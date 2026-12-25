//! The parts of the shortcut that need the live desktop: the user's registry, the
//! low-level keyboard hook installed for an overlay session, and the listener thread
//! with its `RegisterHotKey` message loop. What the hook does with a keystroke, and how
//! shortcuts are parsed and matched, is decided in the parent module.
use super::{
    HOOK_STATE, HOTKEY_ID, HookState, HotkeyConfig, ListenerError, OVERLAY_ACTIVE, OVERLAY_HWND,
    OVERLAY_IME_COMPOSING, OVERLAY_LOCAL_HOOK, OVERLAY_TEXT_EDITING, RECORDED_KEY,
    SNAPSHOT_HANDLED, TARGET_MODS, TARGET_VK, forget_held_keys, listener_started, listener_stopped,
    low_level_keyboard_proc, overlay_opened, set_recording_window, trigger_capture,
    trigger_instant,
};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, HHOOK, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY, WM_QUIT,
};

/// Asks the listener thread to install its keyboard hook again.
const WM_RENEW_HOOK: u32 = WM_APP + 140;
/// The thread of the running listener, 0 for none.
static LISTENER_THREAD: AtomicU32 = AtomicU32::new(0);
/// The hook that only serves shortcut recording, 0 for none.
static RECORDING_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Switches the Windows option that opens the Snipping Tool with PrintScreen:
/// HKCU\Control Panel\Keyboard -> PrintScreenKeyForSnippingEnabled (REG_DWORD, 1 = on).
pub fn set_windows_print_screen_option(enabled: bool) -> windows::core::Result<()> {
    use windows::Win32::System::Registry::*;
    let value = u32::from(enabled);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Control Panel\\Keyboard"),
            windows::core::w!("PrintScreenKeyForSnippingEnabled"),
            REG_DWORD.0,
            Some((&value as *const u32).cast()),
            4,
        )
        .ok()
    }
}

/// Installs the low-level keyboard hook on the calling thread, which has to pump messages.
fn install_hook() -> windows::core::Result<HHOOK> {
    unsafe {
        let instance =
            GetModuleHandleW(None).map_or_else(|_| HINSTANCE::default(), HINSTANCE::from);
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), instance, 0)
    }
}

/// Renews the listener's keyboard hook (see [`super::hook_needs_renewal`]) and tries again to
/// register a PrintScreen shortcut that Windows held.
pub fn refresh_listener() {
    let thread = LISTENER_THREAD.load(Ordering::SeqCst);
    if thread != 0
        && let Err(error) =
            unsafe { PostThreadMessageW(thread, WM_RENEW_HOOK, WPARAM(0), LPARAM(0)) }
    {
        crate::diagnostics::record("hotkey", &error.to_string());
    }
}

/// Starts recording a shortcut in `window`. Only a hook sees PrintScreen and the shortcuts of other
/// programs; when neither the listener nor the editor has one, it is installed until
/// [`finish_recording`].
pub fn start_recording(window: HWND) {
    RECORDED_KEY.store(0, Ordering::SeqCst);
    let hooked = super::hook_state().is_some()
        || OVERLAY_LOCAL_HOOK.load(Ordering::SeqCst) != 0
        || RECORDING_HOOK.load(Ordering::SeqCst) != 0;
    if !hooked {
        match install_hook() {
            Ok(hook) => RECORDING_HOOK.store(hook.0 as isize, Ordering::SeqCst),
            // Plain key messages still record what no other program takes.
            Err(error) => crate::diagnostics::record("hotkey", &error.to_string()),
        }
    }
    set_recording_window(Some(window));
}

/// Ends recording for good, when the window that records goes away.
pub fn finish_recording() {
    set_recording_window(None);
    RECORDED_KEY.store(0, Ordering::SeqCst);
    let hook = RECORDING_HOOK.swap(0, Ordering::SeqCst);
    if hook != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(hook as *mut _));
        }
    }
}

/// Registers the active overlay window handle and marks the overlay as active.
/// If no global low-level hook is currently running, installs a temporary hook
/// for the duration of the overlay session.
pub fn register_overlay(hwnd: HWND) -> windows::core::Result<()> {
    overlay_opened(hwnd, unsafe { GetForegroundWindow() });

    let has_hook = HOOK_STATE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .is_some();

    if !has_hook {
        let hook = match install_hook() {
            Ok(hook) => hook,
            Err(error) => {
                unregister_overlay();
                return Err(error);
            }
        };
        OVERLAY_LOCAL_HOOK.store(hook.0 as isize, Ordering::SeqCst);
    }
    Ok(())
}

