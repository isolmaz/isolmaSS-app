//! What a click in the editor snaps to: the window under the pointer or, on the desktop, the
//! monitor. `list.rs` collects the windows.
use crate::capture::{Monitor, Rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT};

mod list;
pub use list::{find_window_at_point, get_visible_windows};

/// Information about an enumerated top-level window.
#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub hwnd: HWND,
    pub class_name: String,
    /// True visible bounds in screen coordinates (via DWMWA_EXTENDED_FRAME_BOUNDS).
    pub bounds: Rect,
}

/// True for windows that cannot be a snap target: click-through windows, and
/// layered windows with a constant alpha of 0 (vendor in-game overlays span
/// the whole monitor but show nothing). `constant_alpha` runs only for
/// layered windows and yields `None` when no `LWA_ALPHA` value is set.
fn is_invisible_to_input(ex_style: u32, constant_alpha: impl FnOnce() -> Option<u8>) -> bool {
    if ex_style & WS_EX_TRANSPARENT.0 != 0 {
        return true;
    }
    ex_style & WS_EX_LAYERED.0 != 0 && constant_alpha() == Some(0)
}

/// Whether a visible window is something to snap to. Untitled tool windows are mostly shadows
/// and other helpers, but menus, drop-down lists and flyouts are such windows too; those are
/// known by their class. `has_title` runs only for tool windows.
fn is_snap_target(class_name: &str, ex_style: u32, has_title: impl FnOnce() -> bool) -> bool {
    ex_style & WS_EX_TOOLWINDOW.0 == 0
        || matches!(
            class_name,
            // Win32 menus and drop-down lists, WinUI flyouts, Firefox and Chromium popups.
            "#32768"
                | "ComboLBox"
                | "Xaml_WindowedPopupClass"
                | "Microsoft.UI.Content.PopupWindowSiteBridge"
                | "MozillaDropShadowWindowClass"
        )
        || class_name.starts_with("Chrome_WidgetWin_")
        || has_title()
}

pub fn find_window_in_list(
    windows: &[WindowInfo],
    screen_point: (i32, i32),
) -> Option<&WindowInfo> {
    windows
        .iter()
        .find(|window| window.bounds.contains(screen_point.0, screen_point.1))
}

/// The screen area a click at `screen_point` selects: the topmost of `windows` there. The window
/// of the desktop spans every monitor, so on it the one of `monitors` under the point counts.
pub fn snap_area(
    windows: &[WindowInfo],
    monitors: &[Monitor],
    screen_point: (i32, i32),
) -> Option<Rect> {
    let window = find_window_in_list(windows, screen_point)?;
    if matches!(window.class_name.as_str(), "Progman" | "WorkerW") {
        return monitors
            .iter()
            .map(|monitor| monitor.bounds)
            .find(|bounds| bounds.contains(screen_point.0, screen_point.1));
    }
    Some(window.bounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_through_and_fully_transparent_windows_are_skipped() {
        let (click_through, layered) = (WS_EX_TRANSPARENT.0, WS_EX_LAYERED.0);
        // The style, the constant alpha, whether the window is skipped and whether the alpha
        // had to be asked for.
        for (style, alpha, skipped, asks) in [
            (click_through, None, true, false),
            (click_through | layered, Some(255), true, false),
            (layered, Some(0), true, true),
            (layered, Some(1), false, true),
            (layered, Some(255), false, true),
            // Alpha not set via LWA_ALPHA (colour key or per-pixel alpha).
            (layered, None, false, true),
            (0, Some(0), false, false),
            (WS_EX_TOOLWINDOW.0, Some(0), false, false),
        ] {
            let mut asked = false;
            let query = || {
                asked = true;
                alpha
            };
            let case = format!("style {style:#x}, alpha {alpha:?}");
            assert_eq!(is_invisible_to_input(style, query), skipped, "{case}");
            assert_eq!(asked, asks, "{case}");
        }
    }

    #[test]
    fn open_menus_and_popups_are_snap_targets_but_untitled_helpers_are_not() {
        let tool = WS_EX_TOOLWINDOW.0;
        for (class_name, style, titled, target, asks) in [
            ("#32768", tool, false, true, false),
            ("ComboLBox", tool, false, true, false),
            ("Chrome_WidgetWin_1", tool, false, true, false),
            ("SysShadow", tool, false, false, true),
            ("Palette", tool, true, true, true),
            ("Notepad", 0, false, true, false),
        ] {
            let mut asked = false;
            let title = || {
                asked = true;
                titled
            };
            assert_eq!(
                is_snap_target(class_name, style, title),
                target,
                "{class_name}"
            );
            assert_eq!(asked, asks, "{class_name}");
        }
    }

    #[test]
    fn a_click_snaps_to_the_topmost_window_and_on_the_desktop_to_one_monitor() {
        let window = |class_name: &str, bounds| WindowInfo {
            hwnd: HWND::default(),
            class_name: class_name.to_string(),
            bounds,
        };
        let monitors = [
            Monitor {
                bounds: Rect::new(0, 0, 1920, 1080),
                primary: true,
            },
            Monitor {
                bounds: Rect::new(1920, 0, 3200, 1024),
                primary: false,
            },
        ];
        let menu = Rect::new(150, 150, 250, 400);
        let program = Rect::new(100, 100, 900, 700);
        for desktop in ["Progman", "WorkerW"] {
            let windows = [
                window("#32768", menu),
                window("Notepad", program),
                window(desktop, Rect::new(0, 0, 3200, 1080)),
            ];
            let at = |point| snap_area(&windows, &monitors, point);
            assert_eq!(at((200, 200)), Some(menu));
            assert_eq!(at((120, 200)), Some(program));
            assert_eq!(at((1000, 900)), Some(monitors[0].bounds));
            assert_eq!(at((2000, 900)), Some(monitors[1].bounds));
            // Below the shorter monitor there is no screen.
            assert_eq!(at((2000, 1050)), None);
            assert_eq!(at((-10, 0)), None);
        }
    }
}
