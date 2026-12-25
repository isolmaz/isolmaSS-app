use super::*;
use crate::i18n::t;
use crate::settings::Settings;
use crate::updater::tests::Scratch;
use std::sync::{Arc, mpsc};

/// The tests share the updater's process-wide state. Whoever holds the guard has it to
/// themselves and starts from a quiet updater: nothing running, nothing pending.
pub(in crate::updater) fn exclusive() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = lock(&LOCK);
    let worker = lock(&WORKER).take();
    let _ = worker.map(JoinHandle::join);
    for flag in [
        &CANCELLED,
        &RUNNING,
        &AUTOMATIC,
        &CHECKING,
        &MANUAL_REQUESTED,
        &PROMPT_OPEN,
    ] {
        flag.store(false, Ordering::Release);
    }
    *lock(&EVENT) = None;
    *lock(&READY) = None;
    *lock(&NEXT_CHECK) = None;
    *lock(&OFFER) = None;
    *lock(&REQUESTED) = None;
    guard
}

/// Waits for the worker started last to finish.
fn wait_until_idle() {
    let worker = lock(&WORKER).take();
    worker
        .expect("a worker was started")
        .join()
        .expect("the worker finished");
}

/// Work that blocks until the returned sender releases it, then yields `event`.
fn gated(event: impl FnOnce() -> Event + Send + 'static) -> (mpsc::Sender<()>, Work) {
    let (release, wait) = mpsc::channel::<()>();
    let work = move || {
        wait.recv().expect("the worker is released");
        event()
    };
    (release, Box::new(work))
}

fn pending() -> Option<Event> {
    lock(&EVENT).take()
}

fn ready() -> Option<PathBuf> {
    lock(&READY).clone()
}

fn set_pending(event: Event) {
    *lock(&EVENT) = Some(event);
}

fn set_ready(path: &Path) {
    *lock(&READY) = Some(path.to_path_buf());
}

fn next_check() -> Option<u64> {
    *lock(&NEXT_CHECK)
}

fn update(version: &str) -> UpdateInfo {
    UpdateInfo {
        version: version.to_string(),
        download_url: String::new(),
        sha256: String::new(),
        signature_url: String::new(),
        release_url: String::new(),
    }
}

/// A staged installer and its signature in `scratch`.
fn stage(scratch: &Scratch, version: &str) -> PathBuf {
    let path = scratch.join(&format!("isolmass-setup-{version}.exe"));
    std::fs::write(&path, b"installer").expect("write installer");
    std::fs::write(path.with_extension("exe.sig"), b"signature").expect("write signature");
    path
}

fn staged(path: &Path) -> bool {
    path.exists() || path.with_extension("exe.sig").exists()
}

fn nothing() -> Event {
    Event::Checked(Ok(None), false)
}

fn settings(check_updates_automatically: bool) -> Settings {
    Settings {
        check_updates_automatically,
        ..Settings::default()
    }
}

#[test]
fn a_poisoned_lock_hands_its_data_back() {
    let mutex = Arc::new(Mutex::new(5));
    let poisoner = mutex.clone();
    let crashed = std::thread::spawn(move || {
        let _guard = poisoner.lock();
        panic!("the thread dies holding the lock");
    })
    .join();
    assert!(crashed.is_err());
    assert!(mutex.is_poisoned());
    assert_eq!(*lock(&mutex), 5);
}

#[test]
fn an_idle_start_runs_the_work_and_publishes_its_event() {
    let _state = exclusive();
    let (release, work) = gated(nothing);
    assert!(start(true, true, work));
    assert!(RUNNING.load(Ordering::Acquire));
    assert!(AUTOMATIC.load(Ordering::Acquire));
    assert!(is_checking());
    assert!(
        pending().is_none(),
        "nothing is published before the work ends"
    );
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(!is_checking());
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), false))));

    // A handle left over from an earlier run is joined by the next start, which is manual
    // this time.
    *lock(&WORKER) = Some(std::thread::spawn(|| {}));
    assert!(start(
        false,
        false,
        Box::new(|| Event::Checked(Ok(None), true))
    ));
    assert!(!AUTOMATIC.load(Ordering::Acquire));
    assert!(!is_checking(), "a download is not a check");
    wait_until_idle();
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), true))));
}

