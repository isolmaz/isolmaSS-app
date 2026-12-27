use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, KBDLLHOOKSTRUCT, KBDLLHOOKSTRUCT_FLAGS,
    PBT_APMRESUMEAUTOMATIC, PostMessageW, WM_KEYDOWN, WM_KEYUP, WM_POWERBROADCAST, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_USER, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK,
};

mod system;
pub use system::{
    HotkeyHandle, finish_recording, refresh_listener, register_overlay,
    set_windows_print_screen_option, start_hotkey_listener, start_recording, unregister_overlay,
};

pub const HOTKEY_ID: i32 = 1001;

/// Configuration for a global hotkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub modifiers: u32,
    pub vk: u32,
    pub description: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            modifiers: MOD_NOREPEAT.0,
            vk: VK_SNAPSHOT.0 as u32,
            description: "PrintScreen".to_string(),
        }
    }
}

impl HotkeyConfig {
    pub fn is_valid(&self) -> bool {
        Self::from_str(&self.description).is_some_and(|parsed| {
            parsed.vk == self.vk && parsed.modifiers == (self.modifiers | MOD_NOREPEAT.0)
        })
    }

    /// Recommended fallback hotkey when PrintScreen is claimed by Windows Snipping Tool.
    pub fn fallback() -> Self {
        Self {
            modifiers: (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT).0,
            vk: 0x53, // 'S' key
            description: "Ctrl+Shift+S".to_string(),
        }
    }

    /// Parses a human-readable hotkey string like "Ctrl+Shift+S" or "PrintScreen".
    pub fn from_str(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("printscreen") || trimmed.eq_ignore_ascii_case("prtsc") {
            return Some(Self::default());
        }

        let mut modifiers = MOD_NOREPEAT.0;
        let mut vk = 0u32;

        for part in trimmed.split('+').map(|p| p.trim()) {
            if vk != 0
                && !matches!(
                    part.to_ascii_lowercase().as_str(),
                    "ctrl" | "control" | "shift" | "alt" | "win" | "windows"
                )
            {
                return None;
            }
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" if modifiers & MOD_CONTROL.0 == 0 => modifiers |= MOD_CONTROL.0,
                "shift" if modifiers & MOD_SHIFT.0 == 0 => modifiers |= MOD_SHIFT.0,
                "alt" if modifiers & MOD_ALT.0 == 0 => modifiers |= MOD_ALT.0,
                "win" | "windows" if modifiers & MOD_WIN.0 == 0 => modifiers |= MOD_WIN.0,
                "prtsc" | "printscreen" => vk = VK_SNAPSHOT.0 as u32,
                key if key.len() == 1 => {
                    let ch = key.chars().next().unwrap().to_ascii_uppercase();
                    if ch.is_ascii_alphanumeric() {
                        vk = ch as u32;
                    } else {
                        return None;
                    }
                }
                f_key if f_key.starts_with('f') => {
                    if let Ok(num) = f_key[1..].parse::<u32>() {
                        if (1..=24).contains(&num) {
                            vk = 0x6F + num; // VK_F1 is 0x70
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }

        if vk == 0 || (vk != VK_SNAPSHOT.0 as u32 && modifiers == MOD_NOREPEAT.0) {
            return None;
        }

        Some(Self {
            modifiers,
            vk,
            description: s.to_string(),
        })
    }

    /// Loads the saved hotkey configuration from settings.json.
    pub fn load() -> std::io::Result<Self> {
        crate::settings::Settings::load().map(|settings| settings.hotkey)
    }
}

/// The `MOD_*` bits a user presses; the rest are registration flags.
const PRESSED_MODIFIERS: u32 = MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0 | MOD_WIN.0;

/// Whether `vk` is a letter or digit key.
fn is_typed_key(vk: u32) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5a)
}

/// The shortcut text (parsed back by [`HotkeyConfig::from_str`]) for a pressed key, or `None` when
/// the key cannot be part of a shortcut: an unsupported key, or a key without a modifier
/// (PrintScreen needs none).
pub fn shortcut_description(modifiers: u32, vk: u32) -> Option<String> {
    let key = match vk {
        vk if is_typed_key(vk) => char::from_u32(vk)?.to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6f),
        vk if vk == VK_SNAPSHOT.0 as u32 => "PrintScreen".to_string(),
        _ => return None,
    };
    let mut parts = Vec::with_capacity(5);
    for (flag, name) in [
        (MOD_CONTROL.0, "Ctrl"),
        (MOD_ALT.0, "Alt"),
        (MOD_SHIFT.0, "Shift"),
        (MOD_WIN.0, "Win"),
    ] {
        if modifiers & flag != 0 {
            parts.push(name.to_string());
        }
    }
    if parts.is_empty() && vk != VK_SNAPSHOT.0 as u32 {
        return None;
    }
    parts.push(key);
    Some(parts.join("+"))
}

/// Combinations that must stay with the system and with text editing: Alt+F4
/// closes windows, Ctrl+C/V/X/Z/Y/A/S are the editing commands, and Ctrl+Alt
/// is AltGr on many keyboard layouts, so a global Ctrl+Alt+letter would
/// swallow typed characters (Ctrl+Alt+Q is "@" on the Turkish-Q layout).
fn is_reserved_shortcut(modifiers: u32, vk: u32) -> bool {
    const F4: u32 = 0x73;
    let modifiers = modifiers & PRESSED_MODIFIERS;
    let control_alt = MOD_CONTROL.0 | MOD_ALT.0;
    let alt_gr = (modifiers & control_alt) == control_alt && (modifiers & MOD_WIN.0) == 0;
    (modifiers == MOD_ALT.0 && vk == F4)
        || (modifiers == MOD_CONTROL.0
            && matches!(vk, 0x43 | 0x56 | 0x58 | 0x5a | 0x59 | 0x41 | 0x53))
        || (alt_gr && is_typed_key(vk))
}

/// What is wrong with a shortcut that types a character: Shift with a letter or digit.
fn typing_problem(shortcut: &HotkeyConfig) -> Option<String> {
    let types = shortcut.modifiers & PRESSED_MODIFIERS == MOD_SHIFT.0 && is_typed_key(shortcut.vk);
    types.then(|| {
        crate::i18n::tf(
            "{} also types a character, and no app receives that character while the shortcut is active. Record a shortcut with Ctrl, Alt or Win.",
            &[&shortcut.description],
        )
    })
}

/// Why Settings does not take a newly recorded shortcut; `None` when nothing speaks against it.
pub fn refused_shortcut(shortcut: &HotkeyConfig) -> Option<String> {
    typing_problem(shortcut).or_else(|| {
        is_reserved_shortcut(shortcut.modifiers, shortcut.vk).then(|| {
            crate::i18n::tf(
                "{} is reserved. Choose another shortcut.",
                &[&shortcut.description],
            )
        })
    })
}

/// Why the shortcut listener did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenerError {
    /// Windows or another program holds the shortcut; everything else works without it.
    Taken(String),
    /// The listener itself could not be set up.
    Failed(String),
}

impl std::fmt::Display for ListenerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Taken(message) | Self::Failed(message)) = self;
        formatter.write_str(message)
    }
}

impl std::error::Error for ListenerError {}

impl ListenerError {
    /// Tells a taken shortcut from any other failure of `RegisterHotKey`.
    fn from_registration(description: &str, error: &windows::core::Error) -> Self {
        let taken = windows::core::HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0);
        if error.code() == taken {
            Self::taken(description)
        } else {
            Self::Failed(crate::i18n::tf(
                "The shortcut '{}' could not be registered: {}",
                &[&description, error],
            ))
        }
    }

    fn taken(description: &str) -> Self {
        Self::Taken(crate::i18n::tf(
            "The shortcut '{}' is already registered by Windows or another application.",
            &[&description],
        ))
    }

    /// The verdict of the installer's startup check. A taken shortcut says nothing about the
    /// new version, and a rollback for it would keep the user from ever updating.
    pub fn tolerate_taken(self) -> Result<(), Self> {
        match self {
            Self::Taken(_) => {
                crate::diagnostics::record("health check", "The saved shortcut is taken.");
                Ok(())
            }
            failed => Err(failed),
        }
    }
}

/// What the shortcut listener of this process does, for Settings.
struct Listener {
    running: Option<HotkeyConfig>,
    /// The shortcut that could not be started last, and why.
    refused: Option<(HotkeyConfig, ListenerError)>,
}

static LISTENER: Mutex<Listener> = Mutex::new(Listener {
    running: None,
    refused: None,
});

fn listener() -> MutexGuard<'static, Listener> {
    match LISTENER.lock() {
        Ok(listener) => listener,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Notes the outcome of starting the listener for `shortcut`.
fn listener_started(shortcut: HotkeyConfig, error: Option<ListenerError>) {
    let mut listener = listener();
    match error {
        Some(error) => listener.refused = Some((shortcut, error)),
        None => {
            if listener
                .refused
                .as_ref()
                .is_some_and(|(refused, _)| *refused == shortcut)
            {
                listener.refused = None;
            }
            listener.running = Some(shortcut);
        }
    }
}

fn listener_stopped() {
    listener().running = None;
}

/// Whether the listener runs with this shortcut now.
pub fn is_running(shortcut: &HotkeyConfig) -> bool {
    listener().running.as_ref() == Some(shortcut)
}

/// Why the `saved` shortcut does not start captures and what to do about it; `None` while it does,
/// and in a process that never started a listener.
fn inactive_note(saved: &HotkeyConfig) -> Option<String> {
    let listener = listener();
    let (refused, error) = listener.refused.as_ref()?;
    if listener.running.as_ref() == Some(saved) {
        return None;
    }
    if refused != saved {
        return Some(
            crate::i18n::t(
                "This shortcut is not active. Record it again and close Settings to start it; until then, capture from the tray icon.",
            )
            .to_string(),
        );
    }
    // Composed again for a taken shortcut, so that it follows a language change.
    let reason = match error {
        ListenerError::Taken(_) => ListenerError::taken(&saved.description).to_string(),
        ListenerError::Failed(message) => message.clone(),
    };
    Some(match &listener.running {
        Some(running) => crate::i18n::tf(
            "Not active: {} This session captures with {}. To retry, record the shortcut again and close Settings.",
            &[&reason, &running.description],
        ),
        None => crate::i18n::tf(
            "Not active: {} Capture from the tray icon. To retry, record the shortcut again and close Settings.",
            &[&reason],
        ),
    })
}

/// What Settings says under the `shown` shortcut: that the `saved` one is not active, or what is
/// wrong with it although it works.
pub fn shortcut_note(shown: &HotkeyConfig, saved: &HotkeyConfig) -> Option<String> {
    (shown == saved)
        .then(|| inactive_note(saved))
        .flatten()
        .or_else(|| typing_problem(shown))
}

static SETTINGS_SAVED: AtomicBool = AtomicBool::new(false);

/// Notes that the user recorded a shortcut that is not running, also the stored one again, so that
/// applying the settings tries it.
pub fn request_registration() {
    SETTINGS_SAVED.store(true, Ordering::Release);
}

/// Takes the request left by [`request_registration`].
pub fn take_registration_request() -> bool {
    SETTINGS_SAVED.swap(false, Ordering::AcqRel)
}

/// Whether the listener has to be started for the `saved` shortcut, given the `previous`
/// setting and the shortcut that is `active`. The two differ while the session fallback or no
/// shortcut runs; only recording it again in Settings retries then, because settings are also
/// applied after every capture and a shortcut that is still taken must not be reported each time.
pub fn needs_registration(
    previous: &HotkeyConfig,
    saved: &HotkeyConfig,
    active: Option<&HotkeyConfig>,
    saved_by_user: bool,
) -> bool {
    active != Some(saved) && (saved != previous || saved_by_user)
}

/// Helper to get the canonical settings.json path in AppData.
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| {
        let mut p = PathBuf::from(appdata);
        p.push("isolmaSS");
        p.push("settings.json");
        p
    })
}