/// Unregisters the overlay window and tears down any temporary overlay hook.
pub fn unregister_overlay() {
    OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
    OVERLAY_TEXT_EDITING.store(false, Ordering::SeqCst);
    OVERLAY_IME_COMPOSING.store(false, Ordering::SeqCst);
    OVERLAY_HWND.store(0, Ordering::SeqCst);

    let prev_hook = OVERLAY_LOCAL_HOOK.swap(0, Ordering::SeqCst);
    if prev_hook != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(prev_hook as *mut _));
        }
    }
}

/// Active hotkey handle with thread cleanup and hook removal on Drop.
struct ListenerResources(HHOOK);

impl ListenerResources {
    /// Puts the new hook `installed` in place of the old one, which Windows may have dropped.
    /// Without a new one the old one stays, which can have missed the release of a key as well.
    fn renew(&mut self, installed: windows::core::Result<HHOOK>) {
        match installed {
            Ok(hook) => {
                let old = std::mem::replace(&mut self.0, hook);
                let _ = unsafe { UnhookWindowsHookEx(old) };
            }
            Err(error) => crate::diagnostics::record("hotkey", &error.to_string()),
        }
        forget_held_keys();
    }
}

impl Drop for ListenerResources {
    fn drop(&mut self) {
        LISTENER_THREAD.store(0, Ordering::SeqCst);
        listener_stopped();
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
            let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
        }
        TARGET_VK.store(0, Ordering::SeqCst);
        TARGET_MODS.store(0, Ordering::SeqCst);
        SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);
        *HOOK_STATE
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = None;
    }
}

struct StopSignal(isize);
impl Drop for StopSignal {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(
                self.0 as *mut _,
            ));
        }
    }
}

pub struct HotkeyHandle {
    stop: std::sync::Arc<StopSignal>,
    thread_id: u32,
    join_handle: Option<JoinHandle<()>>,
    pub active_description: String,
}

impl Drop for HotkeyHandle {
    fn drop(&mut self) {
        if let Err(error) = unsafe {
            windows::Win32::System::Threading::SetEvent(windows::Win32::Foundation::HANDLE(
                self.stop.0 as *mut _,
            ))
        } {
            crate::diagnostics::record("hotkey shutdown", &error.to_string());
        }
        if self.thread_id != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.join_handle.take()
            && handle.join().is_err()
        {
            crate::diagnostics::record("hotkey", "Keyboard listener terminated unexpectedly.");
        }
    }
}

/// Starts the global hotkey listener on a dedicated Win32 message-loop thread.
/// Returns a Receiver for hotkey trigger events and a HotkeyHandle that unregisters on drop.
pub fn start_hotkey_listener(
    config: HotkeyConfig,
) -> Result<(Receiver<Instant>, HotkeyHandle), ListenerError> {
    let started = listen(config.clone());
    listener_started(config, started.as_ref().err().cloned());
    started
}

/// Registers `requested_config` with the system, as the hook alone does not get keys that are
/// pressed while a window with administrator rights is in front.
fn register(requested_config: &HotkeyConfig) -> windows::core::Result<()> {
    unsafe {
        RegisterHotKey(
            HWND::default(),
            HOTKEY_ID,
            HOT_KEY_MODIFIERS(requested_config.modifiers),
            requested_config.vk,
        )
    }
}