#[test]
fn automatic_work_is_refused_while_a_worker_runs() {
    let _state = exclusive();
    let (release, work) = gated(nothing);
    assert!(start(true, true, work));
    assert!(!start(true, true, Box::new(nothing)));
    assert!(!MANUAL_REQUESTED.load(Ordering::Acquire));
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), false))));
}

#[test]
fn a_manual_request_during_a_check_is_folded_into_its_result() {
    let _state = exclusive();
    let (release, work) = gated(nothing);
    assert!(start(true, true, work));
    assert!(start(false, true, Box::new(nothing)));
    assert!(MANUAL_REQUESTED.load(Ordering::Acquire));
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(!MANUAL_REQUESTED.load(Ordering::Acquire));
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), true))));
}

#[test]
fn a_manual_request_marks_a_pending_check_result_manual() {
    let _state = exclusive();
    set_pending(nothing());
    RUNNING.store(true, Ordering::Release);
    assert!(start(false, true, Box::new(nothing)));
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), true))));
    RUNNING.store(false, Ordering::Release);
}

#[test]
fn a_manual_request_is_refused_while_a_download_runs() {
    let _state = exclusive();
    let (release, work) = gated(nothing);
    assert!(start(true, false, work));
    assert!(!start(false, true, Box::new(nothing)));
    assert!(!MANUAL_REQUESTED.load(Ordering::Acquire));
    release.send(()).expect("release the worker");
    wait_until_idle();
}

#[test]
fn an_automatic_check_does_not_displace_a_finished_download() {
    let _state = exclusive();
    set_pending(Event::Downloaded(Ok(PathBuf::from("setup.exe"))));
    assert!(start(true, true, Box::new(nothing)));
    wait_until_idle();
    assert!(matches!(pending(), Some(Event::Downloaded(Ok(_)))));
}

#[test]
fn a_manual_result_replaces_a_pending_automatic_one() {
    let _state = exclusive();
    set_pending(nothing());
    let work = || Event::Checked(Err("fresh".to_string()), true);
    assert!(start(false, true, Box::new(work)));
    wait_until_idle();
    assert!(matches!(
        pending(),
        Some(Event::Checked(Err(message), true)) if message == "fresh"
    ));
}

#[test]
fn an_automatic_result_never_displaces_a_pending_manual_one() {
    let _state = exclusive();
    set_pending(Event::Checked(Ok(None), true));
    let work = || Event::Checked(Err("automatic".to_string()), false);
    assert!(start(true, true, Box::new(work)));
    wait_until_idle();
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), true))));
}

#[test]
fn cancelled_work_is_discarded_together_with_its_staged_files() {
    let _state = exclusive();
    let scratch = Scratch::new("job-cancelled");
    let installer = stage(&scratch, "9.9.9");
    let path = installer.clone();
    let (release, work) = gated(move || Event::Downloaded(Ok(path)));
    assert!(start(true, false, work));
    CANCELLED.store(true, Ordering::Release);
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(pending().is_none());
    assert!(!staged(&installer));
}

#[test]
fn discarding_a_downloaded_installer_spares_the_one_ready_to_install() {
    let _state = exclusive();
    let scratch = Scratch::new("job-discard");
    let (kept, dropped) = (stage(&scratch, "1.0.0"), stage(&scratch, "2.0.0"));
    set_ready(&kept);
    discard_event(Event::Downloaded(Ok(kept.clone())));
    assert!(staged(&kept));
    discard_event(Event::Downloaded(Ok(dropped.clone())));
    assert!(!staged(&dropped));
    // Events without a staged file leave everything alone.
    discard_event(Event::Downloaded(Err(DownloadError::network(
        "offline".to_string(),
    ))));
    discard_event(nothing());
    assert!(staged(&kept));
    assert_eq!(ready(), Some(kept));
}

