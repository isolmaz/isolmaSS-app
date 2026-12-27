use crate::settings::Settings;
use crate::updater::UpdateInfo;
use menu::Choice;
use rules::{Busy, NoticeAction, Refusal};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{
    BOOL, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::{
    _LI_METRIC, LIM_LARGE, LIM_SMALL, LoadIconMetric, LoadIconWithScaleDown,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub const WM_TRAYICON: u32 = WM_APP + 101;
pub const WM_SHOW_EXISTING: u32 = WM_APP + 102;
const TRAY_CLASS_NAME: PCWSTR = w!("isolmaSS_TrayClass");
const TRAY_ICON_ID: u32 = 1001;
const RESOURCE_ICON_ID: usize = 101;
/// Timer of the tray window that tries again to show a missing icon.
const ICON_TIMER: usize = 43;
/// Timer of the tray window that removes the notification of a delayed capture.
const COUNTDOWN_TIMER: usize = 44;
/// How long a delayed capture waits. The menu item names the same time.
pub const CAPTURE_DELAY_MS: u32 = 3_000;
// The windows crate does not expose the SDK's `NIN_KEYSELECT` macro.
const NIN_KEYSELECT_EVENT: u32 = NIN_SELECT + 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    Capture(Instant),
    /// A capture that opens the editor on the region of the last export.
    CaptureLastRegion(Instant),
    /// A capture that starts after [`CAPTURE_DELAY_MS`].
    CaptureDelayed(Instant),
    CancelCapture,
    Settings,
    CheckUpdates,
    OpenRecent(PathBuf),
    /// Opens the folder of this file with the file selected.
    ShowInFolder(PathBuf),
    OpenFolder,
    /// Asks whether to start with Windows.
    OfferStartup,
    Exit,
}

static PREFERENCES: std::sync::Mutex<Option<Settings>> = std::sync::Mutex::new(None);
static ACTIVE_HOTKEY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Records the shortcut the running hook actually registered. An empty
/// description means no shortcut is active and none must be advertised.
pub fn set_active_hotkey(description: &str) {
    *ACTIVE_HOTKEY
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(description.to_owned());
    apply_tooltip();
}

/// Temporary status text (update check/download) that replaces the base tooltip.
static UPDATE_ACTIVITY: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// The one tooltip text of the icon: the update activity while there is one,
/// otherwise the capture shortcut. Translated on every call, so it follows the
/// interface language.
fn current_tooltip() -> String {
    if let Some(activity) = *UPDATE_ACTIVITY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
    {
        return crate::i18n::t(crate::i18n::english_of(activity)).to_owned();
    }
    let hotkey = ACTIVE_HOTKEY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .filter(|description| !description.is_empty());
    match hotkey {
        Some(description) => crate::i18n::tf("isolmaSS — {} to capture", &[&description]),
        None => crate::i18n::t("isolmaSS — click to capture").to_owned(),
    }
}

/// Pushes the current tooltip text to the shell icon, if the icon exists.
pub fn apply_tooltip() {
    if !icon_shown() {
        return;
    }
    let mut data = NOTIFYICONDATAW {
        uFlags: NIF_TIP | NIF_SHOWTIP,
        ..icon_identity(window_handle())
    };
    copy_wide(&mut data.szTip, &current_tooltip());
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
        crate::diagnostics::record("tray tooltip", "Could not update the tray tooltip.");
    }
}
pub fn refresh_preferences(settings: &Settings) {
    *PREFERENCES
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(settings.clone());
    crate::save::recent::refresh(&settings.save_directory);
    apply_tooltip();
}

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_FINISHED: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
static CAPTURE_PENDING: AtomicBool = AtomicBool::new(false);
pub const WM_CANCEL_CAPTURE: u32 = WM_APP + 103;
pub const WM_CAPTURE_REFUSED: u32 = WM_APP + 104;
pub fn capture_finished() {
    *LAST_FINISHED
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
    CAPTURE_PENDING.store(false, Ordering::Release);
}
pub fn capture_pending() -> bool {
    CAPTURE_PENDING.load(Ordering::Acquire)
}
pub fn window_handle() -> HWND {
    HWND(TRAY_HWND.load(Ordering::Acquire) as *mut _)
}

