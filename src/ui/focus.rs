//! Keyboard focus of the dialogs built from plain child controls. Windows takes the focus away from
//! a control that is disabled, so that no key reaches the dialog, and gives it to the bare window
//! on activation, where typed text reaches nothing.
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_CHILD, GW_HWNDNEXT, GWL_STYLE, GetPropW, GetWindow, GetWindowLongW, IsChild, RemovePropW,
    SetPropW, WINDOW_STYLE, WS_DISABLED, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

/// The window property that holds the control to give the focus back to.
const LAST_FOCUS: PCWSTR = w!("isolmaSS_LastFocus");
/// The window property that holds the control of [`set_home`].
const HOME: PCWSTR = w!("isolmaSS_HomeFocus");

fn style(window: HWND) -> WINDOW_STYLE {
    WINDOW_STYLE(unsafe { GetWindowLongW(window, GWL_STYLE) } as u32)
}

/// Whether the control itself is shown and enabled, also while its window is still hidden.
fn usable(control: HWND) -> bool {
    let style = style(control);
    style.contains(WS_VISIBLE) && !style.contains(WS_DISABLED)
}

/// The controls that Tab stops at, in its order.
fn tab_stops(window: HWND) -> impl Iterator<Item = HWND> {
    let first = unsafe { GetWindow(window, GW_CHILD) }.ok();
    std::iter::successors(first, |child| {
        unsafe { GetWindow(*child, GW_HWNDNEXT) }.ok()
    })
    .filter(|child| style(*child).contains(WS_TABSTOP) && usable(*child))
}

/// Whether `control` is the first one that Tab stops at.
pub fn is_first(window: HWND, control: HWND) -> bool {
    tab_stops(window).next() == Some(control)
}

/// Names the control that takes the focus when the one that had it is gone. Without one it is the
/// first that is no button.
pub fn set_home(window: HWND, control: Option<HWND>) {
    unsafe {
        let _ = match control {
            Some(control) => SetPropW(window, HOME, HANDLE(control.0)),
            None => RemovePropW(window, HOME).map(drop),
        };
    }
}

/// Where the focus goes when `lost`, the control that had it, cannot keep it: the control of
/// [`set_home`], or else the first other tab stop that is not a button, because a key that is
/// pressed twice would press the button. That is the first combo box in Settings. Where there is
/// none, the window itself takes the focus, where Tab and Esc still work.
fn resting_place(window: HWND, lost: HWND) -> HWND {
    let home = HWND(unsafe { GetPropW(window, HOME) }.0);
    if home != lost && unsafe { IsChild(window, home) }.as_bool() && usable(home) {
        return home;
    }
    tab_stops(window)
        .find(|stop| *stop != lost && !super::is_class(*stop, "Button"))
        .unwrap_or(window)
}

/// Moves the focus out of a control that is about to be disabled or hidden.
pub fn leave(window: HWND, control: HWND) {
    if unsafe { GetFocus() } == control {
        // A window that gets the focus itself hands it on to the control remembered here.
        let _ = unsafe { RemovePropW(window, LAST_FOCUS) };
        let _ = unsafe { SetFocus(resting_place(window, control)) };
    }
}

/// Enables or disables a control, which must not keep the focus while it is disabled.
pub fn set_enabled(window: HWND, control: HWND, enabled: bool) {
    if !enabled {
        leave(window, control);
    }
    let _ = unsafe { EnableWindow(control, enabled) };
}

/// Remembers the focused control of a window that is being deactivated.
pub fn remember(window: HWND) {
    unsafe {
        let focus = GetFocus();
        if IsChild(window, focus).as_bool() {
            let _ = SetPropW(window, LAST_FOCUS, HANDLE(focus.0));
        }
    }
}

/// Hands the focus from the bare window to the control that had it last, or to a place where no key
/// does harm when that control is gone, hidden or disabled. That can be the window itself.
pub fn restore(window: HWND) {
    unsafe {
        let last = HWND(GetPropW(window, LAST_FOCUS).0);
        let target = Some(last)
            .filter(|last| IsChild(window, *last).as_bool() && usable(*last))
            .unwrap_or_else(|| resting_place(window, last));
        if target != window {
            let _ = SetFocus(target);
        }
    }
}

