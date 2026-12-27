//! Shared Win32 lifetime and modal-loop rules. Child windows never quit the UI thread.
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub mod focus;
pub mod scroll;
#[cfg(test)]
pub(crate) mod test_dialog;

/// The picker's 16 "Custom colors" slots, kept for the life of the process so
/// colors the user adds are still there the next time it opens.
static CUSTOM_COLORS: std::sync::Mutex<Option<[COLORREF; 16]>> = std::sync::Mutex::new(None);

/// Slot 0 holds the last custom color; empty slots show white, as in the stock picker.
fn initial_custom_colors() -> [COLORREF; 16] {
    let mut colors = [COLORREF(0x00FF_FFFF); 16];
    if let Some(settings) = crate::settings::Settings::config_path()
        .and_then(|path| crate::settings::Settings::load_from_path(&path).ok())
    {
        colors[0] = crate::annotation::bgra_to_colorref(settings.last_custom_color);
    }
    colors
}

/// Native Windows color picker; cancellation is distinct from a dialog failure.
pub fn choose_color(owner: HWND, initial: [u8; 4]) -> Result<Option<[u8; 4]>> {
    use windows::Win32::UI::Controls::Dialogs::{
        CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, CommDlgExtendedError,
    };
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let mut custom = *CUSTOM_COLORS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get_or_insert_with(initial_custom_colors);
    let mut dialog = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: crate::annotation::bgra_to_colorref(initial),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    let accepted = unsafe { ChooseColorW(&mut dialog).as_bool() };
    *CUSTOM_COLORS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(custom);
    if !accepted {
        let error = unsafe { CommDlgExtendedError() };
        return if error.0 == 0 {
            Ok(None)
        } else {
            Err(windows::core::Error::from_hresult(
                windows::core::HRESULT::from_win32(error.0),
            ))
        };
    }
    let value = dialog.rgbResult.0;
    Ok(Some([
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
        255,
    ]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpdateChoice {
    Install,
    /// Open the release page: the notes, and for a portable copy the download.
    ReleasePage,
    Later,
    SkipVersion,
}

/// Explicit outcomes only; task-dialog failure never authorizes an install. A portable copy
/// (`installed` is false) cannot install the update, so it offers the download page instead.
pub fn ask_for_update(owner: HWND, version: &str, installed: bool) -> Result<UpdateChoice> {
    const INSTALL: i32 = 100;
    const LATER: i32 = 101;
    const SKIP: i32 = 102;
    const RELEASE_PAGE: i32 = 103;
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let later = (LATER, crate::i18n::t("Later"));
    let skip = (SKIP, crate::i18n::t("Skip this version"));
    let (title, message, buttons) = if installed {
        (
            crate::i18n::tf("isolmaSS {} is ready", &[&version]),
            crate::i18n::t(
                "Save your work first. After verification isolmaSS closes, installs the update and starts again. Continue?",
            ),
            vec![
                (INSTALL, crate::i18n::t("Install")),
                (RELEASE_PAGE, crate::i18n::t("Release notes")),
                later,
                skip,
            ],
        )
    } else {
        (
            crate::i18n::tf("isolmaSS {} is available", &[&version]),
            crate::i18n::t(
                "This portable copy does not update itself. The download page has the new portable ZIP and the release notes.",
            ),
            vec![
                (RELEASE_PAGE, crate::i18n::t("Open download page")),
                later,
                skip,
            ],
        )
    };
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let selected = task_dialog(owner, &title, &message, PCWSTR::null(), &buttons, LATER)?;
    Ok(match selected {
        INSTALL => UpdateChoice::Install,
        RELEASE_PAGE => UpdateChoice::ReleasePage,
        SKIP => UpdateChoice::SkipVersion,
        _ => UpdateChoice::Later,
    })
}

/// Activates `hwnd` even when another process (e.g. the browser used for a
/// Cloudflare login) owns the foreground. Windows only lets the foreground
/// thread hand activation over, so the input queues are joined for the call;
/// when activation is still refused the taskbar button flashes instead.
pub fn bring_to_front(hwnd: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let foreground = GetForegroundWindow();
        let current = GetCurrentThreadId();
        let other = if foreground.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let attached =
            other != 0 && other != current && AttachThreadInput(current, other, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let activated = SetForegroundWindow(hwnd).as_bool();
        if attached {
            let _ = AttachThreadInput(current, other, false);
        }
        if !activated && GetForegroundWindow() != hwnd {
            let flash = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 3,
                dwTimeout: 0,
            };
            let _ = FlashWindowEx(&flash);
        }
    }
}

/// Declare after the state stored in GWLP_USERDATA so the window is destroyed first.
pub struct OwnedWindow(pub HWND);

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        if unsafe { IsWindow(self.0).as_bool() } {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum WindowKind {
    Overlay,
    Settings,
    CloudSettings,
}

/// Whether `window` is a native control of the class `name`.
pub fn is_class(window: HWND, name: &str) -> bool {
    let mut class = [0u16; 16];
    let length = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..length]).eq_ignore_ascii_case(name)
}

fn combo_dropped(target: HWND) -> bool {
    is_class(target, "ComboBox")
        && unsafe { SendMessageW(target, CB_GETDROPPEDSTATE, WPARAM(0), LPARAM(0)) }.0 != 0
}

/// Posted by [`window_loop`] to a tabbed dialog for Ctrl+Tab / Ctrl+PageDown
/// (`wparam` 1) and Ctrl+Shift+Tab / Ctrl+PageUp (`wparam` −1, which is
/// `usize::MAX`). The dialog answers with [`next_tab`].
pub const WM_SWITCH_TAB: u32 = WM_APP + 120;

/// The tab a [`WM_SWITCH_TAB`] `wparam` selects from `current`, wrapping around
/// the `count` tabs.
pub fn next_tab(current: usize, count: usize, wparam: WPARAM) -> usize {
    let step = (wparam.0 as isize).signum();
    (current as isize + step).rem_euclid(count as isize) as usize
}

/// The tab-switch direction (1 or −1) a key press asks for, if any.
fn tab_step(key: u32, ctrl: bool, shift: bool) -> Option<isize> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_NEXT, VK_PRIOR, VK_TAB};
    if !ctrl {
        return None;
    }
    match key {
        key if key == VK_TAB.0 as u32 => Some(if shift { -1 } else { 1 }),
        key if key == VK_NEXT.0 as u32 => Some(1),
        key if key == VK_PRIOR.0 as u32 => Some(-1),
        _ => None,
    }
}

