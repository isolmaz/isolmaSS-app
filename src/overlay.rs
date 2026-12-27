use crate::annotation::{
    AnnotationKind, AnnotationObject, AnnotationResizeHandle, EditCommand, HistoryManager,
    MergeKey, ToolKind, covered_annotations, follow_region, snap_angle_45, snap_square,
};
use crate::capture::{CaptureBuffer, Monitor, Rect, SelectionHitZone};
use crate::clipboard::copy_image;
use crate::hotkey::{
    WM_OVERLAY_CHAR, WM_OVERLAY_KEYDOWN, register_overlay, set_overlay_ime_composing,
    set_overlay_text_editing, unregister_overlay,
};
use crate::ocr::Intent;
use crate::save::Destination;
use crate::settings::{SaveFormat, Settings, show_settings_dialog};
use crate::toolbar::{MORE_TOOLS, Toolbar, ToolbarAction, ToolbarButton, ToolbarItem};
use crate::window_snap::{WindowInfo, get_visible_windows, snap_area};
use std::ffi::c_void;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
    RECT as WIN_RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, GdiFlush, GetDC,
    GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, HMONITOR, HRGN, IntersectClipRect, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, RDW_INTERNALPAINT, RGBQUAD,
    RedrawWindow, ReleaseDC, RestoreDC, SRCCOPY, SaveDC, ScreenToClient, SelectObject,
};
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_CONTROL, ReleaseCapture, SetCapture, SetFocus, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_DOWN, VK_ESCAPE, VK_OEM_COMMA, VK_RETURN, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow,
    EVENT_OBJECT_LIVEREGIONCHANGED, GWLP_USERDATA, GetCaretBlinkTime, GetCursorPos,
    GetWindowLongPtrW, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW,
    IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IsWindow, KillTimer, LWA_ALPHA, LoadCursorW, MA_ACTIVATE,
    OBJID_CLIENT, PostMessageW, RegisterClassExW, SM_CXDRAG, SM_CYDRAG, SW_SHOW, SetCursor,
    SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

mod frame;
mod magnifier;
mod mouse;
mod recognition;
mod render;
mod session;
mod window;
use recognition::{RecognitionJob, RecognitionState};
pub use session::{measure_overlay, show_overlay_session};

#[cfg(test)]
mod action_tests;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod mouse_tests;
#[cfg(test)]
mod recognition_tests;
#[cfg(test)]
mod test_support;

const OVERLAY_CLASS_NAME: windows::core::PCWSTR = w!("isolmaSS_OverlayClass");

const DEFAULT_FONT_SIZE: i32 = 22;
const DEFAULT_BLUR_BLOCK: i32 = 12;
const CARET_TIMER: usize = 1;
const FADE_TIMER: usize = 2;
const NOTICE_TIMER: usize = 3;
/// How long a transient notice stays on screen.
const NOTICE_MS: u32 = 1500;
/// Length of the dimming fade-in when the overlay opens.
const FADE_IN_MS: u32 = 120;
/// Fade timer period, about one display frame.
const FADE_STEP_MS: u32 = 16;
/// `wParam` flag of the mouse messages: Shift is held.
const MK_SHIFT: usize = 0x0004;
const WM_EDITOR_SETTINGS: u32 = 0x8000 + 301;
const WM_EDITOR_ERROR: u32 = 0x8000 + 302;
const WM_EDITOR_SAVE_AS: u32 = 0x8000 + 303;
const WM_EDITOR_PICK_COLOR: u32 = 0x8000 + 304;
const WM_EDITOR_CLOUD_SETUP: u32 = 0x8000 + 305;
/// Opens the command menu. It is posted because the menu runs a message loop of its own, which
/// must not start while a handler has the state borrowed.
const WM_EDITOR_MENU: u32 = 0x8000 + 306;
/// The editor became the active window (`wParam` 1) or stopped being it (0).
const WM_EDITOR_ACTIVATED: u32 = 0x8000 + 307;
/// The displays changed; posted, so that Windows has moved the windows before it is handled.
const WM_EDITOR_DISPLAYS: u32 = 0x8000 + 308;
/// The window has to move to show the region; posted, because moving it sends it messages, which
/// must not arrive while a handler has the state borrowed.
const WM_EDITOR_PLACE: u32 = 0x8000 + 309;
const WM_EDITOR_PIN: u32 = 0x8000 + 330;
/// Asks for the password and the expiry of an upload; posted because the dialog has a message
/// loop of its own.
const WM_EDITOR_UPLOAD_OPTIONS: u32 = 0x8000 + 340;
/// Posted by the text recognition worker: `lParam` is the id of the finished job.
const WM_EDITOR_RECOGNIZED: u32 = 0x8000 + 360;
thread_local! { static ACTION_ERROR: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) }; }
// Whether the editor holds the mouse for a press whose release it still waits for. It lives
// outside `OverlayState` because letting go of the mouse sends `WM_CAPTURECHANGED` at once,
// while that state is borrowed.
thread_local! { static MOUSE_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// Keeps the mouse messages of a press coming to `hwnd`, wherever the pointer goes.
fn hold_mouse(hwnd: HWND) {
    unsafe { SetCapture(hwnd) };
    MOUSE_HELD.set(true);
}

/// Lets go of the mouse. The flag goes first, so the `WM_CAPTURECHANGED` this sends is not
/// read as a mouse taken away; a mouse something else holds by now is left to it.
fn release_mouse() {
    if MOUSE_HELD.take() {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

/// Whether a dialog on top of the editor keeps `message` from it: input, and what a key or a
/// click before the dialog still asks for. Cloudflare setup goes through, because an upload
/// waits for it.
fn is_kept_from_editor(message: u32) -> bool {
    matches!(
        message,
        WM_OVERLAY_KEYDOWN
            | WM_OVERLAY_CHAR
            | WM_CHAR
            | WM_KEYDOWN
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_MOUSEMOVE
            | WM_MOUSEWHEEL
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONUP
            | WM_TIMER
            | WM_EDITOR_SETTINGS
            | WM_EDITOR_PICK_COLOR
            | WM_EDITOR_SAVE_AS
            | WM_EDITOR_MENU
            | WM_EDITOR_PIN
            | WM_EDITOR_UPLOAD_OPTIONS
    )
}

/// Queues one of the `WM_EDITOR_*` requests that need no further data.
fn post_request(hwnd: HWND, message: u32) {
    unsafe {
        let _ = PostMessageW(hwnd, message, WPARAM(0), LPARAM(0));
    }
}

/// Names the editor window `text`. Screen readers read the name when the window gets the
/// focus.
fn name_window(hwnd: HWND, text: &str) {
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(text));
    }
}

/// The name of the editor window while it has nothing to say.
fn editor_name() -> &'static str {
    crate::i18n::t("Screenshot editor. F10 lists all commands.")
}

/// Has screen readers read `text`, which the editor only paints. Its window is a live region:
/// its name is read out when this event says that it changed.
fn say(hwnd: HWND, text: &str) {
    name_window(hwnd, text);
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_LIVEREGIONCHANGED,
            hwnd,
            OBJID_CLIENT.0,
            CHILDID_SELF as i32,
        );
    }
}

/// The pointer's screen position; a point outside every monitor when Windows cannot tell.
fn pointer_on_screen() -> (i32, i32) {
    let mut point = windows::Win32::Foundation::POINT::default();
    unsafe { GetCursorPos(&mut point) }.map_or((i32::MIN, i32::MIN), |()| (point.x, point.y))
}

pub fn tool_for_key(vk: u32) -> Option<ToolKind> {
    match vk {
        0x56 => Some(ToolKind::Select),
        0x52 => Some(ToolKind::Rectangle),
        0x41 => Some(ToolKind::Arrow),
        0x45 => Some(ToolKind::Ellipse),
        0x4c => Some(ToolKind::Line),
        0x50 => Some(ToolKind::Pen),
        0x54 => Some(ToolKind::Text),
        0x48 => Some(ToolKind::Highlight),
        0x4e => Some(ToolKind::Step),
        0x42 => Some(ToolKind::Blur),
        0x4d => Some(ToolKind::Redact),
        0x49 => Some(ToolKind::ColorPicker),
        _ => None,
    }
}

/// The tool a new editor starts with. The colour picker is a detour the editor never
/// saves, so a settings file that names it falls back to the default tool.
fn initial_tool(saved: ToolKind) -> ToolKind {
    if saved == ToolKind::ColorPicker {
        ToolKind::default()
    } else {
        saved
    }
}

pub fn is_editor_shortcut(vk: u32, modifiers: u32, editing: bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_SHIFT, MOD_WIN};
    if modifiers & (MOD_ALT.0 | MOD_WIN.0) != 0 {
        return false;
    }
    if modifiers & MOD_CONTROL.0 != 0 {
        matches!(
            vk,
            0x41 | 0x42 | 0x43 | 0x53 | 0x54 | 0x55 | 0x5a | 0x59 | 0xbc | 37..=40
        ) || modifiers & MOD_SHIFT.0 != 0 && vk == 0x52
            || editing && matches!(vk, 0x56 | 0x58 | 8 | 46)
    } else {
        matches!(vk, 8 | 13 | 27 | 35..=40 | 46)
            || !editing && (vk == u32::from(VK_TAB.0) || tool_for_key(vk).is_some())
    }
}

/// Whether holding this shortcut down repeats it: the arrows, Backspace, Delete, undo and redo.
/// Everything else runs once per press, so a held key neither uploads twice nor closes the
/// editor right after committing a text.
pub fn is_repeating_shortcut(vk: u32, modifiers: u32) -> bool {
    matches!(vk, 8 | 37..=40 | 46) || modifiers & MOD_CONTROL.0 != 0 && matches!(vk, 0x59 | 0x5a)
}

fn rects_intersect(a: &Rect, b: &Rect) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.left < b.right
        && b.left < a.right
        && a.top < b.bottom
        && b.top < a.bottom
}

/// What an annotation is called when it is selected with the keyboard.
fn annotation_name(kind: &AnnotationKind) -> &'static str {
    match kind {
        AnnotationKind::Rectangle { .. } => crate::i18n::t("Frame"),
        AnnotationKind::Arrow { .. } => crate::i18n::t("Arrow"),
        AnnotationKind::Ellipse { .. } => crate::i18n::t("Ellipse"),
        AnnotationKind::Line { .. } => crate::i18n::t("Line"),
        AnnotationKind::Pen { .. } => crate::i18n::t("Pen"),
        AnnotationKind::Highlight { .. } => crate::i18n::t("Highlighter"),
        AnnotationKind::Step { .. } => crate::i18n::t("Numbered step"),
        AnnotationKind::Text { .. } => crate::i18n::t("Text"),
        AnnotationKind::Blur { .. } => crate::i18n::t("Blur"),
        AnnotationKind::Redact { .. } => crate::i18n::t("Redact"),
    }
}

/// The commands without a button, each after the command it follows in the command menu.
const MENU_COMMANDS: &[(ToolbarAction, ToolbarAction)] = &[
    (ToolbarAction::Save, ToolbarAction::SaveAs),
    (ToolbarAction::Upload, ToolbarAction::UploadOptions),
    (ToolbarAction::UploadOptions, ToolbarAction::Pin),
    (ToolbarAction::Pin, ToolbarAction::RedactSensitive),
    (ToolbarAction::RedactSensitive, ToolbarAction::SelectMonitor),
];

/// A row of the command menu that has no button on screen.
fn menu_row(item: ToolbarItem, is_enabled: bool, is_checked: bool) -> ToolbarButton {
    ToolbarButton {
        item,
        rect: Rect::default(),
        is_enabled,
        is_checked,
    }
}

/// Edge length of a selection grip; `Rect::hit_test_selection` uses half of it.
fn selection_handle_size(dpi: u32) -> i32 {
    (8 * dpi as i32 / 96).max(8)
}

/// Grips sit on the accent frame drawn around the selection, so the zones follow it.
fn hit_selection(selection: &Rect, pt: (i32, i32), dpi: u32) -> SelectionHitZone {
    selection.selection_frame(dpi).hit_test_selection(
        pt,
        4 * dpi as i32 / 96,
        selection_handle_size(dpi),
    )
}

/// Half size, in pixels, of an object's resize grip and its hit tolerance.
fn object_grip_radius(dpi: u32) -> i32 {
    4 * dpi as i32 / 96
}

/// Places the "W × H px" readout outside `selection`, where it covers nothing of the image. The
/// first place in a fixed order wins that fits `viewport` and clears every obstacle (the toolbar
/// panels, the width wheel): above and then below the selection, flush with its left and then its
/// right edge; past an obstacle along its lower and then its upper edge; beside it, level with
/// its top and then its bottom; past an obstacle, beyond the end of the edge. `None` without such
/// a place, as for a selection that fills the work area.
fn place_capture_hud(
    selection: Rect,
    viewport: Rect,
    dpi: u32,
    obstacles: &[Rect],
) -> Option<Rect> {
    let scale = |value: i32| (value * dpi as i32 / 96).max(1);
    let width = scale(136).min(viewport.width().max(1));
    let height = scale(28);
    let air = scale(8);
    // Clears the frame around the selection and the grips on it.
    let gap = Rect::selection_frame_thickness(dpi) + selection_handle_size(dpi) / 2 + scale(4);
    let (above, below) = (selection.top - gap - height, selection.bottom + gap);
    let max_x = (viewport.right - width).max(viewport.left);
    let max_y = (viewport.bottom - height).max(viewport.top);
    let flush = [above, below].into_iter().flat_map(|y| {
        [selection.left, selection.right - width].map(|x| (x.clamp(viewport.left, max_x), y))
    });
    let past_obstacles = [below, above].into_iter().flat_map(|y| {
        let shown = obstacles.iter().filter(|obstacle| !obstacle.is_empty());
        shown.flat_map(move |panel| [(panel.left - air - width, y), (panel.right + air, y)])
    });
    let along_the_edge = past_obstacles
        .clone()
        .filter(|&(x, _)| x < selection.right && x + width > selection.left);
    let beside = [selection.top, selection.bottom - height]
        .into_iter()
        .flat_map(|y| {
            let y = y.clamp(viewport.top, max_y);
            [
                (selection.left - gap - width, y),
                (selection.right + gap, y),
            ]
        });
    flush
        .chain(along_the_edge)
        .chain(beside)
        .chain(past_obstacles)
        .map(|(x, y)| Rect::new(x, y, x + width, y + height))
        .find(|place| {
            place.left >= viewport.left
                && place.top >= viewport.top
                && place.right <= viewport.right
                && place.bottom <= viewport.bottom
                && !obstacles
                    .iter()
                    .any(|blocked| rects_intersect(place, blocked))
        })
}

/// Places the transient notice of `size` beside the action bar `bar`, `gap` away from it:
/// on the side away from `selection` first, centred on the bar, then flush with either end.
/// The first spot that fits `viewport` and clears every obstacle (the tool rail, the width
/// wheel, the size readout) wins; otherwise the preferred spot is pushed into the viewport.
fn place_notice(
    size: (i32, i32),
    bar: Rect,
    selection: Rect,
    viewport: Rect,
    obstacles: &[Rect],
    gap: i32,
) -> Rect {
    let (width, height) = size;
    let max_x = (viewport.right - width).max(viewport.left);
    let max_y = (viewport.bottom - height).max(viewport.top);
    let at = |x: i32, y: i32| {
        let x = x.clamp(viewport.left, max_x);
        Rect::new(x, y, x + width, y + height)
    };
    let below = bar.bottom + gap;
    let above = bar.top - gap - height;
    let (first, second) = if bar.top + bar.bottom >= selection.top + selection.bottom {
        (below, above)
    } else {
        (above, below)
    };
    let columns = [
        (bar.left + bar.right - width) / 2,
        bar.left,
        bar.right - width,
    ];
    [first, second]
        .into_iter()
        .flat_map(|y| columns.into_iter().map(move |x| at(x, y)))
        .find(|spot| {
            spot.top >= viewport.top
                && spot.bottom <= viewport.bottom
                && !obstacles
                    .iter()
                    .any(|blocked| rects_intersect(spot, blocked))
        })
        .unwrap_or_else(|| at(columns[0], first.clamp(viewport.top, max_y)))
}