/// Drops what [`remember`] and [`set_home`] stored; a window has to do this before it is gone.
pub fn forget(window: HWND) {
    for property in [LAST_FOCUS, HOME] {
        let _ = unsafe { RemovePropW(window, property) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    fn focus(control: HWND) {
        let _ = unsafe { SetFocus(control) };
        assert_eq!(unsafe { GetFocus() }, control);
    }

    fn text_field(dialog: &TestDialog) -> HWND {
        dialog.control(w!("EDIT"), WS_TABSTOP, (0, 40, 80, 24))
    }

    #[test]
    fn disabling_the_focused_control_moves_the_focus_to_the_first_one_that_is_no_button() {
        let dialog = TestDialog::new();
        let check = dialog.button("Check now", WS_TABSTOP);
        let limit = text_field(&dialog);
        let _save = dialog.button("Save", WS_TABSTOP);
        let password = text_field(&dialog);

        focus(check);
        set_enabled(dialog.window, check, false);
        assert!(!usable(check));
        assert_eq!(unsafe { GetFocus() }, limit, "the keyboard keeps a control");
        set_enabled(dialog.window, check, true);
        assert!(usable(check));
        assert_eq!(unsafe { GetFocus() }, limit, "enabling moves nothing");

        // It gives way to the next one that a second key press leaves alone.
        set_enabled(dialog.window, limit, false);
        assert_eq!(unsafe { GetFocus() }, password);
    }

    #[test]
    fn a_second_key_press_on_a_button_that_works_does_not_reach_cancel() {
        // The guided setup: everything but Cancel waits for the running task.
        let dialog = TestDialog::new();
        let connect = dialog.button("Continue with Cloudflare", WS_TABSTOP);
        let cancel = dialog.button("Cancel", WS_TABSTOP);
        focus(cancel);
        remember(dialog.window);
        focus(connect);
        set_enabled(dialog.window, connect, false);
        assert_eq!(unsafe { GetFocus() }, dialog.window);
        // What the window does when it gets the focus, also on the way back from the browser.
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, dialog.window);
        remember(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, dialog.window);

        // Someone who chose Cancel gets it back.
        focus(cancel);
        remember(dialog.window);
        focus(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, cancel);
    }

    #[test]
    fn disabling_another_control_leaves_the_focus_alone() {
        let dialog = TestDialog::new();
        let _limit = text_field(&dialog);
        let format = dialog.button("Format", WS_TABSTOP);
        let quality = dialog.button("Quality", WS_TABSTOP);
        focus(format);
        set_enabled(dialog.window, quality, false);
        assert!(!usable(quality));
        assert_eq!(unsafe { GetFocus() }, format);
    }

    #[test]
    fn activation_returns_the_focus_to_the_control_that_had_it() {
        let dialog = TestDialog::new();
        let limit = text_field(&dialog);
        let password = text_field(&dialog);

        focus(password);
        remember(dialog.window);
        // Windows gives an activated window the focus itself.
        focus(dialog.window);
        remember(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, password);

        // Hidden with its view meanwhile, it cannot take the focus back.
        let _ = unsafe { ShowWindow(password, SW_HIDE) };
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, limit);

        forget(dialog.window);
        assert!(unsafe { GetPropW(dialog.window, LAST_FOCUS) }.is_invalid());
    }

    #[test]
    fn a_window_can_name_the_control_that_the_focus_goes_to() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let retry = dialog.button("Try again", WS_TABSTOP);
        let show = dialog.button("Show", WS_TABSTOP);
        let password = text_field(&dialog);
        set_home(window, Some(show));
        focus(retry);
        leave(window, retry);
        assert_eq!(unsafe { GetFocus() }, show);

        // Also after the control has gone while the window was not active.
        focus(retry);
        remember(window);
        let _ = unsafe { ShowWindow(retry, SW_HIDE) };
        restore(window);
        assert_eq!(unsafe { GetFocus() }, show);

        // It is not there itself, or none is named any more.
        leave(window, show);
        assert_eq!(unsafe { GetFocus() }, password);
        set_home(window, None);
        focus(show);
        leave(window, show);
        assert_eq!(unsafe { GetFocus() }, password);
        forget(window);
        assert!(unsafe { GetPropW(window, HOME) }.is_invalid());
    }

    #[test]
    fn a_window_without_tab_stops_keeps_the_focus() {
        let dialog = TestDialog::new();
        dialog.button("Label", WINDOW_STYLE(0));
        focus(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, dialog.window);
    }
}