#[test]
fn removing_a_staged_update_deletes_both_files_and_tolerates_what_is_gone_or_stuck() {
    let scratch = Scratch::new("job-remove");
    let installer = stage(&scratch, "1.0.0");
    remove_staged_update(&installer);
    assert!(!staged(&installer));
    remove_staged_update(&installer);

    // An installer path that is a folder cannot be deleted as a file; its signature goes.
    let stuck = scratch.join("isolmass-setup-2.0.0.exe");
    std::fs::create_dir(&stuck).expect("create folder");
    std::fs::write(stuck.with_extension("exe.sig"), b"signature").expect("write signature");
    remove_staged_update(&stuck);
    assert!(stuck.is_dir());
    assert!(!stuck.with_extension("exe.sig").exists());
}

static STARTUP_LOG: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn sweep() {
    lock(&STARTUP_LOG).push("sweep");
}

fn offline() -> Result<Option<UpdateInfo>, String> {
    lock(&STARTUP_LOG).push("check");
    Err("offline".to_string())
}

fn startup(check_for_updates: bool) -> (Event, Vec<&'static str>) {
    lock(&STARTUP_LOG).clear();
    let event = startup_event(check_for_updates, sweep, offline);
    (event, std::mem::take(&mut *lock(&STARTUP_LOG)))
}

#[test]
fn startup_sweeps_leftovers_before_checking_and_only_checks_when_enabled() {
    let (event, log) = startup(true);
    assert_eq!(log, ["sweep", "check"]);
    assert!(matches!(
        event,
        Event::Checked(Err(message), false) if message == "offline"
    ));
    let (event, log) = startup(false);
    assert_eq!(log, ["sweep"]);
    assert!(matches!(event, Event::Checked(Ok(None), false)));
}

#[test]
fn disabling_automatic_checks_cancels_and_clears_everything_automatic() {
    let _state = exclusive();
    schedule_checks(true);
    AUTOMATIC.store(true, Ordering::Release);
    set_pending(nothing());
    configure(&settings(true), &settings(false));
    assert!(CANCELLED.load(Ordering::Acquire));
    assert!(pending().is_none());
    assert_eq!(next_check(), None);
    assert!(matches!(next_step(u64::MAX), Step::Idle), "never due again");
}

#[test]
fn disabling_automatic_checks_keeps_what_the_user_asked_for() {
    let _state = exclusive();
    let scratch = Scratch::new("job-configure-manual");
    let ready_path = stage(&scratch, "1.0.0");
    AUTOMATIC.store(true, Ordering::Release);
    set_ready(&ready_path);
    set_pending(Event::Checked(Ok(None), true));
    configure(&settings(true), &settings(false));
    assert!(!CANCELLED.load(Ordering::Acquire));
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), true))));
    assert_eq!(ready(), Some(ready_path.clone()));
    assert!(staged(&ready_path));

    // A manual request recorded for the running check protects it as well.
    set_pending(nothing());
    MANUAL_REQUESTED.store(true, Ordering::Release);
    configure(&settings(true), &settings(false));
    assert!(!CANCELLED.load(Ordering::Acquire));
    assert!(pending().is_none(), "only the automatic result is cleared");
}

#[test]
fn an_unchanged_setting_leaves_the_updater_alone_and_enabling_schedules_a_check() {
    let _state = exclusive();
    AUTOMATIC.store(true, Ordering::Release);
    set_pending(nothing());
    configure(&settings(true), &settings(true));
    assert!(!CANCELLED.load(Ordering::Acquire));
    assert!(matches!(pending(), Some(Event::Checked(Ok(None), false))));
    assert_eq!(next_check(), None);
    configure(&settings(false), &settings(true));
    assert!(matches!(next_step(uptime()), Step::Check), "due at once");
}

