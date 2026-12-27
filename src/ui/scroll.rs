//! Vertical scrolling of a dialog that shows only a part of its content, because the work area is
//! too low for all of it or because the dialog has one height. [`lay_out`] places its controls. The
//! native scroll bar holds the position and the child controls move with it; what the window paints
//! itself follows through [`offset`].
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromRect,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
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
/// heading over the first row of a group and the margin under the last button.
const REVEAL_MARGIN: i32 = 36;

thread_local! {
    /// What the wheel was turned beyond the last whole pixel, in parts of a pixel: [`WHEEL_DELTA`]
    /// of them are one. A touchpad scrolls in steps of less than a pixel.
    static WHEEL_REST: Cell<i32> = const { Cell::new(0) };
}

/// Left, top, width and height.
type Bounds = (i32, i32, i32, i32);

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

/// Where [`lay_out`] puts the window.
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

/// The work area that the window is in, or that `place` brings it to with this `content`.
fn target_area(window: HWND, content: (i32, i32), place: Place) -> RECT {
    match place {
        Place::Keep => work_area(&window_rect(window)),
        Place::At(left, top) => work_area(&RECT {
            left,
            top,
            right: left + content.0,
            bottom: top + content.1,
        }),
        Place::Centered { work, .. } => work,
    }
}

/// Gives the window its `fitted` size at its `place` in the `work` area.
fn move_window(window: HWND, fitted: &Fit, place: Place, work: &RECT) {
    let current = window_rect(window);
    let size = (fitted.width, fitted.height);
    let grows = size.0 > current.right - current.left || size.1 > current.bottom - current.top;
    let minimized = unsafe { IsIconic(window) }.as_bool();
    let (x, y) = match place {
        Place::Keep if grows && !minimized => kept_inside((current.left, current.top), size, work),
        Place::Keep => (current.left, current.top),
        Place::At(x, y) => (x, y),
        Place::Centered { anchor, .. } => {
            let x = (anchor.left + anchor.right - size.0) / 2;
            let y = (anchor.top + anchor.bottom - size.1) / 2;
            kept_inside((x, y), size, work)
        }
    };
    // The scroll bar that came or went changes the client area.
    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED;
    let _ = unsafe { SetWindowPos(window, None, x, y, size.0, size.1, flags) };
}

/// How a dialog with this `content` (width, height) and `view`, as [`lay_out`] takes them, fits into
/// the work area that `place` brings it to.
fn fit_at(window: HWND, content: (i32, i32), view: Option<i32>, place: Place) -> (Fit, RECT) {
    let bar = bar_width(window);
    // A dialog of one height has the room for the bar at all times.
    let (part, bar) = view.map_or((content, bar), |view| ((content.0 + bar, view), 0));
    let work = target_area(window, part, place);
    let area = (work.right - work.left, work.bottom - work.top);
    (fit(part, frame(window), area, bar), work)
}

/// The device pixels (width, height) that [`lay_out`] is going to show of a dialog of one height
/// whose content is `width` wide. The width is that of the content and the scroll bar.
pub fn visible_size(window: HWND, width: i32, view: i32, place: Place) -> (i32, i32) {
    let (fitted, _) = fit_at(window, (width, view), Some(view), place);
    (fitted.width - frame(window).0, fitted.view)
}

/// Brings the top of the content into view with the next [`lay_out`].
pub fn to_top(window: HWND) {
    update(window, SIF_POS, SCROLLINFO::default());
}

/// Lays out a dialog for its `content` (width, height) in device pixels. One of one height shows
/// `view` pixels of it and has the room for a scroll bar beside it also while there is nothing to
/// scroll; without a `view`, the dialog is as high as its content and gets a scroll bar only on a
/// screen that is too low for it. No dialog is higher than the screen. Each of the `controls` goes
/// to its bounds in the content; one without bounds is hidden, which takes it out of the Tab order.
/// What the user looks at keeps its place while other rows come and go. `scales` are those of the
/// layout before and of this one.
pub fn lay_out(
    window: HWND,
    controls: &[(HWND, Option<Bounds>)],
    content: (i32, i32),
    view: Option<i32>,
    scales: (u32, u32),
    place: Place,
) {
    let (fitted, work) = fit_at(window, content, view, place);
    let state = SCROLLINFO {
        nMax: content.1 - 1,
        nPage: fitted.view as u32,
        nPos: kept_position(window, controls, scales),
        ..Default::default()
    };
    update(window, SIF_RANGE | SIF_PAGE | SIF_POS, state);
    move_window(window, &fitted, place, &work);
    let scrolled = offset(window);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW;
    let set = |control: HWND, (x, y, width, height): Bounds, change: SET_WINDOW_POS_FLAGS| {
        let top = y - scrolled;
        let _ = unsafe { SetWindowPos(control, None, x, top, width, height, flags | change) };
    };
    for &(control, bounds) in controls {
        if let Some(bounds) = bounds {
            set(control, bounds, SWP_SHOWWINDOW);
        }
    }
    // After the others, one of which may take over the focus.
    for (control, _) in controls.iter().filter(|(_, bounds)| bounds.is_none()) {
        super::focus::leave(window, *control);
        let hide = SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE;
        set(*control, Bounds::default(), hide);
    }
    repaint(window);
}