/// Pointer travel, in pixels, that turns a click into a drag (`SM_CXDRAG`/`SM_CYDRAG`).
pub(crate) fn drag_threshold(dpi: u32) -> (i32, i32) {
    unsafe {
        (
            windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXDRAG, dpi).max(1),
            windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CYDRAG, dpi).max(1),
        )
    }
}

pub(crate) fn exceeds_drag_threshold(
    origin: (i32, i32),
    pt: (i32, i32),
    threshold: (i32, i32),
) -> bool {
    (pt.0 - origin.0).abs() > threshold.0 || (pt.1 - origin.1).abs() > threshold.1
}

/// Distance from the pressed point to the edge being resized, so the edge keeps that
/// offset from the pointer instead of snapping to it.
fn resize_grab_offset(zone: SelectionHitZone, selection: Rect, press: (i32, i32)) -> (i32, i32) {
    let edge_x = match zone {
        SelectionHitZone::TopLeftCorner
        | SelectionHitZone::BottomLeftCorner
        | SelectionHitZone::LeftEdge => selection.left,
        SelectionHitZone::TopRightCorner
        | SelectionHitZone::BottomRightCorner
        | SelectionHitZone::RightEdge => selection.right,
        _ => press.0,
    };
    let edge_y = match zone {
        SelectionHitZone::TopLeftCorner
        | SelectionHitZone::TopRightCorner
        | SelectionHitZone::TopEdge => selection.top,
        SelectionHitZone::BottomLeftCorner
        | SelectionHitZone::BottomRightCorner
        | SelectionHitZone::BottomEdge => selection.bottom,
        _ => press.1,
    };
    (press.0 - edge_x, press.1 - edge_y)
}

/// Clamps `pt` into `bounds`, edges included.
fn clamp_point(pt: (i32, i32), bounds: Rect) -> (i32, i32) {
    (
        pt.0.clamp(bounds.left, bounds.right.max(bounds.left)),
        pt.1.clamp(bounds.top, bounds.bottom.max(bounds.top)),
    )
}

/// The last pixel column and row of `selection`: inclusive bounds for pixel positions.
fn pixel_bounds(selection: Rect) -> Rect {
    Rect::new(
        selection.left,
        selection.top,
        selection.right - 1,
        selection.bottom - 1,
    )
}

/// Whether the pointer can stand on the pixel (`x`, `y`) of `capture`.
fn on_screen(capture: &CaptureBuffer, x: i32, y: i32) -> bool {
    capture
        .monitors
        .iter()
        .any(|monitor| monitor.bounds.contains(x + capture.x, y + capture.y))
}

/// Where a drag from `start` reaches with the pointer at `pt`. The right and bottom edges of
/// a rectangle lie past its pixels, but the pointer stops on the last pixel of the screen, so
/// there it reaches the edge behind that pixel.
fn drag_reach(capture: &CaptureBuffer, start: (i32, i32), pt: (i32, i32)) -> (i32, i32) {
    (
        pt.0 + i32::from(pt.0 > start.0 && !on_screen(capture, pt.0 + 1, pt.1)),
        pt.1 + i32::from(pt.1 > start.1 && !on_screen(capture, pt.0, pt.1 + 1)),
    )
}

/// The region a drag from `start` to the pointer at `pt` selects; Shift makes it square.
fn dragged_region(
    capture: &CaptureBuffer,
    start: (i32, i32),
    pt: (i32, i32),
    shift_down: bool,
) -> Rect {
    // Dragged to the left or up, the press is the right or bottom end.
    let anchor = drag_reach(capture, pt, start);
    let end = drag_reach(capture, start, pt);
    Rect::normalized(
        anchor,
        if shift_down {
            snap_square(anchor, end)
        } else {
            end
        },
    )
    .clamp(capture.width, capture.height)
}

/// Where an edge or corner that was grabbed `grab` away goes for the pointer at `pt`: it keeps
/// that distance, except on the border of the screen. The pointer cannot go on from there, but
/// the edge has to reach it.
fn grabbed_edge(capture: &CaptureBuffer, pt: (i32, i32), grab: (i32, i32)) -> (i32, i32) {
    let axis = |at: i32, grab: i32, before: bool, after: bool| match (before, after) {
        (false, _) => at,
        (true, false) => at + 1,
        (true, true) => at - grab,
    };
    (
        axis(
            pt.0,
            grab.0,
            on_screen(capture, pt.0 - 1, pt.1),
            on_screen(capture, pt.0 + 1, pt.1),
        ),
        axis(
            pt.1,
            grab.1,
            on_screen(capture, pt.0, pt.1 - 1),
            on_screen(capture, pt.0, pt.1 + 1),
        ),
    )
}

/// How far an object that spans `object` on one axis moves for a requested `delta` without
/// leaving `limit`. One that already sticks out is not pulled in, and one longer than the
/// limit stays.
fn move_within(delta: i32, object: (i32, i32), limit: (i32, i32)) -> i32 {
    let (low, high) = (limit.0 - object.0, limit.1 - object.1);
    if low > high {
        0
    } else {
        delta.clamp(low.min(0), high.max(0))
    }
}

/// The corner a frame pressed at `start` keeps while it is dragged to `end`. Dragged to the
/// left or up from the last pixel column or row of `region`, the frame includes that pixel, so
/// the corner is the edge behind it.
fn frame_anchor(start: (i32, i32), end: (i32, i32), region: Rect) -> (i32, i32) {
    let last = pixel_bounds(region);
    (
        start.0 + i32::from(start.0 == last.right && end.0 < start.0),
        start.1 + i32::from(start.1 == last.bottom && end.1 < start.1),
    )
}

/// The frame a drag from `start` to `end` spans inside `region`.
fn frame_between(start: (i32, i32), end: (i32, i32), region: Rect) -> Rect {
    Rect::normalized(frame_anchor(start, end, region), end)
}

/// Where the drag of a frame, ellipse, blur or redaction from `start` ends for the pointer at
/// `pt`: Shift makes the shape square, and the point stays inside `region`.
fn frame_drag_end(start: (i32, i32), pt: (i32, i32), shift_down: bool, region: Rect) -> (i32, i32) {
    clamp_point(
        if shift_down {
            snap_square(frame_anchor(start, pt, region), pt)
        } else {
            pt
        },
        region,
    )
}

/// Where an arrow or line drag from `start` ends for the pointer at `pt`: Shift snaps it to
/// the nearest 45 degrees, and the point stays on a pixel of `region`.
fn segment_drag_end(
    start: (i32, i32),
    pt: (i32, i32),
    shift_down: bool,
    region: Rect,
) -> (i32, i32) {
    clamp_point(
        if shift_down {
            snap_angle_45(start, pt)
        } else {
            pt
        },
        pixel_bounds(region),
    )
}

/// The rectangle a released frame, ellipse, blur or redaction drag leaves; `None` when it is
/// under 6 px on a side.
fn dragged_frame(
    start: (i32, i32),
    current: (i32, i32),
    shift_down: bool,
    region: Rect,
) -> Option<Rect> {
    let end = frame_drag_end(start, current, shift_down, region);
    let frame = frame_between(start, end, region);
    (frame.width() >= 6 && frame.height() >= 6).then_some(frame)
}

/// The ends a released arrow or line drag leaves; `None` when they are under 3 px apart on
/// both axes.
fn dragged_segment(
    start: (i32, i32),
    current: (i32, i32),
    shift_down: bool,
    region: Rect,
) -> Option<((i32, i32), (i32, i32))> {
    let end = segment_drag_end(start, current, shift_down, region);
    ((end.0 - start.0).abs() >= 3 || (end.1 - start.1).abs() >= 3).then_some((start, end))
}

/// How many pixels of `area` the `monitors` show.
fn shown_pixels(monitors: &[Monitor], area: Rect) -> i64 {
    monitors
        .iter()
        .map(|monitor| monitor.bounds.intersection(&area))
        .map(|part| i64::from(part.width()) * i64::from(part.height()))
        .sum()
}

/// How far the window has to move from the captured area for `region`, a rectangle of the screen
/// that was captured with the monitors `before`, to be seen on those connected `now`. They may
/// show as much of it as before. Otherwise it goes onto the one that shows most of it, else onto
/// the primary one, with its top-left corner when it is larger.
fn offset_onto_screen(region: Rect, before: &[Monitor], now: &[Monitor]) -> (i32, i32) {
    if shown_pixels(now, region) >= shown_pixels(before, region) {
        return (0, 0);
    }
    let shown_on = |monitor: &Monitor| shown_pixels(std::slice::from_ref(monitor), region);
    let Some(target) = now
        .iter()
        .max_by_key(|monitor| (shown_on(monitor), monitor.primary))
    else {
        return (0, 0);
    };
    let onto = |start: i32, end: i32, low: i32, high: i32| {
        start.min(high - (end - start)).max(low) - start
    };
    let target = target.bounds;
    (
        onto(region.left, region.right, target.left, target.right),
        onto(region.top, region.bottom, target.top, target.bottom),
    )
}

/// `selection`, in client coordinates of a window that covers `window`, on the screen.
fn selection_screen_rect(window: Rect, selection: Rect) -> WIN_RECT {
    WIN_RECT {
        left: selection.left + window.left,
        top: selection.top + window.top,
        right: selection.right + window.left,
        bottom: selection.bottom + window.top,
    }
}

fn selection_monitor_dpi(window: Rect, selection: Rect, fallback: u32) -> u32 {
    let screen_selection = selection_screen_rect(window, selection);
    let monitor = unsafe { MonitorFromRect(&screen_selection, MONITOR_DEFAULTTONEAREST) };
    monitor_dpi(monitor, fallback)
}

/// Effective DPI of `monitor`, `fallback` when Windows cannot tell.
fn monitor_dpi(monitor: HMONITOR, fallback: u32) -> u32 {
    let mut dpi_x = fallback;
    let mut dpi_y = fallback;
    if unsafe {
        windows::Win32::UI::HiDpi::GetDpiForMonitor(
            monitor,
            windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI,
            &mut dpi_x,
            &mut dpi_y,
        )
    }
    .is_ok()
    {
        dpi_x.max(48)
    } else {
        fallback
    }
}

fn selection_work_viewport(window: Rect, selection: Rect) -> Rect {
    let screen_selection = selection_screen_rect(window, selection);
    let monitor = unsafe { MonitorFromRect(&screen_selection, MONITOR_DEFAULTTONEAREST) };
    monitor_work_viewport(monitor, window)
}

/// Work area of `monitor` in client coordinates of a window that covers `window`; all of it when
/// Windows cannot report it or when the monitor was attached after the capture and lies outside.
fn monitor_work_viewport(monitor: HMONITOR, window: Rect) -> Rect {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // Left empty when the call fails.
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    let work = Rect::new(
        info.rcWork.left - window.left,
        info.rcWork.top - window.top,
        info.rcWork.right - window.left,
        info.rcWork.bottom - window.top,
    )
    .clamp(window.width(), window.height());
    if work.is_empty() {
        Rect::new(0, 0, window.width(), window.height())
    } else {
        work
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    Hovering,
    DraggingSelection,
    SelectionActive,
}

#[derive(Debug, Clone)]
enum InProgressDrawing {
    Rectangle {
        start: (i32, i32),
        current: (i32, i32),
    },
    Ellipse {
        start: (i32, i32),
        current: (i32, i32),
    },
    Arrow {
        start: (i32, i32),
        current: (i32, i32),
    },
    Line {
        start: (i32, i32),
        current: (i32, i32),
    },
    Pen {
        points: Vec<(i32, i32)>,
    },
    Blur {
        start: (i32, i32),
        current: (i32, i32),
        redact: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragSelectionAction {
    Move,
    Resize(SelectionHitZone),
}

#[derive(Debug)]
struct DragSelectionState {
    original_selection: Rect,
    action: DragSelectionAction,
    last_pos: (i32, i32),
    /// Pointer offset from the grabbed edge at press time (resizes only).
    grab: (i32, i32),
    /// The annotations that were covered at press time; they do not follow a move.
    covered: Vec<usize>,
}

impl DragSelectionState {
    fn new(
        selection: Rect,
        action: DragSelectionAction,
        press: (i32, i32),
        objects: &[AnnotationObject],
    ) -> Self {
        let (grab, covered) = match action {
            DragSelectionAction::Move => ((0, 0), covered_annotations(objects)),
            DragSelectionAction::Resize(zone) => {
                (resize_grab_offset(zone, selection, press), Vec::new())
            }
        };
        Self {
            original_selection: selection,
            action,
            last_pos: press,
            grab,
            covered,
        }
    }
}

/// Everything a discarded selection held, kept so Ctrl+Z can bring it back.
struct DiscardedSession {
    selection: Rect,
    objects: Vec<AnnotationObject>,
    history: HistoryManager,
    /// The automatic redaction still running for it; the boxes are added here.
    redaction: Option<RecognitionJob>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    CancelledGesture,
    CancelledTextEdit,
    CancelledThicknessEdit,
    DeselectedObject(usize),
    CancelledSelection,
    CloseOverlay,
}

mod text;
pub use text::TextEditState;

#[derive(Debug, Clone, Copy)]
enum DragObjectAction {
    Move,
    /// The grip being dragged and the pointer's offset from the geometry it moves at press
    /// time ([`AnnotationObject::resize_grab`]).
    Resize(AnnotationResizeHandle, (i32, i32)),
}

#[derive(Debug, Clone)]
struct DragObjectState {
    id: usize,
    action: DragObjectAction,
    last_pos: (i32, i32),
    /// The pointer has left the click threshold around the press. Until then nothing moves
    /// and `last_pos` is the press.
    moved: bool,
    original_kind: AnnotationKind,
}

/// Blink period for the system caret blink time: `INFINITE` turns blinking off, 0 is a
/// failed query and falls back to the Windows default.
fn caret_blink_interval(blink_time: u32) -> Option<u32> {
    match blink_time {
        u32::MAX => None,
        0 => Some(500),
        milliseconds => Some(milliseconds),
    }
}

/// Starts or restarts the caret blink cycle at the system rate. Restarting makes the
/// caret solid for a whole period after every edit; with blinking off it stays solid.
fn start_caret_timer(hwnd: HWND) {
    set_caret_timer(hwnd, caret_blink_interval(unsafe { GetCaretBlinkTime() }));
}

/// Runs the caret timer at `interval` milliseconds, or stops it for `None`.
fn set_caret_timer(hwnd: HWND, interval: Option<u32>) {
    unsafe {
        match interval {
            Some(interval) => {
                let _ = SetTimer(hwnd, CARET_TIMER, interval, None);
            }
            None => {
                let _ = KillTimer(hwnd, CARET_TIMER);
            }
        }
    }
}

/// Window opacity `elapsed_ms` into the opening fade: eases out from nearly clear to opaque.
fn fade_alpha(elapsed_ms: u32) -> u8 {
    let progress = elapsed_ms.min(FADE_IN_MS) as f32 / FADE_IN_MS as f32;
    let eased = 1.0 - (1.0 - progress) * (1.0 - progress);
    (1.0 + 254.0 * eased).round() as u8
}

/// Hands the keyboard to a text box that opens: the caret blinks and the IME works.
fn start_text_input(hwnd: HWND) {
    text::enable_ime(hwnd, true);
    set_overlay_text_editing(true);
    start_caret_timer(hwnd);
}

/// Stops the caret timer and hands the keyboard back to shortcuts. The IME is off outside text
/// boxes; whatever it was still composing is dropped.
fn stop_text_input(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, CARET_TIMER);
    }
    text::take_composition(hwnd);
    text::enable_ime(hwnd, false);
    set_overlay_text_editing(false);
    set_overlay_ime_composing(false);
}

/// Names an open editor to what can outlive it, such as a save. The window handle alone would not
/// do: Windows gives that of a closed window to a new one, which can be the next editor.
pub struct EditorLink {
    window: HWND,
    open: Weak<()>,
}

impl EditorLink {
    /// The window of the editor; `None` once that has closed or is about to.
    pub fn window(&self) -> Option<HWND> {
        let open = self.open.strong_count() > 0 && unsafe { IsWindow(self.window) }.as_bool();
        open.then_some(self.window)
    }
}

pub struct OverlayState {
    capture: Rc<CaptureBuffer>,
    /// How far the window is from the area it was captured from: (0, 0) unless the display with
    /// the region is gone.
    window_offset: (i32, i32),
    /// The connected monitors; `None` until they change while the editor is open.
    displays: Option<Vec<Monitor>>,
    mode: OverlayMode,
    drag_start: Option<(i32, i32)>,
    committed_selection: Option<Rect>,
    hover_snap_rect: Option<Rect>,
    visible_windows: Vec<WindowInfo>,
    dpi: u32,

    settings: Settings,
    active_tool: ToolKind,
    active_color: [u8; 4],
    active_thickness: i32,
    /// `Some` while the line-width wheel is open; holds digits typed into it.
    thickness_input: Option<String>,
    thickness_drag: Option<ThicknessDrag>,
    thickness_wheel_remainder: i32,
    thickness_drag_original: Option<(usize, AnnotationKind)>,
    objects: Vec<AnnotationObject>,
    selected_id: Option<usize>,
    next_id: usize,
    history: HistoryManager,

    drawing_shape: Option<InProgressDrawing>,
    dragging_object: Option<DragObjectState>,
    dragging_selection: Option<DragSelectionState>,
    text_edit: Option<TextEditState>,
    /// The button went down inside the text box: moving the pointer extends the selection.
    text_dragging: bool,
    /// Start of the opening fade; `None` once the overlay is fully opaque.
    fade_started: Option<std::time::Instant>,
    /// A press outside the selection becomes a new region only once the pointer drags.
    pending_reselect: Option<(i32, i32)>,
    /// A new region was started outside the previous session; Esc puts that session back.
    reselecting: bool,
    /// The sessions Esc and new regions discarded, the latest last.
    discarded_sessions: Vec<DiscardedSession>,
    last_down_mode: Option<OverlayMode>,

    toolbar: Option<Toolbar>,
    /// Size readout placed after the toolbar layout of the latest frame; `None` without a target
    /// or without room outside it.
    hud_rect: Option<Rect>,
    tools_expanded: bool,
    /// The tool the colour picker interrupted; `Some` exactly while the picker is active.
    tool_before_pick: Option<ToolKind>,
    /// Transient confirmation near the toolbar; `NOTICE_TIMER` clears it.
    notice: Option<String>,
    /// Where the latest frame placed the notice.
    notice_rect: Option<Rect>,

    mem_dc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    bits_ptr: *mut u8,

    committed_result: bool,
    /// What each [`EditorLink`] to this editor lives by; `None` once the image was handed to its
    /// upload card or pin and the window is about to close.
    open: Option<Rc<()>>,
    setup_pending: bool,
    /// The state has changed since the back buffer was drawn.
    scene_dirty: bool,
    /// The frame that the back buffer shows; `None` while it holds something else.
    painted: Option<frame::Painted>,
    /// The part of the back buffer that the window does not show yet.
    unshown: Rect,
    /// The whole capture with the finished annotations, redactions aside, and nothing of the
    /// editor; empty until there are annotations. It belongs to `painted`.
    base_cache: Vec<u8>,
    /// Where the pointer is; outside the capture until it moves.
    pointer: (i32, i32),
    preferences_dirty: bool,
    recognition: RecognitionState,
}

/// A press on the line-width wheel: dragging scrolls it, a plain click picks the row.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ThicknessDrag {
    start_y: i32,
    start_value: i32,
    picked: i32,
    moved: bool,
}