#[test]
fn a_failed_check_is_retried_soon_and_a_successful_one_repeated_daily() {
    let _state = exclusive();
    let check = |result: Result<Option<UpdateInfo>, String>, manual: bool| {
        let started = uptime();
        assert!(start(
            !manual,
            true,
            Box::new(move || Event::Checked(result, manual))
        ));
        wait_until_idle();
        assert!(matches!(next_step(started), Step::Event(_)));
        started
    };

    schedule_checks(true);
    let started = check(Err("no network yet".to_string()), false);
    let retry = next_check().expect("scheduled");
    assert!(retry >= started + RETRY_AFTER);
    assert!(matches!(next_step(retry - 1), Step::Idle));
    assert!(matches!(next_step(retry), Step::Check));
    // Sleep only moves the clock on: a check that fell due meanwhile runs after waking up.
    assert!(matches!(next_step(retry + 10 * REPEAT_AFTER), Step::Check));

    // A check the user asked for counts as well.
    for manual in [false, true] {
        let started = check(Ok(None), manual);
        let repeat = next_check().expect("scheduled");
        assert!(repeat >= started + REPEAT_AFTER);
        assert!(matches!(next_step(repeat - 1), Step::Idle));
        assert!(matches!(next_step(repeat), Step::Check));
    }

    // An update that could not be announced is not lost until the next day.
    let started = check(Ok(Some(update("9.9.9"))), false);
    let repeat = next_check();
    announced(true, started);
    assert_eq!(next_check(), repeat);
    announced(false, started);
    assert_eq!(next_check(), Some(started + RETRY_AFTER));

    // With the setting off, a check on request does not bring the schedule back.
    schedule_checks(false);
    check(Err("no network".to_string()), true);
    assert_eq!(next_check(), None);
    announced(false, started);
    assert_eq!(next_check(), None);
}

#[test]
fn a_cancelled_check_does_not_postpone_the_one_that_replaces_it() {
    let _state = exclusive();
    schedule_checks(true);
    let (release, work) = gated(|| Event::Checked(Err("cancelled".to_string()), false));
    assert!(start(true, true, work));
    configure(&settings(true), &settings(false));
    configure(&settings(false), &settings(true));
    assert!(
        matches!(next_step(uptime()), Step::Busy),
        "one check at a time"
    );
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(matches!(next_step(uptime()), Step::Check));
}

#[test]
fn a_clicked_offer_and_the_chosen_download_wait_for_their_turn() {
    let _state = exclusive();
    let (release, work) = gated(nothing);
    assert!(start(true, true, work));
    // The prompt does not need the worker, the download does.
    offer(update("9.9.9"));
    assert!(matches!(
        next_step(0),
        Step::Offer(update) if update.version == "9.9.9"
    ));
    request_download(update("9.9.9"));
    assert!(matches!(next_step(0), Step::Busy));
    release.send(()).expect("release the worker");
    wait_until_idle();
    assert!(matches!(
        next_step(0),
        Step::Download(update) if update.version == "9.9.9"
    ));
    assert!(matches!(next_step(0), Step::Event(_)));
    assert!(matches!(next_step(0), Step::Idle));
}

#[test]
fn nothing_else_happens_while_the_prompt_is_open() {
    let _state = exclusive();
    schedule_checks(true);
    set_pending(Event::Checked(Ok(None), true));
    let prompt = PromptOpen::new();
    offer(update("9.9.9"));
    assert!(matches!(next_step(u64::MAX), Step::Busy));
    drop(prompt);
    assert!(matches!(next_step(u64::MAX), Step::Offer(_)));
    assert!(matches!(next_step(u64::MAX), Step::Event(_)));
    assert!(matches!(next_step(u64::MAX), Step::Check));
}

#[test]
fn no_check_is_due_while_a_verified_installer_waits() {
    let _state = exclusive();
    let scratch = Scratch::new("job-ready-waits");
    schedule_checks(true);
    set_ready(&stage(&scratch, "1.0.0"));
    assert!(matches!(next_step(u64::MAX), Step::Idle));
    take_ready(true);
    assert!(matches!(next_step(u64::MAX), Step::Check));
}