fn listen(
    requested_config: HotkeyConfig,
) -> Result<(Receiver<Instant>, HotkeyHandle), ListenerError> {
    let (event_tx, event_rx) = sync_channel::<Instant>(1);
    let (ready_tx, ready_rx) = channel::<Result<(u32, String), ListenerError>>();

    let event = unsafe { windows::Win32::System::Threading::CreateEventW(None, true, false, None) }
        .map_err(|error| ListenerError::Failed(error.to_string()))?;
    let stop = std::sync::Arc::new(StopSignal(event.0 as isize));
    let listener_stop = stop.clone();
    let join_handle = thread::spawn(move || {
        let thread_id = unsafe { GetCurrentThreadId() };

        // Force creation of message queue for this thread
        let mut msg = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
        }

        let is_snapshot = requested_config.vk == VK_SNAPSHOT.0 as u32;

        // Populate delivery state before installing the hook so no callback can
        // ever run without it, and fail startup loudly on a poisoned state lock
        // instead of continuing with a shortcut that swallows keys silently.
        {
            let mut guard = match HOOK_STATE.lock() {
                Ok(guard) => guard,
                Err(_) => {
                    let _ = ready_tx.send(Err(ListenerError::Failed(
                        crate::i18n::t(
                            "Keyboard hook state could not be initialized: state lock poisoned.",
                        )
                        .to_string(),
                    )));
                    return;
                }
            };
            *guard = Some(HookState {
                event_tx: event_tx.clone(),
                _config: requested_config.clone(),
            });
        }

        // Set target VK and modifiers for low-level hook
        TARGET_VK.store(requested_config.vk, Ordering::SeqCst);
        TARGET_MODS.store(requested_config.modifiers, Ordering::SeqCst);
        SNAPSHOT_HANDLED.store(false, Ordering::SeqCst);

        let hook = match install_hook() {
            Ok(hook) => hook,
            Err(error) => {
                TARGET_VK.store(0, Ordering::SeqCst);
                TARGET_MODS.store(0, Ordering::SeqCst);
                *HOOK_STATE
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = None;
                let _ = ready_tx.send(Err(ListenerError::Failed(crate::i18n::tf(
                    "Keyboard hook could not be installed: {}",
                    &[&error],
                ))));
                return;
            }
        };
        let mut resources = ListenerResources(hook);

        let mut registered = match register(&requested_config) {
            Ok(()) => true,
            // The low-level hook is primary for PrintScreen: it intercepts VK_SNAPSHOT and
            // consumes it, so no fallback is needed.
            Err(_) if is_snapshot => {
                crate::diagnostics::record(
                    "hotkey",
                    "Windows or another program holds PrintScreen; the keyboard hook serves it.",
                );
                false
            }
            // For any other key RegisterHotKey is primary.
            Err(error) => {
                let _ = ready_tx.send(Err(ListenerError::from_registration(
                    &requested_config.description,
                    &error,
                )));
                return;
            }
        };

        LISTENER_THREAD.store(thread_id, Ordering::SeqCst);
        let _ = ready_tx.send(Ok((thread_id, requested_config.description.clone())));

        // Wait on shutdown and input together: no polling or detached listener on a lost quit message.
        use windows::Win32::UI::WindowsAndMessaging::{
            MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, QS_ALLINPUT,
        };
        let event = windows::Win32::Foundation::HANDLE(listener_stop.0 as *mut _);
        'messages: loop {
            let result = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[event]),
                    u32::MAX,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            if result == windows::Win32::Foundation::WAIT_OBJECT_0 {
                break;
            }
            if result == windows::Win32::Foundation::WAIT_FAILED {
                crate::diagnostics::record(
                    "hotkey",
                    &windows::core::Error::from_win32().to_string(),
                );
                break;
            }
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    break 'messages;
                }
                if msg.message == WM_HOTKEY {
                    trigger_capture(&event_tx, trigger_instant(msg.time));
                }
                if msg.message == WM_RENEW_HOOK {
                    resources.renew(install_hook());
                    // The option of Windows that held PrintScreen can be off by now.
                    registered = registered || register(&requested_config).is_ok();
                }
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                    windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
                }
            }
        }
    });

    let (thread_id, active_description) = match ready_rx.recv() {
        Ok(Ok(info)) => info,
        Ok(Err(error)) => {
            let _ = join_handle.join();
            return Err(error);
        }
        Err(_) => {
            let _ = join_handle.join();
            return Err(ListenerError::Failed(
                crate::i18n::t("Shortcut thread exited unexpectedly").to_string(),
            ));
        }
    };

    Ok((
        event_rx,
        HotkeyHandle {
            stop,
            thread_id,
            join_handle: Some(join_handle),
            active_description,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::HELD_KEY;
    use crate::settings::test_env::lock;

    #[test]
    fn a_hook_that_cannot_be_renewed_forgets_the_held_keys_too() {
        let _serial = lock(&crate::tray::TEST_STATE);
        // Dropping the resources would stop the listener of another test.
        let mut resources = std::mem::ManuallyDrop::new(ListenerResources(HHOOK::default()));
        HELD_KEY.store(u32::from(VK_SNAPSHOT.0), Ordering::SeqCst);
        SNAPSHOT_HANDLED.store(true, Ordering::SeqCst);
        resources.renew(Err(windows::core::Error::from(
            windows::Win32::Foundation::E_ACCESSDENIED,
        )));
        assert_eq!(HELD_KEY.load(Ordering::SeqCst), 0);
        assert!(!SNAPSHOT_HANDLED.load(Ordering::SeqCst));
    }
}