/// Tells the user, from any thread, that a capture did not start because another window of the
/// app is open.
pub fn capture_refused() {
    unsafe {
        let _ = PostMessageW(window_handle(), WM_CAPTURE_REFUSED, WPARAM(0), LPARAM(0));
    }
}

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

static PENDING_COMMANDS: std::sync::Mutex<Vec<TrayCommand>> = std::sync::Mutex::new(Vec::new());
const MAX_PENDING_COMMANDS: usize = 16;

/// Enqueues one command, coalescing it with an identical pending command so the
/// queue is bounded by the distinct command set. Returns false only when the
/// hard capacity bound rejects it.
fn push_pending(command: TrayCommand) -> bool {
    let mut pending = PENDING_COMMANDS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if pending.contains(&command) {
        return true;
    }
    if pending.len() >= MAX_PENDING_COMMANDS {
        crate::diagnostics::record("tray", &format!("Command queue full; dropped {command:?}."));
        return false;
    }
    pending.push(command);
    true
}

/// Queues a control command for the daemon message loop and wakes the loop, so
/// a command produced during a nested modal session is delivered right after
/// that session returns instead of being dropped.
pub fn queue_command(command: TrayCommand) {
    push_pending(command);
    notify_tray_wakeup();
}

/// Queues a command that the user gave in the tray menu, or the installer with `WM_CLOSE`, and
/// tells the user when it has to wait.
fn request(command: TrayCommand) {
    let busy = Busy {
        window: crate::hotkey::is_overlay_active() || crate::hotkey::overlay_input_suspended(),
        capture: capture_pending(),
        upload: crate::toast::upload_in_flight(),
        save: crate::pin::saving(),
    };
    let quits = command == TrayCommand::Exit;
    let delay = rules::delay(quits, busy);
    queue_command(command);
    let Some((title, message)) = delay else {
        return;
    };
    show_notification(title, message);
    if !quits && let Some(window) = waiting_window() {
        crate::ui::bring_to_front(window);
    }
}

/// Whether commands wait for the daemon message loop.
pub fn has_commands() -> bool {
    !PENDING_COMMANDS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_empty()
}

/// Moves every pending command out for the daemon message loop. Commands are
/// taken under the lock so running one may safely open a nested modal loop.
pub fn take_commands() -> Vec<TrayCommand> {
    std::mem::take(
        &mut *PENDING_COMMANDS
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    )
}

fn copy_wide<const N: usize>(destination: &mut [u16; N], value: &str) {
    destination.fill(0);
    for (slot, code_unit) in destination
        .iter_mut()
        .take(N.saturating_sub(1))
        .zip(value.encode_utf16())
    {
        *slot = code_unit;
    }
    if N > 1 && (0xd800..=0xdbff).contains(&destination[N - 2]) {
        destination[N - 2] = 0;
    }
}

/// The application icon at the system large-icon size (title bars, Alt+Tab).
pub fn app_icon() -> HICON {
    cached_icon(&LARGE_ICON, LIM_LARGE)
}

/// The application icon at the system small-icon size (tray, caption). Loaded
/// from its own frame instead of letting Windows shrink the 32 px one.
pub fn app_icon_small() -> HICON {
    cached_icon(&SMALL_ICON, LIM_SMALL)
}

static LARGE_ICON: AtomicIsize = AtomicIsize::new(0);
static SMALL_ICON: AtomicIsize = AtomicIsize::new(0);

