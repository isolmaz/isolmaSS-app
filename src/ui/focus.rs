//! Keyboard focus of the dialogs built from plain child controls. Windows takes the focus away from
//! a control that is disabled, so that no key reaches the dialog, and gives it to the bare window
//! on activation, where typed text reaches nothing.
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_SETDONTCLICK, BS_AUTORADIOBUTTON, BS_RADIOBUTTON, BS_TYPEMASK, GW_CHILD, GW_HWNDNEXT,
    GWL_STYLE, GetPropW, GetWindow, GetWindowLongW, IsChild, RemovePropW, SendMessageW, SetPropW,
    SetWindowLongW, WINDOW_STYLE, WS_DISABLED, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

/// The window property that holds the control to give the focus back to.
const LAST_FOCUS: PCWSTR = w!("isolmaSS_LastFocus");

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

/// Whether Space does something in the control at once. Of the buttons only radio buttons, such as
/// the tabs of the dialogs, can be pressed again without an effect.
fn acts_on_space(control: HWND) -> bool {
    let kind = style(control).0 as i32 & BS_TYPEMASK;
    super::is_class(control, "Button") && !matches!(kind, BS_RADIOBUTTON | BS_AUTORADIOBUTTON)
}

/// Where the focus goes when `lost`, the control that had it, cannot keep it: the first other tab
/// stop on which a key that is pressed twice changes nothing. That is the selected tab in Settings
/// and in the tabbed Cloudflare window. While the guided setup works, only its Cancel button may be
/// left; then the window itself takes the focus, where Tab and Esc still work.
fn resting_place(window: HWND, lost: HWND) -> HWND {
    tab_stops(window)
        .find(|stop| *stop != lost && !acts_on_space(*stop))
        .unwrap_or(window)
}

/// Moves the focus out of a control that is about to be disabled or hidden.
pub fn leave(window: HWND, control: HWND) {
    if unsafe { GetFocus() } == control {
        // A window that gets the focus itself hands it on to the control remembered here.
        forget(window);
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

/// Drops what [`remember`] stored; a window has to do this before it is gone.
pub fn forget(window: HWND) {
    let _ = unsafe { RemovePropW(window, LAST_FOCUS) };
}

/// Windows lets Tab reach a group of radio buttons only through the checked one. While none is
/// checked, the `first` button of the group takes that role, and the focus alone does not choose it.
pub fn keep_radio_group_reachable(first: HWND, any_checked: bool) {
    unsafe {
        SendMessageW(
            first,
            BM_SETDONTCLICK,
            WPARAM(usize::from(!any_checked)),
            LPARAM(0),
        );
        if !any_checked {
            let reachable = style(first) | WS_TABSTOP;
            SetWindowLongW(first, GWL_STYLE, reachable.0 as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_SETCHECK, BN_CLICKED, SW_HIDE, ShowWindow, WS_GROUP,
    };

    fn focus(control: HWND) {
        let _ = unsafe { SetFocus(control) };
        assert_eq!(unsafe { GetFocus() }, control);
    }

    /// The style of the tabs in both dialogs.
    const TAB: WINDOW_STYLE = WINDOW_STYLE(BS_AUTORADIOBUTTON as u32 | WS_TABSTOP.0);

    #[test]
    fn disabling_the_focused_control_moves_the_focus_to_the_first_tab_stop() {
        let dialog = TestDialog::new();
        let tab = dialog.button("Tab", TAB);
        let check = dialog.button("Check now", WS_TABSTOP);
        let _save = dialog.button("Save", WS_TABSTOP);
        let password = dialog.control(w!("EDIT"), WS_TABSTOP, (0, 40, 80, 24));

        focus(check);
        set_enabled(dialog.window, check, false);
        assert!(!usable(check));
        assert_eq!(unsafe { GetFocus() }, tab, "the keyboard keeps a control");
        set_enabled(dialog.window, check, true);
        assert!(usable(check));
        assert_eq!(unsafe { GetFocus() }, tab, "enabling moves nothing");

        // The first tab stop itself gives way to the next one that a second key press leaves alone.
        set_enabled(dialog.window, check, false);
        set_enabled(dialog.window, tab, false);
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
        let _tab = dialog.button("Tab", WS_TABSTOP);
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
        let tab = dialog.button("Tab", TAB);
        let password = dialog.button("Password", WS_TABSTOP);

        focus(password);
        remember(dialog.window);
        // Windows gives an activated window the focus itself.
        focus(dialog.window);
        remember(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, password);

        // Hidden with its tab meanwhile, it cannot take the focus back.
        let _ = unsafe { ShowWindow(password, SW_HIDE) };
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, tab);

        forget(dialog.window);
        assert!(unsafe { GetPropW(dialog.window, LAST_FOCUS) }.is_invalid());
    }

    #[test]
    fn a_window_without_tab_stops_keeps_the_focus() {
        let dialog = TestDialog::new();
        dialog.button("Label", WINDOW_STYLE(0));
        focus(dialog.window);
        restore(dialog.window);
        assert_eq!(unsafe { GetFocus() }, dialog.window);
    }

    #[test]
    fn a_radio_group_without_a_choice_is_reachable_and_not_changed_by_the_focus() {
        let dialog = TestDialog::new();
        let radio = WINDOW_STYLE(BS_AUTORADIOBUTTON as u32) | WS_TABSTOP;
        let other = dialog.button("Custom", WS_TABSTOP);
        let red = dialog.button("Red", radio | WS_GROUP);
        let blue = dialog.button("Blue", radio);
        let check = |button: HWND, checked: bool| {
            let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
            unsafe { SendMessageW(button, BM_SETCHECK, WPARAM(state.0 as usize), LPARAM(0)) };
        };
        let stops = || tab_stops(dialog.window).collect::<Vec<_>>();

        check(red, false);
        check(blue, true);
        keep_radio_group_reachable(red, true);
        assert_eq!(stops(), [other, blue], "the checked button is the tab stop");

        check(blue, false);
        assert_eq!(stops(), [other], "Windows drops the group");
        keep_radio_group_reachable(red, false);
        assert_eq!(stops(), [other, red]);

        focus(other);
        dialog.take_commands();
        focus(red);
        assert!(
            dialog.take_commands().is_empty(),
            "Tab does not choose the color"
        );
        // Without the switch the focus alone counts as a click.
        keep_radio_group_reachable(red, true);
        focus(other);
        dialog.take_commands();
        focus(red);
        assert_eq!(dialog.take_commands(), [(red, BN_CLICKED)]);
    }
}