/// What the Settings and Cloudflare windows do alike: the focus goes back to the control that had
/// it when the window is activated, and content that does not fit the screen scrolls. `Some` is the
/// answer to a message that needs nothing else.
pub fn dialog_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_ACTIVATE if (wparam.0 & 0xffff) as u32 == WA_INACTIVE => focus::remember(hwnd),
        // The default answer to an activation focuses the bare window.
        WM_SETFOCUS => {
            focus::restore(hwnd);
            return Some(LRESULT(0));
        }
        WM_NCDESTROY => focus::forget(hwnd),
        // The window's own scroll bar sends no control handle.
        WM_VSCROLL if lparam.0 == 0 => {
            scroll::on_scroll_bar(hwnd, wparam);
            return Some(LRESULT(0));
        }
        WM_MOUSEWHEEL if scroll::on_wheel(hwnd, wparam) => return Some(LRESULT(0)),
        _ => {}
    }
    None
}

/// The DPI at which a dialog of `width` design pixels lays itself out and draws: the `dpi` of its
/// window, enlarged by the Windows text size as far as the screen is wide enough.
pub fn dialog_dpi(hwnd: HWND, dpi: u32, width: i32) -> u32 {
    crate::theme::text_dpi(dpi.max(96), width, scroll::room(hwnd))
}

