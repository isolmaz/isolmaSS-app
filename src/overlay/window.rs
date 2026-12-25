//! The window procedure of the editor: it unpacks messages for the handlers of [`OverlayState`]
//! and runs the dialogs, whose message loops need a desktop and a person.
use super::mouse::message_point;
use super::*;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Accessibility::{IAccPropServices, LiveSetting_Property_GUID};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    WM_ACTIVATE, WM_DISPLAYCHANGE, WM_NCDESTROY,
};

impl OverlayState {
    /// Starts the upload of the selection: the first one opens Cloudflare setup instead.
    /// The encoded image goes to the upload toast, which sends it from a background
    /// thread and shows the link, and the editor closes. After an error, such as an image
    /// that is too large, it stays open with the capture.
    pub(super) fn upload_selection(&mut self, hwnd: HWND) -> std::result::Result<(), String> {
        let Some((prepared, anchor)) = self.begin_upload(hwnd)? else {
            return Ok(());
        };
        crate::toast::show_upload(prepared, anchor)?;
        self.finish_upload(hwnd)
    }

    /// Pins the selection to the screen and closes the editor, as an upload does once its
    /// toast is up: the pin is its own window and outlives the editor.
    fn pin_selection(&mut self, hwnd: HWND) -> std::result::Result<(), String> {
        let image = self.begin_pin()?;
        crate::pin::show(image)?;
        self.finish_upload(hwnd)
    }
}

/// Runs `action` on the state of the editor window `hwnd`; `None` once that is closed. The
/// state is borrowed only for as long as `action` runs, so a dialog must not open inside it:
/// its message loop brings the next message to this window.
fn with_state<R>(hwnd: HWND, action: impl FnOnce(&mut OverlayState) -> R) -> Option<R> {
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut OverlayState;
    unsafe { state.as_mut() }.map(action)
}

fn take_focus(hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
    }
}

thread_local! {
    /// What makes the editor window a live region, whose name screen readers read when it
    /// changes; taken away before the window goes.
    pub(super) static LIVE_REGION: std::cell::Cell<Option<IAccPropServices>> =
        const { std::cell::Cell::new(None) };
}

fn end_live_region(hwnd: HWND) {
    if let Some(services) = LIVE_REGION.take() {
        unsafe {
            let _ = services.ClearHwndProps(
                hwnd,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                &[LiveSetting_Property_GUID],
            );
        }
    }
}