/// The scroll position at which what the user looks at keeps its place with the new bounds of the
/// `controls`: the control with the focus or else the topmost one, of those that show and stay. At
/// its top the window stays at the top, where whatever is new should be seen.
fn kept_position(window: HWND, controls: &[(HWND, Option<Bounds>)], (old, new): (u32, u32)) -> i32 {
    let scrolled = offset(window);
    if scrolled == 0 {
        return 0;
    }
    let focus = unsafe { GetFocus() };
    let seen = controls.iter().filter_map(|&(control, bounds)| {
        let (_, target, ..) = bounds?;
        let top = rect_within(window, control).top;
        shows(window, control).then_some((control != focus, top, target))
    });
    let Some((_, top, target)) = seen.min() else {
        return scrolled;
    };
    target - top * new as i32 / old as i32
}

/// Whether all of `control` is in the visible part.
pub fn shows(window: HWND, control: HWND) -> bool {
    let style = WINDOW_STYLE(unsafe { GetWindowLongW(control, GWL_STYLE) } as u32);
    let rect = rect_within(window, control);
    style.contains(WS_VISIBLE) && rect.top >= 0 && rect.bottom <= info(window).nPage as i32
}

/// Children move without repainting, and the parent leaves out the area under them. The scroll bar of
/// a list belongs to its frame.
fn repaint(window: HWND) {
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN;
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

/// Changes the parts of the scroll bar named by `mask`; Windows keeps the position in range.
/// Returns how far down that moves the content.
fn update(window: HWND, mask: SCROLLINFO_MASK, values: SCROLLINFO) -> i32 {
    let before = offset(window);
    let values = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: mask,
        ..values
    };
    unsafe { SetScrollInfo(window, SB_VERT, &values, true) };
    before - offset(window)
}

/// Moves the picture of the window and its controls down by `distance` in one step. Only the strip
/// that comes into view is painted.
fn move_content(window: HWND, distance: i32) {
    let flags = SW_SCROLLCHILDREN | SW_INVALIDATE;
    unsafe { ScrollWindowEx(window, 0, distance, None, None, None, None, flags) };
}