impl Drop for OverlayState {
    fn drop(&mut self) {
        unregister_overlay();
        set_overlay_ime_composing(false);
        crate::drawing::clear_text_metrics();
        unsafe {
            if !self.mem_dc.0.is_null() {
                SelectObject(self.mem_dc, self.old_bmp);
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.dib.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.dib.0));
            }
        }
    }
}

impl OverlayState {
    /// Aborts the gesture in progress and puts back the state it started from.
    fn cancel_active_gesture(&mut self) -> bool {
        let mut cancelled = self.pending_reselect.take().is_some();
        cancelled |= self
            .toolbar
            .as_mut()
            .and_then(|toolbar| toolbar.pressed_item.take())
            .is_some();
        cancelled |= self.drawing_shape.take().is_some();
        if let Some(drag) = self.dragging_object.take() {
            if let Some(object) = self.objects.iter_mut().find(|object| object.id == drag.id) {
                object.kind = drag.original_kind;
            }
            cancelled = true;
        }
        if let Some(drag) = self.dragging_selection.take() {
            if drag.action == DragSelectionAction::Move
                && let Some(current) = self.committed_selection
            {
                let dx = drag.original_selection.left - current.left;
                let dy = drag.original_selection.top - current.top;
                follow_region(&mut self.objects, &drag.covered, dx, dy);
            }
            self.committed_selection = Some(drag.original_selection);
            cancelled = true;
        }
        if let Some(drag) = self.thickness_drag.take() {
            if let Some((id, kind)) = self.thickness_drag_original.take()
                && let Some(object) = self.objects.iter_mut().find(|object| object.id == id)
            {
                object.kind = kind;
            }
            self.active_thickness = drag.start_value;
            cancelled = true;
        }
        if self.reselecting {
            cancelled |= self.restore_discarded_session();
        }
        cancelled |= self.leave_color_picker();
        if cancelled {
            release_mouse();
        }
        cancelled
    }

    /// Something else took the mouse in the middle of a press, so its release never comes:
    /// puts back what the gesture started from.
    fn lose_mouse(&mut self, hwnd: HWND) {
        self.text_dragging = false;
        self.cancel_active_gesture();
        // A first region being dragged has nothing to go back to.
        if self.mode == OverlayMode::DraggingSelection {
            self.discard_session();
        }
        self.redraw(hwnd);
    }

    /// Moves `region`, the committed selection, by `(dx, dy)` as far as the capture allows,
    /// and the annotations that follow it, which the `covered` ones do not. Returns how far it
    /// went.
    fn move_region(&mut self, region: Rect, dx: i32, dy: i32, covered: &[usize]) -> (i32, i32) {
        let dx = dx.clamp(-region.left, self.capture.width - region.right);
        let dy = dy.clamp(-region.top, self.capture.height - region.bottom);
        self.committed_selection = Some(Rect::new(
            region.left + dx,
            region.top + dy,
            region.right + dx,
            region.bottom + dy,
        ));
        follow_region(&mut self.objects, covered, dx, dy);
        (dx, dy)
    }

    /// Moves or resizes the pressed object for the pointer at `pt`; history gets one command
    /// on release. `None` while the press is still a click.
    fn drag_object(&mut self, pt: (i32, i32)) -> Option<()> {
        let drag = self.dragging_object.as_mut()?;
        if !drag.moved && !exceeds_drag_threshold(drag.last_pos, pt, drag_threshold(self.dpi)) {
            return None;
        }
        let region = self.committed_selection.unwrap_or_default();
        let object = self
            .objects
            .iter_mut()
            .find(|object| object.id == drag.id)?;
        match drag.action {
            DragObjectAction::Move => {
                let bounds = object.geometry_bounds();
                object.translate(
                    move_within(
                        pt.0 - drag.last_pos.0,
                        (bounds.left, bounds.right),
                        (region.left, region.right),
                    ),
                    move_within(
                        pt.1 - drag.last_pos.1,
                        (bounds.top, bounds.bottom),
                        (region.top, region.bottom),
                    ),
                );
            }
            DragObjectAction::Resize(handle, grab) => {
                // Blur and Redact reach beyond a region that moved away from them; dragging
                // one edge must not cut off that part.
                let limit = match &drag.original_kind {
                    AnnotationKind::Blur { rect, .. } | AnnotationKind::Redact { rect } => {
                        region.union(rect)
                    }
                    _ => region,
                };
                let cursor = grabbed_edge(&self.capture, pt, grab);
                object.resize_from(&drag.original_kind, handle, cursor, limit);
            }
        }
        drag.last_pos = pt;
        drag.moved = true;
        Some(())
    }

    /// Makes `tool` the active tool. The colour picker remembers the tool it interrupted;
    /// choosing any other tool forgets that. The picker only starts over an active
    /// selection, so that Esc without a region still closes the editor.
    fn select_tool(&mut self, tool: ToolKind) {
        if tool != ToolKind::ColorPicker {
            self.tool_before_pick = None;
        } else if self.mode != OverlayMode::SelectionActive {
            return;
        } else if self.tool_before_pick.is_none() {
            self.tool_before_pick = Some(self.active_tool);
        }
        self.active_tool = tool;
        self.selected_id = None;
        self.persist_editor_preferences();
    }

    /// Puts back the tool the colour picker interrupted; false when it is not active.
    fn leave_color_picker(&mut self) -> bool {
        let Some(tool) = self.tool_before_pick.take() else {
            return false;
        };
        self.active_tool = tool;
        true
    }

    /// Copies the colour of the original capture under `pt` as `#RRGGBB`, confirms it in
    /// a notice and goes back to the tool the picker interrupted. The selection and the
    /// annotations stay as they are.
    fn pick_color(&mut self, hwnd: HWND, pt: (i32, i32)) {
        let Some(hex) = self.capture.color_hex_at(pt.0, pt.1) else {
            return;
        };
        match crate::clipboard::copy_text_to_clipboard(Some(hwnd), &hex) {
            Ok(()) => {
                self.leave_color_picker();
                self.show_notice(hwnd, crate::i18n::tf("Copied {}", &[&hex]));
            }
            Err(error) => {
                Self::show_action_error(hwnd, crate::i18n::t("Copy failed"), &error.to_string())
            }
        }
    }

    /// Shows `text` near the toolbar for `NOTICE_MS`; a newer notice restarts the clock.
    fn show_notice(&mut self, hwnd: HWND, text: String) {
        self.notice = Some(text);
        unsafe {
            let _ = SetTimer(hwnd, NOTICE_TIMER, NOTICE_MS, None);
        }
        self.notice_changed(hwnd);
    }

    /// Draws the notice there is now and tells it to screen readers.
    fn notice_changed(&mut self, hwnd: HWND) {
        match self.notice_text() {
            Some(text) => say(hwnd, text),
            None => name_window(hwnd, editor_name()),
        }
        self.redraw(hwnd);
    }

    fn clear_notice(&mut self, hwnd: HWND) {
        unsafe {
            let _ = KillTimer(hwnd, NOTICE_TIMER);
        }
        if self.notice.take().is_some() {
            self.notice_changed(hwnd);
        }
    }

    /// Whether a drawing is being drawn, moved or resized. The toolbar, the size readout and the
    /// notice stay away meanwhile, so they cover nothing of where it goes. Within the click
    /// threshold the press may still become a click.
    fn shape_in_motion(&self) -> bool {
        let threshold = drag_threshold(self.dpi);
        let drawn = match &self.drawing_shape {
            Some(InProgressDrawing::Pen { points }) => points
                .iter()
                .any(|point| exceeds_drag_threshold(points[0], *point, threshold)),
            Some(
                InProgressDrawing::Rectangle { start, current }
                | InProgressDrawing::Ellipse { start, current }
                | InProgressDrawing::Arrow { start, current }
                | InProgressDrawing::Line { start, current }
                | InProgressDrawing::Blur { start, current, .. },
            ) => exceeds_drag_threshold(*start, *current, threshold),
            None => false,
        };
        drawn || self.dragging_object.as_ref().is_some_and(|drag| drag.moved)
    }

    /// Tab and Shift+Tab: selects the next or the previous annotation in the order they were
    /// added, with Select/move, so that the keys for the selected annotation work on it. One
    /// that lies wholly outside the region is left out, as it is for the mouse.
    fn select_next(&mut self, hwnd: HWND, backwards: bool) {
        let Some(region) = self
            .committed_selection
            .filter(|_| self.mode == OverlayMode::SelectionActive)
        else {
            return;
        };
        let shown: Vec<&AnnotationObject> = self
            .objects
            .iter()
            .filter(|object| object.bounds().intersects(&region))
            .collect();
        let count = shown.len();
        if count == 0 {
            return;
        }
        let selected = shown
            .iter()
            .position(|object| Some(object.id) == self.selected_id);
        let next = match selected {
            Some(at) if backwards => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            None if backwards => count - 1,
            None => 0,
        };
        let id = shown[next].id;
        let name = annotation_name(&shown[next].kind);
        if self.active_tool != ToolKind::Select {
            self.select_tool(ToolKind::Select);
        }
        self.selected_id = Some(id);
        let position = crate::i18n::tf("{}, {} of {}", &[&name, &(next + 1), &count]);
        self.show_notice(hwnd, position);
    }

    /// An export succeeded: the result counts as committed, and its region is what
    /// "Capture last region" reopens.
    fn mark_exported(&mut self) {
        self.committed_result = true;
        if let Some(selection) = self.committed_selection {
            crate::capture::remember_last_region(self.capture.screen_rect(selection));
        }
    }

    /// Opens with `region` already selected; the first paint draws it.
    fn preselect(&mut self, region: Rect) {
        self.mode = OverlayMode::SelectionActive;
        self.committed_selection = Some(region);
        self.scene_dirty = true;
    }

    /// Ctrl+A: selects the whole monitor under `cursor`, a screen point. A region that
    /// was already selected changes like it does when resized: undoable, and the
    /// annotations stay where they are.
    fn select_whole_monitor(&mut self, hwnd: HWND, cursor: (i32, i32)) {
        if self.has_active_gesture() {
            return;
        }
        let before = self
            .committed_selection
            .filter(|_| self.mode == OverlayMode::SelectionActive);
        let (dx, dy) = self.window_offset;
        let captured_at = (cursor.0 - dx, cursor.1 - dy);
        let target = self.capture.monitor_selection(captured_at, before);
        self.commit_selection(hwnd, target);
        if let Some(before) = before
            && let Some(after) = self.committed_selection
            && before != after
        {
            self.history.record(EditCommand::Selection {
                before,
                after,
                shift: (0, 0),
                covered: Vec::new(),
            });
        }
    }

    /// Drops the selection and every annotation; Ctrl+Z can bring an active selection back.
    fn discard_session(&mut self) {
        self.set_session_aside();
        self.forget_bare_session();
    }

    /// Forgets the session discarded last when it has no annotations but the one before it
    /// does, so Ctrl+Z goes straight back to the annotations.
    fn forget_bare_session(&mut self) {
        if let [.., earlier, last] = self.discarded_sessions.as_slice()
            && last.objects.is_empty()
            && !earlier.objects.is_empty()
        {
            self.discarded_sessions.pop();
        }
    }

    /// Moves an active selection with everything in it to the discarded sessions and goes
    /// back to choosing a region.
    fn set_session_aside(&mut self) {
        if self.mode == OverlayMode::SelectionActive
            && let Some(selection) = self.committed_selection
        {
            self.discarded_sessions.push(DiscardedSession {
                selection,
                objects: std::mem::take(&mut self.objects),
                history: std::mem::take(&mut self.history),
                redaction: self
                    .recognition
                    .job
                    .take_if(|job| job.intent == Intent::RedactSensitive),
            });
        }
        self.leave_color_picker();
        self.mode = OverlayMode::Hovering;
        self.drag_start = None;
        self.hover_snap_rect = None;
        self.committed_selection = None;
        self.toolbar = None;
        self.hud_rect = None;
        self.objects.clear();
        self.history.clear();
        self.selected_id = None;
        self.drawing_shape = None;
        self.dragging_object = None;
        self.dragging_selection = None;
        self.pending_reselect = None;
        self.reselecting = false;
    }

    /// Puts the session discarded last back in place of the current one.
    pub fn restore_discarded_session(&mut self) -> bool {
        let Some(session) = self.discarded_sessions.pop() else {
            return false;
        };
        self.mode = OverlayMode::SelectionActive;
        self.committed_selection = Some(session.selection);
        self.objects = session.objects;
        self.history = session.history;
        // A running redaction belongs to its session: this one's comes back and that of the
        // session it replaces is dropped.
        if session.redaction.is_some() || self.is_redacting() {
            self.recognition.job = session.redaction;
        }
        self.hover_snap_rect = None;
        self.drag_start = None;
        self.reselecting = false;
        self.selected_id = None;
        true
    }

    /// Starts a new region from `origin`; Esc puts the current session back.
    fn begin_reselect(&mut self, origin: (i32, i32)) {
        self.set_session_aside();
        self.mode = OverlayMode::DraggingSelection;
        self.drag_start = Some(origin);
        self.reselecting = true;
    }