pub fn window_loop(hwnd: HWND, kind: WindowKind) -> Result<()> {
    // Only dialogs show update results; nothing may open over the editor.
    let dialog = kind != WindowKind::Overlay;
    let mut focused = HWND::default();
    let mut msg = MSG::default();
    while unsafe { IsWindow(hwnd).as_bool() } {
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if status == -1 {
            return Err(windows::core::Error::from_win32());
        }
        if status == 0 {
            // Preserve a real application quit for the enclosing message loop.
            unsafe {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        if dialog {
            crate::updater::poll(hwnd, false);
        }
        // Central cache invalidation for every window this loop pumps; the
        // message is still dispatched so window procs keep their own arms.
        if msg.message == WM_SETTINGCHANGE {
            crate::theme::invalidate_theme_cache();
        }
        if kind == WindowKind::Settings && crate::settings_window::handle_key(hwnd, &msg) {
            continue;
        }
        // Escape closes an open combo-box list first, like a native dialog.
        if dialog
            && msg.message == WM_KEYDOWN
            && msg.wParam == WPARAM(27)
            && !combo_dropped(msg.hwnd)
        {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
            }
            continue;
        }
        if dialog && msg.message == WM_KEYDOWN && !combo_dropped(msg.hwnd) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
            let held = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
            // The property-sheet shortcuts change tabs; IsDialogMessage would turn
            // Ctrl+Tab into plain focus navigation.
            if kind == WindowKind::CloudSettings
                && let Some(step) =
                    tab_step(msg.wParam.0 as u32, held(VK_CONTROL.0), held(VK_SHIFT.0))
            {
                unsafe {
                    PostMessageW(hwnd, WM_SWITCH_TAB, WPARAM(step as usize), LPARAM(0))?;
                }
                continue;
            }
            if scroll::on_key(hwnd, msg.hwnd, msg.wParam.0 as u32) {
                continue;
            }
        }
        if dialog
            && msg.message == WM_MOUSEWHEEL
            && !combo_dropped(msg.hwnd)
            && scroll::takes_wheel(hwnd, msg.hwnd)
        {
            scroll::on_wheel(hwnd, msg.wParam);
            continue;
        }
        if !dialog || !unsafe { IsDialogMessageW(hwnd, &msg).as_bool() } {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if dialog && unsafe { IsWindow(hwnd).as_bool() } {
            focused = scroll::follow_focus(hwnd, focused);
            crate::updater::poll(hwnd, false);
        }
    }
    Ok(())
}

/// A task dialog whose buttons follow the interface language; the common OK/Yes/No
/// buttons of `TaskDialog` would follow the Windows display language instead.
fn task_dialog(
    owner: HWND,
    title: &[u16],
    message: &[u16],
    icon: PCWSTR,
    buttons: &[(i32, &str)],
    default: i32,
) -> Result<i32> {
    use windows::Win32::UI::Controls::{
        TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDF_ALLOW_DIALOG_CANCELLATION,
        TaskDialogIndirect,
    };
    let labels: Vec<Vec<u16>> = buttons
        .iter()
        .map(|(_, label)| label.encode_utf16().chain(Some(0)).collect())
        .collect();
    let specs: Vec<TASKDIALOG_BUTTON> = buttons
        .iter()
        .zip(&labels)
        .map(|((id, _), label)| TASKDIALOG_BUTTON {
            nButtonID: *id,
            pszButtonText: PCWSTR(label.as_ptr()),
        })
        .collect();
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: w!("isolmaSS"),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: icon },
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(message.as_ptr()),
        cButtons: specs.len() as u32,
        pButtons: specs.as_ptr(),
        nDefaultButton: default,
        ..Default::default()
    };
    let mut selected = 0;
    unsafe { TaskDialogIndirect(&config, Some(&mut selected), None, None)? };
    Ok(selected)
}

pub fn error(owner: HWND, title: &str, message: &str) {
    crate::diagnostics::record(title, message);
    show_error(owner, title, message);
}

/// [`error`] for a message that names Cloudflare accounts: only the title is logged.
pub fn private_error(owner: HWND, title: &str, message: &str) {
    crate::diagnostics::record(title, "The message names accounts and is not logged.");
    show_error(owner, title, message);
}