/// Hides the editor while another top-level flow needs the screen, and brings
/// it back topmost and focused afterwards if it still exists.
struct HiddenOverlay(HWND, bool);
impl HiddenOverlay {
    fn new(hwnd: HWND) -> Self {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        Self(hwnd, true)
    }
    /// The editor is about to close (the upload continues in its toast), so it
    /// is not shown again.
    fn stay_hidden(mut self) {
        self.1 = false;
    }
}
impl Drop for HiddenOverlay {
    fn drop(&mut self) {
        if !self.1 || !unsafe { IsWindow(self.0).as_bool() } {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.0,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        crate::ui::bring_to_front(self.0);
        unsafe {
            let _ = SetFocus(self.0);
        }
    }
}

/// Takes over the Cloudflare address: a Cloudflare window stores a new one even when it returns
/// no settings.
fn adopt_connection(hwnd: HWND) {
    if let Some(Err(error)) = with_state(hwnd, |state| state.settings.adopt_stored_elsewhere()) {
        crate::diagnostics::record("settings merge", &error.to_string());
    }
}

/// Opens the command menu and runs the command the user picks.
fn open_command_menu(hwnd: HWND) {
    let menu = with_state(hwnd, |state| {
        Some((
            state.command_menu_buttons()?,
            state.command_menu_anchor(hwnd),
        ))
    });
    if let Some((buttons, anchor)) = menu.flatten() {
        let choice = crate::toolbar::show_command_menu(hwnd, &buttons, anchor);
        with_state(hwnd, |state| {
            state.apply_command_menu_choice(hwnd, &buttons, choice);
        });
    }
}

fn pick_color(hwnd: HWND) {
    let Some(initial) = with_state(hwnd, |state| state.active_color) else {
        return;
    };
    match crate::ui::choose_color(hwnd, initial) {
        Ok(Some(color)) => {
            with_state(hwnd, |state| {
                state.settings.last_custom_color = color;
                state.change_color(color);
                if let Some(edit) = &mut state.text_edit {
                    edit.color = color;
                }
                state.redraw(hwnd);
            });
        }
        Ok(None) => {}
        Err(error) => crate::ui::error(
            hwnd,
            crate::i18n::t("Could not open the color picker"),
            &error.to_string(),
        ),
    }
    // The dialog took the keyboard; typing continues in the same text box.
    if with_state(hwnd, |state| state.text_edit.is_some()) == Some(true) {
        take_focus(hwnd);
    }
}

fn save_as(hwnd: HWND) {
    let format = with_state(hwnd, |state| {
        (!state.export_blocked(hwnd)).then_some(state.settings.save_format)
    });
    let Some(format) = format.flatten() else {
        return;
    };
    match crate::save::choose_output_path(hwnd, format) {
        Ok(Some(chosen)) => {
            with_state(hwnd, |state| state.save_selection(hwnd, Some(chosen)));
        }
        Ok(None) => {}
        Err(error) => crate::ui::error(
            hwnd,
            crate::i18n::t("Could not open the save dialog"),
            &error.to_string(),
        ),
    }
}

fn open_settings(hwnd: HWND) {
    let Some(settings) = with_state(hwnd, |state| state.settings.clone()) else {
        return;
    };
    match show_settings_dialog(&settings, Some(hwnd)) {
        Ok(Some(settings)) => {
            with_state(hwnd, |state| {
                state.active_color = settings.default_color;
                state.active_thickness = settings.default_thickness;
                state.settings = settings;
                state.preferences_dirty = false;
                state.redraw(hwnd);
            });
        }
        Ok(None) => adopt_connection(hwnd),
        Err(error) => crate::ui::error(
            hwnd,
            crate::i18n::t("Could not open Settings"),
            &error.to_string(),
        ),
    }
}

/// Connects the user's Cloudflare account and then continues the upload that asked for it.
fn set_up_sharing(hwnd: HWND) {
    let Some(settings) = with_state(hwnd, |state| state.settings.clone()) else {
        return;
    };
    // The full-screen topmost editor would cover the browser's Cloudflare
    // consent page, so it steps aside (keeping the capture and edits in
    // memory) until setup finishes, then returns and continues the upload.
    let hidden = HiddenOverlay::new(hwnd);
    let result = crate::cloud_settings_window::show_for_upload(&settings);
    with_state(hwnd, |state| state.setup_pending = false);
    match result {
        Ok(Some(settings)) => {
            let uploaded = with_state(hwnd, |state| {
                state.settings = settings;
                if state.export_blocked(hwnd) {
                    return Ok(false);
                }
                state.upload_selection(hwnd).map(|()| true)
            });
            match uploaded {
                Some(Ok(true)) => hidden.stay_hidden(),
                Some(Err(error)) => {
                    drop(hidden);
                    let title = crate::i18n::t("Upload failed");
                    OverlayState::show_action_error(hwnd, title, &error);
                }
                // The editor comes back with the notice, or is closed.
                Some(Ok(false)) | None => {}
            }
        }
        // A setup closed while the Worker was being created still stores its address; the next
        // upload uses that Worker.
        Ok(None) => adopt_connection(hwnd),
        Err(error) => {
            drop(hidden);
            crate::ui::error(
                hwnd,
                crate::i18n::t("Could not open Cloudflare setup"),
                &error.to_string(),
            );
        }
    }
}

/// Connects the user's Cloudflare account before the options of an upload are asked for, with
/// the editor out of the way of the browser. `None`: there is no connection.
fn connect_sharing(hwnd: HWND, settings: &Settings) -> Option<Settings> {
    let hidden = HiddenOverlay::new(hwnd);
    let result = crate::cloud_settings_window::show_before_options(settings);
    drop(hidden);
    match result {
        Ok(Some(connected)) => {
            with_state(hwnd, |state| state.settings = connected.clone())?;
            Some(connected)
        }
        Ok(None) => {
            adopt_connection(hwnd);
            None
        }
        Err(error) => {
            crate::ui::error(
                hwnd,
                crate::i18n::t("Could not open Cloudflare setup"),
                &error.to_string(),
            );
            None
        }
    }
}

/// Uploads the selection with the password and the expiry that the user chooses for it.
fn upload_with_options(hwnd: HWND) {
    let Some(settings) = with_state(hwnd, |state| state.settings.clone()) else {
        return;
    };
    let connected = if settings.cloud_url.is_some() {
        Some(settings)
    } else {
        connect_sharing(hwnd, &settings)
    };
    let Some(settings) = connected else {
        return;
    };
    let options = match crate::cloud_settings_window::ask_upload_options(&settings, hwnd) {
        Ok(Some(options)) => options,
        Ok(None) => return,
        Err(error) => {
            crate::ui::error(hwnd, crate::i18n::t("Upload failed"), &error.to_string());
            return;
        }
    };
    with_state(hwnd, |state| {
        if state.export_blocked(hwnd) {
            return;
        }
        let uploaded = state.begin_upload(hwnd).and_then(|upload| {
            let Some((prepared, anchor)) = upload else {
                return Ok(());
            };
            crate::toast::show_upload(prepared.with_options(options), anchor)?;
            state.finish_upload(hwnd)
        });
        if let Err(error) = uploaded {
            OverlayState::show_action_error(hwnd, crate::i18n::t("Upload failed"), &error);
        }
    });
}

/// Puts the window back over the area it was captured from, or where the region can be seen:
/// Windows moves and resizes windows when a display goes away or changes its resolution.
fn place_after_display_change(hwnd: HWND) {
    let area = with_state(hwnd, |state| {
        let monitors = crate::capture::display_monitors(state.window_area());
        state.place_window(&monitors)
    });
    if let Some(area) = area {
        move_window(hwnd, area);
        with_state(hwnd, |state| state.displays_changed(hwnd));
    }
}

/// Puts the window where the region can be seen, after that was cleared, came back or changed.
fn place_after_region_change(hwnd: HWND) {
    if let Some(area) = with_state(hwnd, OverlayState::place_again).flatten() {
        move_window(hwnd, area);
        // The toolbar goes by the display that the region is on.
        with_state(hwnd, |state| state.redraw(hwnd));
    }
}

fn move_window(hwnd: HWND, area: Rect) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            area.left,
            area.top,
            area.width(),
            area.height(),
            SWP_NOACTIVATE,
        );
    }
}