fn cached_icon(slot: &AtomicIsize, metric: _LI_METRIC) -> HICON {
    let cached = slot.load(Ordering::Acquire);
    if cached != 0 {
        return HICON(cached as *mut _);
    }
    let instance = module_instance();
    let resource = PCWSTR(RESOURCE_ICON_ID as *const u16);
    let icon = unsafe {
        LoadIconMetric(instance, resource, metric)
            .or_else(|_| LoadIconW(instance, resource))
            .or_else(|_| LoadIconW(HINSTANCE::default(), IDI_APPLICATION))
            .unwrap_or_default()
    };
    // Icons live for the whole process; a lost race only loads one extra copy.
    slot.store(icon.0 as isize, Ordering::Release);
    icon
}

fn module_instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }
        .map(|module| HINSTANCE(module.0))
        .unwrap_or_default()
}

/// The tray's own copy of the icon, 0 until one is loaded.
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static ICON_SHOWN: AtomicBool = AtomicBool::new(false);
static ICON_FAILURES: AtomicU32 = AtomicU32::new(0);

/// Whether the shell accepted the tray icon.
pub fn icon_shown() -> bool {
    ICON_SHOWN.load(Ordering::Acquire)
}

/// The icon at the size the taskbar draws now. The metrics behind [`app_icon_small`] keep the
/// display scale of the sign-in, and window classes hold on to that icon, so it is not replaced.
fn load_tray_icon() -> Option<HICON> {
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let dpi = GetDpiForWindow(taskbar);
        LoadIconWithScaleDown(
            module_instance(),
            PCWSTR(RESOURCE_ICON_ID as *const u16),
            GetSystemMetricsForDpi(SM_CXSMICON, dpi),
            GetSystemMetricsForDpi(SM_CYSMICON, dpi),
        )
        .ok()
    }
}

/// The fields that name the tray icon to the shell.
fn icon_identity(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    }
}

/// Hands the icon to the shell; false when the shell does not take it.
fn place_tray_icon(hwnd: HWND) -> bool {
    let icon = load_tray_icon();
    let mut data = NOTIFYICONDATAW {
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: icon.unwrap_or_else(app_icon_small),
        ..icon_identity(hwnd)
    };
    copy_wide(&mut data.szTip, &current_tooltip());
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // Windows also announces a new taskbar when the display scale changes. The icon is still
    // there then and only takes the new size; adding it a second time would fail.
    let placed = unsafe {
        let shown = Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
            || Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        let current = shown && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool();
        if shown && !current {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
        current
    };
    if let Some(icon) = icon {
        let previous = TRAY_ICON.swap(icon.0 as isize, Ordering::AcqRel);
        if previous != 0 {
            unsafe {
                let _ = DestroyIcon(HICON(previous as *mut _));
            }
        }
    }
    placed
}

/// Shows the tray icon, or tries again later: Explorer can still be starting after sign-in or
/// after a restart. The app works without the icon meanwhile.
fn ensure_tray_icon(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(hwnd, ICON_TIMER);
    }
    let placed = place_tray_icon(hwnd);
    ICON_SHOWN.store(placed, Ordering::Release);
    if placed {
        ICON_FAILURES.store(0, Ordering::Release);
        return;
    }
    let failures = ICON_FAILURES.fetch_add(1, Ordering::AcqRel) + 1;
    if failures == 1 {
        crate::diagnostics::record("tray icon", "Windows did not take the icon; trying again.");
    }
    if unsafe { SetTimer(hwnd, ICON_TIMER, rules::icon_retry_delay(failures), None) } == 0 {
        crate::diagnostics::record("tray icon", "Could not start the retry timer.");
    }
}

pub fn capture_is_stale(triggered: Instant) -> bool {
    LAST_FINISHED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some_and(|finished| triggered < finished)
}

pub fn queue_capture(triggered: Instant) {
    queue_capture_command(triggered, TrayCommand::Capture(triggered));
}

/// Queues a capture that opens the editor on the region of the last export.
pub fn queue_last_region_capture(triggered: Instant) {
    queue_capture_command(triggered, TrayCommand::CaptureLastRegion(triggered));
}

/// Queues a capture that starts after a countdown. It counts as pending until then, so Esc
/// cancels it and no other capture starts meanwhile.
fn queue_delayed_capture(triggered: Instant) {
    queue_capture_command(triggered, TrayCommand::CaptureDelayed(triggered));
}