fn show_error(owner: HWND, title: &str, message: &str) {
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    use windows::Win32::UI::Controls::TD_ERROR_ICON;
    let ok = [(IDOK.0, crate::i18n::t("OK"))];
    if task_dialog(owner, &title, &message, TD_ERROR_ICON, &ok, IDOK.0).is_err() {
        unsafe {
            let _ = MessageBoxW(
                owner,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

pub fn info(owner: HWND, title: &str, message: &str) {
    use windows::Win32::UI::Controls::TD_INFORMATION_ICON;
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let ok = [(IDOK.0, crate::i18n::t("OK"))];
    if task_dialog(owner, &title, &message, TD_INFORMATION_ICON, &ok, IDOK.0).is_err() {
        unsafe {
            let _ = MessageBoxW(
                owner,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}

pub fn confirm(owner: HWND, title: &str, message: &str) -> bool {
    use windows::Win32::UI::Controls::TD_INFORMATION_ICON;
    let buttons = [
        (IDYES.0, crate::i18n::t("Yes")),
        (IDNO.0, crate::i18n::t("No")),
    ];
    ask(
        owner,
        title,
        message,
        TD_INFORMATION_ICON,
        &buttons,
        MB_ICONQUESTION,
    )
}

/// Confirmation whose commit button names the action (Windows guidance), with
/// Cancel as the default. `destructive` marks an irreversible action with the
/// warning icon.
pub fn confirm_action(
    owner: HWND,
    title: &str,
    message: &str,
    commit_label: &str,
    destructive: bool,
) -> bool {
    use windows::Win32::UI::Controls::{TD_INFORMATION_ICON, TD_WARNING_ICON};
    let buttons = [(IDYES.0, commit_label), (IDNO.0, crate::i18n::t("Cancel"))];
    let (icon, fallback_icon) = if destructive {
        (TD_WARNING_ICON, MB_ICONWARNING)
    } else {
        (TD_INFORMATION_ICON, MB_ICONINFORMATION)
    };
    ask(owner, title, message, icon, &buttons, fallback_icon)
}

/// Two-button question: `buttons` is `[(IDYES, commit), (IDNO, cancel)]`, and the
/// second one is the default, as in the message-box fallback below.
fn ask(
    owner: HWND,
    title: &str,
    message: &str,
    icon: PCWSTR,
    buttons: &[(i32, &str); 2],
    fallback_icon: MESSAGEBOX_STYLE,
) -> bool {
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    match task_dialog(owner, &title, &message, icon, buttons, IDNO.0) {
        Ok(selected) => selected == IDYES.0,
        Err(error) => {
            crate::diagnostics::record("confirmation dialog", &error.to_string());
            let selected = unsafe {
                MessageBoxW(
                    owner,
                    PCWSTR(message.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_YESNO | fallback_icon | MB_DEFBUTTON2,
                )
            };
            if selected.0 == 0 {
                crate::diagnostics::record(
                    "confirmation fallback",
                    &windows::core::Error::from_win32().to_string(),
                );
            }
            selected == IDYES
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_NEXT, VK_PRIOR, VK_TAB};

    #[test]
    fn tab_switch_wraps_in_both_directions() {
        let forward = WPARAM(1);
        let backward = WPARAM(usize::MAX);
        assert_eq!(next_tab(0, 5, forward), 1);
        assert_eq!(next_tab(4, 5, forward), 0);
        assert_eq!(next_tab(2, 5, backward), 1);
        assert_eq!(next_tab(0, 5, backward), 4);
    }

    #[test]
    fn tab_shortcuts_need_control() {
        let (tab, next, prior) = (VK_TAB.0 as u32, VK_NEXT.0 as u32, VK_PRIOR.0 as u32);
        assert_eq!(tab_step(tab, true, false), Some(1));
        assert_eq!(tab_step(tab, true, true), Some(-1));
        assert_eq!(tab_step(next, true, false), Some(1));
        assert_eq!(tab_step(prior, true, false), Some(-1));
        assert_eq!(tab_step(tab, false, false), None);
        assert_eq!(tab_step(tab, false, true), None);
        assert_eq!(tab_step(0x41, true, false), None);
    }
}
