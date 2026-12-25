//! Vertical scrolling of a dialog that is taller than the work area. The native scroll bar holds the
//! position and the child controls move with it; what the window paints itself follows through
//! [`offset`] and [`content_bottom`].
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromRect,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetFocus, VIRTUAL_KEY, VK_END, VK_HOME, VK_NEXT, VK_PRIOR,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Distance of one scroll step, in 96-DPI pixels.
const LINE: i32 = 24;
/// Room kept visible around a control that is scrolled into view, in 96-DPI pixels. It covers the
/// rest of the button band below Save and Cancel.
const REVEAL_MARGIN: i32 = 16;

/// The outer size of a dialog and how much of its content it shows, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fit {
    width: i32,
    height: i32,
    /// Visible height of the content; less than the content when the dialog scrolls.
    view: i32,
}

/// Fits a dialog for `content` (width, height) with a window `frame` around it into a `work` area.
/// A dialog that is too tall is cut to the work area and gets room for a scroll `bar`.
fn fit(content: (i32, i32), frame: (i32, i32), work: (i32, i32), bar: i32) -> Fit {
    let view = content.1.min(work.1 - frame.1).max(1);
    let bar = if view < content.1 { bar } else { 0 };
    Fit {
        width: content.0 + frame.0 + bar,
        height: view + frame.1,
        view,
    }
}

/// The position nearest to `(x, y)` that keeps a window of `size` inside `work`; one that is larger
/// starts at the top-left corner.
fn kept_inside((x, y): (i32, i32), size: (i32, i32), work: &RECT) -> (i32, i32) {
    (
        x.clamp(work.left, (work.right - size.0).max(work.left)),
        y.clamp(work.top, (work.bottom - size.1).max(work.top)),
    )
}

/// Where [`resize`] puts the window.
#[derive(Clone, Copy)]
pub enum Place {
    /// Where it is, moved only when it grows out of the work area.
    Keep,
    /// With its top-left corner here.
    At(i32, i32),
    /// Centered on `anchor`, inside `work`.
    Centered { anchor: RECT, work: RECT },
}

fn window_rect(window: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    rect
}

/// The work area of the monitor that holds most of `rect`.
fn work_area(rect: &RECT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
    let known = unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool();
    if known { info.rcWork } else { *rect }
}

/// What the title bar and borders add to the client size of `window`.
fn frame(window: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32);
        let extended = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        let dpi = GetDpiForWindow(window);
        let _ = AdjustWindowRectExForDpi(&mut rect, style, false, extended, dpi);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn bar_width(window: HWND) -> i32 {
    unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(window)) }
}

/// The width that the screen of `window` offers to its content, next to a scroll bar.
pub fn room(window: HWND) -> i32 {
    let work = work_area(&window_rect(window));
    work.right - work.left - frame(window).0 - bar_width(window)
}

/// Gives the window the size for `content` (width, height) device pixels. When the screen is too
/// low for it, the window takes the height there is and scrolls.
pub fn resize(window: HWND, content: (i32, i32), place: Place) {
    let current = window_rect(window);
    let work = match place {
        Place::Keep => work_area(&current),
        Place::At(left, top) => work_area(&RECT {
            left,
            top,
            right: left + content.0,
            bottom: top + content.1,
        }),
        Place::Centered { work, .. } => work,
    };
    let area = (work.right - work.left, work.bottom - work.top);
    let fitted = fit(content, frame(window), area, bar_width(window));
    let size = (fitted.width, fitted.height);
    let grows = size.0 > current.right - current.left || size.1 > current.bottom - current.top;
    let minimized = unsafe { IsIconic(window) }.as_bool();
    let (x, y) = match place {
        Place::Keep if grows && !minimized => kept_inside((current.left, current.top), size, &work),
        Place::Keep => (current.left, current.top),
        Place::At(x, y) => (x, y),
        Place::Centered { anchor, .. } => {
            let x = (anchor.left + anchor.right - size.0) / 2;
            let y = (anchor.top + anchor.bottom - size.1) / 2;
            kept_inside((x, y), size, &work)
        }
    };
    set_range(window, content.1, fitted.view);
    // The scroll bar that came or went changes the client area.
    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED;
    let _ = unsafe { SetWindowPos(window, None, x, y, size.0, size.1, flags) };
    repaint(window);
}

/// Children move without repainting, and the parent leaves out the area under them.
fn repaint(window: HWND) {
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
    let _ = unsafe { RedrawWindow(window, None, None, flags) };
}

/// The state of the window's vertical scroll bar; all 0 when it never had one.
fn info(window: HWND) -> SCROLLINFO {
    let mut info = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    let _ = unsafe { GetScrollInfo(window, SB_VERT, &mut info) };
    info
}