// -----------------------------------------------------------------------------
// Windows Registry Fix for PrintScreen & Snipping Tool
// -----------------------------------------------------------------------------

/// The stored state of the Windows option that opens the Snipping Tool with PrintScreen (1 = on);
/// `None` until someone changed it.
fn print_screen_value() -> Option<u32> {
    use windows::Win32::System::Registry::*;
    let mut value = 0u32;
    let mut size = 4u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Control Panel\\Keyboard"),
            windows::core::w!("PrintScreenKeyForSnippingEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    }
    .is_ok();
    read.then_some(value)
}

pub fn is_windows_snipping_tool_disabled() -> bool {
    print_screen_value() == Some(0)
}

/// What Settings offers about the Windows option that opens the Snipping Tool with PrintScreen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintScreenOption {
    /// There is nothing to switch.
    Hidden,
    /// It is on and competes with a PrintScreen shortcut.
    TurnOff,
    /// Someone switched it off, isolmaSS or the user, and the shortcut is another one.
    TurnOn,
}

/// The offer for a shortcut with the key `vk` and the `MOD_*` bits `modifiers`, given the stored
/// `value` of the option and the Windows `build`. Windows 11 has the option on until it is
/// changed, Windows 10 off. The option is about PrintScreen alone, not its combinations; switched
/// on, it would compete with a shortcut that is that key.
fn print_screen_offer(
    modifiers: u32,
    vk: u32,
    value: Option<u32>,
    build: Option<u32>,
) -> PrintScreenOption {
    let on = match value {
        Some(value) => value != 0,
        None => build.is_some_and(|build| build >= 22_000),
    };
    let competes = vk == VK_SNAPSHOT.0 as u32 && modifiers & !MOD_NOREPEAT.0 == 0;
    match (competes, on) {
        (true, true) => PrintScreenOption::TurnOff,
        (false, false) if value.is_some() => PrintScreenOption::TurnOn,
        _ => PrintScreenOption::Hidden,
    }
}

/// What to offer while Settings shows `shortcut`.
pub fn print_screen_option(shortcut: &HotkeyConfig) -> PrintScreenOption {
    print_screen_offer(
        shortcut.modifiers,
        shortcut.vk,
        print_screen_value(),
        crate::theme::read_build_number(),
    )
}

// -----------------------------------------------------------------------------
// Low-Level Keyboard Hook (WH_KEYBOARD_LL) State & Logic
// -----------------------------------------------------------------------------

pub const WM_OVERLAY_KEYDOWN: u32 = WM_USER + 201;
pub const WM_OVERLAY_CHAR: u32 = WM_USER + 202;
/// Posted to the Settings window while it records a shortcut for a press that the hook took:
/// `wparam` is the virtual key, `lparam` the `MOD_*` bits.
pub const WM_RECORD_HOTKEY: u32 = WM_USER + 203;

struct HookState {
    event_tx: SyncSender<Instant>,
    _config: HotkeyConfig,
}

static HOOK_STATE: Mutex<Option<HookState>> = Mutex::new(None);

/// The listener's delivery state. A thread that panicked while holding it must not
/// silence the shortcut for the rest of the session, so a poisoned lock is taken over.
fn hook_state() -> MutexGuard<'static, Option<HookState>> {
    match HOOK_STATE.lock() {
        Ok(state) => state,
        Err(poisoned) => poisoned.into_inner(),
    }
}
static TARGET_VK: AtomicU32 = AtomicU32::new(0);
static TARGET_MODS: AtomicU32 = AtomicU32::new(0);
static SNAPSHOT_HANDLED: AtomicBool = AtomicBool::new(false);
/// The key pressed last, until it is released. Windows repeats only that key while it is held,
/// so another press of it is auto-repeat.
static HELD_KEY: AtomicU32 = AtomicU32::new(0);
/// One bit for each virtual key whose press was taken for the editor or to cancel a capture.
/// Its auto-repeat and release are taken too, so no other window sees half a key press.
static CLAIMED_KEYS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static RECORDING_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The key of the last recorded press until it is released, 0 for none.
static RECORDED_KEY: AtomicU32 = AtomicU32::new(0);

/// The word of [`CLAIMED_KEYS`] and the bit in it that belong to `vk`.
fn claim_of(vk: u32) -> (&'static AtomicU32, u32) {
    let keys = &CLAIMED_KEYS[vk as usize / 32 % CLAIMED_KEYS.len()];
    (keys, 1 << (vk % 32))
}

/// Records that the press of `vk` is taken.
fn claim(vk: u32) {
    let (keys, bit) = claim_of(vk);
    keys.fetch_or(bit, Ordering::SeqCst);
}

fn is_claimed(vk: u32) -> bool {
    let (keys, bit) = claim_of(vk);
    keys.load(Ordering::SeqCst) & bit != 0
}

/// Ends the claim on `vk`; returns whether there was one.
fn end_claim(vk: u32) -> bool {
    let (keys, bit) = claim_of(vk);
    keys.fetch_and(!bit, Ordering::SeqCst) & bit != 0
}

/// Names the window that is recording a new shortcut, or `None` when it stops.
/// Shortcuts that are registered with the system, by isolmaSS or by any other
/// program, never arrive as key messages; while a window records, the hook
/// posts it [`WM_RECORD_HOTKEY`] for them. The key stays swallowed, so neither
/// a capture nor the Snipping Tool starts mid-recording.
pub fn set_recording_window(window: Option<HWND>) {
    RECORDING_WINDOW.store(window.map_or(0, |hwnd| hwnd.0 as isize), Ordering::SeqCst);
}

/// Whether the hook hands a press to the window that records: everything that can be a shortcut.
/// Windows opens the Start menu when it sees no key go down while Win is held, so of the
/// combinations with Win only `running`, which the hook takes at any time, and PrintScreen, which
/// reaches no window by itself, are handed over.
fn is_recordable(modifiers: u32, vk: u32, running: bool) -> bool {
    let may_take = running || modifiers & MOD_WIN.0 == 0 || vk == VK_SNAPSHOT.0 as u32;
    may_take && shortcut_description(modifiers, vk).is_some()
}

/// Whether a window message of the tray means that the keyboard hook has to be installed again.
/// Windows drops the hook without notice when its thread answers too late, which is likely while
/// the computer goes to sleep or wakes up.
pub fn hook_needs_renewal(message: u32, wparam: usize) -> bool {
    matches!(
        (message, wparam as u32),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) | (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK)
    )
}

/// Forgets which keys are held down. Their release goes unseen while no hook is installed, and the
/// next press would then count as auto-repeat and start nothing.
fn forget_held_keys() {
    SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);
    HELD_KEY.store(0, Ordering::SeqCst);
    for keys in &CLAIMED_KEYS {
        keys.store(0, Ordering::SeqCst);
    }
    RECORDED_KEY.store(0, Ordering::SeqCst);
}

static OVERLAY_SUSPENSIONS: AtomicU32 = AtomicU32::new(0);