fn queue_capture_command(triggered: Instant, command: TrayCommand) {
    if capture_is_stale(triggered) {
        return;
    }
    if crate::hotkey::overlay_input_suspended() {
        capture_refused();
        return;
    }
    if crate::hotkey::is_overlay_active() || CAPTURE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    if !push_pending(command) {
        capture_finished();
    }
    notify_tray_wakeup();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayEventAction {
    Capture,
    ContextMenu,
    NotificationClick,
}

fn decode_tray_event(wparam: usize, lparam: isize) -> (u32, u32, bool) {
    let packed = lparam as u32;
    let version_four_icon_id = packed >> 16;
    if version_four_icon_id != 0 {
        (packed & 0xffff, version_four_icon_id, true)
    } else {
        (packed, wparam as u32, false)
    }
}

fn tray_event_action(event: u32, icon_id: u32) -> Option<TrayEventAction> {
    if icon_id != TRAY_ICON_ID {
        return None;
    }
    match event {
        WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT_EVENT => {
            Some(TrayEventAction::Capture)
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => Some(TrayEventAction::ContextMenu),
        NIN_BALLOONUSERCLICK => Some(TrayEventAction::NotificationClick),
        _ => None,
    }
}

fn callback_point(wparam: WPARAM) -> Option<POINT> {
    let packed = wparam.0 as u32;
    let x = (packed as u16 as i16) as i32;
    let y = ((packed >> 16) as u16 as i16) as i32;
    (x != -1 || y != -1).then_some(POINT { x, y })
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == TASKBAR_CREATED.load(Ordering::SeqCst) && msg != 0 {
        ICON_FAILURES.store(0, Ordering::Release);
        ensure_tray_icon(hwnd);
        return LRESULT(0);
    }

    match msg {
        WM_SHOW_EXISTING => {
            request_settings();
            LRESULT(0)
        }
        WM_TRAYICON => {
            let (event, icon_id, is_version_four) = decode_tray_event(wparam.0, lparam.0);
            match tray_event_action(event, icon_id) {
                Some(TrayEventAction::Capture) => queue_capture(Instant::now()),
                Some(TrayEventAction::ContextMenu) => {
                    let anchor = (is_version_four && event == WM_CONTEXTMENU)
                        .then(|| callback_point(wparam))
                        .flatten();
                    show_context_menu(hwnd, anchor);
                }
                Some(TrayEventAction::NotificationClick) => follow_notification(),
                None => {}
            }
            LRESULT(0)
        }
        WM_CANCEL_CAPTURE => {
            queue_command(TrayCommand::CancelCapture);
            LRESULT(0)
        }
        WM_CAPTURE_REFUSED => {
            explain_refused_capture();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ICON_TIMER => {
            ensure_tray_icon(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == COUNTDOWN_TIMER => {
            end_countdown();
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            crate::theme::invalidate_theme_cache();
            if crate::theme::is_color_setting_change(lparam) {
                crate::theme::refresh_native_menus();
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST | WM_WTSSESSION_CHANGE => {
            if crate::hotkey::hook_needs_renewal(msg, wparam.0) {
                crate::hotkey::refresh_listener();
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            request(TrayCommand::Exit);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub(crate) mod menu;
mod rules;

/// Carries out what the clicked notification stands for.
fn follow_notification() {
    match rules::notice_clicked() {
        Some(NoticeAction::ShowFile(path)) => queue_command(TrayCommand::ShowInFolder(path)),
        Some(NoticeAction::OfferUpdate(update)) => crate::updater::offer(update),
        Some(NoticeAction::OfferStartup) => queue_command(TrayCommand::OfferStartup),
        None => {}
    }
}

/// The dialog or window of the app that waits for the user.
fn waiting_window() -> Option<HWND> {
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        let waits = unsafe {
            rules::waits_for_user(
                IsWindowVisible(window).as_bool(),
                IsWindowEnabled(window).as_bool(),
                WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32),
            )
        };
        if waits {
            unsafe { *(found.0 as *mut HWND) = window };
        }
        // Stop at the first one.
        BOOL::from(!waits)
    }
    let mut found = HWND::default();
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(visit),
            LPARAM(std::ptr::from_mut(&mut found) as isize),
        );
    }
    (!found.is_invalid()).then_some(found)
}

/// Shows why a capture did not start: the shortcut is taken from every other program, so
/// silence would look like a broken app.
fn explain_refused_capture() {
    let suspended = crate::hotkey::overlay_input_suspended();
    let menu_open = MENU_OPEN.load(Ordering::Acquire);
    match rules::refusal(suspended, menu_open, waiting_window()) {
        Refusal::Silent => {}
        Refusal::Raise(window) => crate::ui::bring_to_front(window),
        Refusal::Notify => show_notification(
            crate::i18n::t("Capture not started"),
            crate::i18n::t("Close the open isolmaSS window first, then capture again."),
        ),
    }
}

/// Opens Settings, or raises it when it is already open. The daemon loop is
/// blocked inside the open window, so a queued command would only fire after
/// the user closed it. The Cloudflare window sits on top of Settings.
fn request_settings() {
    for class in [w!("isolmaSS_CloudSettings"), w!("isolmaSS_SettingsClass")] {
        if let Ok(window) = unsafe { FindWindowW(class, None) }
            && !window.is_invalid()
        {
            crate::ui::bring_to_front(window);
            return;
        }
    }
    queue_command(TrayCommand::Settings);
}

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

struct MenuGuard;
impl Drop for MenuGuard {
    fn drop(&mut self) {
        MENU_OPEN.store(false, Ordering::Release);
    }
}

/// Runs `menu` with [`MENU_OPEN`] set; `None` when the menu is open already. Tray callbacks are
/// sent messages, so a second right-click arrives in the modal loop of the first menu.
fn while_menu_open<T>(menu: impl FnOnce() -> T) -> Option<T> {
    if MENU_OPEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    let _guard = MenuGuard;
    Some(menu())
}

fn show_context_menu(hwnd: HWND, anchor: Option<POINT>) {
    let choice = match while_menu_open(|| pick_from_menu(hwnd, anchor)) {
        Some(Ok(Some(choice))) => choice,
        Some(Err(error)) => {
            crate::ui::error(
                hwnd,
                crate::i18n::t("Could not open the tray menu"),
                &error.to_string(),
            );
            return;
        }
        Some(Ok(None)) | None => return,
    };
    carry_out(hwnd, choice);
}

fn carry_out(hwnd: HWND, choice: Choice) {
    match choice {
        Choice::Command(TrayCommand::Capture(triggered)) => queue_capture(triggered),
        Choice::Command(TrayCommand::CaptureLastRegion(triggered)) => {
            queue_last_region_capture(triggered);
        }
        Choice::Command(TrayCommand::CaptureDelayed(triggered)) => {
            queue_delayed_capture(triggered);
        }
        Choice::Command(TrayCommand::Settings) => request_settings(),
        Choice::Command(command) => request(command),
        Choice::CopyLastLink => crate::toast::copy_last_link(hwnd),
        Choice::RetryUpload => crate::toast::retry_failed_upload(),
        Choice::FocusPin => crate::pin::focus_next(),
        Choice::ClosePins => crate::pin::close_shown(),
    }
}

/// Shows the menu at `anchor`, or at the pointer, until the user has picked something from it.
fn pick_from_menu(hwnd: HWND, anchor: Option<POINT>) -> Result<Option<Choice>> {
    let mut point = anchor.unwrap_or_default();
    if anchor.is_none() {
        unsafe {
            let _ = GetCursorPos(&mut point);
        }
    }
    let preferences = PREFERENCES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .unwrap_or_default();
    crate::save::recent::refresh(&preferences.save_directory);
    let active_hotkey = ACTIVE_HOTKEY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .unwrap_or(preferences.hotkey.description);
    menu::show(hwnd, point, crate::save::recent::list(), &active_hotkey)
}

fn register_tray_class() -> Result<()> {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    if REGISTERED.load(Ordering::Acquire) {
        return Ok(());
    }

    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: HINSTANCE::default(),
        lpszClassName: TRAY_CLASS_NAME,
        ..Default::default()
    };
    let atom = unsafe { RegisterClassExW(&class) };
    if atom == 0 && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err(windows::core::Error::from_win32());
    }
    REGISTERED.store(true, Ordering::Release);
    Ok(())
}

pub struct TrayManager {
    hwnd: HWND,
}

impl TrayManager {
    pub fn create() -> Result<Self> {
        register_tray_class()?;
        TASKBAR_CREATED.store(
            unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            Ordering::SeqCst,
        );
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                TRAY_CLASS_NAME,
                w!("isolmaSS_TrayWindow"),
                Default::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                HINSTANCE::default(),
                None,
            )?
        };
        TRAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        ICON_FAILURES.store(0, Ordering::Release);
        ensure_tray_icon(hwnd);
        // Reports the unlocking of the session, after which the keyboard hook is renewed.
        if let Err(error) = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }
        {
            crate::diagnostics::record("session changes", &error.to_string());
        }
        Ok(Self { hwnd })
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon_identity(self.hwnd));
            let _ = WTSUnRegisterSessionNotification(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
        }
        ICON_SHOWN.store(false, Ordering::Release);
        TRAY_HWND.store(0, Ordering::SeqCst);
    }
}

pub fn set_update_activity(message: Option<&'static str>) {
    *UPDATE_ACTIVITY
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = message;
    apply_tooltip();
}

pub fn show_notification(title: &str, message: &str) {
    notify(title, message, false, None);
}

pub fn show_update_notification(title: &str, message: &str) {
    notify(title, message, true, None);
}

/// Reports a saved screenshot; a click shows the file in its folder.
pub fn show_saved_notification(path: &Path) {
    notify(
        crate::i18n::t("Screenshot saved"),
        &path.display().to_string(),
        false,
        Some(NoticeAction::ShowFile(path.to_owned())),
    );
}

/// Announces a delayed capture. The notification leaves the screen shortly before it starts, so
/// that the screenshot does not show it.
pub fn announce_countdown() {
    show_notification(
        crate::i18n::t("Capture timer"),
        &crate::i18n::tf(
            "Capturing in {} s. Press Esc to cancel.",
            &[&(CAPTURE_DELAY_MS / 1000)],
        ),
    );
    let visible_ms = rules::countdown_notice_ms(CAPTURE_DELAY_MS);
    if unsafe { SetTimer(window_handle(), COUNTDOWN_TIMER, visible_ms, None) } == 0 {
        clear_notification();
    }
}

/// Takes the notification of [`announce_countdown`] off the screen, if it is still there.
pub fn end_countdown() {
    if unsafe { KillTimer(window_handle(), COUNTDOWN_TIMER) }.is_ok() {
        clear_notification();
    }
}

/// Removes the notification on screen: the shell does that for an empty text.
fn clear_notification() {
    notify("", "", false, None);
}

/// Announces the `update` an automatic check found; a click opens the prompt. False when there
/// is no tray icon to announce it.
pub fn show_update_offer(update: UpdateInfo) -> bool {
    notify(
        &crate::i18n::tf("isolmaSS {} is available", &[&update.version]),
        crate::i18n::t(
            "Click here for your options, or choose Check for updates in the tray menu later.",
        ),
        false,
        Some(NoticeAction::OfferUpdate(update)),
    )
}

/// Offers to start with Windows; a click asks for the decision. False when Windows did not take
/// the notification.
pub fn show_startup_offer() -> bool {
    notify(
        crate::i18n::t("Keep isolmaSS ready after a restart?"),
        crate::i18n::t("Click here to start it with Windows. Settings offers it at any time."),
        false,
        Some(NoticeAction::OfferStartup),
    )
}

fn notify(title: &str, message: &str, user_requested: bool, action: Option<NoticeAction>) -> bool {
    if !icon_shown() {
        return false;
    }
    rules::notice_shown(action);
    let mut data = NOTIFYICONDATAW {
        uFlags: NIF_INFO,
        dwInfoFlags: if user_requested {
            NIIF_INFO
        } else {
            NIIF_INFO | NIIF_RESPECT_QUIET_TIME
        },
        ..icon_identity(window_handle())
    };
    copy_wide(&mut data.szInfoTitle, title);
    copy_wide(&mut data.szInfo, message);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
}

pub fn notify_tray_wakeup() {
    let raw = TRAY_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(HWND(raw as *mut _), 0, WPARAM(0), LPARAM(0));
        }
    }
}