/// Changes the parts of the scroll bar named by `mask`; Windows keeps the position in range. The
/// controls follow the position.
fn update(window: HWND, mask: SCROLLINFO_MASK, values: SCROLLINFO) {
    let before = offset(window);
    let values = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: mask,
        ..values
    };
    unsafe { SetScrollInfo(window, SB_VERT, &values, true) };
    let moved = before - offset(window);
    if moved != 0 {
        shift_children(window, moved);
        repaint(window);
    }
}

/// Tells the scroll bar that `view` of `content` pixels are visible; it hides when that is all.
fn set_range(window: HWND, content: i32, view: i32) {
    let range = SCROLLINFO {
        nMax: content - 1,
        nPage: view as u32,
        ..Default::default()
    };
    update(window, SIF_RANGE | SIF_PAGE, range);
}

fn scroll_to(window: HWND, position: i32) {
    let position = SCROLLINFO {
        nPos: position,
        ..Default::default()
    };
    update(window, SIF_POS, position);
}

fn can_scroll(window: HWND) -> bool {
    let info = info(window);
    info.nMax > 0 && info.nMax >= info.nPage as i32
}

/// How many device pixels of the content are above the visible part.
pub fn offset(window: HWND) -> i32 {
    info(window).nPos
}

/// The bottom edge of the content in client coordinates, below the visible part while the window is
/// not scrolled to its end. Before the first [`resize`] it is the bottom of the client area.
pub fn content_bottom(window: HWND) -> i32 {
    let info = info(window);
    if info.nMax > 0 {
        return info.nMax + 1 - info.nPos;
    }
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };
    client.bottom
}

/// The rectangle of `control` in the client coordinates of `window`.
fn rect_within(window: HWND, control: HWND) -> RECT {
    let rect = window_rect(control);
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    // A null source window maps from screen coordinates.
    unsafe { MapWindowPoints(HWND::default(), window, &mut corners) };
    RECT {
        left: corners[0].x,
        top: corners[0].y,
        right: corners[1].x,
        bottom: corners[1].y,
    }
}

fn shift_children(window: HWND, distance: i32) {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW;
    let mut next = unsafe { GetWindow(window, GW_CHILD) };
    while let Ok(child) = next {
        let rect = rect_within(window, child);
        unsafe {
            let _ = SetWindowPos(child, None, rect.left, rect.top + distance, 0, 0, flags);
            next = GetWindow(child, GW_HWNDNEXT);
        }
    }
}

fn scaled(window: HWND, value: i32) -> i32 {
    value * unsafe { GetDpiForWindow(window) } as i32 / 96
}

/// Where a scroll bar `command` leads from the state in `info`; `track` is the position of a
/// dragged thumb and `line` the length of one step.
fn command_target(command: SCROLLBAR_COMMAND, track: i32, info: &SCROLLINFO, line: i32) -> i32 {
    let page = (info.nPage as i32 - line).max(line);
    match command {
        SB_LINEUP => info.nPos - line,
        SB_LINEDOWN => info.nPos + line,
        SB_PAGEUP => info.nPos - page,
        SB_PAGEDOWN => info.nPos + page,
        SB_TOP => 0,
        SB_BOTTOM => info.nMax,
        SB_THUMBTRACK | SB_THUMBPOSITION => track,
        _ => info.nPos,
    }
}

/// How far a turn of the wheel by `delta` scrolls down: `lines` steps of `line` pixels per notch, as
/// set in Windows, and never more than the visible `page`. Windows asks for whole pages with the
/// highest possible number of lines.
fn wheel_distance(delta: i32, lines: u32, line: i32, page: i32) -> i32 {
    let notch = (lines.min(100) as i32 * line).min(page);
    -delta * notch / WHEEL_DELTA as i32
}

/// The scroll position that shows a control at `(top, bottom)` of the visible part with `margin`
/// around it. A control that is taller than the `view` shows its top.
fn revealing(offset: i32, view: i32, (top, bottom): (i32, i32), margin: i32) -> i32 {
    let above = top - margin;
    let below = bottom + margin - view;
    offset
        + if above < 0 {
            above
        } else {
            below.clamp(0, above)
        }
}

fn run_command(window: HWND, command: SCROLLBAR_COMMAND, track: i32) {
    let target = command_target(command, track, &info(window), scaled(window, LINE));
    scroll_to(window, target);
}