    /// The new region is released: from here on Ctrl+Z puts the previous session back, not Esc.
    fn finish_reselect(&mut self) {
        self.reselecting = false;
        self.forget_bare_session();
    }

    /// Whether Undo has something to do: a step of this session or, when nothing was changed
    /// in it, a discarded session to put back. Steps that can be redone keep a session from
    /// being replaced, because they would be lost with it.
    fn can_undo(&self) -> bool {
        self.history.can_undo() || (self.history.is_empty() && !self.discarded_sessions.is_empty())
    }

    /// Ctrl+Z and the Undo button.
    fn undo(&mut self) {
        if !self.history.undo(&mut self.objects) && self.history.is_empty() {
            self.restore_discarded_session();
        }
        self.finish_history_step();
    }

    /// Ctrl+Y and the Redo button. After a discarded session came back this repeats the steps
    /// that were undone in it; the region it replaced does not return.
    fn redo(&mut self) {
        self.history.redo(&mut self.objects);
        self.finish_history_step();
    }

    fn finish_history_step(&mut self) {
        if let Some(selection) = self.history.take_selection_update() {
            self.committed_selection = Some(selection);
        }
        self.selected_id = None;
    }

    pub fn handle_escape_action(&mut self) -> EscapeAction {
        if self.cancel_active_gesture() {
            EscapeAction::CancelledGesture
        } else if self.thickness_input.take().is_some() {
            set_overlay_text_editing(false);
            EscapeAction::CancelledThicknessEdit
        } else if self.text_edit.take().is_some() {
            EscapeAction::CancelledTextEdit
        } else if let Some(id) = self.selected_id.take() {
            EscapeAction::DeselectedObject(id)
        } else if matches!(
            self.mode,
            OverlayMode::SelectionActive | OverlayMode::DraggingSelection
        ) {
            self.discard_session();
            release_mouse();
            EscapeAction::CancelledSelection
        } else {
            EscapeAction::CloseOverlay
        }
    }

    pub fn create_test_state(capture: Rc<CaptureBuffer>) -> Self {
        Self {
            capture,
            window_offset: (0, 0),
            displays: None,
            mode: OverlayMode::Hovering,
            drag_start: None,
            committed_selection: None,
            hover_snap_rect: None,
            visible_windows: Vec::new(),
            dpi: 96,
            settings: Settings::default(),
            active_tool: ToolKind::Rectangle,
            active_color: [49, 49, 224, 255],
            active_thickness: Settings::default().default_thickness,
            thickness_input: None,
            thickness_drag: None,
            thickness_wheel_remainder: 0,
            thickness_drag_original: None,
            objects: Vec::new(),
            selected_id: None,
            next_id: 1,
            history: HistoryManager::default(),
            drawing_shape: None,
            dragging_object: None,
            dragging_selection: None,
            text_edit: None,
            text_dragging: false,
            fade_started: None,
            pending_reselect: None,
            reselecting: false,
            discarded_sessions: Vec::new(),
            last_down_mode: None,
            toolbar: None,
            hud_rect: None,
            tools_expanded: false,
            tool_before_pick: None,
            notice: None,
            notice_rect: None,
            mem_dc: HDC::default(),
            dib: HBITMAP::default(),
            old_bmp: HGDIOBJ::default(),
            bits_ptr: std::ptr::null_mut(),
            committed_result: false,
            open: Some(Rc::default()),
            setup_pending: false,
            scene_dirty: false,
            painted: None,
            unshown: Rect::default(),
            base_cache: Vec::new(),
            pointer: (-1, -1),
            preferences_dirty: false,
            recognition: RecognitionState::system(),
        }
    }

    pub fn mode(&self) -> OverlayMode {
        self.mode
    }

    pub fn text_edit(&self) -> Option<&TextEditState> {
        self.text_edit.as_ref()
    }

    pub fn set_text_edit(&mut self, edit: Option<TextEditState>) {
        self.text_edit = edit;
    }

    pub fn selected_id(&self) -> Option<usize> {
        self.selected_id
    }

    pub fn set_selected_id(&mut self, id: Option<usize>) {
        self.selected_id = id;
    }

    pub fn committed_selection(&self) -> Option<Rect> {
        self.committed_selection
    }

    pub fn set_selection_active(&mut self, rect: Rect) {
        self.mode = OverlayMode::SelectionActive;
        self.committed_selection = Some(rect);
    }

    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub fn add_test_rectangle(&mut self, rect: Rect) {
        let object = AnnotationObject::new(
            self.next_id,
            AnnotationKind::Rectangle {
                rect,
                color: self.active_color,
                thickness: self.active_thickness,
            },
        );
        self.next_id += 1;
        self.history.record(EditCommand::Add(object.clone()));
        self.objects.push(object);
    }

    /// Smoke-test hooks: start a gesture without synthesising mouse input.
    pub fn begin_test_rectangle_gesture(&mut self, start: (i32, i32), current: (i32, i32)) {
        self.drawing_shape = Some(InProgressDrawing::Rectangle { start, current });
    }

    pub fn begin_test_selection_move(&mut self) {
        if let Some(selection) = self.committed_selection {
            self.dragging_selection = Some(DragSelectionState::new(
                selection,
                DragSelectionAction::Move,
                (0, 0),
                &self.objects,
            ));
        }
    }

    /// Whether the mouse button is held on something that changes with the pointer: a region,
    /// a shape, an object, the width wheel or the selection in a text box.
    pub fn has_active_gesture(&self) -> bool {
        self.mode == OverlayMode::DraggingSelection
            || self.pending_reselect.is_some()
            || self.text_dragging
            || self.drawing_shape.is_some()
            || self.dragging_object.is_some()
            || self.dragging_selection.is_some()
            || self.thickness_drag.is_some()
    }

    /// Ends typing and keeps the text, including what the IME is still composing.
    fn commit_text(&mut self, hwnd: HWND) {
        if let Some(mut edit) = self.text_edit.take() {
            edit.insert_text(&text::take_composition(hwnd));
            stop_text_input(hwnd);
            let text = edit.text.clone();
            if text.trim().is_empty() {
                if let Some(index) = edit
                    .editing_id
                    .and_then(|id| self.objects.iter().position(|o| o.id == id))
                {
                    let object = self.objects.remove(index);
                    self.history.record(EditCommand::Delete { object, index });
                }
                self.selected_id = None;
            } else {
                let (obj_id, is_modify) = if let Some(existing_id) = edit.editing_id {
                    (existing_id, true)
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    (id, false)
                };

                let new_kind = AnnotationKind::Text {
                    pos: edit.pos,
                    text,
                    color: edit.color,
                    font_size: edit.font_size,
                    background: edit.background,
                };
                let obj = AnnotationObject::new(obj_id, new_kind.clone());

                if is_modify {
                    if let Some(existing) = self.objects.iter_mut().find(|o| o.id == obj_id) {
                        let old_kind = existing.kind.clone();
                        existing.kind = new_kind.clone();
                        if old_kind != new_kind {
                            self.history.record(EditCommand::Modify {
                                id: obj_id,
                                old_kind,
                                new_kind,
                            });
                        }
                    } else {
                        let old_kind = AnnotationKind::Text {
                            pos: edit.pos,
                            text: edit.original_text.clone(),
                            color: edit.color,
                            font_size: edit.font_size,
                            background: edit.background,
                        };
                        self.objects.push(obj);
                        self.history.record(EditCommand::Modify {
                            id: obj_id,
                            old_kind,
                            new_kind,
                        });
                    }
                } else {
                    self.history.record(EditCommand::Add(obj.clone()));
                    self.objects.push(obj);
                }
                self.selected_id = if is_modify && self.active_tool == ToolKind::Select {
                    Some(obj_id)
                } else {
                    None
                };
            }
            self.redraw(hwnd);
        }
    }

    /// Runs a toolbar command. Buttons act when released over themselves; the rows of the
    /// line-width wheel act on press because dragging them scrolls the wheel.
    fn activate_toolbar_item(&mut self, hwnd: HWND, item: ToolbarItem, pt: (i32, i32)) {
        if !matches!(
            item,
            ToolbarItem::Thickness | ToolbarItem::ThicknessOption(_)
        ) && self.thickness_input.take().is_some()
        {
            set_overlay_text_editing(false);
            self.redraw(hwnd);
        }
        // Picking a color or the background box restyles the text being typed instead of
        // ending it.
        if !matches!(item, ToolbarItem::Color | ToolbarItem::TextBackground) {
            self.commit_text(hwnd);
        }
        if matches!(
            item,
            ToolbarItem::Action(
                ToolbarAction::Copy
                    | ToolbarAction::Save
                    | ToolbarAction::SaveAs
                    | ToolbarAction::Upload
                    | ToolbarAction::UploadOptions
                    | ToolbarAction::Pin
            )
        ) && self.export_blocked(hwnd)
        {
            return;
        }

        match item {
            ToolbarItem::Tool(k) => {
                self.select_tool(k);
                self.redraw(hwnd);
            }
            ToolbarItem::MoreTools => {
                self.tools_expanded = !self.tools_expanded;
                self.redraw(hwnd);
            }
            ToolbarItem::Action(ToolbarAction::Undo) => {
                self.undo();
                self.redraw(hwnd);
            }
            ToolbarItem::Action(ToolbarAction::Redo) => {
                self.redo();
                self.redraw(hwnd);
            }
            ToolbarItem::Action(ToolbarAction::Save) => self.save_selection(hwnd, None),
            ToolbarItem::Action(ToolbarAction::SaveAs) => post_request(hwnd, WM_EDITOR_SAVE_AS),
            ToolbarItem::Action(ToolbarAction::SelectMonitor) => {
                self.select_whole_monitor(hwnd, pointer_on_screen());
            }
            ToolbarItem::Action(ToolbarAction::Copy) => self.copy_selection(hwnd),
            ToolbarItem::Action(ToolbarAction::Upload) => {
                if let Err(error) = self.upload_selection(hwnd) {
                    Self::show_action_error(hwnd, crate::i18n::t("Upload failed"), &error);
                }
            }
            ToolbarItem::Action(ToolbarAction::UploadOptions) => {
                post_request(hwnd, WM_EDITOR_UPLOAD_OPTIONS);
            }
            ToolbarItem::Action(ToolbarAction::Pin) => self.request_pin(hwnd),
            ToolbarItem::Action(ToolbarAction::CopyText) => {
                self.start_recognition(hwnd, Intent::CopyText)
            }
            ToolbarItem::Action(ToolbarAction::RedactSensitive) => {
                self.start_recognition(hwnd, Intent::RedactSensitive)
            }
            ToolbarItem::Action(ToolbarAction::AllCommands) => post_request(hwnd, WM_EDITOR_MENU),
            ToolbarItem::Action(ToolbarAction::Settings) => post_request(hwnd, WM_EDITOR_SETTINGS),
            // Without a region there is only the editor to close.
            ToolbarItem::Action(ToolbarAction::Cancel) if self.mode == OverlayMode::Hovering => {
                self.step_back(hwnd);
            }
            ToolbarItem::Action(ToolbarAction::Cancel) => {
                self.discard_session();
                self.redraw(hwnd);
            }
            ToolbarItem::Color => post_request(hwnd, WM_EDITOR_PICK_COLOR),
            ToolbarItem::TextBackground => {
                self.toggle_text_background();
                self.redraw(hwnd);
            }
            ToolbarItem::Thickness => {
                let open = self.thickness_input.take().is_none();
                if open {
                    self.thickness_input = Some(String::new());
                }
                set_overlay_text_editing(open);
                self.redraw(hwnd);
            }
            ToolbarItem::ThicknessOption(value) => {
                self.thickness_drag = Some(ThicknessDrag {
                    start_y: pt.1,
                    start_value: self.active_thickness,
                    picked: value,
                    moved: false,
                });
                self.thickness_drag_original = self.selected_id.and_then(|id| {
                    self.objects
                        .iter()
                        .find(|object| object.id == id)
                        .map(|object| (id, object.kind.clone()))
                });
            }
        }
    }

    /// Opens the Text object under `pt` for editing. `place_caret` puts the caret where
    /// it was clicked instead of after the last character.
    fn begin_text_reedit(&mut self, hwnd: HWND, pt: (i32, i32), place_caret: bool) -> bool {
        let Some((id, pos, text, color, font_size, background)) = self
            .objects
            .iter()
            .rev()
            .find_map(|object| match &object.kind {
                AnnotationKind::Text {
                    pos,
                    text,
                    color,
                    font_size,
                    background,
                } if object.hit_test(pt) => Some((
                    object.id,
                    *pos,
                    text.clone(),
                    *color,
                    *font_size,
                    *background,
                )),
                _ => None,
            })
        else {
            return false;
        };
        self.dragging_object = None;
        let mut edit =
            TextEditState::new(pos, text, color, font_size, Some(id)).with_background(background);
        if place_caret {
            let at = edit.caret_at(pt);
            edit.move_to(at, false);
        }
        self.text_edit = Some(edit);
        start_text_input(hwnd);
        self.selected_id = None;
        self.redraw(hwnd);
        true
    }