/// Held by tests that use the tray's or the keyboard hook's process-wide state.
#[cfg(test)]
pub static TEST_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::lock;

    #[test]
    fn version_four_and_legacy_events_dispatch_for_our_icon() {
        assert_eq!(
            decode_tray_event(0x0123_0456, (TRAY_ICON_ID << 16 | WM_CONTEXTMENU) as isize),
            (WM_CONTEXTMENU, TRAY_ICON_ID, true)
        );
        assert_eq!(
            decode_tray_event(TRAY_ICON_ID as usize, WM_RBUTTONUP as isize),
            (WM_RBUTTONUP, TRAY_ICON_ID, false)
        );

        for event in [
            WM_LBUTTONUP,
            WM_LBUTTONDBLCLK,
            NIN_SELECT,
            NIN_KEYSELECT_EVENT,
        ] {
            assert_eq!(
                tray_event_action(event, TRAY_ICON_ID),
                Some(TrayEventAction::Capture)
            );
        }
        for event in [WM_RBUTTONUP, WM_CONTEXTMENU] {
            assert_eq!(
                tray_event_action(event, TRAY_ICON_ID),
                Some(TrayEventAction::ContextMenu)
            );
        }
        assert_eq!(
            decode_tray_event(0, (TRAY_ICON_ID << 16 | NIN_BALLOONUSERCLICK) as isize),
            (NIN_BALLOONUSERCLICK, TRAY_ICON_ID, true)
        );
        assert_eq!(
            tray_event_action(NIN_BALLOONUSERCLICK, TRAY_ICON_ID),
            Some(TrayEventAction::NotificationClick)
        );
        assert_eq!(tray_event_action(NIN_SELECT, TRAY_ICON_ID + 1), None);
        assert_eq!(tray_event_action(WM_CLOSE, TRAY_ICON_ID), None);
    }

    #[test]
    fn a_click_on_a_saved_notification_shows_the_file_in_its_folder() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        let path = PathBuf::from(r"C:\Shots\one.png");
        rules::notice_shown(Some(NoticeAction::ShowFile(path.clone())));
        follow_notification();
        follow_notification();
        assert_eq!(take_commands(), [TrayCommand::ShowInFolder(path)]);
    }

    #[test]
    fn the_menu_counts_as_open_only_until_something_was_picked() {
        let _serial = lock(&TEST_STATE);
        let second = while_menu_open(|| {
            assert!(MENU_OPEN.load(Ordering::Acquire));
            while_menu_open(|| ())
        });
        assert_eq!(second, Some(None), "one menu at a time");
        assert!(!MENU_OPEN.load(Ordering::Acquire));
        assert_eq!(while_menu_open(|| 1), Some(1));
    }

    #[test]
    fn a_click_on_the_startup_offer_only_asks() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        rules::notice_shown(Some(NoticeAction::OfferStartup));
        follow_notification();
        assert_eq!(take_commands(), [TrayCommand::OfferStartup]);
    }

    #[test]
    fn a_capture_refused_by_an_open_dialog_is_reported() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        capture_finished();
        let refused = || {
            let mut msg = MSG::default();
            unsafe {
                PeekMessageW(
                    &mut msg,
                    None,
                    WM_CAPTURE_REFUSED,
                    WM_CAPTURE_REFUSED,
                    PM_REMOVE,
                )
            }
            .as_bool()
        };
        let dialog = crate::hotkey::OverlayInputSuspension::new();
        queue_capture(Instant::now());
        assert!(!has_commands());
        assert!(refused(), "the tray window hears about it");
        drop(dialog);
        assert!(!capture_pending(), "the next capture is not blocked");

        queue_capture(Instant::now());
        assert!(capture_pending());
        assert!(!refused());
        take_commands();
        capture_finished();
    }

    #[test]
    fn last_region_captures_queue_their_own_command() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        capture_finished();
        let triggered = Instant::now();
        queue_last_region_capture(triggered);
        assert_eq!(take_commands(), [TrayCommand::CaptureLastRegion(triggered)]);
        assert!(capture_pending());
        queue_last_region_capture(Instant::now());
        assert!(take_commands().is_empty(), "one capture waits at a time");
        capture_finished();
    }

    #[test]
    fn a_delayed_capture_holds_other_captures_back_until_it_is_over() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        capture_finished();
        let choose = |triggered| {
            let command = TrayCommand::CaptureDelayed(triggered);
            carry_out(HWND::default(), Choice::Command(command));
        };
        let triggered = Instant::now();
        choose(triggered);
        assert_eq!(take_commands(), [TrayCommand::CaptureDelayed(triggered)]);
        assert!(capture_pending(), "Esc can cancel it");

        choose(Instant::now());
        queue_capture(Instant::now());
        queue_last_region_capture(Instant::now());
        assert!(take_commands().is_empty(), "the countdown goes on alone");

        capture_finished();
        let next = Instant::now();
        queue_capture(next);
        assert_eq!(take_commands(), [TrayCommand::Capture(next)]);
        capture_finished();
    }

    #[test]
    fn queued_commands_are_reported_until_taken() {
        let _serial = lock(&TEST_STATE);
        take_commands();
        assert!(!has_commands());
        assert!(push_pending(TrayCommand::Exit));
        assert!(has_commands());
        assert_eq!(take_commands(), [TrayCommand::Exit]);
        assert!(!has_commands());
    }

    #[test]
    fn the_tooltip_is_one_text_in_the_current_language() {
        use crate::i18n::{LanguagePreference, set_preference};
        let _lock = lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        let hotkey = |description: Option<&str>| {
            *lock(&ACTIVE_HOTKEY) = description.map(str::to_owned);
        };

        set_preference(LanguagePreference::English);
        hotkey(Some("PrintScreen"));
        assert_eq!(current_tooltip(), "isolmaSS — PrintScreen to capture");
        hotkey(Some(""));
        assert_eq!(current_tooltip(), "isolmaSS — click to capture");

        set_preference(LanguagePreference::Turkish);
        hotkey(Some("PrintScreen"));
        assert_eq!(
            current_tooltip(),
            "isolmaSS — PrintScreen ile ekran görüntüsü alın"
        );

        // An update status replaces the shortcut text and is translated again
        // when the language changes.
        let checking = crate::i18n::t("isolmaSS · Checking for updates…");
        *lock(&UPDATE_ACTIVITY) = Some(checking);
        assert_eq!(current_tooltip(), "isolmaSS · Güncellemeler denetleniyor…");
        set_preference(LanguagePreference::English);
        assert_eq!(current_tooltip(), "isolmaSS · Checking for updates…");

        *lock(&UPDATE_ACTIVITY) = None;
        hotkey(None);
        set_preference(LanguagePreference::System);
    }

    #[test]
    fn test_tray_manager_lifecycle() {
        let _serial = lock(&TEST_STATE);
        let manager = TrayManager::create();
        assert!(manager.is_ok(), "TrayManager::create should succeed");
        assert!(icon_shown());
        notify_tray_wakeup();
        drop(manager);
        assert_eq!(TRAY_HWND.load(Ordering::SeqCst), 0);
        assert!(!icon_shown());
    }
}