pub struct OverlayInputSuspension;
impl OverlayInputSuspension {
    pub fn new() -> Self {
        OVERLAY_SUSPENSIONS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for OverlayInputSuspension {
    fn drop(&mut self) {
        OVERLAY_SUSPENSIONS.fetch_sub(1, Ordering::SeqCst);
    }
}
pub fn overlay_input_suspended() -> bool {
    OVERLAY_SUSPENSIONS.load(Ordering::SeqCst) != 0
}

static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_TEXT_EDITING: AtomicBool = AtomicBool::new(false);
static OVERLAY_IME_COMPOSING: AtomicBool = AtomicBool::new(false);
static OVERLAY_LOCAL_HOOK: AtomicIsize = AtomicIsize::new(0);
/// The window in front when the editor opened, 0 once another one has been. Windows can refuse
/// to put the editor in front; until the user goes elsewhere the keys are still meant for it.
static OVERLAY_OPENED_OVER: AtomicIsize = AtomicIsize::new(0);
/// A Windows-key combination was pressed in the editor. The emoji panel and the clipboard
/// history read the keyboard while the editor stays the foreground window.
static WINDOWS_PANEL: AtomicBool = AtomicBool::new(false);

/// Sends the keyboard to the editor window `overlay`, which opened with `foreground` in front.
fn overlay_opened(overlay: HWND, foreground: HWND) {
    OVERLAY_HWND.store(overlay.0 as isize, Ordering::SeqCst);
    OVERLAY_OPENED_OVER.store(foreground.0 as isize, Ordering::SeqCst);
    WINDOWS_PANEL.store(false, Ordering::SeqCst);
    // The release of a key is lost on the lock screen or a UAC prompt; its next press must not
    // count as auto-repeat. The capture shortcut may still be held for real.
    if !SNAPSHOT_HANDLED.load(Ordering::SeqCst) {
        HELD_KEY.store(0, Ordering::SeqCst);
    }
    OVERLAY_ACTIVE.store(true, Ordering::SeqCst);
}

/// The editor became the active window: from here on only its own window gets the keys.
pub fn overlay_activated() {
    OVERLAY_OPENED_OVER.store(0, Ordering::SeqCst);
}

/// A key or a click reached the editor window itself, so no Windows panel is reading the keys.
pub fn windows_panel_closed() {
    WINDOWS_PANEL.store(false, Ordering::SeqCst);
}

/// Updates the overlay text editing state.
pub fn set_overlay_text_editing(editing: bool) {
    OVERLAY_TEXT_EDITING.store(editing, Ordering::SeqCst);
}

/// Marks an IME composition in the overlay. While it runs the hook leaves every
/// key alone, so Enter, Backspace, arrows and Esc reach the IME instead of the editor.
pub fn set_overlay_ime_composing(composing: bool) {
    OVERLAY_IME_COMPOSING.store(composing, Ordering::SeqCst);
}

/// Returns whether the overlay is currently active.
pub fn is_overlay_active() -> bool {
    OVERLAY_ACTIVE.load(Ordering::SeqCst)
}

/// Returns whether the overlay is currently in text editing state.
pub fn is_overlay_text_editing() -> bool {
    OVERLAY_TEXT_EDITING.load(Ordering::SeqCst)
}

/// The `MOD_*` bits of the modifier keys that `is_down` reports as held.
fn modifiers_from(is_down: impl Fn(VIRTUAL_KEY) -> bool) -> u32 {
    let mut mods = 0u32;
    if is_down(VK_CONTROL) {
        mods |= MOD_CONTROL.0;
    }
    if is_down(VK_SHIFT) {
        mods |= MOD_SHIFT.0;
    }
    if is_down(VK_MENU) {
        mods |= MOD_ALT.0;
    }
    if is_down(VK_LWIN) || is_down(VK_RWIN) {
        mods |= MOD_WIN.0;
    }
    mods
}

/// Reads the current physical modifier keys (Ctrl, Shift, Alt, Win) via GetAsyncKeyState.
pub fn get_current_modifiers() -> u32 {
    modifiers_from(|key| (unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000) != 0)
}

/// The modifier keys as they were when the key message being handled was sent. They can have
/// been released since.
pub fn message_modifiers() -> u32 {
    modifiers_from(|key| (unsafe { GetKeyState(key.0 as i32) } as u16 & 0x8000) != 0)
}

/// Whether the `lparam` of a key message says that the key was down already: auto-repeat.
pub fn is_auto_repeat(lparam: isize) -> bool {
    lparam & (1 << 30) != 0
}

/// When a trigger key was pressed, from the `GetTickCount` time of its message.
/// Delivering it to the capture thread takes a moment, so captures are timed from the
/// key press itself; a tick further back than five seconds (a stale or wrapped one)
/// counts as five seconds ago, and 0, a message without a time, as now.
fn trigger_instant(tick: u32) -> Instant {
    let now = Instant::now();
    if tick == 0 {
        return now;
    }
    let age = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }
        .wrapping_sub(tick)
        .min(5_000);
    now.checked_sub(std::time::Duration::from_millis(u64::from(age)))
        .unwrap_or(now)
}

/// Starts a capture for a shortcut pressed at `pressed`. Nothing starts while the editor or
/// another window of the app is open; a window that waits for the user is then pointed out.
fn trigger_capture(events: &SyncSender<Instant>, pressed: Instant) {
    if overlay_input_suspended() {
        crate::tray::capture_refused();
    } else if !is_overlay_active() {
        let _ = events.try_send(pressed);
    }
}

/// Whether Esc with these `MOD_*` bits held is a plain Esc. With Ctrl, Alt or Win it belongs
/// to Windows: Ctrl+Shift+Esc opens Task Manager, also when the editor hangs.
pub fn is_plain_escape(modifiers: u32) -> bool {
    modifiers & (MOD_CONTROL.0 | MOD_ALT.0 | MOD_WIN.0) == 0
}

/// Whether a key pressed with `foreground` in front is meant for the editor: it is in front
/// itself, or Windows refused to put it there and the window it opened over still is.
fn editor_in_front(foreground: HWND) -> bool {
    let front = foreground.0 as isize;
    if front == 0 {
        return false;
    }
    if front == OVERLAY_HWND.load(Ordering::SeqCst)
        || front == OVERLAY_OPENED_OVER.load(Ordering::SeqCst)
    {
        return true;
    }
    OVERLAY_OPENED_OVER.store(0, Ordering::SeqCst);
    false
}

/// Whether the editor takes keys now; an open dialog, an IME composition or another window in
/// front keeps them.
fn overlay_takes_keys(foreground: HWND) -> bool {
    is_overlay_active()
        && !overlay_input_suspended()
        && !OVERLAY_IME_COMPOSING.load(Ordering::SeqCst)
        && editor_in_front(foreground)
}

/// Whether the hook takes this key for the editor. While text is typed, and while a Windows
/// panel may be open, only Ctrl shortcuts are taken: the other keys reach the editor window the
/// ordinary way unless the IME or that panel uses them.
fn editor_takes(vk: u32, current_mods: u32, foreground: HWND) -> bool {
    if !overlay_takes_keys(foreground) {
        return false;
    }
    let text_editing = is_overlay_text_editing();
    let ordinary = text_editing || WINDOWS_PANEL.load(Ordering::SeqCst);
    (!ordinary || current_mods & MOD_CONTROL.0 != 0)
        && crate::overlay::is_editor_shortcut(vk, current_mods, text_editing)
}

fn post_to_editor(vk: u32, current_mods: u32) {
    let _ = unsafe {
        PostMessageW(
            HWND(OVERLAY_HWND.load(Ordering::SeqCst) as *mut _),
            WM_OVERLAY_KEYDOWN,
            WPARAM(vk as usize),
            LPARAM(current_mods as isize),
        )
    };
}

/// Takes a new key press for the editor or, with Esc, to cancel a capture that has not opened
/// yet. Returns false when the key belongs to someone else.
fn take_press(vk: u32, current_mods: u32, foreground: HWND) -> bool {
    if editor_takes(vk, current_mods, foreground) {
        post_to_editor(vk, current_mods);
        return true;
    }
    if vk == VK_ESCAPE.0 as u32
        && is_plain_escape(current_mods)
        && !is_overlay_active()
        && crate::tray::capture_pending()
    {
        let _ = unsafe {
            PostMessageW(
                crate::tray::window_handle(),
                crate::tray::WM_CANCEL_CAPTURE,
                WPARAM(0),
                LPARAM(0),
            )
        };
        return true;
    }
    false
}

/// Core processing logic for low-level keyboard hook callback.
/// While Settings records a shortcut, every press that can be one goes to its window instead.
///
/// When the keystroke matches target VK and target modifiers:
/// - Consumes / swallows the keystroke with LRESULT(1) so Windows Snipping Tool never receives it.
/// - Dispatches the capture trigger event on initial keydown.
/// - Also consumes keyup with LRESULT(1).
///
/// While the editor is open and `foreground` is its window:
/// - Posts its shortcuts to the overlay window, consuming them with LRESULT(1). Held down, only
///   the keys of `is_repeating_shortcut` are posted again.
/// - Leaves text, the IME and the panels of Windows their keys; see `editor_takes`.
pub unsafe fn process_keyboard_hook(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
    current_mods: u32,
    foreground: HWND,
) -> LRESULT {
    if ncode < 0 || lparam.0 == 0 {
        return unsafe { CallNextHookEx(None, ncode, wparam, lparam) };
    }

    let kb = unsafe { *(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let msg = wparam.0 as u32;
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    let target_vk = TARGET_VK.load(Ordering::Relaxed);
    let target_mods = TARGET_MODS.load(Ordering::Relaxed);
    let is_target = target_vk != 0 && kb.vkCode == target_vk;
    let mods_match = current_mods == (target_mods & !MOD_NOREPEAT.0);

    // A recorded press ends the recording at once. It stays swallowed until it is released, so
    // that its auto-repeat reaches neither Windows nor the shortcut.
    if kb.vkCode != 0 && RECORDED_KEY.load(Ordering::SeqCst) == kb.vkCode {
        if is_up {
            RECORDED_KEY.store(0, Ordering::SeqCst);
        }
        return LRESULT(1);
    }
    let recording = RECORDING_WINDOW.load(Ordering::SeqCst);
    if recording != 0 && is_down && is_recordable(current_mods, kb.vkCode, is_target && mods_match)
    {
        RECORDED_KEY.store(kb.vkCode, Ordering::SeqCst);
        let _ = unsafe {
            PostMessageW(
                HWND(recording as *mut _),
                WM_RECORD_HOTKEY,
                WPARAM(kb.vkCode as usize),
                LPARAM(current_mods as isize),
            )
        };
        return LRESULT(1);
    }

    if is_up {
        let _ = HELD_KEY.compare_exchange(kb.vkCode, 0, Ordering::SeqCst, Ordering::SeqCst);
        // The release goes where the press went, also when the editor opened or closed between
        // them. It ends the press of the capture shortcut too; otherwise the next press would
        // count as auto-repeat and start nothing.
        let claimed = end_claim(kb.vkCode);
        let captured = is_target && SNAPSHOT_HANDLED.swap(false, Ordering::SeqCst);
        if claimed || captured {
            return LRESULT(1);
        }
    } else if is_down && HELD_KEY.swap(kb.vkCode, Ordering::SeqCst) == kb.vkCode {
        if is_claimed(kb.vkCode) {
            if crate::overlay::is_repeating_shortcut(kb.vkCode, current_mods)
                && editor_takes(kb.vkCode, current_mods, foreground)
            {
                post_to_editor(kb.vkCode, current_mods);
            }
            return LRESULT(1);
        }
        // Still the press that started the capture, whichever modifiers are held by now.
        if is_target && SNAPSHOT_HANDLED.load(Ordering::SeqCst) {
            return LRESULT(1);
        }
    } else if is_down {
        // A claim whose release was lost ends with the next press.
        end_claim(kb.vkCode);
        if take_press(kb.vkCode, current_mods, foreground) {
            claim(kb.vkCode);
            return LRESULT(1);
        }
        if current_mods & MOD_WIN.0 != 0 && overlay_takes_keys(foreground) {
            WINDOWS_PANEL.store(true, Ordering::SeqCst);
        }
    }

    // Typed text goes to the focused window, which translates it, surrogate pairs included.
    if is_overlay_text_editing() && overlay_takes_keys(foreground) {
        return unsafe { CallNextHookEx(None, ncode, wparam, lparam) };
    }

    // -------------------------------------------------------------------------
    // Global Hotkey Check (PrtScn / Custom Hotkey)
    // -------------------------------------------------------------------------
    // If no target VK set, or key does not match target, pass through immediately with zero overhead.
    if !is_target {
        return unsafe { CallNextHookEx(None, ncode, wparam, lparam) };
    }

    if is_down {
        if mods_match {
            let was_down = SNAPSHOT_HANDLED.swap(true, Ordering::SeqCst);
            let event_tx = hook_state().as_ref().map(|state| state.event_tx.clone());
            // First keydown: dispatch capture event to listener channel
            if !was_down && let Some(tx) = event_tx {
                trigger_capture(&tx, trigger_instant(kb.time));
            }
            // Return 1 to swallow keystroke: Windows Shell & Snipping Tool will NEVER receive it!
            return LRESULT(1);
        }
    } else if is_up && mods_match {
        // Consume a keyup whose press was never seen as well
        return LRESULT(1);
    }

    unsafe { CallNextHookEx(None, ncode, wparam, lparam) }
}

/// Win32 WH_KEYBOARD_LL hook callback procedure.
pub unsafe extern "system" fn low_level_keyboard_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mods = get_current_modifiers();
    let foreground = unsafe { GetForegroundWindow() };
    unsafe { process_keyboard_hook(ncode, wparam, lparam, mods, foreground) }
}

/// Helper to create a synthetic KBDLLHOOKSTRUCT for testing hook callback logic.
pub fn create_test_kbdllhookstruct(vk: u32) -> KBDLLHOOKSTRUCT {
    KBDLLHOOKSTRUCT {
        vkCode: vk,
        scanCode: 0,
        flags: KBDLLHOOKSTRUCT_FLAGS(0),
        time: 0,
        dwExtraInfo: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::{Sandbox, lock, poison};
    use std::sync::MutexGuard;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW, WINDOW_STYLE,
    };

    // The hook reads process-wide state, also the tray's; tests that drive it run one at a time.
    use crate::tray::TEST_STATE as HOOK_TEST_LOCK;

    #[test]
    fn an_ime_composition_keeps_every_key() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        hook.open_editor(&window);
        set_overlay_text_editing(true);
        set_overlay_ime_composing(true);
        // Esc, Enter, Backspace, Left, Delete, End
        for vk in [ESCAPE, ENTER, 0x08, 0x25, 0x2E, 0x23] {
            assert!(!hook.taken(vk, 0), "vk {vk:#x} must pass to the IME");
        }
        assert!(!hook.taken(Z, MOD_CONTROL.0), "Ctrl+Z must pass to the IME");

        // Composition over: the shortcuts are the editor's again.
        set_overlay_ime_composing(false);
        assert!(hook.taken(Z, MOD_CONTROL.0));

        // Leaving the overlay resets a composition that never reported its end.
        set_overlay_ime_composing(true);
        unregister_overlay();
        assert!(!OVERLAY_IME_COMPOSING.load(Ordering::SeqCst));
    }

    #[test]
    fn running_shortcut_is_handed_to_the_recording_window() {
        let _serial = lock(&HOOK_TEST_LOCK);
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                HINSTANCE::default(),
                None,
            )
        }
        .expect("message-only window");
        // Alt in the combination keeps the editor-shortcut routing out of the way.
        const F9: u32 = 0x78;
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);
        SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);
        let kb = create_test_kbdllhookstruct(F9);
        let lparam = LPARAM(&kb as *const _ as isize);
        let take_message = || {
            let mut msg = MSG::default();
            let found = unsafe {
                PeekMessageW(
                    &mut msg,
                    window,
                    WM_RECORD_HOTKEY,
                    WM_RECORD_HOTKEY,
                    PM_REMOVE,
                )
            }
            .as_bool();
            found.then_some(msg)
        };

        let send = |message: u32| unsafe {
            process_keyboard_hook(0, WPARAM(message as usize), lparam, mods, HWND::default())
        };

        set_recording_window(Some(window));
        let pressed = send(WM_KEYDOWN);
        let handed_over = take_message();
        let repeated = send(WM_KEYDOWN);
        let repeat_handed_over = take_message();
        let released = send(WM_KEYUP);
        set_recording_window(None);

        TARGET_VK.store(0, Ordering::SeqCst);
        TARGET_MODS.store(0, Ordering::SeqCst);
        SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);
        unsafe {
            let _ = DestroyWindow(window);
        }

        for (name, result) in [
            ("key down", pressed),
            ("key repeat", repeated),
            ("key up", released),
        ] {
            assert_eq!(result, LRESULT(1), "{name} stays swallowed");
        }
        let message = handed_over.expect("the running shortcut is posted to the window");
        assert_eq!(message.wParam.0, F9 as usize);
        assert_eq!(message.lParam.0 as u32, mods);
        assert!(repeat_handed_over.is_none(), "a held key is posted once");
    }

    #[test]
    fn a_recording_gets_printscreen_and_shortcuts_of_other_programs() {
        const PRINT_SCREEN: u32 = VK_SNAPSHOT.0 as u32;
        let hook = HookTest::start();
        let received = hook.listen();
        let window = TestWindow::new();
        // The shortcut that runs is another one.
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(MOD_CONTROL.0 | MOD_NOREPEAT.0, Ordering::SeqCst);
        for (vk, mods) in [
            (PRINT_SCREEN, 0),
            (PRINT_SCREEN, MOD_WIN.0),
            (0x4B, MOD_CONTROL.0 | MOD_SHIFT.0),
            (F9, MOD_CONTROL.0),
        ] {
            set_recording_window(Some(window.0));
            assert_eq!(hook.send(vk, WM_KEYDOWN, mods), LRESULT(1), "{vk:#x}");
            let press = window
                .take(WM_RECORD_HOTKEY)
                .expect("the window gets the press");
            assert_eq!((press.wParam.0, press.lParam.0 as u32), (vk as usize, mods));

            // The window takes it and stops recording while the key is still held.
            set_recording_window(None);
            assert_eq!(
                hook.send(vk, WM_KEYDOWN, mods),
                LRESULT(1),
                "auto-repeat opens no Snipping Tool"
            );
            assert_eq!(hook.send(vk, WM_KEYUP, 0), LRESULT(1), "{vk:#x}");
            assert!(window.take(WM_RECORD_HOTKEY).is_none());
        }
        assert!(received.try_recv().is_err(), "recording captures nothing");

        // Released, the keys have their usual meaning again.
        assert_ne!(hook.send(PRINT_SCREEN, WM_KEYDOWN, 0), LRESULT(1));
        assert_eq!(hook.send(F9, WM_KEYDOWN, MOD_CONTROL.0), LRESULT(1));
        assert!(received.try_recv().is_ok());
    }

    #[test]
    fn a_recording_leaves_keys_alone_that_cannot_be_a_shortcut() {
        const TAB: u32 = 0x09;
        const E: u32 = 0x45;
        let hook = HookTest::start();
        let window = TestWindow::new();
        set_recording_window(Some(window.0));
        for (vk, mods, name) in [
            (TAB, 0, "Tab moves the focus"),
            (E, 0, "a letter without a modifier"),
            (F9, 0, "a function key without a modifier"),
            (VK_CONTROL.0.into(), MOD_CONTROL.0, "a modifier alone"),
            (E, MOD_WIN.0, "Windows keeps its own shortcuts"),
            (ESCAPE, 0, "Esc cancels in the window"),
        ] {
            assert_ne!(hook.send(vk, WM_KEYDOWN, mods), LRESULT(1), "{name}");
            assert_ne!(hook.send(vk, WM_KEYUP, mods), LRESULT(1), "{name}");
        }
        assert!(window.take(WM_RECORD_HOTKEY).is_none());

        TARGET_VK.store(E, Ordering::SeqCst);
        TARGET_MODS.store(MOD_WIN.0 | MOD_NOREPEAT.0, Ordering::SeqCst);
        assert_eq!(hook.send(E, WM_KEYDOWN, MOD_WIN.0), LRESULT(1));
        assert!(
            window.take(WM_RECORD_HOTKEY).is_some(),
            "the running shortcut can be recorded again"
        );
    }

    #[test]
    fn the_hook_is_renewed_after_sleep_and_unlock_only() {
        use windows::Win32::UI::WindowsAndMessaging::{
            PBT_APMPOWERSTATUSCHANGE, PBT_APMSUSPEND, WM_TIMER, WTS_SESSION_LOCK,
        };
        let renews = |message: u32, event: u32| hook_needs_renewal(message, event as usize);
        assert!(renews(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC));
        assert!(renews(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK));
        assert!(!renews(WM_POWERBROADCAST, PBT_APMSUSPEND));
        assert!(!renews(WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE));
        assert!(!renews(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK));
        assert!(!renews(WM_TIMER, PBT_APMRESUMEAUTOMATIC));
    }

    #[test]
    fn a_release_missed_by_a_dropped_hook_does_not_cost_the_next_press() {
        let hook = HookTest::start();
        let received = hook.listen();
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_ok());
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_err(), "still held");

        forget_held_keys();
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_ok(), "a new press captures");
    }

    #[test]
    fn pressed_keys_are_named_as_the_shortcuts_they_parse_to() {
        let all = PRESSED_MODIFIERS;
        for (modifiers, vk, text) in [
            (0, VK_SNAPSHOT.0 as u32, "PrintScreen"),
            (MOD_SHIFT.0, VK_SNAPSHOT.0 as u32, "Shift+PrintScreen"),
            (MOD_CONTROL.0, 0x30, "Ctrl+0"),
            (MOD_ALT.0, 0x5A, "Alt+Z"),
            (MOD_WIN.0, 0x70, "Win+F1"),
            (all, 0x87, "Ctrl+Alt+Shift+Win+F24"),
        ] {
            assert_eq!(shortcut_description(modifiers, vk).as_deref(), Some(text));
            let parsed = HotkeyConfig::from_str(text).expect(text);
            assert_eq!(
                (parsed.vk, parsed.modifiers),
                (vk, modifiers | MOD_NOREPEAT.0)
            );
        }
        for (modifiers, vk) in [(0, 0x41), (0, 0x70), (MOD_CONTROL.0, 0x0D), (all, 0x88)] {
            assert_eq!(shortcut_description(modifiers, vk), None, "{vk:#x}");
        }
    }

    #[test]
    fn shortcuts_that_type_or_edit_text_are_refused() {
        let refusal = |text: &str| refused_shortcut(&HotkeyConfig::from_str(text).expect(text));
        for text in ["Shift+A", "Shift+7"] {
            let reason = refusal(text).expect("a capital letter or a sign");
            assert!(reason.contains(text), "{reason}");
            assert_ne!(Some(reason), refusal("Ctrl+C"), "it says why");
        }
        for text in [
            "Ctrl+C",
            "Ctrl+Z",
            "Alt+F4",
            "Ctrl+Alt+Q",
            "Ctrl+Alt+Shift+4",
        ] {
            assert!(refusal(text).is_some(), "{text}");
        }
        for text in [
            "PrintScreen",
            "Shift+PrintScreen",
            "Shift+F5",
            "Ctrl+Shift+A",
            "Alt+Shift+4",
            "Ctrl+Alt+F9",
            "Ctrl+Alt+Win+Q",
        ] {
            assert_eq!(refusal(text), None, "{text}");
        }
    }

    #[test]
    fn a_saved_shortcut_that_types_a_character_still_loads_and_is_explained() {
        let _serial = lock(&HOOK_TEST_LOCK);
        let _sandbox = Sandbox::new("hotkey_shift_letter");
        let hotkey = HotkeyConfig::from_str("Shift+A").unwrap();
        crate::settings::Settings {
            hotkey: hotkey.clone(),
            ..crate::settings::Settings::default()
        }
        .save()
        .expect("save");
        assert_eq!(HotkeyConfig::load().unwrap(), hotkey);
        listener_started(hotkey.clone(), None);
        let note = shortcut_note(&hotkey, &hotkey).expect("an explanation");
        assert!(note.contains("Shift+A"), "{note}");
        listener_stopped();
        assert_eq!(
            shortcut_note(&HotkeyConfig::default(), &hotkey),
            None,
            "a new choice needs none"
        );
    }

    #[test]
    fn settings_explain_a_saved_shortcut_that_is_not_active() {
        let _serial = lock(&HOOK_TEST_LOCK);
        let _sandbox = Sandbox::new("hotkey_inactive");
        let saved = HotkeyConfig::from_str("Ctrl+Shift+K").unwrap();
        let other = HotkeyConfig::from_str("Ctrl+Shift+L").unwrap();
        let fallback = HotkeyConfig::fallback();
        let note = |shown: &HotkeyConfig| shortcut_note(shown, &saved);
        *listener() = Listener {
            running: None,
            refused: None,
        };
        assert_eq!(note(&saved), None, "no listener, as with --capture-once");

        listener_started(saved.clone(), None);
        assert!(is_running(&saved) && !is_running(&other));
        assert_eq!(note(&saved), None);

        // Taken by another program at the next start, first without and then with the fallback.
        listener_stopped();
        listener_started(saved.clone(), Some(ListenerError::taken("Ctrl+Shift+K")));
        assert!(!is_running(&saved));
        let alone = note(&saved).expect("why it is not active");
        assert!(
            alone.contains("'Ctrl+Shift+K' is already registered"),
            "{alone}"
        );
        assert!(alone.contains("tray icon"), "{alone}");
        listener_started(fallback.clone(), None);
        let session = note(&saved).expect("why it is not active");
        assert!(session.contains("captures with Ctrl+Shift+S"), "{session}");
        assert_eq!(note(&other), None, "a new choice is not active yet");

        // The language can change while Settings is open.
        crate::i18n::set_preference(crate::i18n::LanguagePreference::Turkish);
        let turkish = note(&saved).expect("why it is not active");
        assert!(!turkish.contains("already registered"), "{turkish}");
        crate::i18n::set_preference(crate::i18n::LanguagePreference::English);

        // The other program is closed and the user records the shortcut again.
        listener_stopped();
        listener_started(saved.clone(), None);
        assert_eq!(note(&saved), None);

        let failure = ListenerError::Failed("no keyboard hook".into());
        listener_started(saved.clone(), Some(failure));
        listener_stopped();
        let failed = note(&saved).expect("why it is not active");
        assert!(failed.contains("no keyboard hook"), "{failed}");

        // A refused change was given up without starting the previous shortcut again.
        listener_started(other, Some(ListenerError::taken("Ctrl+Shift+L")));
        let given_up = note(&saved).expect("it is not active");
        assert!(!given_up.contains("Ctrl+Shift+L"), "{given_up}");

        // The previous shortcut starts again after all.
        listener_started(saved.clone(), None);
        assert_eq!(note(&saved), None, "it captures again");

        listener_stopped();
        poison(&LISTENER);
        listener_started(saved.clone(), None);
        assert!(is_running(&saved), "a panic elsewhere does not end this");
        LISTENER.clear_poison();
        *listener() = Listener {
            running: None,
            refused: None,
        };
    }

    #[test]
    fn the_windows_printscreen_option_is_offered_off_when_it_competes_and_on_when_it_would_not() {
        use PrintScreenOption::{Hidden, TurnOff, TurnOn};
        const PRINT_SCREEN: u32 = VK_SNAPSHOT.0 as u32;
        const K: u32 = 0x4B;
        let (windows_10, windows_11) = (Some(19_045), Some(22_631));
        for (vk, value, build, offer, name) in [
            (PRINT_SCREEN, Some(1), windows_10, TurnOff, "switched on"),
            (PRINT_SCREEN, None, windows_11, TurnOff, "on by default"),
            (PRINT_SCREEN, None, windows_10, Hidden, "off by default"),
            (PRINT_SCREEN, None, None, Hidden, "an unknown Windows"),
            (
                PRINT_SCREEN,
                Some(0),
                windows_11,
                Hidden,
                "it would compete",
            ),
            (
                PRINT_SCREEN,
                Some(0),
                windows_10,
                Hidden,
                "it would compete",
            ),
            (K, Some(0), windows_11, TurnOn, "the way back"),
            (K, Some(0), windows_10, TurnOn, "the way back"),
            (K, None, windows_10, Hidden, "nobody switched it off"),
            (K, Some(1), windows_11, Hidden, "no competition"),
            (K, None, windows_11, Hidden, "no competition by default"),
        ] {
            for modifiers in [0, MOD_NOREPEAT.0] {
                let offered = print_screen_offer(modifiers, vk, value, build);
                assert_eq!(offered, offer, "{name}");
            }
        }
        // The option does nothing for PrintScreen with other keys.
        for description in ["Ctrl+PrintScreen", "Alt+PrintScreen", "Shift+PrintScreen"] {
            let shortcut = HotkeyConfig::from_str(description).expect(description);
            let offer =
                |value| print_screen_offer(shortcut.modifiers, shortcut.vk, value, windows_11);
            assert_eq!(offer(Some(1)), Hidden, "{description}");
            assert_eq!(offer(None), Hidden, "{description}");
            assert_eq!(offer(Some(0)), TurnOn, "{description}: the way back");
        }

        // What this Windows has stored.
        let another = HotkeyConfig::from_str("Ctrl+Shift+K").expect("a shortcut");
        assert_eq!(
            print_screen_option(&another) == TurnOn,
            is_windows_snipping_tool_disabled()
        );
        let bare = HotkeyConfig::from_str("PrintScreen").expect("a shortcut");
        assert_ne!(print_screen_option(&bare), TurnOn);
    }

    #[test]
    fn recorder_shortcuts_require_supported_key_and_modifier() {
        for description in ["PrintScreen", "Ctrl+F24", "Alt+7", "Win+Shift+PrintScreen"] {
            assert!(
                HotkeyConfig::from_str(description).is_some(),
                "{description}"
            );
        }
        for description in [
            "A",
            "F2",
            "Ctrl+F25",
            "Ctrl+Ctrl+S",
            "Ctrl+Mouse4",
            "Ctrl+VolumeUp",
            "Ctrl+A+B",
        ] {
            assert!(
                HotkeyConfig::from_str(description).is_none(),
                "{description}"
            );
        }
    }

    /// Restores the hook's idle state around a test and keeps tests that drive it apart.
    struct HookTest {
        _serial: MutexGuard<'static, ()>,
    }

    impl HookTest {
        fn start() -> Self {
            let serial = lock(&HOOK_TEST_LOCK);
            let test = Self { _serial: serial };
            test.reset();
            test
        }

        fn reset(&self) {
            OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
            OVERLAY_TEXT_EDITING.store(false, Ordering::SeqCst);
            OVERLAY_IME_COMPOSING.store(false, Ordering::SeqCst);
            OVERLAY_HWND.store(0, Ordering::SeqCst);
            TARGET_VK.store(0, Ordering::SeqCst);
            TARGET_MODS.store(0, Ordering::SeqCst);
            SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);
            HELD_KEY.store(0, Ordering::SeqCst);
            for keys in &CLAIMED_KEYS {
                keys.store(0, Ordering::SeqCst);
            }
            OVERLAY_OPENED_OVER.store(0, Ordering::SeqCst);
            WINDOWS_PANEL.store(false, Ordering::SeqCst);
            RECORDING_WINDOW.store(0, Ordering::SeqCst);
            RECORDED_KEY.store(0, Ordering::SeqCst);
            HOOK_STATE.clear_poison();
            *hook_state() = None;
            crate::tray::capture_finished();
        }

        /// The hook state of a running listener: its capture events go to the receiver.
        fn listen(&self) -> std::sync::mpsc::Receiver<Instant> {
            let (events, received) = sync_channel(1);
            *hook_state() = Some(HookState {
                event_tx: events,
                _config: HotkeyConfig::fallback(),
            });
            received
        }

        /// The editor opens as `window` and is in front.
        fn open_editor(&self, window: &TestWindow) {
            overlay_opened(window.0, window.0);
        }

        /// What the hook answers for one key message with the given modifiers held while the
        /// editor, if it is open, is in front.
        fn send(&self, vk: u32, message: u32, mods: u32) -> LRESULT {
            let overlay = HWND(OVERLAY_HWND.load(Ordering::SeqCst) as *mut _);
            self.send_from(vk, message, mods, overlay)
        }

        /// The same with `foreground` in front.
        fn send_from(&self, vk: u32, message: u32, mods: u32, foreground: HWND) -> LRESULT {
            let kb = create_test_kbdllhookstruct(vk);
            unsafe {
                process_keyboard_hook(
                    0,
                    WPARAM(message as usize),
                    LPARAM(&kb as *const _ as isize),
                    mods,
                    foreground,
                )
            }
        }

        /// Presses and releases a key; whether the hook took it. Press and release always go
        /// the same way.
        fn taken(&self, vk: u32, mods: u32) -> bool {
            let down = self.send(vk, WM_KEYDOWN, mods);
            assert_eq!(self.send(vk, WM_KEYUP, mods), down, "vk {vk:#x}");
            down == LRESULT(1)
        }
    }

    impl Drop for HookTest {
        fn drop(&mut self) {
            self.reset();
        }
    }

    const ENTER: u32 = 0x0D;
    const ESCAPE: u32 = 0x1B;
    const LEFT: u32 = 0x25;
    const S: u32 = 0x53;
    const U: u32 = 0x55;
    const Z: u32 = 0x5A;
    const F9: u32 = 0x78;

    /// A message-only window that receives what the hook posts.
    struct TestWindow(HWND);

    impl TestWindow {
        fn new() -> Self {
            Self(
                unsafe {
                    CreateWindowExW(
                        Default::default(),
                        windows::core::w!("STATIC"),
                        windows::core::w!(""),
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        None,
                        HINSTANCE::default(),
                        None,
                    )
                }
                .expect("message-only window"),
            )
        }

        /// The next queued `message` for this window, taken off the queue.
        fn take(&self, message: u32) -> Option<MSG> {
            take_message(self.0, message)
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    /// The next queued `message` of this thread (for `window` or, with a null window, posted
    /// without one), taken off the queue.
    fn take_message(window: HWND, message: u32) -> Option<MSG> {
        let mut msg = MSG::default();
        unsafe { PeekMessageW(&mut msg, window, message, message, PM_REMOVE) }
            .as_bool()
            .then_some(msg)
    }

    #[test]
    fn calls_that_are_not_key_events_pass_through() {
        let hook = HookTest::start();
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(MOD_NOREPEAT.0, Ordering::SeqCst);
        let kb = create_test_kbdllhookstruct(F9);
        let lparam = LPARAM(&kb as *const _ as isize);
        let down = WPARAM(WM_KEYDOWN as usize);
        // A negative code means "do not process"; a null pointer has no key to read.
        assert_ne!(
            unsafe { process_keyboard_hook(-1, down, lparam, 0, HWND::default()) },
            LRESULT(1)
        );
        assert_ne!(
            unsafe { process_keyboard_hook(0, down, LPARAM(0), 0, HWND::default()) },
            LRESULT(1)
        );
        assert_ne!(
            unsafe { low_level_keyboard_proc(-1, down, lparam) },
            LRESULT(1)
        );
        assert_ne!(
            unsafe { low_level_keyboard_proc(0, down, LPARAM(0)) },
            LRESULT(1)
        );
        // Other messages (characters, timers) are neither press nor release.
        assert_ne!(hook.send(F9, 0x0102, 0), LRESULT(1));
        assert!(!SNAPSHOT_HANDLED.load(Ordering::SeqCst));
    }

    #[test]
    fn escape_cancels_a_pending_capture_and_stays_swallowed() {
        let hook = HookTest::start();
        while take_message(HWND::default(), crate::tray::WM_CANCEL_CAPTURE).is_some() {}
        crate::tray::queue_capture(Instant::now());
        assert!(
            crate::tray::capture_pending(),
            "a capture waits for its overlay"
        );

        assert_eq!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
        assert!(
            take_message(HWND::default(), crate::tray::WM_CANCEL_CAPTURE).is_some(),
            "the tray is asked to cancel the capture"
        );
        assert_eq!(
            hook.send(ESCAPE, WM_KEYUP, 0),
            LRESULT(1),
            "the release is swallowed too"
        );
        assert!(
            take_message(HWND::default(), crate::tray::WM_CANCEL_CAPTURE).is_none(),
            "only the press cancels"
        );
        assert_ne!(
            hook.send(0x41, WM_KEYDOWN, 0),
            LRESULT(1),
            "other keys are not affected"
        );

        crate::tray::capture_finished();
        assert_ne!(
            hook.send(ESCAPE, WM_KEYDOWN, 0),
            LRESULT(1),
            "no capture, no claim on Esc"
        );
    }

    #[test]
    fn esc_with_ctrl_alt_or_win_stays_with_windows() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        let modified = [
            MOD_CONTROL.0 | MOD_SHIFT.0,
            MOD_CONTROL.0,
            MOD_ALT.0,
            MOD_WIN.0,
        ];

        hook.open_editor(&window);
        assert!(
            hook.taken(ESCAPE, MOD_SHIFT.0),
            "Shift alone keeps Esc with the editor"
        );
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_some());
        for mods in modified {
            assert_ne!(hook.send(ESCAPE, WM_KEYDOWN, mods), LRESULT(1), "{mods:#x}");
            // The modifiers are often released first.
            assert_ne!(hook.send(ESCAPE, WM_KEYUP, 0), LRESULT(1), "{mods:#x}");
        }
        assert!(
            window.take(WM_OVERLAY_KEYDOWN).is_none(),
            "the editor sees no Esc"
        );
        OVERLAY_ACTIVE.store(false, Ordering::SeqCst);

        crate::tray::queue_capture(Instant::now());
        assert!(crate::tray::capture_pending());
        while take_message(HWND::default(), crate::tray::WM_CANCEL_CAPTURE).is_some() {}
        for mods in modified {
            assert!(!hook.taken(ESCAPE, mods), "{mods:#x}");
        }
        assert!(
            take_message(HWND::default(), crate::tray::WM_CANCEL_CAPTURE).is_none(),
            "the waiting capture is not cancelled"
        );
    }

    #[test]
    fn the_release_of_esc_goes_where_its_press_went() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        let below = TestWindow::new();
        hook.open_editor(&window);
        assert_eq!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
        // This Esc closed the editor. Held on, it must not close a dialog in the window below.
        OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
        let send_below = |message| hook.send_from(ESCAPE, message, 0, below.0);
        assert_eq!(send_below(WM_KEYDOWN), LRESULT(1));
        assert_eq!(send_below(WM_KEYUP), LRESULT(1));
        assert_ne!(
            send_below(WM_KEYUP),
            LRESULT(1),
            "only one release belongs to the press"
        );
        assert_ne!(
            send_below(WM_KEYDOWN),
            LRESULT(1),
            "the next press is not the editor's"
        );
        assert_ne!(send_below(WM_KEYUP), LRESULT(1));

        // In a text box Esc goes to the window itself. Held on after it closed the box, it is
        // not a new press that would close the editor as well.
        while window.take(WM_OVERLAY_KEYDOWN).is_some() {}
        hook.open_editor(&window);
        set_overlay_text_editing(true);
        assert_ne!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
        set_overlay_text_editing(false);
        assert_ne!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
        assert_ne!(hook.send(ESCAPE, WM_KEYUP, 0), LRESULT(1));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());
    }

    #[test]
    fn a_shortcut_released_in_the_editor_works_on_the_next_press() {
        let hook = HookTest::start();
        let received = hook.listen();
        let window = TestWindow::new();
        // Ctrl+Shift+S is also the editor's Save as.
        let mods = MOD_CONTROL.0 | MOD_SHIFT.0;
        TARGET_VK.store(S, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);

        assert_eq!(hook.send(S, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_ok(), "the first press captures");
        hook.open_editor(&window);
        // Still held, also with Shift released first, it is not the editor's Save.
        for held in [mods, MOD_CONTROL.0] {
            assert_eq!(hook.send(S, WM_KEYDOWN, held), LRESULT(1));
        }
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());
        assert_eq!(
            hook.send(S, WM_KEYUP, mods),
            LRESULT(1),
            "the release arrives when the editor is already open"
        );

        // Inside the editor the same keys are its own command.
        assert_eq!(hook.send(S, WM_KEYDOWN, mods), LRESULT(1));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_some());
        assert_eq!(hook.send(S, WM_KEYUP, mods), LRESULT(1));
        assert!(received.try_recv().is_err());

        OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
        assert_eq!(hook.send(S, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_ok(), "the next press captures again");
    }

    #[test]
    fn overlay_commands_are_posted_to_the_overlay_window() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        hook.open_editor(&window);

        assert_eq!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
        let escape = window
            .take(WM_OVERLAY_KEYDOWN)
            .expect("Esc reaches the editor");
        assert_eq!((escape.wParam.0, escape.lParam.0), (ESCAPE as usize, 0));
        assert_eq!(hook.send(ESCAPE, WM_KEYUP, 0), LRESULT(1));
        assert!(
            window.take(WM_OVERLAY_KEYDOWN).is_none(),
            "a release is not a command"
        );

        // Ctrl+Z (undo) carries the modifiers, the plain key a tool shortcut.
        assert_eq!(hook.send(0x5A, WM_KEYDOWN, MOD_CONTROL.0), LRESULT(1));
        let undo = window
            .take(WM_OVERLAY_KEYDOWN)
            .expect("Ctrl+Z reaches the editor");
        assert_eq!((undo.wParam.0, undo.lParam.0 as u32), (0x5A, MOD_CONTROL.0));
        assert_eq!(hook.send(0x52, WM_KEYDOWN, 0), LRESULT(1));
        assert_eq!(
            window
                .take(WM_OVERLAY_KEYDOWN)
                .expect("R reaches the editor")
                .wParam
                .0,
            0x52
        );
        assert_eq!(hook.send(0x52, WM_KEYUP, 0), LRESULT(1));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());

        // While text is typed only Ctrl shortcuts are taken; characters and editing keys go to
        // the focused window, where the emoji panel or the clipboard history can use them.
        set_overlay_text_editing(true);
        assert!(is_overlay_text_editing());
        for vk in [0x52, 0x08, ENTER, ESCAPE, LEFT] {
            assert!(!hook.taken(vk, 0), "vk {vk:#x}");
        }
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());
        assert!(hook.taken(Z, MOD_CONTROL.0));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_some());
    }

    #[test]
    fn keys_pressed_in_another_window_stay_there() {
        let hook = HookTest::start();
        let editor = TestWindow::new();
        let search = TestWindow::new();
        hook.open_editor(&editor);
        // Start search or a program that came to the front over the open editor.
        for (vk, mods) in [
            (0x52, 0),
            (ENTER, 0),
            (LEFT, 0),
            (ESCAPE, 0),
            (S, MOD_CONTROL.0),
        ] {
            for message in [WM_KEYDOWN, WM_KEYUP] {
                for front in [search.0, HWND::default()] {
                    assert_ne!(
                        hook.send_from(vk, message, mods, front),
                        LRESULT(1),
                        "vk {vk:#x}"
                    );
                }
            }
        }
        assert!(editor.take(WM_OVERLAY_KEYDOWN).is_none());
        assert!(
            hook.taken(0x52, 0),
            "back in front, the editor has its keys"
        );
        assert!(editor.take(WM_OVERLAY_KEYDOWN).is_some());
    }

    #[test]
    fn shortcuts_work_when_windows_keeps_the_editor_in_the_background() {
        let hook = HookTest::start();
        let editor = TestWindow::new();
        let program = TestWindow::new();
        let other = TestWindow::new();
        let press = |front: &TestWindow| {
            let taken = hook.send_from(0x52, WM_KEYDOWN, 0, front.0) == LRESULT(1);
            hook.send_from(0x52, WM_KEYUP, 0, front.0);
            taken
        };
        overlay_opened(editor.0, program.0);
        assert!(press(&program), "the editor opened over this program");
        // Once the user has been elsewhere, that program gets its keys again.
        assert!(!press(&other));
        assert!(!press(&program));
        assert!(press(&editor));

        overlay_opened(editor.0, program.0);
        overlay_activated();
        assert!(!press(&program), "the editor had been in front");
    }

    #[test]
    fn a_panel_opened_with_the_windows_key_gets_the_plain_keys() {
        const V: u32 = 0x56;
        let hook = HookTest::start();
        let editor = TestWindow::new();
        hook.open_editor(&editor);
        // Win+V opens the clipboard history over the editor.
        assert!(!hook.taken(V, MOD_WIN.0));
        for vk in [LEFT, ENTER, ESCAPE] {
            assert!(!hook.taken(vk, 0), "vk {vk:#x}");
        }
        assert!(hook.taken(Z, MOD_CONTROL.0), "Ctrl shortcuts stay");
        while editor.take(WM_OVERLAY_KEYDOWN).is_some() {}

        // A key that arrived at the editor itself shows that no panel took it.
        windows_panel_closed();
        assert!(hook.taken(ENTER, 0));
        assert!(editor.take(WM_OVERLAY_KEYDOWN).is_some());

        // The same combination in another window says nothing about the editor.
        let program = TestWindow::new();
        hook.send_from(V, WM_KEYDOWN, MOD_WIN.0, program.0);
        hook.send_from(V, WM_KEYUP, MOD_WIN.0, program.0);
        assert!(hook.taken(ENTER, 0));
    }

    #[test]
    fn a_held_key_runs_its_command_once_unless_it_moves_or_edits() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        hook.open_editor(&window);
        let ctrl = MOD_CONTROL.0;
        let posted = |vk: u32, mods: u32| {
            for _ in 0..3 {
                assert_eq!(hook.send(vk, WM_KEYDOWN, mods), LRESULT(1), "vk {vk:#x}");
            }
            assert_eq!(hook.send(vk, WM_KEYUP, mods), LRESULT(1), "vk {vk:#x}");
            std::iter::from_fn(|| window.take(WM_OVERLAY_KEYDOWN)).count()
        };
        for (vk, mods) in [(ENTER, 0), (ESCAPE, 0), (U, ctrl), (S, ctrl), (0x54, ctrl)] {
            assert_eq!(posted(vk, mods), 1, "vk {vk:#x}");
            assert_eq!(posted(vk, mods), 1, "vk {vk:#x} pressed again");
        }
        for (vk, mods) in [(LEFT, 0), (0x08, 0), (0x2E, 0), (Z, ctrl), (0x59, ctrl)] {
            assert_eq!(posted(vk, mods), 3, "vk {vk:#x}");
        }

        // The user goes to another window with the key still down.
        assert_eq!(hook.send(LEFT, WM_KEYDOWN, 0), LRESULT(1));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_some());
        let other = TestWindow::new();
        for message in [WM_KEYDOWN, WM_KEYUP] {
            assert_eq!(hook.send_from(LEFT, message, 0, other.0), LRESULT(1));
        }
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());
    }

    #[test]
    fn a_release_lost_before_the_editor_opened_does_not_cost_a_press() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        // Enter confirmed a UAC prompt, where no hook sees its release.
        HELD_KEY.store(ENTER, Ordering::SeqCst);
        hook.open_editor(&window);
        assert!(hook.taken(ENTER, 0));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_some());
    }

    #[test]
    fn suspended_overlay_input_lets_keys_through() {
        let hook = HookTest::start();
        let window = TestWindow::new();
        hook.open_editor(&window);
        assert!(is_overlay_active());

        assert!(!overlay_input_suspended());
        let outer = OverlayInputSuspension::new();
        let inner = OverlayInputSuspension::new();
        assert!(overlay_input_suspended());
        assert!(!hook.taken(ESCAPE, 0), "a dialog owns the keyboard");
        assert!(!hook.taken(0x52, 0));
        assert!(window.take(WM_OVERLAY_KEYDOWN).is_none());
        drop(inner);
        assert!(
            overlay_input_suspended(),
            "the outer suspension still holds"
        );
        drop(outer);
        assert!(!overlay_input_suspended());
        assert_eq!(hook.send(ESCAPE, WM_KEYDOWN, 0), LRESULT(1));
    }

    #[test]
    fn the_running_shortcut_starts_one_capture_per_key_press() {
        let hook = HookTest::start();
        let received = hook.listen();
        // Alt in the combination keeps the editor-shortcut routing out of the way.
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);

        for (down, up) in [(WM_KEYDOWN, WM_KEYUP), (WM_SYSKEYDOWN, WM_SYSKEYUP)] {
            assert_eq!(
                hook.send(F9, down, mods),
                LRESULT(1),
                "the shortcut never reaches Windows"
            );
            let pressed = received
                .try_recv()
                .expect("the first press starts a capture");
            assert!(pressed.elapsed() < Duration::from_secs(5));
            assert_eq!(
                hook.send(F9, down, mods),
                LRESULT(1),
                "auto-repeat is swallowed"
            );
            assert!(
                received.try_recv().is_err(),
                "a held key starts only one capture"
            );
            assert_eq!(
                hook.send(F9, up, mods),
                LRESULT(1),
                "the release is swallowed"
            );
            assert!(received.try_recv().is_err());
        }
        // Released, so the next press is a new one.
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_ok());
    }

    #[test]
    fn the_running_shortcut_needs_exactly_its_modifiers() {
        let hook = HookTest::start();
        let received = hook.listen();
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);

        for wrong in [0, MOD_CONTROL.0, mods | MOD_SHIFT.0] {
            assert_ne!(
                hook.send(F9, WM_KEYDOWN, wrong),
                LRESULT(1),
                "modifiers {wrong:#x}"
            );
            assert_ne!(
                hook.send(F9, WM_KEYUP, wrong),
                LRESULT(1),
                "modifiers {wrong:#x}"
            );
        }
        assert!(
            received.try_recv().is_err(),
            "no capture without the full shortcut"
        );
        assert!(!SNAPSHOT_HANDLED.load(Ordering::SeqCst));
        assert_ne!(
            hook.send(0x41, WM_KEYDOWN, mods),
            LRESULT(1),
            "another key is not the shortcut"
        );
        // A release whose press was never seen (modifiers matching) is still swallowed.
        assert_eq!(hook.send(F9, WM_KEYUP, mods), LRESULT(1));
    }

    #[test]
    fn a_capture_is_not_started_while_an_overlay_or_dialog_is_open() {
        let hook = HookTest::start();
        let received = hook.listen();
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);

        OVERLAY_ACTIVE.store(true, Ordering::SeqCst);
        assert_eq!(
            hook.send(F9, WM_KEYDOWN, mods),
            LRESULT(1),
            "still swallowed"
        );
        assert!(received.try_recv().is_err(), "the overlay is already open");
        assert_eq!(hook.send(F9, WM_KEYUP, mods), LRESULT(1));
        OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
        let refusal = || take_message(HWND::default(), crate::tray::WM_CAPTURE_REFUSED);
        assert!(refusal().is_none(), "the open editor speaks for itself");

        let suspension = OverlayInputSuspension::new();
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_err(), "a dialog is open");
        assert!(refusal().is_some(), "the tray points out the dialog");
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(refusal().is_none(), "a held key is refused once");
        assert_eq!(hook.send(F9, WM_KEYUP, mods), LRESULT(1));
        drop(suspension);

        // Without a listener (no state) the key is still claimed but nothing is sent.
        *hook_state() = None;
        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn a_capture_is_timed_from_the_key_press() {
        let hook = HookTest::start();
        let received = hook.listen();
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);
        let mut kb = create_test_kbdllhookstruct(F9);
        kb.time = unsafe { GetTickCount() }.wrapping_sub(300);
        let result = unsafe {
            process_keyboard_hook(
                0,
                WPARAM(WM_KEYDOWN as usize),
                LPARAM(&kb as *const _ as isize),
                mods,
                HWND::default(),
            )
        };
        assert_eq!(result, LRESULT(1));
        let pressed = received.try_recv().expect("a capture was started");
        let age = pressed.elapsed();
        assert!(
            age >= Duration::from_millis(300),
            "the press happened {age:?} ago"
        );
    }

    #[test]
    fn a_poisoned_delivery_state_does_not_silence_the_shortcut() {
        let hook = HookTest::start();
        let received = hook.listen();
        let mods = MOD_CONTROL.0 | MOD_ALT.0;
        TARGET_VK.store(F9, Ordering::SeqCst);
        TARGET_MODS.store(mods | MOD_NOREPEAT.0, Ordering::SeqCst);
        // Some other thread panics while it holds the state.
        poison(&HOOK_STATE);
        assert!(HOOK_STATE.lock().is_err());

        assert_eq!(hook.send(F9, WM_KEYDOWN, mods), LRESULT(1));
        assert!(
            received.try_recv().is_ok(),
            "the capture still starts after the panic"
        );
    }

    #[test]
    fn trigger_times_look_back_at_most_five_seconds() {
        let tick = unsafe { GetTickCount() };
        let recent = trigger_instant(tick.wrapping_sub(250));
        assert!(recent.elapsed() >= Duration::from_millis(250));
        assert!(recent.elapsed() < Duration::from_secs(5));
        let stale = trigger_instant(tick.wrapping_sub(60_000));
        assert!(stale.elapsed() >= Duration::from_secs(5));
        assert!(stale.elapsed() < Duration::from_secs(10));
        let now = trigger_instant(unsafe { GetTickCount() });
        assert!(now.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn modifier_bits_follow_the_held_keys() {
        let held = |keys: &'static [VIRTUAL_KEY]| move |key: VIRTUAL_KEY| keys.contains(&key);
        assert_eq!(modifiers_from(held(&[])), 0);
        assert_eq!(modifiers_from(held(&[VK_CONTROL])), MOD_CONTROL.0);
        assert_eq!(modifiers_from(held(&[VK_SHIFT])), MOD_SHIFT.0);
        assert_eq!(modifiers_from(held(&[VK_MENU])), MOD_ALT.0);
        assert_eq!(modifiers_from(held(&[VK_LWIN])), MOD_WIN.0);
        assert_eq!(modifiers_from(held(&[VK_RWIN])), MOD_WIN.0);
        assert_eq!(modifiers_from(held(&[VK_LWIN, VK_RWIN])), MOD_WIN.0);
        assert_eq!(
            modifiers_from(held(&[VK_CONTROL, VK_SHIFT, VK_MENU, VK_RWIN])),
            MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_ALT.0 | MOD_WIN.0
        );
        assert_eq!(
            modifiers_from(held(&[VIRTUAL_KEY(0x41)])),
            0,
            "letters are not modifiers"
        );
        let live = get_current_modifiers();
        assert_eq!(
            live & !(MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_ALT.0 | MOD_WIN.0),
            0
        );
    }

    #[test]
    fn message_modifiers_are_those_of_the_message() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState};
        // The state belongs to this thread; the real keyboard is not touched.
        let mut before = [0u8; 256];
        unsafe { GetKeyboardState(&mut before) }.expect("the thread's key state");
        let mut held = [0u8; 256];
        held[VK_SHIFT.0 as usize] = 0x80;
        unsafe { SetKeyboardState(&held) }.expect("a key state for this thread");
        let modifiers = message_modifiers();
        unsafe { SetKeyboardState(&before) }.expect("the previous key state");
        assert_eq!(modifiers, MOD_SHIFT.0);
    }

    #[test]
    fn printscreen_and_modifier_combinations_parse_to_their_key_codes() {
        let default = HotkeyConfig::from_str("PrintScreen").unwrap();
        assert_eq!(default, HotkeyConfig::default());
        assert_eq!(HotkeyConfig::from_str("  prtsc ").unwrap(), default);
        assert_eq!(HotkeyConfig::from_str("PRTSC").unwrap(), default);

        let all = HotkeyConfig::from_str("Alt+Shift+Win+Ctrl+A").unwrap();
        assert_eq!(all.vk, 0x41);
        assert_eq!(
            all.modifiers,
            MOD_ALT.0 | MOD_SHIFT.0 | MOD_WIN.0 | MOD_CONTROL.0 | MOD_NOREPEAT.0
        );
        assert_eq!(all.description, "Alt+Shift+Win+Ctrl+A");

        let spaced = HotkeyConfig::from_str(" control + windows + 7 ").unwrap();
        assert_eq!(spaced.vk, 0x37);
        assert_eq!(spaced.modifiers, MOD_CONTROL.0 | MOD_WIN.0 | MOD_NOREPEAT.0);
        assert_eq!(
            spaced.description, " control + windows + 7 ",
            "kept as typed"
        );

        let function = HotkeyConfig::from_str("ctrl+f1").unwrap();
        assert_eq!(
            (function.vk, function.modifiers),
            (0x70, MOD_CONTROL.0 | MOD_NOREPEAT.0)
        );
        assert_eq!(HotkeyConfig::from_str("Ctrl+F24").unwrap().vk, 0x87);
        assert_eq!(
            HotkeyConfig::from_str("Ctrl+F").unwrap().vk,
            0x46,
            "the letter F"
        );

        let snapshot = HotkeyConfig::from_str("Ctrl+PrintScreen").unwrap();
        assert_eq!(snapshot.vk, VK_SNAPSHOT.0 as u32);
        assert_eq!(snapshot.modifiers, MOD_CONTROL.0 | MOD_NOREPEAT.0);
        let after = HotkeyConfig::from_str("PrintScreen+Shift").unwrap();
        assert_eq!(
            after.modifiers,
            MOD_SHIFT.0 | MOD_NOREPEAT.0,
            "modifiers may follow the key"
        );
    }

    #[test]
    fn malformed_shortcuts_are_refused() {
        for text in [
            "",
            "Ctrl",
            "Ctrl+",
            "+A",
            "Ctrl+Shift",
            "Ctrl+Ctrl+A",
            "Shift+Shift+A",
            "Alt+Alt+A",
            "Win+Windows+A",
            "A",
            "Ctrl+AB",
            "Ctrl+-",
            "Ctrl+F0",
            "Ctrl+F25",
            "Ctrl+Fx",
            "Ctrl+Delete",
            "Ctrl+A+B",
            "Ctrl+A+Shift+B",
            "F5",
        ] {
            assert_eq!(HotkeyConfig::from_str(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_stored_shortcut_must_match_its_description() {
        assert!(HotkeyConfig::default().is_valid());
        let fallback = HotkeyConfig::fallback();
        assert_eq!(
            fallback,
            HotkeyConfig::from_str("Ctrl+Shift+S").unwrap(),
            "the fallback is the shortcut it describes"
        );
        assert!(fallback.is_valid());

        let without_repeat_flag = HotkeyConfig {
            modifiers: MOD_CONTROL.0 | MOD_SHIFT.0,
            ..fallback.clone()
        };
        assert!(
            without_repeat_flag.is_valid(),
            "the no-repeat flag is implied"
        );
        for broken in [
            HotkeyConfig {
                vk: 0x41,
                ..fallback.clone()
            },
            HotkeyConfig {
                modifiers: MOD_CONTROL.0 | MOD_NOREPEAT.0,
                ..fallback.clone()
            },
            HotkeyConfig {
                description: "Ctrl+Shift".into(),
                ..fallback.clone()
            },
            HotkeyConfig {
                description: "Ctrl+Shift+T".into(),
                ..fallback.clone()
            },
        ] {
            assert!(!broken.is_valid(), "{broken:?}");
        }
    }

    #[test]
    fn saving_settings_registers_a_shortcut_that_is_not_running() {
        let saved = HotkeyConfig::from_str("Ctrl+Alt+F9").unwrap();
        let other = HotkeyConfig::from_str("Ctrl+Shift+K").unwrap();
        let fallback = HotkeyConfig::fallback();

        // Unchanged in Settings, but taken at startup: nothing or the fallback runs.
        assert!(needs_registration(&saved, &saved, None, true));
        assert!(needs_registration(&saved, &saved, Some(&fallback), true));
        // The same settings applied after a capture do not ask again.
        assert!(!needs_registration(&saved, &saved, None, false));
        assert!(!needs_registration(&saved, &saved, Some(&fallback), false));

        // A changed shortcut is registered however it got there, unless it already runs.
        for by_user in [true, false] {
            assert!(needs_registration(&other, &saved, Some(&other), by_user));
            assert!(needs_registration(&other, &saved, None, by_user));
            assert!(!needs_registration(&other, &saved, Some(&saved), by_user));
            assert!(!needs_registration(&saved, &saved, Some(&saved), by_user));
        }

        request_registration();
        assert!(take_registration_request());
        assert!(!take_registration_request(), "one save, one retry");
    }

    #[test]
    fn the_startup_check_accepts_a_taken_shortcut_but_no_other_failure() {
        use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
        let failure = |code: u32| {
            let code = windows::core::HRESULT::from_win32(code);
            ListenerError::from_registration(
                "Ctrl+Alt+F9",
                &windows::core::Error::from_hresult(code),
            )
        };
        let taken = failure(ERROR_HOTKEY_ALREADY_REGISTERED.0);
        assert!(matches!(taken, ListenerError::Taken(_)));
        assert!(taken.to_string().contains("Ctrl+Alt+F9"), "{taken}");
        assert_eq!(taken.tolerate_taken(), Ok(()));

        let refused = failure(ERROR_ACCESS_DENIED.0);
        assert!(refused.to_string().contains("Ctrl+Alt+F9"), "{refused}");
        assert!(matches!(
            refused.tolerate_taken(),
            Err(ListenerError::Failed(_))
        ));
        let hook = ListenerError::Failed("no keyboard hook".into());
        assert!(hook.tolerate_taken().is_err());
    }

    #[test]
    fn the_shortcut_is_read_from_the_stored_settings() {
        let sandbox = Sandbox::new("hotkey_load");
        assert_eq!(
            HotkeyConfig::load().unwrap(),
            HotkeyConfig::default(),
            "a new installation uses PrintScreen"
        );
        let hotkey = HotkeyConfig::from_str("Ctrl+Alt+F9").unwrap();
        crate::settings::Settings {
            hotkey: hotkey.clone(),
            ..crate::settings::Settings::default()
        }
        .save()
        .expect("save");
        assert_eq!(HotkeyConfig::load().unwrap(), hotkey);

        assert_eq!(settings_path(), Some(sandbox.settings_file()));
        sandbox.remove_appdata();
        assert_eq!(settings_path(), None);
    }

    /// Whether `reg.exe` reports the Snipping Tool value as 0, read separately from the
    /// code under test.
    fn reg_exe_reports_snipping_tool_disabled() -> bool {
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Control Panel\Keyboard",
                "/v",
                "PrintScreenKeyForSnippingEnabled",
            ])
            .output()
            .expect("run reg.exe");
        let text = String::from_utf8_lossy(&output.stdout);
        text.contains("REG_DWORD") && text.contains("0x0")
    }

    #[test]
    fn the_snipping_tool_state_is_read_from_the_user_registry() {
        assert_eq!(
            is_windows_snipping_tool_disabled(),
            reg_exe_reports_snipping_tool_disabled()
        );
    }
}