/// Scrolls for a `WM_VSCROLL` of the window's own scroll bar.
pub fn on_scroll_bar(window: HWND, wparam: WPARAM) {
    let command = SCROLLBAR_COMMAND((wparam.0 & 0xffff) as i32);
    run_command(window, command, ((wparam.0 >> 16) & 0xffff) as i32);
}

/// Scrolls for a `WM_MOUSEWHEEL`; false when there is nothing to scroll.
pub fn on_wheel(window: HWND, wparam: WPARAM) -> bool {
    if !can_scroll(window) {
        return false;
    }
    let mut lines = 3u32;
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let info = info(window);
    let delta = i32::from((wparam.0 >> 16) as u16 as i16);
    let distance = wheel_distance(delta, lines, scaled(window, LINE), info.nPage as i32);
    scroll_to(window, info.nPos + distance);
    true
}

/// Whether the window scrolls for a wheel that is turned over its control `target`. A drop-down
/// list or slider that passes under the pointer must not change its value; a list keeps its wheel.
pub fn takes_wheel(window: HWND, target: HWND) -> bool {
    let inside = unsafe { IsChild(window, target) }.as_bool();
    inside && can_scroll(window) && !super::is_class(target, "ListBox")
}

/// Scrolls for a key that the focused `target` does not use itself; false when the key is not one
/// of those or there is nothing to scroll.
pub fn on_key(window: HWND, target: HWND, key: u32) -> bool {
    let command = match VIRTUAL_KEY(key as u16) {
        VK_PRIOR => SB_PAGEUP,
        VK_NEXT => SB_PAGEDOWN,
        VK_HOME => SB_TOP,
        VK_END => SB_BOTTOM,
        _ => return false,
    };
    // Text fields, lists and the slider move their own caret, selection or thumb with these keys.
    let wants = unsafe { SendMessageW(target, WM_GETDLGCODE, WPARAM(0), LPARAM(0)) }.0 as u32;
    if wants & DLGC_WANTARROWS != 0 || !can_scroll(window) {
        return false;
    }
    run_command(window, command, 0);
    true
}

fn reveal(window: HWND, control: HWND) {
    let info = info(window);
    let rect = rect_within(window, control);
    let margin = scaled(window, REVEAL_MARGIN);
    let bounds = (rect.top, rect.bottom);
    scroll_to(
        window,
        revealing(info.nPos, info.nPage as i32, bounds, margin),
    );
}