    /// One step of the opening fade; the timer stops once the overlay is opaque.
    fn advance_fade(&mut self, hwnd: HWND) {
        let elapsed = self.fade_started.map_or(FADE_IN_MS, |started| {
            started.elapsed().as_millis().min(FADE_IN_MS as u128) as u32
        });
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), fade_alpha(elapsed), LWA_ALPHA);
            if elapsed >= FADE_IN_MS {
                let _ = KillTimer(hwnd, FADE_TIMER);
            }
        }
        if elapsed >= FADE_IN_MS {
            self.fade_started = None;
        }
    }

    /// A key message that reached the window itself because the keyboard hook left it alone: the
    /// keys of a text box, F10, and everything while a Windows panel may be open. `repeat` is
    /// auto-repeat. False when the key belongs to Windows.
    fn handle_window_key(&mut self, hwnd: HWND, vk: usize, mods: u32, repeat: bool) -> bool {
        // Win+Esc closes Magnifier.
        if vk == VK_ESCAPE.0 as usize && !crate::hotkey::is_plain_escape(mods) {
            return false;
        }
        let typing = self.text_edit.is_some() || self.thickness_input.is_some();
        if is_editor_shortcut(vk as u32, mods, typing) {
            crate::hotkey::windows_panel_closed();
        }
        if !repeat || is_repeating_shortcut(vk as u32, mods) {
            self.handle_key_down(hwnd, vk, mods as isize);
        }
        true
    }

    /// Esc and the right mouse button: leaves the innermost thing that is open, at last the
    /// editor.
    fn step_back(&mut self, hwnd: HWND) {
        let action = self.handle_escape_action();
        if action == EscapeAction::CloseOverlay {
            let _ = unsafe { DestroyWindow(hwnd) };
            return;
        }
        if action == EscapeAction::CancelledTextEdit {
            stop_text_input(hwnd);
        }
        self.redraw(hwnd);
    }

    /// The caret only shows where typed text arrives, so it stops when another window becomes
    /// the active one.
    fn window_activated(&mut self, hwnd: HWND, active: bool) {
        if let Some(edit) = &mut self.text_edit {
            edit.caret_visible = active;
            if active {
                start_caret_timer(hwnd);
            } else {
                set_caret_timer(hwnd, None);
            }
            self.redraw(hwnd);
        }
    }

    /// The area of the screen that the window covers.
    fn window_area(&self) -> Rect {
        let (dx, dy) = self.window_offset;
        let (x, y) = (self.capture.x + dx, self.capture.y + dy);
        Rect::new(x, y, x + self.capture.width, y + self.capture.height)
    }

    /// The area for the window now that `monitors` are connected: the one it was captured from,
    /// or beside it when the region would be out of sight there.
    fn place_window(&mut self, monitors: &[Monitor]) -> Rect {
        self.displays = Some(monitors.to_vec());
        if !self.has_active_gesture() {
            self.window_offset = (0, 0);
        }
        self.window_offset = self.wanted_offset();
        self.window_area()
    }

    /// The area for the window after the region was cleared, came back or changed; `None` when
    /// the window can stay where it is.
    fn place_again(&mut self) -> Option<Rect> {
        let wanted = self.wanted_offset();
        if wanted == self.window_offset {
            return None;
        }
        self.window_offset = wanted;
        Some(self.window_area())
    }

    /// The `window_offset` that the region needs on the connected displays: the present one while
    /// it shows the region, and during a gesture, whose points are those of the window. Without a
    /// region that is none: every capture holds the top-left corner of the primary display, and
    /// that is where Windows has its origin.
    fn wanted_offset(&self) -> (i32, i32) {
        let Some(displays) = &self.displays else {
            return self.window_offset;
        };
        if self.has_active_gesture() {
            return self.window_offset;
        }
        let Some(region) = self
            .committed_selection
            .filter(|_| self.mode == OverlayMode::SelectionActive)
        else {
            return (0, 0);
        };
        let captured = self.capture.screen_rect(region);
        let (dx, dy) = self.window_offset;
        let present = Rect::new(
            captured.left + dx,
            captured.top + dy,
            captured.right + dx,
            captured.bottom + dy,
        );
        let before = &self.capture.monitors;
        if shown_pixels(displays, present) >= shown_pixels(before, captured) {
            return self.window_offset;
        }
        offset_onto_screen(captured, before, displays)
    }

    /// The displays changed while the editor is open, and the window was put in its place. The
    /// image, the region and the annotations stay as they are; the toolbar goes to a display
    /// that is still there.
    fn displays_changed(&mut self, hwnd: HWND) {
        self.redraw(hwnd);
        let text = crate::i18n::t("The displays changed. The screenshot stays as it was taken.");
        self.show_notice(hwnd, text.to_owned());
    }

    fn handle_key_down(&mut self, hwnd: HWND, vk: usize, mods: isize) -> LRESULT {
        // A gesture goes on from the state it started in; an edit underneath it would leave
        // objects and history apart. Only Esc gets through, which cancels the gesture.
        if vk != VK_ESCAPE.0 as usize && self.has_active_gesture() {
            return LRESULT(0);
        }
        // A Ctrl shortcut closes the width wheel and then does what it always does.
        if mods & MOD_CONTROL.0 as isize != 0
            && is_editor_shortcut(vk as u32, mods as u32, false)
            && self.thickness_input.take().is_some()
        {
            set_overlay_text_editing(false);
            self.redraw(hwnd);
        }
        if let Some(digits) = &mut self.thickness_input {
            match vk {
                value if value == VK_BACK.0 as usize => {
                    digits.pop();
                }
                value if value == VK_RETURN.0 as usize => {
                    if digits.is_empty() {
                        self.thickness_input = None;
                        set_overlay_text_editing(false);
                    } else if let Ok(value @ 1..=64) = digits.parse::<i32>() {
                        self.thickness_input = None;
                        set_overlay_text_editing(false);
                        self.change_thickness(value, true);
                    }
                }
                value if value == VK_UP.0 as usize || value == VK_DOWN.0 as usize => {
                    digits.clear();
                    let step = if value == VK_UP.0 as usize { -1 } else { 1 };
                    let next = (self.active_thickness + step).clamp(1, 64);
                    if next != self.active_thickness {
                        self.change_thickness(next, true);
                    }
                }
                value if value == VK_ESCAPE.0 as usize => {
                    // A wheel drag is cancelled first; the wheel closes on the next Esc.
                    self.handle_escape_action();
                }
                _ => {}
            }
            self.redraw(hwnd);
            return LRESULT(0);
        }
        // F10 / Apps: expose every command as a native popup menu for keyboard and
        // screen-reader access, before a region exists too.
        if matches!(vk, 0x79 | 0x5d)
            && self.text_edit.is_none()
            && (self.mode == OverlayMode::Hovering || self.toolbar.is_some())
        {
            post_request(hwnd, WM_EDITOR_MENU);
            return LRESULT(0);
        }
        if !is_editor_shortcut(vk as u32, mods as u32, self.text_edit.is_some()) {
            return LRESULT(0);
        }
        let ctrl_down = (mods & MOD_CONTROL.0 as isize) != 0
            || ((unsafe { GetKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000) != 0);
        let shift = mods as u32 & windows::Win32::UI::Input::KeyboardAndMouse::MOD_SHIFT.0 != 0;

        // 1. Hierarchical Escape flow (production method used directly)
        if vk == VK_ESCAPE.0 as usize {
            self.step_back(hwnd);
            return LRESULT(0);
        }

        // Settings is also available while text is being edited. Dispatch after
        // releasing this borrow, and keep the current text edit intact.
        if ctrl_down && vk == VK_OEM_COMMA.0 as usize {
            post_request(hwnd, WM_EDITOR_SETTINGS);
            return LRESULT(0);
        }

        // Text recognition: Ctrl+Shift+C copies the selection's text, Ctrl+Shift+R covers its
        // e-mail addresses and phone numbers. Both work while a text box is open.
        if ctrl_down
            && shift
            && let Some(intent) = Intent::for_key(vk)
        {
            self.start_recognition(hwnd, intent);
            return LRESULT(0);
        }

        // 2. Text editing owns keys, except copy: commit first so the flattened
        // screenshot contains the final text and never includes editor affordances.
        if self.text_edit.is_some() {
            if ctrl_down && matches!(vk as u8, b'C' | b'S' | b'T' | b'U') {
                self.commit_text(hwnd);
            } else if vk == VK_RETURN.0 as usize && !shift {
                self.commit_text(hwnd);
                return LRESULT(0);
            } else {
                if ctrl_down && vk == 'V' as usize {
                    match crate::clipboard::read_text(hwnd) {
                        Ok(text) => {
                            if let Some(edit) = &mut self.text_edit {
                                edit.insert_text(&text);
                            }
                        }
                        Err(error) => Self::show_action_error(
                            hwnd,
                            crate::i18n::t("Paste failed"),
                            &error.to_string(),
                        ),
                    }
                } else if ctrl_down && vk == 'B' as usize {
                    self.toggle_text_background();
                } else {
                    let edit = self.text_edit.as_mut().expect("a text box is open");
                    match vk {
                        13 => edit.insert_text("\n"),
                        8 if ctrl_down => {
                            edit.delete_word(false);
                        }
                        8 => {
                            edit.backspace();
                        }
                        46 if ctrl_down => {
                            edit.delete_word(true);
                        }
                        46 => {
                            edit.delete();
                        }
                        37 if ctrl_down => edit.move_word(false, shift),
                        37 => edit.step(false, shift),
                        39 if ctrl_down => edit.move_word(true, shift),
                        39 => edit.step(true, shift),
                        36 => edit.move_line_edge(false, shift),
                        35 => edit.move_line_edge(true, shift),
                        38 => edit.move_line(false, shift),
                        40 => edit.move_line(true, shift),
                        0x41 if ctrl_down => edit.select_all(),
                        0x58 if ctrl_down => {
                            if let Some(selected) = edit.selected_text() {
                                match crate::clipboard::copy_text_to_clipboard(
                                    Some(hwnd),
                                    &selected.replace('\n', "\r\n"),
                                ) {
                                    Ok(()) => {
                                        edit.delete_selected();
                                    }
                                    Err(error) => Self::show_action_error(
                                        hwnd,
                                        crate::i18n::t("Cut failed"),
                                        &error.to_string(),
                                    ),
                                }
                            }
                        }
                        0x5a if ctrl_down && !shift => edit.undo(),
                        // Ctrl+Y and Ctrl+Shift+Z; every other key that reaches a text box is
                        // handled above.
                        _ => {
                            if ctrl_down && matches!(vk, 0x59 | 0x5a) {
                                edit.redo();
                            }
                        }
                    }
                    edit.caret_visible = true;
                }
                start_caret_timer(hwnd);
                self.redraw(hwnd);
                return LRESULT(0);
            }
        }

        // Ctrl+B: the filled box behind text, with the Text tool or a text object selected.
        if ctrl_down && vk == 'B' as usize && self.toggle_text_background() {
            self.redraw(hwnd);
            return LRESULT(0);
        }

        // Select the whole monitor under the pointer: Ctrl+A. While a text box is open the
        // key selects its text instead (handled above).
        if ctrl_down && vk == 'A' as usize {
            self.select_whole_monitor(hwnd, pointer_on_screen());
            return LRESULT(0);
        }

        // Copy, Save, Upload and Pin wait for the boxes of an automatic redaction.
        if self.mode == OverlayMode::SelectionActive
            && (vk == VK_RETURN.0 as usize
                || ctrl_down && matches!(vk as u8, b'C' | b'S' | b'T' | b'U'))
            && self.export_blocked(hwnd)
        {
            return LRESULT(0);
        }

        // 3. Save shortcuts: Ctrl+S, Ctrl+Shift+S for Save as
        if self.mode == OverlayMode::SelectionActive && ctrl_down && vk == 'S' as usize {
            if shift {
                post_request(hwnd, WM_EDITOR_SAVE_AS);
            } else {
                self.save_selection(hwnd, None);
            }
            return LRESULT(0);
        }

        if self.mode == OverlayMode::SelectionActive && ctrl_down && vk == 'U' as usize {
            if let Err(error) = self.upload_selection(hwnd) {
                Self::show_action_error(hwnd, crate::i18n::t("Upload failed"), &error);
            }
            return LRESULT(0);
        }

        if self.mode == OverlayMode::SelectionActive && ctrl_down && vk == 'T' as usize {
            self.request_pin(hwnd);
            return LRESULT(0);
        }

        // 5. Copy shortcut: Ctrl+C or Enter
        if self.mode == OverlayMode::SelectionActive
            && ((ctrl_down && vk == 'C' as usize) || vk == VK_RETURN.0 as usize)
        {
            self.copy_selection(hwnd);
            return LRESULT(0);
        }

        // 6. Undo: Ctrl+Z
        if ctrl_down && vk == 'Z' as usize && !shift {
            self.undo();
            self.redraw(hwnd);
            return LRESULT(0);
        }

        // 7. Redo: Ctrl+Y, Ctrl+Shift+Z
        if ctrl_down && matches!(vk as u8, b'Y' | b'Z') {
            self.redo();
            self.redraw(hwnd);
            return LRESULT(0);
        }

        // 8. Delete / Backspace selected object
        if (vk == VK_DELETE.0 as usize || vk == VK_BACK.0 as usize)
            && let Some(pos) = self
                .selected_id
                .take()
                .and_then(|id| self.objects.iter().position(|o| o.id == id))
        {
            let removed = self.objects.remove(pos);
            self.history.record(EditCommand::Delete {
                object: removed,
                index: pos,
            });
            self.redraw(hwnd);
            return LRESULT(0);
        }

        if vk == VK_TAB.0 as usize {
            self.select_next(hwnd, shift);
            return LRESULT(0);
        }

        if !ctrl_down && let Some(tool) = tool_for_key(vk as u32) {
            self.select_tool(tool);
            self.redraw(hwnd);
        }
        if (37..=40).contains(&vk) && self.mode == OverlayMode::SelectionActive {
            let amount = if shift { 10 } else { 1 };
            let (dx, dy) = match vk {
                37 => (-amount, 0),
                38 => (0, -amount),
                39 => (amount, 0),
                _ => (0, amount),
            };
            if let Some(object) = self
                .selected_id
                .and_then(|id| self.objects.iter_mut().find(|o| o.id == id))
            {
                let bounds = object.geometry_bounds();
                let limit = self.committed_selection.unwrap_or(Rect::new(
                    0,
                    0,
                    self.capture.width,
                    self.capture.height,
                ));
                let dx = move_within(dx, (bounds.left, bounds.right), (limit.left, limit.right));
                let dy = move_within(dy, (bounds.top, bounds.bottom), (limit.top, limit.bottom));
                if dx == 0 && dy == 0 {
                    return LRESULT(0);
                }
                let old_kind = object.kind.clone();
                object.translate(dx, dy);
                self.history.record_merge(
                    EditCommand::Modify {
                        id: object.id,
                        old_kind,
                        new_kind: object.kind.clone(),
                    },
                    MergeKey::Nudge,
                );
            } else if let Some(before) = self.committed_selection {
                let covered = self
                    .history
                    .covered_in_run(std::time::Instant::now())
                    .unwrap_or_else(|| covered_annotations(&self.objects));
                let shift = if ctrl_down {
                    let mut resized = before;
                    resized.right = (before.right + dx).clamp(
                        (before.left + 8).min(self.capture.width),
                        self.capture.width,
                    );
                    resized.bottom = (before.bottom + dy).clamp(
                        (before.top + 8).min(self.capture.height),
                        self.capture.height,
                    );
                    self.committed_selection = Some(resized);
                    (0, 0)
                } else {
                    self.move_region(before, dx, dy, &covered)
                };
                if let Some(after) = self.committed_selection.filter(|after| *after != before) {
                    self.history.record_merge(
                        EditCommand::Selection {
                            before,
                            after,
                            shift,
                            covered,
                        },
                        MergeKey::Nudge,
                    );
                }
            }
            self.redraw(hwnd);
        }
        LRESULT(0)
    }

    /// Every command for the F10 menu: the buttons on screen, the tools the collapsed tool
    /// strip hides and the commands that have no button. Before a region exists, the few that
    /// work without one. `None` until a frame has laid the toolbar out.
    fn command_menu_buttons(&self) -> Option<Vec<ToolbarButton>> {
        if self.mode == OverlayMode::Hovering {
            let command = |action, enabled| menu_row(ToolbarItem::Action(action), enabled, false);
            return Some(vec![
                command(ToolbarAction::Undo, self.can_undo()),
                command(ToolbarAction::SelectMonitor, true),
                command(ToolbarAction::Settings, true),
                command(ToolbarAction::Cancel, true),
            ]);
        }
        let mut buttons = self.toolbar.as_ref()?.buttons.clone();
        // The menu does not list itself, nor the rows of the width wheel: the wheel closes
        // when the menu opens.
        buttons.retain(|button| {
            !matches!(
                button.item,
                ToolbarItem::Action(ToolbarAction::AllCommands) | ToolbarItem::ThicknessOption(_)
            )
        });
        for tool in MORE_TOOLS {
            let item = ToolbarItem::Tool(tool);
            if !buttons.iter().any(|button| button.item == item) {
                let at = buttons
                    .iter()
                    .position(|button| button.item == ToolbarItem::Action(ToolbarAction::Undo))
                    .unwrap_or(buttons.len());
                buttons.insert(at, menu_row(item, true, tool == self.active_tool));
            }
        }
        for &(before, action) in MENU_COMMANDS {
            let at = buttons
                .iter()
                .position(|button| button.item == ToolbarItem::Action(before))
                .map_or(buttons.len(), |index| index + 1);
            buttons.insert(at, menu_row(ToolbarItem::Action(action), true, false));
        }
        Some(buttons)
    }

    /// Screen position the command menu opens at: below its button. `None`, for the pointer's
    /// position, before there is a toolbar.
    fn command_menu_anchor(&self, hwnd: HWND) -> Option<(i32, i32)> {
        let button = self
            .toolbar
            .as_ref()?
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::Action(ToolbarAction::AllCommands))?;
        let mut origin = windows::Win32::Foundation::POINT {
            x: button.rect.left,
            y: button.rect.bottom,
        };
        unsafe {
            let _ = ClientToScreen(hwnd, &mut origin);
        }
        Some((origin.x, origin.y))
    }

    /// Applies what the command menu returned. A tool and the commands without a button on screen
    /// take effect directly; any other command is replayed as a click on its toolbar button so
    /// behavior stays identical.
    fn apply_command_menu_choice(
        &mut self,
        hwnd: HWND,
        buttons: &[ToolbarButton],
        choice: Result<Option<ToolbarItem>>,
    ) {
        match choice {
            Ok(Some(ToolbarItem::Tool(tool))) => {
                self.select_tool(tool);
                self.redraw(hwnd);
            }
            Ok(Some(item)) => {
                let rect = buttons
                    .iter()
                    .find(|button| button.item == item)
                    .map(|button| button.rect);
                match rect {
                    Some(rect) if rect.is_empty() => {
                        self.activate_toolbar_item(hwnd, item, self.pointer);
                    }
                    Some(rect) => {
                        let packed = (((rect.left + rect.right) / 2) as u16 as u32)
                            | ((((rect.top + rect.bottom) / 2) as u16 as u32) << 16);
                        unsafe {
                            let packed = LPARAM(packed as isize);
                            let _ = PostMessageW(hwnd, WM_LBUTTONDOWN, WPARAM(1), packed);
                            let _ = PostMessageW(hwnd, WM_LBUTTONUP, WPARAM(0), packed);
                        }
                    }
                    None => {}
                }
            }
            Ok(None) => {}
            Err(error) => Self::show_action_error(
                hwnd,
                crate::i18n::t("Command menu failed"),
                &error.to_string(),
            ),
        }
    }

    fn handle_char(&mut self, hwnd: HWND, ch_code: u32) -> LRESULT {
        // As for key presses, see `handle_key_down`.
        if self.has_active_gesture() {
            return LRESULT(0);
        }
        if let Some(digits) = &mut self.thickness_input {
            if let Some(digit @ '0'..='9') = char::from_u32(ch_code)
                && digits.len() < 2
            {
                let next = digits.parse::<i32>().unwrap_or(0) * 10 + (digit as i32 - '0' as i32);
                if (1..=64).contains(&next) {
                    digits.push(digit);
                    self.redraw(hwnd);
                }
            }
            return LRESULT(0);
        }
        if let Some(edit) = &mut self.text_edit {
            edit.insert_utf16(ch_code);
            edit.caret_visible = true;
            start_caret_timer(hwnd);
            self.redraw(hwnd);
        }
        LRESULT(0)
    }

    /// Asks for a new frame. Which part of the window it changes is only known once it has been
    /// composed, so nothing is invalidated here; `WM_PAINT` comes regardless. The region can have
    /// been cleared or restored, so the window may belong elsewhere.
    fn redraw(&mut self, hwnd: HWND) {
        self.scene_dirty = true;
        unsafe {
            let _ = RedrawWindow(hwnd, None, HRGN::default(), RDW_INTERNALPAINT);
        }
        if self.wanted_offset() != self.window_offset {
            post_request(hwnd, WM_EDITOR_PLACE);
        }
    }

    fn commit_selection(&mut self, hwnd: HWND, rect: Rect) {
        let rect = rect.clamp(self.capture.width, self.capture.height);
        if rect.width() < 8 || rect.height() < 8 {
            self.mode = OverlayMode::Hovering;
            self.committed_selection = None;
            self.redraw(hwnd);
            return;
        }
        self.mode = OverlayMode::SelectionActive;
        self.committed_selection = Some(rect);
        self.hover_snap_rect = None;
        self.selected_id = None;
        self.redraw(hwnd);
    }

    /// Has the window `hwnd` of an editor show `error`, once no handler is running.
    pub(crate) fn show_action_error(hwnd: HWND, action: &str, error: &str) {
        ACTION_ERROR
            .with(|pending| *pending.borrow_mut() = Some((action.to_string(), error.to_string())));
        post_request(hwnd, WM_EDITOR_ERROR);
    }

    fn selected_region(&self) -> std::result::Result<Rect, String> {
        self.committed_selection
            .ok_or_else(|| crate::i18n::t("Select a screen region first.").to_string())
    }

    /// Ends Copy and Save: the editor closes if the user wants that, and stays open after a
    /// failure, which `title` names.
    fn finish_export(&mut self, hwnd: HWND, title: &str, outcome: std::result::Result<(), String>) {
        match outcome {
            Err(error) => Self::show_action_error(hwnd, title, &error),
            Ok(()) if self.settings.close_after_action => {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            Ok(()) => self.redraw(hwnd),
        }
    }

    /// Copies the selection and, if the user wants that, saves it as well: the recent captures in
    /// the tray menu are the newest files in the screenshots folder.
    fn copy_selection(&mut self, hwnd: HWND) {
        let copied = self.copy_selection_to_clipboard(hwnd);
        if copied.is_err() || !self.settings.save_copies {
            self.finish_export(hwnd, crate::i18n::t("Copy failed"), copied);
            return;
        }
        let saved = self.start_save(hwnd, None, false, false);
        self.finish_export(hwnd, crate::i18n::t("Save failed"), saved);
    }

    fn copy_selection_to_clipboard(&mut self, hwnd: HWND) -> std::result::Result<(), String> {
        let selection = self.selected_region()?;
        self.composite_export();

        let width = self.capture.width;
        let height = self.capture.height;
        let len = (width as usize) * (height as usize) * 4;
        let buffer = unsafe { std::slice::from_raw_parts(self.bits_ptr, len) };
        let result = copy_image(Some(hwnd), buffer, width, height, &selection);

        if result.is_err() || !self.settings.close_after_action {
            self.composite_scene();
        }
        if result.is_ok() {
            self.mark_exported();
        }
        result
    }

    /// Saves the selection to the file `chosen` in Save as or, without one, as a new file in the
    /// screenshots folder.
    fn save_selection(&mut self, hwnd: HWND, chosen: Option<(Destination, SaveFormat)>) {
        let started = self.start_save(hwnd, chosen, self.settings.notify_after_save, true);
        self.finish_export(hwnd, crate::i18n::t("Save failed"), started);
    }

    /// Encoding and writing go on in the background, so the editor can close at once. How it
    /// ended is reported by [`crate::pin::save`], which keeps the image until then.
    fn start_save(
        &mut self,
        hwnd: HWND,
        chosen: Option<(Destination, SaveFormat)>,
        notify: bool,
        keep_on_failure: bool,
    ) -> std::result::Result<(), String> {
        let selection = self.selected_region()?;
        // Named now, so that the names follow the order of the saves.
        let (destination, format) = chosen.unwrap_or_else(|| {
            let format = self.settings.save_format;
            let destination = Destination::screenshot(&self.settings.save_directory, format);
            (destination, format)
        });
        let started = self.export_image(selection).and_then(|image| {
            crate::pin::save(
                image,
                destination,
                format,
                notify,
                keep_on_failure,
                self.link(hwnd),
            )
        });

        if started.is_err() || !self.settings.close_after_action {
            self.composite_scene();
        }
        if started.is_ok() {
            self.mark_exported();
        }
        started
    }

    /// The selection as the export renders it, with the screen position it was selected at. The
    /// back buffer holds the export afterwards, not the editor's scene.
    fn export_image(
        &mut self,
        selection: Rect,
    ) -> std::result::Result<crate::pin::PinImage, String> {
        self.composite_export();
        let width = self.capture.width;
        let height = self.capture.height;
        let buffer = unsafe {
            std::slice::from_raw_parts(self.bits_ptr, width as usize * height as usize * 4)
        };
        let (pixels, image_width, image_height) =
            crate::save::extract_selection(buffer, width, height, &selection)?;
        let placed = selection.clamp(width, height);
        let window = self.window_area();
        Ok(crate::pin::PinImage {
            pixels,
            width: image_width,
            height: image_height,
            origin: (window.left + placed.left, window.top + placed.top),
            format: self.settings.save_format,
            jpeg_quality: self.settings.jpeg_quality,
            save_directory: self.settings.save_directory.clone(),
        })
    }

    /// Lightshot-style upload: encode the selection, hand it to the upload toast
    /// (which sends it in the background and shows the link), and close the
    /// editor right away. The first upload opens Cloudflare setup instead.
    fn begin_upload(
        &mut self,
        hwnd: HWND,
    ) -> std::result::Result<
        Option<(crate::upload::Prepared, windows::Win32::Foundation::POINT)>,
        String,
    > {
        let selection = self.selected_region()?;
        if self.settings.cloud_url.is_none() {
            if self.setup_pending {
                return Ok(None);
            }
            unsafe { PostMessageW(hwnd, WM_EDITOR_CLOUD_SETUP, WPARAM(0), LPARAM(0)) }.map_err(
                |error| crate::i18n::tf("Could not open Cloudflare setup: {}", &[&error]),
            )?;
            self.setup_pending = true;
            return Ok(None);
        }
        self.prepare_upload(selection).map(Some)
    }

    /// Encodes the selection as the export renders it, and finds the screen point the
    /// upload toast appears at: the middle of the selection.
    fn prepare_upload(
        &mut self,
        selection: Rect,
    ) -> std::result::Result<(crate::upload::Prepared, windows::Win32::Foundation::POINT), String>
    {
        self.composite_export();
        let width = self.capture.width;
        let height = self.capture.height;
        let pixels = unsafe {
            std::slice::from_raw_parts(self.bits_ptr, width as usize * height as usize * 4)
        };
        let prepared = crate::upload::prepare(pixels, width, height, &selection, &self.settings);
        self.composite_scene();
        let prepared = prepared?;
        let window = self.window_area();
        let anchor = windows::Win32::Foundation::POINT {
            x: window.left + (selection.left + selection.right) / 2,
            y: window.top + (selection.top + selection.bottom) / 2,
        };
        Ok((prepared, anchor))
    }

    /// The upload continues in its toast: the editor counts as committed and closes. It is no
    /// longer `open` from here on, so a request that is already queued does not export a second
    /// time, and a save that fails does not report to a window that nobody sees any more.
    fn finish_upload(&mut self, hwnd: HWND) -> std::result::Result<(), String> {
        self.mark_exported();
        unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) }
            .map_err(|error| crate::i18n::tf("Could not close the editor: {}", &[&error]))?;
        self.open = None;
        Ok(())
    }

    /// Names this editor, whose window is `hwnd`, to a save.
    fn link(&self, hwnd: HWND) -> EditorLink {
        EditorLink {
            window: hwnd,
            open: self.open.as_ref().map_or_else(Weak::new, Rc::downgrade),
        }
    }

    /// Asks the window to pin the selection. The pin window is opened by the window
    /// procedure, after the key or menu handler that asked has returned.
    fn request_pin(&self, hwnd: HWND) {
        post_request(hwnd, WM_EDITOR_PIN);
    }

    /// The image to pin, which is what Copy would put on the clipboard.
    fn begin_pin(&mut self) -> std::result::Result<crate::pin::PinImage, String> {
        let selection = self.selected_region()?;
        let image = self.export_image(selection);
        self.composite_scene();
        image.map_err(|error| {
            crate::i18n::tf(
                "Could not prepare the screenshot for pinning: {}",
                &[&error],
            )
        })
    }

    fn editor_cursor(&self, pt: (i32, i32)) -> PCWSTR {
        if self.mode != OverlayMode::SelectionActive {
            return IDC_CROSS;
        }
        if self.active_tool == ToolKind::ColorPicker {
            return IDC_ARROW;
        }
        if self.text_edit.is_some() {
            return IDC_IBEAM;
        }
        let Some(selection) = self.committed_selection else {
            return IDC_CROSS;
        };
        let zone = hit_selection(&selection, pt, self.dpi);
        match zone {
            SelectionHitZone::TopLeftCorner | SelectionHitZone::BottomRightCorner => {
                return IDC_SIZENWSE;
            }
            SelectionHitZone::TopRightCorner | SelectionHitZone::BottomLeftCorner => {
                return IDC_SIZENESW;
            }
            SelectionHitZone::TopEdge | SelectionHitZone::BottomEdge => return IDC_SIZENS,
            SelectionHitZone::LeftEdge | SelectionHitZone::RightEdge => return IDC_SIZEWE,
            SelectionHitZone::BorderEdge | SelectionHitZone::Interior | SelectionHitZone::None => {}
        }
        if self.hud_rect.is_some_and(|hud| hud.contains(pt.0, pt.1)) {
            return IDC_SIZEALL;
        }
        if self.active_tool != ToolKind::Select {
            // Drawing tools only act inside the selection.
            return if !selection.contains(pt.0, pt.1) {
                IDC_ARROW
            } else if self.active_tool == ToolKind::Text {
                IDC_IBEAM
            } else {
                IDC_CROSS
            };
        }

        if let Some(object) = self
            .selected_id
            .and_then(|id| self.objects.iter().find(|object| object.id == id))
        {
            if let Some(handle) =
                object.hit_resize_handle(pt, object_grip_radius(self.dpi), self.dpi)
            {
                return match handle {
                    AnnotationResizeHandle::TopLeft | AnnotationResizeHandle::BottomRight => {
                        IDC_SIZENWSE
                    }
                    AnnotationResizeHandle::TopRight | AnnotationResizeHandle::BottomLeft => {
                        IDC_SIZENESW
                    }
                    AnnotationResizeHandle::Start | AnnotationResizeHandle::End => IDC_SIZEALL,
                };
            }
            if object.geometry_bounds().inflate(4, 4).contains(pt.0, pt.1) {
                return IDC_SIZEALL;
            }
        }

        // The resize zones were answered above.
        match zone {
            SelectionHitZone::BorderEdge => IDC_SIZEALL,
            SelectionHitZone::Interior => {
                if self.topmost_object_at(pt).is_some() {
                    IDC_SIZEALL
                } else {
                    IDC_ARROW
                }
            }
            _ => IDC_CROSS,
        }
    }

    /// The topmost object whose visible stroke is under `pt`; a hollow frame's interior
    /// only counts when no stroke is hit, so objects inside a frame stay selectable.
    fn topmost_object_at(&self, pt: (i32, i32)) -> Option<&AnnotationObject> {
        self.objects
            .iter()
            .rev()
            .find(|object| object.hit_test_stroke(pt))
            .or_else(|| self.objects.iter().rev().find(|object| object.hit_test(pt)))
    }

    fn change_color(&mut self, color: [u8; 4]) {
        self.active_color = color;
        if let Some(object) = self
            .selected_id
            .and_then(|id| self.objects.iter_mut().find(|object| object.id == id))
        {
            let before = object.kind.clone();
            object.set_color(color);
            if before != object.kind {
                self.history.record(EditCommand::Modify {
                    id: object.id,
                    old_kind: before,
                    new_kind: object.kind.clone(),
                });
            }
        }
        self.persist_editor_preferences();
    }

    /// Flips the filled box behind text: on the text box being edited, else on the selected
    /// text object (one undo step), else on the choice kept for new text while the Text tool
    /// is active. Whatever was chosen is remembered for new text. `false` when there is no
    /// text to restyle.
    fn toggle_text_background(&mut self) -> bool {
        let on = if let Some(edit) = &mut self.text_edit {
            edit.background = !edit.background;
            edit.caret_visible = true;
            edit.background
        } else if let Some(object) = self.selected_id.and_then(|id| {
            self.objects
                .iter_mut()
                .find(|object| object.id == id && object.text_background().is_some())
        }) {
            let before = object.kind.clone();
            let on = object.text_background() != Some(true);
            object.set_text_background(on);
            self.history.record(EditCommand::Modify {
                id: object.id,
                old_kind: before,
                new_kind: object.kind.clone(),
            });
            on
        } else if self.active_tool == ToolKind::Text {
            !self.settings.text_background
        } else {
            return false;
        };
        self.settings.text_background = on;
        self.persist_editor_preferences();
        true
    }

    fn change_thickness(&mut self, value: i32, record: bool) {
        self.active_thickness = value.clamp(1, 64);
        if let Some(object) = self
            .selected_id
            .and_then(|id| self.objects.iter_mut().find(|object| object.id == id))
        {
            let before = object.kind.clone();
            object.set_thickness(self.active_thickness);
            if record && before != object.kind {
                self.history.record_merge(
                    EditCommand::Modify {
                        id: object.id,
                        old_kind: before,
                        new_kind: object.kind.clone(),
                    },
                    MergeKey::Thickness,
                );
            }
        }
        if record {
            self.persist_editor_preferences();
        }
    }
    fn persist_editor_preferences(&mut self) {
        self.settings.default_color = self.active_color;
        self.settings.default_thickness = self.active_thickness;
        // The picker is a detour: the tool it interrupted is what the next editor opens with.
        self.settings.last_tool = self.tool_before_pick.unwrap_or(self.active_tool);
        self.preferences_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Rect = Rect::new(0, 0, 1920, 1040);

    fn test_state() -> OverlayState {
        OverlayState::create_test_state(Rc::new(CaptureBuffer::dummy(800, 600)))
    }

    fn state_with_rectangle() -> OverlayState {
        let mut state = test_state();
        state.set_selection_active(Rect::new(100, 100, 500, 400));
        state.add_test_rectangle(Rect::new(150, 150, 250, 250));
        state
    }

    #[test]
    fn hud_goes_above_the_selection_when_nothing_blocks_it() {
        let selection = Rect::new(400, 300, 1000, 700);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 96, &[]),
            Some(Rect::new(400, 262, 536, 290))
        );
    }

    #[test]
    fn hud_drops_below_a_selection_touching_the_top() {
        let selection = Rect::new(200, 0, 900, 400);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 96, &[]),
            Some(Rect::new(200, 410, 336, 438))
        );
    }

    #[test]
    fn hud_takes_the_right_end_or_goes_below_when_the_action_bar_sits_above() {
        let selection = Rect::new(400, 300, 1000, 700);
        let over_the_left_end = Rect::new(348, 250, 632, 292);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 96, &[over_the_left_end]),
            Some(Rect::new(864, 262, 1000, 290))
        );
        let over_both_ends = Rect::new(348, 250, 1052, 292);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 96, &[over_both_ends]),
            Some(Rect::new(400, 710, 536, 738))
        );
    }

    #[test]
    fn hud_goes_beside_when_everything_above_and_below_is_blocked() {
        let selection = Rect::new(400, 300, 1000, 700);
        let above = Rect::new(0, 200, 1920, 300);
        let below = Rect::new(0, 690, 1920, 800);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 96, &[above, below]),
            Some(Rect::new(254, 300, 390, 328))
        );
    }

    #[test]
    fn hud_scales_with_dpi() {
        let selection = Rect::new(400, 300, 1000, 700);
        assert_eq!(
            place_capture_hud(selection, VIEWPORT, 192, &[]),
            Some(Rect::new(400, 224, 672, 280))
        );
    }

    /// What the readout has to clear: the panels of the real toolbar for `selection`.
    fn toolbar_panels(
        selection: Rect,
        viewport: Rect,
        dpi: u32,
        expanded: bool,
        wheel_open: bool,
    ) -> [Rect; 3] {
        let toolbar = Toolbar::layout(
            &selection,
            viewport,
            ToolKind::Rectangle,
            [49, 49, 224, 255],
            4,
            expanded,
            true,
            true,
            wheel_open,
            true,
            true,
            dpi,
            None,
        );
        [
            toolbar.tool_bounds,
            toolbar.action_bounds,
            toolbar.wheel_bounds.unwrap_or_default(),
        ]
    }

    /// The readout beside the closed toolbar, in `VIEWPORT` at 96 DPI.
    fn hud_with_toolbar(selection: Rect) -> Option<Rect> {
        let panels = toolbar_panels(selection, VIEWPORT, 96, false, false);
        place_capture_hud(selection, VIEWPORT, 96, &panels)
    }

    #[test]
    fn hud_clears_the_bar_below_a_selection_at_the_top_edge() {
        // The bar is under the left end of the edge, the right one is free.
        assert_eq!(
            hud_with_toolbar(Rect::new(1000, 0, 1900, 500)),
            Some(Rect::new(1764, 510, 1900, 538))
        );
        // It reaches under both ends: the readout goes past it, to the right and to the left.
        assert_eq!(
            hud_with_toolbar(Rect::new(1465, 0, 1895, 500)),
            Some(Rect::new(1780, 510, 1916, 538))
        );
        assert_eq!(
            hud_with_toolbar(Rect::new(150, 0, 500, 500)),
            Some(Rect::new(49, 510, 185, 538))
        );
    }

    #[test]
    fn hud_sits_beside_a_selection_of_full_height() {
        assert_eq!(
            hud_with_toolbar(Rect::new(960, 0, 1920, 1040)),
            Some(Rect::new(814, 0, 950, 28))
        );
        assert_eq!(
            hud_with_toolbar(Rect::new(0, 0, 960, 1040)),
            Some(Rect::new(970, 0, 1106, 28))
        );
    }

    #[test]
    fn hud_sits_beside_a_selection_that_leaves_too_little_above_below_and_on_the_left() {
        assert_eq!(
            hud_with_toolbar(Rect::new(100, 30, 700, 1010)),
            Some(Rect::new(710, 30, 846, 58))
        );
    }

    #[test]
    fn hud_sits_above_or_below_a_selection_of_full_width() {
        assert_eq!(
            hud_with_toolbar(Rect::new(0, 300, 1920, 700)),
            Some(Rect::new(0, 262, 136, 290))
        );
        assert_eq!(
            hud_with_toolbar(Rect::new(0, 0, 1920, 400)),
            Some(Rect::new(0, 410, 136, 438))
        );
    }

    #[test]
    fn hud_goes_past_the_end_of_an_edge_that_the_bar_covers() {
        // The bar of a tiny selection in the corner is in the way below it and beside it.
        assert_eq!(
            hud_with_toolbar(Rect::new(0, 0, 12, 12)),
            Some(Rect::new(375, 22, 511, 50))
        );
    }

    #[test]
    fn hud_is_left_out_when_the_selection_fills_the_work_area() {
        assert_eq!(hud_with_toolbar(VIEWPORT), None);
        // The whole monitor, with the taskbar.
        assert_eq!(hud_with_toolbar(Rect::new(0, 0, 1920, 1080)), None);
    }

    fn assert_hud_is_clear(
        selection: Rect,
        viewport: Rect,
        dpi: u32,
        (expanded, wheel_open): (bool, bool),
    ) {
        let panels = toolbar_panels(selection, viewport, dpi, expanded, wheel_open);
        let what = (selection, viewport, dpi, expanded, wheel_open);
        // The selection with its frame and the grips on that.
        let grip = selection_handle_size(dpi) / 2;
        let framed = selection.selection_frame(dpi).inflate(grip, grip);
        let Some(hud) = place_capture_hud(selection, viewport, dpi, &panels) else {
            // It needs its size and 4 px of air on some side. A grid can cover such a side.
            let scale = |value: i32| value * dpi as i32 / 96;
            let (width, height) = (scale(136) + scale(4), scale(28) + scale(4));
            let has_room = framed.left - viewport.left >= width
                || viewport.right - framed.right >= width
                || framed.top - viewport.top >= height
                || viewport.bottom - framed.bottom >= height;
            assert!(!has_room || panels[0] == panels[1], "{what:?}");
            return;
        };
        assert_eq!(viewport.union(&hud), viewport, "{what:?}: {hud:?}");
        assert!(!rects_intersect(&hud, &framed), "{what:?}: {hud:?}");
        for panel in panels {
            assert!(!rects_intersect(&hud, &panel), "{what:?}: {hud:?}");
        }
    }

    #[test]
    fn hud_is_never_on_the_selection_or_the_toolbar() {
        // The two ends of a selection on one axis: every pair of places near to and far from
        // the edges of the work area.
        let spans = |low: i32, high: i32| -> Vec<(i32, i32)> {
            let middle = (low + high) / 2;
            let near_low = [low, low + 12, low + 60, low + 160];
            let near_high = [high - 160, high - 60, high - 12, high];
            let ends: Vec<i32> = near_low
                .into_iter()
                .chain([middle])
                .chain(near_high)
                .collect();
            ends.iter()
                .flat_map(|&start| ends.iter().map(move |&end| (start, end)))
                .filter(|(start, end)| start < end)
                .collect()
        };
        for viewport in [
            VIEWPORT,
            Rect::new(0, 0, 1366, 728),
            Rect::new(-1280, 40, 0, 760),
        ] {
            let rows = spans(viewport.top, viewport.bottom);
            for (left, right) in spans(viewport.left, viewport.right) {
                for &(top, bottom) in &rows {
                    let selection = Rect::new(left, top, right, bottom);
                    for dpi in [96, 144, 192] {
                        for state in [(false, false), (true, false), (false, true)] {
                            assert_hud_is_clear(selection, viewport, dpi, state);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rect_intersection_ignores_touching_and_empty_rects() {
        let a = Rect::new(0, 0, 10, 10);
        assert!(!rects_intersect(&a, &Rect::new(10, 0, 20, 10)));
        assert!(rects_intersect(&a, &Rect::new(5, 5, 15, 15)));
        assert!(!rects_intersect(&a, &Rect::default()));
    }

    #[test]
    fn drag_starts_only_beyond_the_threshold() {
        let threshold = (4, 4);
        assert!(!exceeds_drag_threshold((50, 50), (54, 46), threshold));
        assert!(exceeds_drag_threshold((50, 50), (55, 50), threshold));
        assert!(exceeds_drag_threshold((50, 50), (50, 44), threshold));
    }

    #[test]
    fn resize_keeps_the_offset_the_edge_was_grabbed_at() {
        let selection = Rect::new(100, 100, 300, 200);
        assert_eq!(
            resize_grab_offset(SelectionHitZone::TopLeftCorner, selection, (103, 98)),
            (3, -2)
        );
        assert_eq!(
            resize_grab_offset(SelectionHitZone::RightEdge, selection, (297, 150)),
            (-3, 0)
        );
        assert_eq!(
            resize_grab_offset(SelectionHitZone::BottomEdge, selection, (200, 204)),
            (0, 4)
        );
    }

    #[test]
    fn drawing_points_stay_inside_the_selection() {
        let selection = Rect::new(100, 100, 300, 200);
        assert_eq!(clamp_point((50, 400), selection), (100, 200));
        assert_eq!(clamp_point((50, 400), pixel_bounds(selection)), (100, 199));
        assert_eq!(clamp_point((150, 150), selection), (150, 150));
    }

    #[test]
    fn frame_and_ellipse_drags_turn_square_with_shift_and_stay_in_the_region() {
        let region = Rect::new(100, 100, 300, 200);
        assert_eq!(
            frame_drag_end((150, 150), (250, 170), false, region),
            (250, 170)
        );
        assert_eq!(
            frame_drag_end((150, 150), (250, 170), true, region),
            (250, 200)
        );
        assert_eq!(
            frame_drag_end((250, 150), (200, 100), true, region),
            (200, 100)
        );
        assert_eq!(
            frame_drag_end((150, 150), (350, 50), false, region),
            (300, 100)
        );
    }

    #[test]
    fn arrow_and_line_drags_snap_to_45_degrees_with_shift_and_stay_on_a_pixel_of_the_region() {
        let region = Rect::new(100, 100, 300, 200);
        assert_eq!(
            segment_drag_end((150, 150), (200, 160), false, region),
            (200, 160)
        );
        assert_eq!(
            segment_drag_end((150, 150), (200, 160), true, region),
            (201, 150)
        );
        assert_eq!(
            segment_drag_end((150, 120), (200, 180), true, region),
            (205, 175)
        );
        assert_eq!(
            segment_drag_end((150, 150), (500, 150), false, region),
            (299, 150)
        );
        assert_eq!(
            segment_drag_end((150, 150), (150, 400), false, region),
            (150, 199)
        );
    }

    #[test]
    fn released_frames_need_six_pixels_and_released_segments_three() {
        let region = Rect::new(100, 100, 300, 200);
        assert_eq!(dragged_frame((150, 150), (155, 300), false, region), None);
        assert_eq!(
            dragged_frame((150, 150), (160, 160), false, region),
            Some(Rect::new(150, 150, 160, 160))
        );
        assert_eq!(
            dragged_frame((150, 150), (250, 160), true, region),
            Some(Rect::new(150, 150, 250, 200))
        );
        assert_eq!(
            dragged_frame((250, 190), (240, 120), false, region),
            Some(Rect::new(240, 120, 250, 190))
        );

        assert_eq!(dragged_segment((150, 150), (152, 152), false, region), None);
        assert_eq!(
            dragged_segment((150, 150), (153, 150), false, region),
            Some(((150, 150), (153, 150)))
        );
        assert_eq!(
            dragged_segment((150, 150), (250, 160), true, region),
            Some(((150, 150), (250, 150)))
        );
    }

    /// A 1600 x 600 capture that starts at x = -200 on the desktop: a 1000 x 600 monitor
    /// with a 600 x 400 one to its right.
    fn two_monitor_capture() -> CaptureBuffer {
        let mut capture = CaptureBuffer::dummy(1600, 600);
        capture.x = -200;
        capture.monitors = [Rect::new(-200, 0, 800, 600), Rect::new(800, 0, 1400, 400)]
            .map(|bounds| crate::capture::Monitor {
                bounds,
                primary: bounds.left < 0,
            })
            .to_vec();
        capture
    }

    #[test]
    fn a_region_dragged_to_or_from_the_last_pixel_includes_it() {
        let capture = CaptureBuffer::dummy(800, 600);
        let region = |start, pt| dragged_region(&capture, start, pt, false);
        let corner = Rect::new(100, 100, 800, 600);
        assert_eq!(region((100, 100), (799, 599)), corner);
        assert_eq!(region((799, 599), (100, 100)), corner);
        assert_eq!(
            region((799, 100), (100, 599)),
            corner,
            "either end of the drag can be the right or bottom one"
        );
        let inside = Rect::new(100, 100, 500, 400);
        assert_eq!(region((100, 100), (500, 400)), inside);
        assert_eq!(region((500, 400), (100, 100)), inside);
        assert_eq!(region((500, 400), (0, 0)), Rect::new(0, 0, 500, 400));
        assert_eq!(
            dragged_region(&capture, (700, 100), (799, 150), true),
            Rect::new(700, 100, 800, 200)
        );
    }

    #[test]
    fn the_last_pixel_is_that_of_the_monitor_the_pointer_cannot_leave() {
        let capture = two_monitor_capture();
        let reach = |pt| drag_reach(&capture, (10, 10), pt);
        assert_eq!(reach((1599, 399)), (1600, 400));
        // The right monitor continues the row, further down nothing does.
        assert_eq!(reach((999, 300)), (999, 300));
        assert_eq!(reach((999, 500)), (1000, 500));
    }

    #[test]
    fn a_grabbed_edge_keeps_its_distance_until_the_border_of_the_screen() {
        let capture = CaptureBuffer::dummy(800, 600);
        assert_eq!(grabbed_edge(&capture, (400, 300), (3, -2)), (397, 302));
        assert_eq!(grabbed_edge(&capture, (0, 0), (-2, -4)), (0, 0));
        assert_eq!(grabbed_edge(&capture, (799, 599), (4, 2)), (800, 600));
        assert_eq!(grabbed_edge(&capture, (799, 300), (4, 2)), (800, 298));
    }

    #[test]
    fn a_move_stops_at_the_limit_and_never_exceeds_what_was_asked_for() {
        let limit = (0, 100);
        assert_eq!(move_within(5, (10, 20), limit), 5);
        assert_eq!(move_within(200, (10, 20), limit), 80);
        assert_eq!(move_within(-50, (10, 20), limit), -10);
        // Sticking out on the left: it may come back in, at its own pace.
        assert_eq!(move_within(0, (-30, 20), limit), 0);
        assert_eq!(move_within(5, (-30, 20), limit), 5);
        assert_eq!(move_within(-5, (-30, 20), limit), 0);
        assert_eq!(move_within(-5, (90, 130), limit), -5);
        assert_eq!(
            move_within(7, (-10, 200), limit),
            0,
            "longer than the limit"
        );
    }

    #[test]
    fn a_frame_pressed_on_the_last_pixel_of_the_region_includes_it() {
        let region = Rect::new(100, 100, 300, 200);
        assert_eq!(
            dragged_frame((299, 199), (150, 120), false, region),
            Some(Rect::new(150, 120, 300, 200))
        );
        assert_eq!(
            dragged_frame((299, 199), (250, 180), true, region),
            Some(Rect::new(250, 150, 300, 200))
        );
        assert_eq!(
            dragged_frame((298, 198), (150, 120), false, region),
            Some(Rect::new(150, 120, 298, 198))
        );
        // Dragged on towards the edge, the press is the left end.
        assert_eq!(
            frame_between((299, 150), (300, 180), region),
            Rect::new(299, 150, 300, 180)
        );
    }

    fn redaction(rect: Rect) -> AnnotationKind {
        AnnotationKind::Redact { rect }
    }

    #[test]
    fn redactions_and_blur_stay_put_when_the_region_moves_and_when_the_move_is_cancelled() {
        let mut state = state_with_rectangle();
        let region = state.committed_selection().unwrap();
        let frame = state.objects[0].kind.clone();
        let fixed = [
            redaction(Rect::new(300, 200, 400, 220)),
            AnnotationKind::Blur {
                rect: Rect::new(120, 300, 180, 340),
                block_size: DEFAULT_BLUR_BLOCK,
            },
        ];
        for (id, kind) in fixed.iter().enumerate() {
            state
                .objects
                .push(AnnotationObject::new(50 + id, kind.clone()));
        }
        let unmoved = |state: &OverlayState| {
            state.objects[1..]
                .iter()
                .map(|object| object.kind.clone())
                .eq(fixed.iter().cloned())
        };
        state.dragging_selection = Some(DragSelectionState::new(
            region,
            DragSelectionAction::Move,
            (200, 200),
            &state.objects,
        ));
        // The left border of the capture is 100 px away and stops the move.
        assert_eq!(state.move_region(region, -300, 10, &[]), (-100, 10));
        assert_eq!(
            state.committed_selection(),
            Some(Rect::new(0, 110, 400, 410))
        );
        assert_eq!(
            state.objects[0].geometry_bounds(),
            Rect::new(50, 160, 150, 260)
        );
        assert!(unmoved(&state));

        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.committed_selection(), Some(region));
        assert_eq!(state.objects[0].kind, frame);
        assert!(unmoved(&state));
    }

    /// Presses the only object of a state at `press` to do `action`.
    fn press_object(state: &mut OverlayState, action: DragObjectAction, press: (i32, i32)) {
        state.dragging_object = Some(DragObjectState {
            id: state.objects[0].id,
            action,
            last_pos: press,
            moved: false,
            original_kind: state.objects[0].kind.clone(),
        });
    }

    #[test]
    fn a_pressed_object_moves_once_the_pointer_leaves_the_click_threshold() {
        let mut state = state_with_rectangle();
        let (x, y) = drag_threshold(state.dpi);
        press_object(&mut state, DragObjectAction::Move, (150, 200));
        assert_eq!(state.drag_object((150 + x, 200 - y)), None);
        assert_eq!(
            state.objects[0].geometry_bounds(),
            Rect::new(150, 150, 250, 250)
        );
        // Then it catches up with the pointer, and follows it pixel by pixel.
        assert!(state.drag_object((150 + x + 1, 200)).is_some());
        assert_eq!(state.objects[0].geometry_bounds().left, 150 + x + 1);
        assert!(state.drag_object((151, 200)).is_some());
        assert_eq!(
            state.objects[0].geometry_bounds(),
            Rect::new(151, 150, 251, 250)
        );
        state.dragging_object = None;
        assert_eq!(state.drag_object((300, 300)), None);
    }

    #[test]
    fn an_object_that_sticks_out_of_the_region_is_not_pulled_in() {
        let mut state = state_with_rectangle();
        state.committed_selection = Some(Rect::new(200, 100, 500, 400));
        press_object(&mut state, DragObjectAction::Move, (250, 200));
        assert!(state.drag_object((250, 220)).is_some());
        assert_eq!(
            state.objects[0].geometry_bounds(),
            Rect::new(150, 170, 250, 270),
            "straight down, although 50 px stick out on the left"
        );
    }

    #[test]
    fn resizing_a_redaction_keeps_the_part_outside_the_region() {
        let mut state = state_with_rectangle();
        state.committed_selection = Some(Rect::new(200, 100, 500, 400));
        state.objects[0].kind = redaction(Rect::new(150, 150, 250, 250));
        let grip = DragObjectAction::Resize(AnnotationResizeHandle::BottomRight, (3, 3));
        press_object(&mut state, grip, (253, 253));
        assert_eq!(state.drag_object((254, 254)), None, "still a click");
        assert!(state.drag_object((303, 303)).is_some());
        assert_eq!(
            state.objects[0].kind,
            redaction(Rect::new(150, 150, 300, 300))
        );
        // Any other drawing is cut to what will be exported.
        let mut state = state_with_rectangle();
        state.committed_selection = Some(Rect::new(200, 100, 500, 400));
        press_object(&mut state, grip, (253, 253));
        assert!(state.drag_object((303, 303)).is_some());
        assert_eq!(
            state.objects[0].geometry_bounds(),
            Rect::new(200, 150, 300, 300)
        );
    }

    #[test]
    fn escape_cancels_a_shape_without_touching_the_session() {
        let mut state = state_with_rectangle();
        state.begin_test_rectangle_gesture((300, 300), (350, 350));
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert!(!state.has_active_gesture());
        assert_eq!(state.object_count(), 1);
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
        assert!(state.history.can_undo());
    }

    #[test]
    fn escape_restores_a_dragged_object() {
        let mut state = state_with_rectangle();
        let id = state.objects[0].id;
        let original_kind = state.objects[0].kind.clone();
        state.objects[0].translate(30, 20);
        state.dragging_object = Some(DragObjectState {
            id,
            action: DragObjectAction::Move,
            last_pos: (0, 0),
            moved: true,
            original_kind: original_kind.clone(),
        });
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.objects[0].kind, original_kind);
        assert!(state.dragging_object.is_none());
    }

    #[test]
    fn escape_restores_a_moved_selection_and_its_objects() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection().unwrap();
        let original_kind = state.objects[0].kind.clone();
        state.dragging_selection = Some(DragSelectionState::new(
            original,
            DragSelectionAction::Move,
            (200, 200),
            &state.objects,
        ));
        state.committed_selection = Some(Rect::new(140, 125, 540, 425));
        state.objects[0].translate(40, 25);
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.committed_selection(), Some(original));
        assert_eq!(state.objects[0].kind, original_kind);
    }

    #[test]
    fn escape_restores_a_resized_selection_without_moving_objects() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection().unwrap();
        let original_kind = state.objects[0].kind.clone();
        state.dragging_selection = Some(DragSelectionState::new(
            original,
            DragSelectionAction::Resize(SelectionHitZone::RightEdge),
            (500, 250),
            &state.objects,
        ));
        state.committed_selection = Some(Rect::new(100, 100, 460, 400));
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.committed_selection(), Some(original));
        assert_eq!(state.objects[0].kind, original_kind);
    }

    #[test]
    fn escape_restores_a_thickness_drag() {
        let mut state = state_with_rectangle();
        let id = state.objects[0].id;
        let original_kind = state.objects[0].kind.clone();
        let start_value = state.active_thickness;
        state.selected_id = Some(id);
        state.thickness_drag = Some(ThicknessDrag {
            start_y: 0,
            start_value,
            picked: start_value,
            moved: true,
        });
        state.thickness_drag_original = Some((id, original_kind.clone()));
        state.change_thickness(start_value + 5, false);
        assert_ne!(state.objects[0].kind, original_kind);
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.objects[0].kind, original_kind);
        assert_eq!(state.active_thickness, start_value);
    }

    #[test]
    fn a_pending_click_outside_is_cancelled_without_discarding_anything() {
        let mut state = state_with_rectangle();
        state.pending_reselect = Some((10, 10));
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert!(state.pending_reselect.is_none());
        assert_eq!(state.object_count(), 1);
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
    }

    #[test]
    fn a_cancelled_session_comes_back_with_its_history() {
        let mut state = state_with_rectangle();
        assert_eq!(
            state.handle_escape_action(),
            EscapeAction::CancelledSelection
        );
        assert_eq!(state.object_count(), 0);
        assert!(!state.history.can_undo());
        assert!(state.restore_discarded_session());
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
        assert_eq!(state.object_count(), 1);
        assert!(state.history.can_undo());
        assert!(!state.restore_discarded_session());
    }

    #[test]
    fn escape_during_a_new_region_puts_the_old_session_back() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection().unwrap();
        state.begin_reselect((10, 10));
        assert_eq!(state.mode(), OverlayMode::DraggingSelection);
        assert_eq!(state.object_count(), 0);
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
        assert_eq!(state.committed_selection(), Some(original));
        assert_eq!(state.object_count(), 1);
    }

    const OTHER_REGION: Rect = Rect::new(550, 450, 700, 550);

    /// Releases a new region, as dragging outside the current one does.
    fn drag_new_region(state: &mut OverlayState, region: Rect) {
        state.begin_reselect((region.left, region.top));
        state.finish_reselect();
        state.set_selection_active(region);
    }

    #[test]
    fn undo_puts_back_the_session_a_new_region_discarded() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection();
        // An undone step of the first session, to be redone after it came back.
        state.add_test_rectangle(Rect::new(300, 300, 340, 340));
        state.undo();
        assert_eq!(state.object_count(), 1);
        drag_new_region(&mut state, OTHER_REGION);
        assert_eq!(state.object_count(), 0);
        assert!(state.can_undo());

        state.undo();
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
        assert_eq!(state.committed_selection(), original);
        assert_eq!(state.object_count(), 1);
        // Redo goes on in the session that came back; the newer region does not return.
        state.redo();
        assert_eq!(state.committed_selection(), original);
        assert_eq!(state.object_count(), 2);
        state.undo();
        state.undo();
        assert_eq!(state.object_count(), 0);
        assert!(!state.can_undo());
    }

    #[test]
    fn a_new_region_with_steps_of_its_own_is_not_replaced_by_undo() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection();
        drag_new_region(&mut state, OTHER_REGION);
        state.add_test_rectangle(Rect::new(560, 460, 600, 500));
        state.undo();
        assert_eq!(state.object_count(), 0);
        // One press too many must not lose what can still be redone.
        assert!(!state.can_undo());
        state.undo();
        assert_eq!(state.committed_selection(), Some(OTHER_REGION));
        state.redo();
        assert_eq!(state.object_count(), 1);
        // Esc and Ctrl+Z go back one session at a time.
        state.discard_session();
        state.undo();
        assert_eq!(state.committed_selection(), Some(OTHER_REGION));
        assert_eq!(state.discarded_sessions.len(), 1);
        assert!(state.restore_discarded_session());
        assert_eq!(state.committed_selection(), original);
    }

    #[test]
    fn a_region_without_drawings_does_not_bury_a_discarded_one_that_has_some() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection();
        drag_new_region(&mut state, OTHER_REGION);
        // Moving the region makes history but no drawings.
        let (dx, dy) = state.move_region(OTHER_REGION, 5, 0, &[]);
        state.history.record(EditCommand::Selection {
            before: OTHER_REGION,
            after: state.committed_selection().unwrap(),
            shift: (dx, dy),
            covered: Vec::new(),
        });
        assert_eq!(
            state.handle_escape_action(),
            EscapeAction::CancelledSelection
        );
        state.undo();
        assert_eq!(state.committed_selection(), original);
        assert_eq!(state.object_count(), 1);

        // Two regions in a row: the first new one is forgotten once the second is released.
        drag_new_region(&mut state, OTHER_REGION);
        drag_new_region(&mut state, Rect::new(10, 10, 60, 60));
        state.undo();
        assert_eq!(state.committed_selection(), original);
        assert_eq!(state.object_count(), 1);
    }

    #[test]
    fn escape_during_a_new_region_puts_a_region_without_drawings_back_too() {
        let mut state = state_with_rectangle();
        let original = state.committed_selection();
        drag_new_region(&mut state, OTHER_REGION);
        state.begin_reselect((10, 10));
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.committed_selection(), Some(OTHER_REGION));
        assert_eq!(state.object_count(), 0);
        state.undo();
        assert_eq!(state.committed_selection(), original);
    }

    #[test]
    fn escape_cancels_a_pressed_toolbar_button_only() {
        let mut state = state_with_rectangle();
        let selection = state.committed_selection().unwrap();
        let mut toolbar = Toolbar::layout(
            &selection,
            Rect::new(0, 0, 800, 600),
            ToolKind::Rectangle,
            state.active_color,
            state.active_thickness,
            false,
            true,
            true,
            false,
            true,
            false,
            96,
            None,
        );
        toolbar.pressed_item = Some(ToolbarItem::Action(ToolbarAction::Cancel));
        state.toolbar = Some(toolbar);
        assert_eq!(state.handle_escape_action(), EscapeAction::CancelledGesture);
        assert_eq!(state.toolbar.as_ref().unwrap().pressed_item, None);
        assert_eq!(state.mode(), OverlayMode::SelectionActive);
        assert_eq!(state.object_count(), 1);
    }

    #[test]
    fn grip_zones_follow_the_frame_drawn_outside_the_selection() {
        let selection = Rect::new(100, 100, 300, 200);
        // The frame is two pixels out at 96 DPI, so the top-left grip is centred on (98, 98).
        assert_eq!(
            hit_selection(&selection, (95, 95), 96),
            SelectionHitZone::TopLeftCorner
        );
        assert_ne!(
            hit_selection(&selection, (103, 103), 96),
            SelectionHitZone::TopLeftCorner
        );
        assert_eq!(
            hit_selection(&selection, (200, 95), 96),
            SelectionHitZone::TopEdge
        );
    }

    #[test]
    fn editing_text_forwards_word_shortcuts_to_the_overlay() {
        let ctrl = MOD_CONTROL.0;
        for vk in [8, 46, 0x58, 0x41, 0x56, 37, 39] {
            assert!(is_editor_shortcut(vk, ctrl, true), "vk {vk:#x}");
        }
        // Outside a text box those keys belong to the focused application.
        for vk in [8, 46, 0x58] {
            assert!(!is_editor_shortcut(vk, ctrl, false), "vk {vk:#x}");
        }
    }

    #[test]
    fn caret_blinks_at_the_system_rate_unless_blinking_is_off() {
        assert_eq!(caret_blink_interval(530), Some(530));
        assert_eq!(caret_blink_interval(u32::MAX), None);
        assert_eq!(caret_blink_interval(0), Some(500));
    }

    #[test]
    fn fade_runs_from_nearly_clear_to_opaque_and_stays_there() {
        assert_eq!(fade_alpha(0), 1);
        assert_eq!(fade_alpha(FADE_IN_MS), 255);
        assert_eq!(fade_alpha(FADE_IN_MS * 10), 255);
        let steps: Vec<u8> = (0..=FADE_IN_MS).step_by(8).map(fade_alpha).collect();
        assert!(steps.windows(2).all(|pair| pair[0] <= pair[1]));
        // Ease-out: more than half of the opacity is reached by the midpoint.
        assert!(fade_alpha(FADE_IN_MS / 2) > 128);
    }

    #[test]
    fn the_notice_goes_on_the_side_of_the_bar_away_from_the_selection() {
        let selection = Rect::new(400, 300, 1000, 700);
        let below_selection = Rect::new(348, 710, 632, 752);
        assert_eq!(
            place_notice((140, 30), below_selection, selection, VIEWPORT, &[], 8),
            Rect::new(420, 760, 560, 790)
        );
        let above_selection = Rect::new(348, 100, 632, 142);
        assert_eq!(
            place_notice((140, 30), above_selection, selection, VIEWPORT, &[], 8),
            Rect::new(420, 62, 560, 92)
        );
    }

    #[test]
    fn the_notice_slides_along_or_flips_to_clear_the_obstacles() {
        let selection = Rect::new(400, 300, 1000, 700);
        let bar = Rect::new(348, 710, 632, 752);
        // Blocked below at every column: it goes above the bar.
        let wide = Rect::new(340, 755, 640, 800);
        assert_eq!(
            place_notice((140, 30), bar, selection, VIEWPORT, &[wide], 8),
            Rect::new(420, 672, 560, 702)
        );
        // Blocked only in the middle: flush with the left end of the bar.
        let middle = Rect::new(500, 755, 560, 800);
        assert_eq!(
            place_notice((140, 30), bar, selection, VIEWPORT, &[middle], 8),
            Rect::new(348, 760, 488, 790)
        );
    }

    #[test]
    fn the_notice_stays_inside_the_work_area() {
        let selection = Rect::new(0, 0, 1920, 1040);
        // No room below the bar: above it, left of the tool rail.
        let bar = Rect::new(1500, 978, 1780, 1020);
        let rail = Rect::new(1700, 900, 1780, 978);
        assert_eq!(
            place_notice((140, 30), bar, selection, VIEWPORT, &[rail], 8),
            Rect::new(1500, 940, 1640, 970)
        );
        // Centred on a bar at the right edge, it is pushed back into the viewport.
        let edge_bar = Rect::new(1850, 710, 1910, 752);
        assert_eq!(
            place_notice(
                (140, 30),
                edge_bar,
                Rect::new(400, 300, 1000, 700),
                VIEWPORT,
                &[],
                8
            ),
            Rect::new(1780, 760, 1920, 790)
        );
        // Nowhere is free: the preferred spot is squeezed into the viewport.
        assert_eq!(
            place_notice((140, 30), bar, selection, VIEWPORT, &[VIEWPORT], 8),
            Rect::new(1570, 1010, 1710, 1040)
        );
    }
}