#[test]
fn failures_are_worded_by_what_went_wrong() {
    assert_eq!(
        download_failure_status(DownloadFailure::Network),
        t("The update could not be downloaded. Check your connection and try again.")
    );
    assert_eq!(
        download_failure_status(DownloadFailure::Integrity),
        t("Verification failed. Try the update again.")
    );
    assert_eq!(
        download_failure_status(DownloadFailure::Storage),
        t(
            "The update could not be saved. Check free disk space and folder access, then try again."
        )
    );
}

#[test]
fn a_tick_waits_for_a_running_worker_then_takes_the_result() {
    let _state = exclusive();
    RUNNING.store(true, Ordering::Release);
    set_pending(nothing());
    assert!(matches!(next_step(0), Step::Busy));
    RUNNING.store(false, Ordering::Release);
    assert!(matches!(
        next_step(0),
        Step::Event(Event::Checked(Ok(None), false))
    ));
    assert!(matches!(next_step(0), Step::Idle));
}

#[test]
fn a_verified_installer_replaces_the_previous_one_and_waits_for_permission() {
    let _state = exclusive();
    let scratch = Scratch::new("job-ready");
    let (first, second) = (stage(&scratch, "1.0.0"), stage(&scratch, "2.0.0"));
    stage_ready(first.clone());
    assert_eq!(ready(), Some(first.clone()));
    stage_ready(second.clone());
    assert_eq!(ready(), Some(second.clone()));
    assert!(!staged(&first), "the replaced installer is deleted");
    // The same installer again keeps its files.
    stage_ready(second.clone());
    assert_eq!(ready(), Some(second.clone()));
    assert!(staged(&second));

    assert_eq!(take_ready(false), None);
    assert_eq!(ready(), Some(second.clone()));
    assert_eq!(take_ready(true), Some(second));
    assert_eq!(take_ready(true), None);
}

#[test]
fn skipped_versions_stay_quiet_and_portable_copies_announce_each_version_once() {
    let skipping = Settings {
        skipped_update_version: Some("1.2.3".to_string()),
        ..Settings::default()
    };
    let announced = Settings {
        announced_update_version: Some("1.2.3".to_string()),
        ..Settings::default()
    };
    for installed in [true, false] {
        assert!(should_announce(&Settings::default(), "1.2.3", installed));
        assert!(!should_announce(&skipping, "1.2.3", installed));
        assert!(should_announce(&skipping, "1.2.4", installed));
        assert!(should_announce(&announced, "1.2.4", installed));
    }
    assert!(should_announce(&announced, "1.2.3", true));
    assert!(!should_announce(&announced, "1.2.3", false));
}

#[test]
fn shutdown_cancels_the_worker_and_deletes_every_staged_installer() {
    let _state = exclusive();
    let scratch = Scratch::new("job-shutdown");
    let (ready_path, finished) = (stage(&scratch, "1.0.0"), stage(&scratch, "2.0.0"));
    set_ready(&ready_path);
    let result = finished.clone();
    // Whether the worker publishes before or after the cancellation, nothing may survive.
    let work = move || {
        std::thread::sleep(Duration::from_millis(50));
        Event::Downloaded(Ok(result))
    };
    assert!(start(true, false, Box::new(work)));
    shutdown();
    assert!(CANCELLED.load(Ordering::Acquire));
    assert!(!RUNNING.load(Ordering::Acquire));
    assert!(pending().is_none());
    assert!(ready().is_none());
    assert!(!staged(&ready_path) && !staged(&finished));
}

#[test]
fn shutdown_discards_an_unclaimed_result_and_survives_a_crashed_worker() {
    let _state = exclusive();
    let scratch = Scratch::new("job-shutdown-pending");
    let unclaimed = stage(&scratch, "1.0.0");
    set_pending(Event::Downloaded(Ok(unclaimed.clone())));
    shutdown();
    assert!(pending().is_none());
    assert!(!staged(&unclaimed));

    assert!(start(
        true,
        false,
        Box::new(|| panic!("the worker crashes"))
    ));
    shutdown();
    assert!(lock(&WORKER).is_none());
}