/// Scrolls the control that has the keyboard focus into view unless it is still the `previous` one,
/// and returns the window with the focus. A control that holds the mouse stays where it is until it
/// lets go: moved away from the pointer, it would lose the click. It is remembered at once, because
/// that click can open a dialog, which takes the focus before the window is deactivated.
pub fn follow_focus(window: HWND, previous: HWND) -> HWND {
    let focus = unsafe { GetFocus() };
    if focus == previous {
        return previous;
    }
    super::focus::remember(window);
    if !unsafe { GetCapture() }.is_invalid() {
        return previous;
    }
    if unsafe { IsChild(window, focus) }.as_bool() && can_scroll(window) {
        reveal(window, focus);
    }
    focus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
    use windows::core::w;

    #[test]
    fn a_dialog_that_fits_gets_its_full_size_and_no_scroll_bar() {
        assert_eq!(
            fit((480, 400), (16, 39), (1920, 1032), 17),
            Fit {
                width: 496,
                height: 439,
                view: 400
            }
        );
        // Down to the last pixel.
        assert_eq!(fit((480, 993), (16, 39), (1920, 1032), 17).view, 993);
    }

    #[test]
    fn a_dialog_that_is_too_tall_is_cut_to_the_work_area_with_room_for_the_bar() {
        // 250 % on a 1080p screen: a 120 px taskbar, and content of 480 × 430 design pixels.
        let work = (1920, 1080 - 120);
        let fitted = fit((1200, 1075), (40, 98), work, 43);
        assert_eq!(fitted.height, work.1, "the whole window is on the screen");
        assert_eq!(fitted.view, work.1 - 98);
        assert_eq!(fitted.width, 1200 + 40 + 43, "no control is under the bar");
        assert_eq!(fit((480, 400), (16, 39), (800, 20), 17).view, 1);
    }

    #[test]
    fn a_window_is_moved_into_the_work_area_by_the_shortest_way() {
        let work = RECT {
            left: 100,
            top: 50,
            right: 1100,
            bottom: 850,
        };
        assert_eq!(kept_inside((300, 200), (400, 300), &work), (300, 200));
        assert_eq!(kept_inside((900, 700), (400, 300), &work), (700, 550));
        assert_eq!(kept_inside((0, 0), (400, 300), &work), (100, 50));
        assert_eq!(
            kept_inside((300, 200), (2000, 2000), &work),
            (100, 50),
            "the title bar stays reachable"
        );
    }

    #[test]
    fn scroll_bar_commands_move_by_lines_pages_and_to_the_ends() {
        let info = SCROLLINFO {
            nMax: 999,
            nPage: 300,
            nPos: 400,
            ..Default::default()
        };
        let target = |command| command_target(command, 123, &info, 24);
        assert_eq!(target(SB_LINEUP), 376);
        assert_eq!(target(SB_LINEDOWN), 424);
        // A page leaves one line of context.
        assert_eq!(target(SB_PAGEUP), 124);
        assert_eq!(target(SB_PAGEDOWN), 676);
        assert_eq!(target(SB_TOP), 0);
        assert_eq!(target(SB_BOTTOM), 999);
        assert_eq!(target(SB_THUMBTRACK), 123);
        assert_eq!(target(SB_THUMBPOSITION), 123);
        assert_eq!(target(SB_ENDSCROLL), 400);
    }

    #[test]
    fn the_wheel_follows_the_windows_setting_and_never_skips_content() {
        assert_eq!(wheel_distance(120, 3, 24, 300), -72, "away from the user");
        assert_eq!(wheel_distance(-240, 3, 24, 300), 144);
        assert_eq!(wheel_distance(-30, 3, 24, 300), 18, "a precise wheel");
        assert_eq!(wheel_distance(-120, u32::MAX, 24, 300), 300, "one page");
        assert_eq!(wheel_distance(-120, 0, 24, 300), 0, "switched off");
    }

    #[test]
    fn a_control_is_revealed_with_the_shortest_scroll() {
        assert_eq!(revealing(100, 300, (50, 80), 16), 100, "already visible");
        assert_eq!(revealing(100, 300, (-40, -10), 16), 44);
        assert_eq!(revealing(100, 300, (310, 340), 16), 156);
        assert_eq!(
            revealing(100, 300, (40, 900), 16),
            124,
            "the top of a control that is taller than the view"
        );
    }

    /// A dialog with controls at the top and the bottom of `height` pixels of content.
    fn dialog(height: i32) -> (TestDialog, HWND, HWND) {
        let dialog = TestDialog::new();
        let first = dialog.control(w!("BUTTON"), WS_TABSTOP, (10, 10, 80, 24));
        let last = dialog.control(w!("BUTTON"), WS_TABSTOP, (10, height - 40, 80, 24));
        resize(dialog.window, (300, height), Place::Keep);
        (dialog, first, last)
    }

    fn client(window: HWND) -> RECT {
        let mut rect = RECT::default();
        unsafe { GetClientRect(window, &mut rect) }.expect("client area");
        rect
    }

    /// More content than any screen shows.
    const TALL: i32 = 9_000;

    #[test]
    fn tall_content_makes_the_window_scroll_inside_the_work_area() {
        let (dialog, first, last) = dialog(TALL);
        let window = dialog.window;
        let outer = window_rect(window);
        let work = work_area(&outer);
        assert!(outer.top >= work.top && outer.bottom <= work.bottom);
        assert_eq!(client(window).right, 300, "the bar takes no content width");
        assert!(can_scroll(window));
        assert_eq!((offset(window), content_bottom(window)), (0, TALL));
        assert!(rect_within(window, last).top > client(window).bottom);

        on_scroll_bar(window, WPARAM(SB_BOTTOM.0 as usize));
        let view = client(window).bottom;
        assert_eq!(offset(window), TALL - view, "Windows stops at the end");
        assert_eq!(content_bottom(window), view);
        assert_eq!(rect_within(window, last).top, view - 40);
        assert_eq!(rect_within(window, first).top, 10 - (TALL - view));

        let halfway = (TALL / 2) as usize;
        on_scroll_bar(window, WPARAM(halfway << 16 | SB_THUMBTRACK.0 as usize));
        assert_eq!(offset(window), TALL / 2);
        assert_eq!(rect_within(window, first).top, 10 - TALL / 2);
    }

    #[test]
    fn content_that_fits_again_returns_to_the_top_without_a_bar() {
        let (dialog, first, _last) = dialog(TALL);
        let window = dialog.window;
        on_scroll_bar(window, WPARAM(SB_BOTTOM.0 as usize));
        resize(window, (300, 200), Place::Keep);
        assert!(!can_scroll(window));
        assert_eq!((offset(window), content_bottom(window)), (0, 200));
        assert_eq!(rect_within(window, first).top, 10);
        let area = client(window);
        assert_eq!((area.right, area.bottom), (300, 200));
        assert!(!on_wheel(window, WPARAM(0)), "the wheel has nothing to do");
        assert!(!on_key(window, first, VK_NEXT.0.into()));
    }

    #[test]
    fn a_window_without_a_scroll_bar_is_at_the_top() {
        let dialog = TestDialog::new();
        assert_eq!(offset(dialog.window), 0);
        assert_eq!(content_bottom(dialog.window), client(dialog.window).bottom);
        assert!(!takes_wheel(
            dialog.window,
            dialog.button("One", WS_TABSTOP)
        ));
    }

    #[test]
    fn the_window_is_centered_on_its_owner_or_put_where_windows_suggests() {
        let (dialog, ..) = dialog(200);
        let work = work_area(&window_rect(dialog.window));
        let anchor = RECT {
            left: work.left + 100,
            top: work.top + 100,
            right: work.left + 600,
            bottom: work.top + 500,
        };
        resize(dialog.window, (300, 200), Place::Centered { anchor, work });
        let rect = window_rect(dialog.window);
        assert!((rect.left + rect.right - anchor.left - anchor.right).abs() <= 1);
        assert!((rect.top + rect.bottom - anchor.top - anchor.bottom).abs() <= 1);

        resize(
            dialog.window,
            (300, 200),
            Place::At(work.left + 7, work.top + 9),
        );
        let rect = window_rect(dialog.window);
        assert_eq!((rect.left, rect.top), (work.left + 7, work.top + 9));
        assert!(room(dialog.window) > 300);
        assert!(room(dialog.window) < work.right - work.left);
    }

    #[test]
    fn the_wheel_scrolls_the_window_and_not_the_value_under_the_pointer() {
        let (dialog, first, _last) = dialog(TALL);
        let window = dialog.window;
        let area = (10, 60, 80, 100);
        let combo = WINDOW_STYLE(CBS_DROPDOWNLIST as u32);
        let choices = dialog.control(w!("COMBOBOX"), combo, area);
        let images = dialog.control(w!("LISTBOX"), WINDOW_STYLE(0), area);
        assert!(takes_wheel(window, first));
        assert!(takes_wheel(window, choices));
        assert!(!takes_wheel(window, images), "a list scrolls itself");
        assert!(!takes_wheel(window, window));

        let down = WPARAM((-120i16 as u16 as usize) << 16);
        assert!(on_wheel(window, down));
        let scrolled = offset(window);
        assert!(scrolled > 0);
        assert!(on_wheel(window, WPARAM(120 << 16)));
        assert_eq!(offset(window), 0);
    }

    #[test]
    fn page_keys_scroll_unless_the_control_uses_them() {
        let (dialog, first, last) = dialog(TALL);
        let window = dialog.window;
        let edit = dialog.control(w!("EDIT"), WS_TABSTOP, (10, 60, 80, 24));
        let press = |target: HWND, key: VIRTUAL_KEY| on_key(window, target, key.0.into());
        assert!(!press(edit, VK_NEXT), "the caret moves instead");
        assert_eq!(offset(window), 0);
        assert!(press(first, VK_NEXT));
        let page = offset(window);
        assert!(page > 0 && page < client(window).bottom);
        assert!(press(first, VK_END));
        assert!(rect_within(window, last).bottom <= client(window).bottom);
        assert!(press(first, VK_PRIOR));
        assert!(press(first, VK_HOME));
        assert_eq!(offset(window), 0);
        assert!(!press(first, VIRTUAL_KEY(0x41)), "a letter");
    }

    #[test]
    fn the_focused_control_is_scrolled_into_view_after_the_mouse_let_go() {
        let (dialog, first, last) = dialog(TALL);
        let window = dialog.window;
        let focus = |control: HWND| {
            let _ = unsafe { SetFocus(control) };
        };
        let visible = |control: HWND| {
            let rect = rect_within(window, control);
            rect.top >= 0 && rect.bottom <= client(window).bottom
        };
        focus(last);
        unsafe { SetCapture(last) };
        assert_eq!(follow_focus(window, first), first, "a press is under way");
        assert!(!visible(last));
        // The click opens a dialog; when it closes, Windows focuses the bare window.
        focus(window);
        crate::ui::focus::restore(window);
        assert_eq!(unsafe { GetFocus() }, last);
        unsafe { ReleaseCapture() }.expect("release the mouse");

        assert_eq!(follow_focus(window, first), last);
        assert!(visible(last));
        assert_eq!(
            content_bottom(window),
            client(window).bottom,
            "the band below the button shows as well"
        );
        assert_eq!(follow_focus(window, last), last);
        focus(first);
        assert_eq!(follow_focus(window, last), first);
        assert_eq!(offset(window), 0);
    }
}
