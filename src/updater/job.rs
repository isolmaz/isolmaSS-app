use super::*;
use std::sync::MutexGuard;
use std::thread::JoinHandle;
use windows::Win32::System::SystemInformation::GetTickCount64;

/// Milliseconds until an automatic check that failed is repeated: right after sign-in or waking
/// up there is often no network yet.
const RETRY_AFTER: u64 = 15 * 60_000;
/// Milliseconds until the check after a successful one.
const REPEAT_AFTER: u64 = 24 * 60 * 60_000;

pub(super) static CANCELLED: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static AUTOMATIC: AtomicBool = AtomicBool::new(false);
static CHECKING: AtomicBool = AtomicBool::new(false);
static MANUAL_REQUESTED: AtomicBool = AtomicBool::new(false);
static WORKER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static EVENT: Mutex<Option<Event>> = Mutex::new(None);
static READY: Mutex<Option<PathBuf>> = Mutex::new(None);
/// When the next automatic check is due, on the [`uptime`] clock; `None` while they are off.
static NEXT_CHECK: Mutex<Option<u64>> = Mutex::new(None);
/// The update whose notification the user clicked.
static OFFER: Mutex<Option<UpdateInfo>> = Mutex::new(None);
/// The update the user chose to install, until the worker is free to download it.
static REQUESTED: Mutex<Option<UpdateInfo>> = Mutex::new(None);
static PROMPT_OPEN: AtomicBool = AtomicBool::new(false);

pub(super) enum Event {
    /// The flag tells whether the user asked for the check.
    Checked(Result<Option<UpdateInfo>, String>, bool),
    /// Every download follows the user's choice to install.
    Downloaded(Result<PathBuf, DownloadError>),
}

impl Event {
    fn manual(&self) -> bool {
        match self {
            Event::Checked(_, manual) => *manual,
            Event::Downloaded(_) => true,
        }
    }
}

/// Work for the update worker thread.
pub(super) type Work = Box<dyn FnOnce() -> Event + Send>;

/// Locks `mutex`, taking the data back from a thread that panicked while holding it. Every
/// critical section here leaves the state consistent, so a panic elsewhere must not wedge the
/// updater.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

pub(super) fn remove_staged_update(path: &Path) {
    for file in [path.to_path_buf(), path.with_extension("exe.sig")] {
        if let Err(error) = std::fs::remove_file(&file)
            && super::cleanup_failure_matters(&error)
        {
            crate::diagnostics::record("update cleanup", &error.to_string());
        }
    }
}

fn discard_event(event: Event) {
    if let Event::Downloaded(Ok(path)) = event {
        let ready = lock(&READY);
        if ready.as_ref() == Some(&path) {
            return;
        }
        drop(ready);
        remove_staged_update(&path);
    }
}

pub(super) fn start(automatic: bool, checking: bool, work: Work) -> bool {
    if RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        if !automatic {
            let mut pending = lock(&EVENT);
            if let Some(Event::Checked(_, manual)) = pending.as_mut() {
                *manual = true;
                return true;
            }
            if CHECKING.load(Ordering::Acquire) {
                MANUAL_REQUESTED.store(true, Ordering::Release);
                return true;
            }
        }
        return false;
    }
    if let Some(previous) = lock(&WORKER).take() {
        let _ = previous.join();
    }
    CANCELLED.store(false, Ordering::Release);
    AUTOMATIC.store(automatic, Ordering::Release);
    CHECKING.store(checking, Ordering::Release);
    MANUAL_REQUESTED.store(false, Ordering::Release);
    let handle = std::thread::spawn(move || {
        let mut event = work();
        {
            // Publish under the EVENT lock and recheck cancellation there, so a
            // concurrent cancel either discards this result or clears it afterwards.
            let mut pending = lock(&EVENT);
            if checking
                && MANUAL_REQUESTED.swap(false, Ordering::AcqRel)
                && let Event::Checked(_, manual) = &mut event
            {
                *manual = true;
            }
            if CANCELLED.load(Ordering::Acquire) {
                discard_event(event);
            } else {
                if let Event::Checked(result, _) = &event {
                    schedule_next(result.is_ok(), uptime());
                }
                // Never let automatic work displace a pending manual request.
                if event.manual() || !pending.as_ref().is_some_and(Event::manual) {
                    *pending = Some(event);
                }
            }
        }
        CHECKING.store(false, Ordering::Release);
        RUNNING.store(false, Ordering::Release);
        crate::tray::notify_tray_wakeup();
    });
    *lock(&WORKER) = Some(handle);
    true
}

pub fn is_checking() -> bool {
    CHECKING.load(Ordering::Acquire)
}

/// Milliseconds since Windows started. Sleep counts too, so a check that falls due while the
/// computer sleeps runs soon after it wakes up.
pub(super) fn uptime() -> u64 {
    unsafe { GetTickCount64() }
}

/// Switches the automatic schedule on or off at launch. The launch itself runs the first check;
/// the schedule continues from its result.
pub(super) fn schedule_checks(enabled: bool) {
    *lock(&NEXT_CHECK) = enabled.then(|| uptime() + RETRY_AFTER);
}

/// Plans the next automatic check after one that ended `now`, whoever asked for it.
fn schedule_next(succeeded: bool, now: u64) {
    if let Some(next) = lock(&NEXT_CHECK).as_mut() {
        *next = now + if succeeded { REPEAT_AFTER } else { RETRY_AFTER };
    }
}