fn paint(hwnd: HWND, state: &mut OverlayState) {
    if state.scene_dirty {
        state.composite_scene();
        state.scene_dirty = false;
    }
    let unshown = std::mem::take(&mut state.unshown);
    if !unshown.is_empty() {
        let changed = WIN_RECT {
            left: unshown.left,
            top: unshown.top,
            right: unshown.right,
            bottom: unshown.bottom,
        };
        // `BeginPaint` adds it to what other windows uncovered.
        unsafe {
            let _ = InvalidateRect(hwnd, Some(&changed), false);
        }
    }
    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let width = ps.rcPaint.right - ps.rcPaint.left;
    let height = ps.rcPaint.bottom - ps.rcPaint.top;
    if width > 0 && height > 0 {
        let _ = unsafe {
            BitBlt(
                hdc,
                ps.rcPaint.left,
                ps.rcPaint.top,
                width,
                height,
                state.mem_dc,
                ps.rcPaint.left,
                ps.rcPaint.top,
                SRCCOPY,
            )
        };
    }
    let _ = unsafe { EndPaint(hwnd, &ps) };
}

pub(super) unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    if crate::hotkey::overlay_input_suspended() && is_kept_from_editor(msg) {
        return LRESULT(0);
    }
    match msg {
        WM_EDITOR_MENU => open_command_menu(hwnd),
        WM_EDITOR_PICK_COLOR => pick_color(hwnd),
        WM_EDITOR_SAVE_AS => save_as(hwnd),
        WM_EDITOR_SETTINGS => open_settings(hwnd),
        WM_EDITOR_CLOUD_SETUP => set_up_sharing(hwnd),
        WM_EDITOR_UPLOAD_OPTIONS => upload_with_options(hwnd),
        WM_EDITOR_PIN => {
            with_state(hwnd, |state| {
                if !state.export_blocked(hwnd)
                    && let Err(error) = state.pin_selection(hwnd)
                {
                    OverlayState::show_action_error(hwnd, crate::i18n::t("Pin failed"), &error);
                }
            });
        }
        WM_EDITOR_RECOGNIZED => {
            with_state(hwnd, |state| {
                state.finish_recognition(hwnd, lparam.0 as u64);
            });
        }
        WM_EDITOR_ERROR => {
            let error = ACTION_ERROR.with(|pending| pending.borrow_mut().take());
            if let Some((title, message)) = error {
                crate::ui::error(hwnd, &title, &message);
            }
        }

        // Activation changes arrive in the middle of other handlers, so the state only hears
        // of them afterwards.
        WM_ACTIVATE => {
            let active = wparam.0 & 0xffff != 0;
            if active {
                crate::hotkey::overlay_activated();
            }
            unsafe {
                let _ = PostMessageW(
                    hwnd,
                    WM_EDITOR_ACTIVATED,
                    WPARAM(usize::from(active)),
                    LPARAM(0),
                );
            }
            return default();
        }
        WM_EDITOR_ACTIVATED => {
            with_state(hwnd, |state| state.window_activated(hwnd, wparam.0 != 0));
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_ACTIVATE as isize),
        WM_DISPLAYCHANGE => post_request(hwnd, WM_EDITOR_DISPLAYS),
        WM_EDITOR_DISPLAYS => place_after_display_change(hwnd),
        WM_EDITOR_PLACE => place_after_region_change(hwnd),
        WM_DPICHANGED => {
            with_state(hwnd, |state| {
                state.dpi = (wparam.0 & 0xffff) as u32;
                state.redraw(hwnd);
            });
        }

        WM_SETCURSOR => {
            let mut point = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut point);
                let _ = ScreenToClient(hwnd, &mut point);
            }
            let Some(cursor) = with_state(hwnd, |state| state.cursor_at((point.x, point.y))) else {
                return default();
            };
            unsafe {
                SetCursor(LoadCursorW(HINSTANCE::default(), cursor).unwrap_or_default());
            }
            return LRESULT(1);
        }
        WM_PAINT => {
            if with_state(hwnd, |state| paint(hwnd, state)).is_none() {
                return default();
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => {
            with_state(hwnd, |state| match wparam.0 {
                CARET_TIMER => {
                    if let Some(edit) = &mut state.text_edit {
                        edit.caret_visible = !edit.caret_visible;
                        state.redraw(hwnd);
                    }
                }
                FADE_TIMER => state.advance_fade(hwnd),
                NOTICE_TIMER => state.clear_notice(hwnd),
                _ => {}
            });
        }

        WM_MOUSEMOVE => {
            let shift = wparam.0 & MK_SHIFT != 0;
            with_state(hwnd, |state| {
                state.mouse_move(hwnd, message_point(lparam), shift);
            });
        }
        WM_LBUTTONDOWN => {
            take_focus(hwnd);
            let shift = wparam.0 & MK_SHIFT != 0;
            with_state(hwnd, |state| {
                state.mouse_down(hwnd, message_point(lparam), shift);
            });
        }
        WM_LBUTTONDBLCLK => {
            take_focus(hwnd);
            let shift = wparam.0 & MK_SHIFT != 0;
            with_state(hwnd, |state| {
                state.double_click(hwnd, message_point(lparam), shift);
            });
        }
        WM_LBUTTONUP => {
            let shift = wparam.0 & MK_SHIFT != 0;
            with_state(hwnd, |state| {
                state.mouse_up(hwnd, message_point(lparam), shift);
            });
        }
        WM_MOUSEWHEEL => {
            let (x, y) = message_point(lparam);
            let mut point = POINT { x, y };
            let inside = unsafe { ScreenToClient(hwnd, &mut point) }.as_bool();
            let delta = i32::from((wparam.0 >> 16) as i16);
            let turn = |state: &mut OverlayState| {
                inside && state.mouse_wheel(hwnd, (point.x, point.y), delta)
            };
            if with_state(hwnd, turn) != Some(true) {
                return default();
            }
        }
        WM_RBUTTONDOWN => take_focus(hwnd),
        WM_RBUTTONUP => {
            with_state(hwnd, |state| state.step_back(hwnd));
        }
        // Another window took the mouse in the middle of a press: a dialog, Alt+Tab, the lock
        // screen. The editor's own releases clear the flag before they cause this message.
        WM_CAPTURECHANGED => {
            if lparam.0 != hwnd.0 as isize && MOUSE_HELD.take() {
                with_state(hwnd, |state| state.lose_mouse(hwnd));
            }
        }

        WM_OVERLAY_KEYDOWN => {
            with_state(hwnd, |state| {
                state.handle_key_down(hwnd, wparam.0, lparam.0);
            });
        }
        // F10 and Shift+F10 arrive as system keys. Handling them here opens the command
        // menu and keeps Windows from entering its own menu mode.
        WM_KEYDOWN | WM_SYSKEYDOWN if msg == WM_KEYDOWN || wparam.0 == 0x79 => {
            let modifiers = crate::hotkey::message_modifiers();
            let repeated = crate::hotkey::is_auto_repeat(lparam.0);
            let handled = with_state(hwnd, |state| {
                state.handle_window_key(hwnd, wparam.0, modifiers, repeated)
            });
            if handled != Some(true) {
                return default();
            }
        }
        WM_OVERLAY_CHAR | WM_CHAR => {
            with_state(hwnd, |state| state.handle_char(hwnd, wparam.0 as u32));
        }
        // While an IME composes, the keyboard hook must leave every key to the IME.
        WM_IME_STARTCOMPOSITION => {
            with_state(hwnd, |state| {
                if let Some(edit) = &state.text_edit {
                    set_overlay_ime_composing(true);
                    edit.place_ime_window(hwnd);
                }
            });
            return default();
        }
        WM_IME_ENDCOMPOSITION => {
            set_overlay_ime_composing(false);
            return default();
        }

        WM_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        WM_DESTROY => {
            unregister_overlay();
            set_overlay_ime_composing(false);
            end_live_region(hwnd);
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return default();
        }
        _ => return default(),
    }
    LRESULT(0)
}