fn scroll_to(window: HWND, position: i32) {
    let position = SCROLLINFO {
        nPos: position,
        ..Default::default()
    };
    let moved = update(window, SIF_POS, position);
    if moved != 0 {
        move_content(window, moved);
        // At once: a fast wheel would else show strips that are still empty.
        let _ = unsafe { RedrawWindow(window, None, None, RDW_UPDATENOW | RDW_ALLCHILDREN) };
    }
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
/// not scrolled to its end. Before the first layout it is the bottom of the client area.
#[cfg(test)]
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

/// How far a turn of the wheel by `delta` scrolls down: `lines` steps of `line` pixels per notch,
/// as set in Windows, and never more than the visible `page`. Windows asks for whole pages with the
/// highest possible number of lines. `rest` is what the turns before left of a pixel; it comes back
/// with what this one leaves.
fn wheel_distance(delta: i32, lines: u32, line: i32, page: i32, rest: i32) -> (i32, i32) {
    let notch = (lines.min(100) as i32 * line).min(page);
    let turned = rest - delta * notch;
    let pixel = WHEEL_DELTA as i32;
    (turned / pixel, turned % pixel)
}

/// The scroll position that shows a control at `(top, bottom)` of the visible part with `margin`
/// around it. One that shows stays where it is, also under the pointer that clicked it. A control
/// that is taller than the `view` shows its top.
fn revealing(offset: i32, view: i32, (top, bottom): (i32, i32), margin: i32) -> i32 {
    if top >= 0 && bottom <= view {
        return offset;
    }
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
    let (line, page) = (scaled(window, LINE), info.nPage as i32);
    let (distance, rest) = wheel_distance(delta, lines, line, page, WHEEL_REST.get());
    WHEEL_REST.set(rest);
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

/// Scrolls `control` into view.
pub fn reveal(window: HWND, control: HWND) {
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
        if !shows(window, focus) && super::focus::is_first(window, focus) {
            // With the title and all else that stands over it.
            scroll_to(window, 0);
        }
        reveal(window, focus);
    }
    focus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::Graphics::Gdi::GetUpdateRect;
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
        let distance = |delta, lines| wheel_distance(delta, lines, 24, 300, 0).0;
        assert_eq!(distance(120, 3), -72, "away from the user");
        assert_eq!(distance(-240, 3), 144);
        assert_eq!(distance(-30, 3), 18, "a precise wheel");
        assert_eq!(distance(-120, u32::MAX), 300, "one page");
        assert_eq!(distance(-120, 0), 0, "switched off");
    }

    #[test]
    fn the_smallest_turns_of_a_touchpad_add_up_to_a_whole_notch() {
        for step in [1, -1, 7, -7] {
            let (mut scrolled, mut rest) = (0, 0);
            for _ in 0..120 {
                let (distance, left) = wheel_distance(step, 3, 24, 300, rest);
                (scrolled, rest) = (scrolled + distance, left);
            }
            assert_eq!((scrolled, rest), (-72 * step, 0), "steps of {step}");
        }

        let (dialog, ..) = dialog(TALL);
        let line = scaled(dialog.window, LINE);
        for _ in 0..120 {
            on_wheel(dialog.window, WPARAM(usize::from(-1i16 as u16) << 16));
        }
        // At least one line per notch, unless Windows has the wheel switched off.
        let scrolled = offset(dialog.window);
        assert!(scrolled == 0 || scrolled >= line, "{scrolled}");
        on_wheel(dialog.window, WPARAM(120 << 16));
        assert_eq!(offset(dialog.window), 0, "the way back is as long");
    }

    #[test]
    fn a_control_is_revealed_with_the_shortest_scroll() {
        for shown in [(50, 80), (0, 30), (270, 300)] {
            assert_eq!(revealing(100, 300, shown, 16), 100, "already visible");
        }
        assert_eq!(revealing(100, 300, (-40, -10), 16), 44);
        assert_eq!(revealing(100, 300, (310, 340), 16), 156);
        assert_eq!(
            revealing(100, 300, (40, 900), 16),
            124,
            "the top of a control that is taller than the view"
        );
    }

    /// Lays out a dialog that shows all of its content, `height` pixels, if the screen lets it: its
    /// controls `first` and `last` are at the top and the bottom.
    fn show_all(window: HWND, (first, last): (HWND, HWND), height: i32, place: Place) {
        let controls = [
            (first, Some((10, 10, 80, 24))),
            (last, Some((10, height - 40, 80, 24))),
        ];
        lay_out(window, &controls, (300, height), None, (96, 96), place);
    }

    fn dialog(height: i32) -> (TestDialog, HWND, HWND) {
        let dialog = TestDialog::new();
        let [first, last] = buttons(&dialog);
        show_all(dialog.window, (first, last), height, Place::Keep);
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
        let (dialog, first, last) = dialog(TALL);
        let window = dialog.window;
        on_scroll_bar(window, WPARAM(SB_BOTTOM.0 as usize));
        show_all(window, (first, last), 200, Place::Keep);
        assert!(!can_scroll(window));
        assert_eq!((offset(window), content_bottom(window)), (0, 200));
        assert_eq!(rect_within(window, first).top, 10);
        let area = client(window);
        assert_eq!((area.right, area.bottom), (300, 200));
        assert!(!on_wheel(window, WPARAM(0)), "the wheel has nothing to do");
        assert!(!on_key(window, first, VK_NEXT.0.into()));
    }

    #[test]
    fn scrolling_repaints_only_the_strip_that_comes_into_view() {
        let dialog = TestDialog::new();
        let whole = dialog.control(w!("BUTTON"), WS_TABSTOP, (10, 60, 80, 24));
        let height = client(dialog.window).bottom;
        // Its last 10 pixels are below the lower edge.
        let cut = dialog.control(w!("BUTTON"), WS_TABSTOP, (10, height - 14, 80, 24));
        dialog.show_unseen();
        let to_paint = |window: HWND| {
            let mut part = RECT::default();
            let _ = unsafe { GetUpdateRect(window, Some(&mut part), false) };
            (part.top, part.bottom)
        };
        let paint = RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN;
        let _ = unsafe { RedrawWindow(dialog.window, None, None, paint) };
        assert_eq!(to_paint(dialog.window), (0, 0));

        move_content(dialog.window, -30);
        assert_eq!(rect_within(dialog.window, whole).top, 30);
        assert_eq!(to_paint(dialog.window), (height - 30, height));
        assert_eq!(to_paint(whole), (0, 0), "its picture moved with it");
        assert_eq!(to_paint(cut), (14, 24), "the part that was cut off");
    }

    /// Lays out rows 100 pixels apart, 80 wide and 24 high, in a dialog that shows 250 pixels. A
    /// row without a place is `None`; `last` is the height of the content.
    fn show_rows(dialog: &TestDialog, rows: &[(HWND, Option<i32>)], last: i32) {
        let bounds = |top| (10, top, 80, 24);
        let rows: Vec<_> = rows
            .iter()
            .map(|&(row, top)| (row, top.map(bounds)))
            .collect();
        lay_out(
            dialog.window,
            &rows,
            (300, last),
            Some(250),
            (96, 96),
            Place::Keep,
        );
    }

    fn buttons<const N: usize>(dialog: &TestDialog) -> [HWND; N] {
        std::array::from_fn(|_| dialog.button("Row", WS_TABSTOP))
    }

    #[test]
    fn a_dialog_of_one_height_keeps_it_whatever_its_content() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let [first, last] = buttons(&dialog);
        let size = || {
            let rect = window_rect(window);
            (rect.right - rect.left, rect.bottom - rect.top)
        };
        show_rows(&dialog, &[(first, Some(10)), (last, Some(560))], 600);
        let (opened, area) = (size(), client(window));
        assert_eq!((area.right, area.bottom), (300, 250));
        assert_eq!(content_bottom(window), 600);
        assert!(shows(window, first) && !shows(window, last));

        for height in [900, TALL, 100, 600] {
            show_rows(&dialog, &[(first, Some(10)), (last, None)], height);
            assert_eq!(size(), opened, "with content of {height}");
            assert_eq!(can_scroll(window), height > 250);
        }
        assert!(!shows(window, last), "it has no place");
    }

    #[test]
    fn a_dialog_of_one_height_is_cut_to_a_low_work_area() {
        let dialog = TestDialog::new();
        let (content, view, place) = ((300, 2 * TALL), Some(TALL), Place::Keep);
        lay_out(dialog.window, &[], content, view, (96, 96), place);
        let outer = window_rect(dialog.window);
        let work = work_area(&outer);
        assert!(outer.top >= work.top && outer.bottom <= work.bottom);
        on_scroll_bar(dialog.window, WPARAM(SB_BOTTOM.0 as usize));
        let bottom = content_bottom(dialog.window);
        assert_eq!(bottom, client(dialog.window).bottom, "all of it is reached");
    }

    #[test]
    fn a_dialog_knows_before_the_layout_what_it_is_going_to_show() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        for view in [250, TALL] {
            let expected = visible_size(window, 300, view, Place::Keep);
            // Also while all of the content shows and there is no scroll bar.
            for height in [100, 2 * TALL] {
                let content = (300, height);
                lay_out(window, &[], content, Some(view), (96, 96), Place::Keep);
                let area = client(window);
                let bar = if can_scroll(window) {
                    bar_width(window)
                } else {
                    0
                };
                assert_eq!((area.right + bar, area.bottom), expected);
            }
        }
    }

    #[test]
    fn a_view_that_is_shown_anew_starts_at_its_top() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let [first, second] = buttons(&dialog);
        show_rows(&dialog, &[(first, Some(10)), (second, Some(400))], 900);
        scroll_to(window, 300);
        to_top(window);
        show_rows(&dialog, &[(first, None), (second, Some(20))], 900);
        assert_eq!((offset(window), rect_within(window, second).top), (0, 20));
    }

    #[test]
    fn a_control_without_a_place_is_hidden_and_gives_the_focus_away() {
        let dialog = TestDialog::new();
        let edit = dialog.control(w!("EDIT"), WS_TABSTOP, (0, 0, 80, 24));
        let [row] = buttons(&dialog);
        show_rows(&dialog, &[(edit, Some(10)), (row, Some(110))], 600);
        let _ = unsafe { SetFocus(row) };
        show_rows(&dialog, &[(edit, Some(10)), (row, None)], 600);
        assert!(!shows(dialog.window, row));
        assert_eq!(unsafe { GetFocus() }, edit);
        show_rows(&dialog, &[(edit, Some(10)), (row, Some(110))], 600);
        assert!(shows(dialog.window, row));

        // One that shows only from now on can take it.
        let [new] = buttons(&dialog);
        super::super::focus::set_home(dialog.window, Some(new));
        let _ = unsafe { SetFocus(row) };
        show_rows(
            &dialog,
            &[(row, None), (edit, Some(10)), (new, Some(110))],
            600,
        );
        assert_eq!(unsafe { GetFocus() }, new);
    }

    #[test]
    fn what_the_user_looks_at_keeps_its_place_when_rows_come_and_go() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let [first, second, third, fourth, new] = buttons(&dialog);
        // The rows without and with a new one after the first.
        let without = [
            (first, Some(10)),
            (new, None),
            (second, Some(110)),
            (third, Some(210)),
            (fourth, Some(310)),
        ];
        let with = [
            (first, Some(10)),
            (new, Some(110)),
            (second, Some(210)),
            (third, Some(310)),
            (fourth, Some(410)),
        ];
        let top = |row| rect_within(window, row).top;
        let _ = unsafe { SetFocus(window) };
        show_rows(&dialog, &without, 1000);
        show_rows(&dialog, &with, 1100);
        assert_eq!((offset(window), top(new)), (0, 110), "at the top it shows");

        show_rows(&dialog, &without, 1000);
        scroll_to(window, 100);
        assert_eq!(top(second), 10);
        show_rows(&dialog, &with, 1100);
        assert_eq!((offset(window), top(second)), (200, 10), "the topmost row");
        show_rows(&dialog, &without, 1000);
        assert_eq!((offset(window), top(second)), (100, 10));

        // The new row pushes the third one down, so the second one would have to give way.
        let _ = unsafe { SetFocus(third) };
        let below = [
            (first, Some(10)),
            (second, Some(110)),
            (new, Some(210)),
            (third, Some(310)),
            (fourth, Some(410)),
        ];
        assert_eq!(top(third), 110);
        show_rows(&dialog, &below, 1100);
        assert_eq!((offset(window), top(third)), (200, 110), "the focus");

        // Nothing that shows has a place in the new layout.
        show_rows(&dialog, &[(first, Some(10)), (second, None)], 1100);
        scroll_to(window, 500);
        show_rows(&dialog, &[(first, Some(10))], 1200);
        assert_eq!(offset(window), 500);
    }

    #[test]
    fn the_visible_part_stays_the_same_at_another_scale() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let [row] = buttons(&dialog);
        let lay_out_at = |scales: (u32, u32)| {
            let scale = |value: i32| value * scales.1 as i32 / 96;
            let bounds = (scale(10), scale(400), scale(80), scale(24));
            let content = (scale(300), scale(1000));
            let rows = [(row, Some(bounds))];
            let view = Some(scale(200));
            lay_out(window, &rows, content, view, scales, Place::Keep);
        };
        lay_out_at((96, 96));
        scroll_to(window, 350);
        lay_out_at((96, 144));
        assert_eq!(rect_within(window, row).top, 75);
        assert_eq!(offset(window), 525);
        lay_out_at((144, 96));
        assert_eq!(offset(window), 350);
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
        let (dialog, first, last) = dialog(200);
        let lay_out_at = |place| show_all(dialog.window, (first, last), 200, place);
        let work = work_area(&window_rect(dialog.window));
        let anchor = RECT {
            left: work.left + 100,
            top: work.top + 100,
            right: work.left + 600,
            bottom: work.top + 500,
        };
        lay_out_at(Place::Centered { anchor, work });
        let rect = window_rect(dialog.window);
        assert!((rect.left + rect.right - anchor.left - anchor.right).abs() <= 1);
        assert!((rect.top + rect.bottom - anchor.top - anchor.bottom).abs() <= 1);

        lay_out_at(Place::At(work.left + 7, work.top + 9));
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

    #[test]
    fn the_content_stays_while_no_control_has_the_focus() {
        let (dialog, _, last) = dialog(TALL);
        let window = dialog.window;
        let halfway = (TALL / 2) as usize;
        on_scroll_bar(window, WPARAM(halfway << 16 | SB_THUMBTRACK.0 as usize));
        let _ = unsafe { SetFocus(window) };
        assert_eq!(follow_focus(window, last), window);
        assert_eq!(offset(window), TALL / 2);
    }

    #[test]
    fn the_first_control_comes_with_all_that_stands_over_it() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let [first, last] = buttons(&dialog);
        let controls = [
            (first, Some((10, 200, 80, 24))),
            (last, Some((10, TALL - 40, 80, 24))),
        ];
        let scales = (96, 96);
        lay_out(window, &controls, (300, TALL), None, scales, Place::Keep);
        let mut focused = HWND::default();
        for (control, at_top) in [(last, false), (first, true)] {
            let _ = unsafe { SetFocus(control) };
            focused = follow_focus(window, focused);
            assert_eq!(focused, control);
            assert_eq!(offset(window) == 0, at_top);
        }
    }
}