/// Notes at `now` whether an update that a check found could be announced. One that nobody saw is
/// checked for again as soon as after a failed check.
pub(super) fn announced(shown: bool, now: u64) {
    if !shown {
        schedule_next(false, now);
    }
}

/// The first work of a launch: sweeps leftovers of earlier updates, then runs the automatic
/// check when enabled. Without a check the result is empty, so nothing is offered.
pub(super) fn startup_event(
    check_for_updates: bool,
    sweep: fn(),
    check: fn() -> Result<Option<UpdateInfo>, String>,
) -> Event {
    sweep();
    Event::Checked(if check_for_updates { check() } else { Ok(None) }, false)
}

pub fn configure(previous: &crate::settings::Settings, current: &crate::settings::Settings) {
    if previous.check_updates_automatically != current.check_updates_automatically {
        {
            // Cancel and clear pending automatic results under the same lock the
            // worker publishes with, so nothing stale survives a settings change
            // while pending manual requests are preserved.
            let mut pending = lock(&EVENT);
            if AUTOMATIC.load(Ordering::Acquire)
                && !MANUAL_REQUESTED.load(Ordering::Acquire)
                && !pending.as_ref().is_some_and(Event::manual)
            {
                CANCELLED.store(true, Ordering::Release);
            }
            if pending.as_ref().is_some_and(|event| !event.manual()) {
                *pending = None;
            }
        }
        // Switched on, the first check is due at once.
        *lock(&NEXT_CHECK) = current.check_updates_automatically.then_some(0);
    }
}

pub(super) fn download_failure_status(kind: DownloadFailure) -> &'static str {
    match kind {
        DownloadFailure::Network => crate::i18n::t(
            "The update could not be downloaded. Check your connection and try again.",
        ),
        DownloadFailure::Integrity => crate::i18n::t("Verification failed. Try the update again."),
        DownloadFailure::Storage => crate::i18n::t(
            "The update could not be saved. Check free disk space and folder access, then try again.",
        ),
    }
}

/// Held while the update prompt is open. Windows below it keep ticking from their timers; a
/// result or a due check taken meanwhile would open a second prompt or occupy the worker.
pub(super) struct PromptOpen;

impl PromptOpen {
    pub(super) fn new() -> Self {
        PROMPT_OPEN.store(true, Ordering::Release);
        Self
    }
}

impl Drop for PromptOpen {
    fn drop(&mut self) {
        PROMPT_OPEN.store(false, Ordering::Release);
    }
}

/// Opens the prompt for `update` on the next tick of a window that may show it. The editor
/// does not tick, so the prompt waits until it closes.
pub fn offer(update: UpdateInfo) {
    *lock(&OFFER) = Some(update);
    crate::tray::notify_tray_wakeup();
}

/// Downloads `update` as soon as the worker is free.
pub(super) fn request_download(update: UpdateInfo) {
    *lock(&REQUESTED) = Some(update);
    crate::tray::notify_tray_wakeup();
}

/// What a UI loop tick should do about the updater.
pub(super) enum Step {
    /// The prompt is open or a worker is still running; look again on the next tick.
    Busy,
    /// Ask about this update.
    Offer(UpdateInfo),
    /// Fetch this update.
    Download(UpdateInfo),
    /// Handle the result a finished worker left.
    Event(Event),
    /// Start an automatic check.
    Check,
    /// Nothing happened.
    Idle,
}

pub(super) fn next_step(now: u64) -> Step {
    if PROMPT_OPEN.load(Ordering::Acquire) {
        return Step::Busy;
    }
    if let Some(update) = lock(&OFFER).take() {
        return Step::Offer(update);
    }
    if RUNNING.load(Ordering::Acquire) {
        return Step::Busy;
    }
    if let Some(update) = lock(&REQUESTED).take() {
        return Step::Download(update);
    }
    if let Some(event) = lock(&EVENT).take() {
        return Step::Event(event);
    }
    // A verified installer already waits for the open window to close.
    if lock(&READY).is_none() && lock(&NEXT_CHECK).is_some_and(|due| now >= due) {
        return Step::Check;
    }
    Step::Idle
}

/// Remembers a verified installer for installation, dropping the one it replaces.
pub(super) fn stage_ready(path: PathBuf) {
    let mut ready = lock(&READY);
    let same_path = ready.as_ref() == Some(&path);
    if let Some(old) = ready.replace(path)
        && !same_path
    {
        remove_staged_update(&old);
    }
}

/// The verified installer to run now, when installing is allowed.
pub(super) fn take_ready(install_now: bool) -> Option<PathBuf> {
    if install_now {
        lock(&READY).take()
    } else {
        None
    }
}

/// Whether an automatic check announces `version`: not when the user skipped it, and only once
/// by a portable copy, which cannot update itself and would repeat it at every launch.
pub(super) fn should_announce(
    settings: &crate::settings::Settings,
    version: &str,
    installed: bool,
) -> bool {
    settings.skipped_update_version.as_deref() != Some(version)
        && (installed || settings.announced_update_version.as_deref() != Some(version))
}

pub fn shutdown() {
    {
        let _guard = lock(&EVENT);
        CANCELLED.store(true, Ordering::Release);
    }
    if let Some(worker) = lock(&WORKER).take()
        && worker.join().is_err()
    {
        crate::diagnostics::record("update", "Update worker terminated unexpectedly.");
    }
    if let Some(event) = lock(&EVENT).take() {
        discard_event(event);
    }
    if let Some(path) = lock(&READY).take() {
        remove_staged_update(&path);
    }
}

#[cfg(test)]
pub(super) mod tests;
