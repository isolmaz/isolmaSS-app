//! The updater's contact with the real world: GitHub, the user's update folder, the shell and
//! the dialogs. Every decision lives in `updater.rs` and `updater/job.rs`, which the unit tests
//! exercise against loopback servers and temporary folders; this file only hands them their
//! production inputs. It needs the internet and a live desktop, so it is excluded from the
//! coverage gate (scripts/coverage-exclude.txt) and checked by hand before a release.

use super::job::{
    Event, PromptOpen, Step, announced, download_failure_status, next_step, remove_staged_update,
    request_download, schedule_checks, should_announce, stage_ready, start, startup_event,
    take_ready, uptime,
};
use super::*;
use crate::settings_window::{UpdateStatus, report_update_status, report_update_version};
use crate::ui::UpdateChoice;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SW_SHOWNORMAL};

pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    fetch_release(LIVE.route, env!("CARGO_PKG_VERSION"))
}

fn download_update(update: &UpdateInfo) -> Result<PathBuf, DownloadError> {
    download_from(&LIVE, update, &update_directory)
}

/// Runs on the update worker, so it never races a download. A finished installer cannot delete
/// itself; the next launch removes it here.
fn remove_stale_update_files() {
    if let (Some(current), Ok(root)) =
        (parse_version(env!("CARGO_PKG_VERSION")), update_directory())
    {
        remove_stale_files_in(&root, current);
    }
}

fn launch_installer(path: &Path) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    let _locked_file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|error| error.to_string())?;
    verify_staged_installer(PINNED_PUBLIC_KEY, &update_directory()?, path)?;
    let parameters = wide(&format!("/S /UPDATE /WAITPID={}", std::process::id()));
    use std::os::windows::ffi::OsStrExt;
    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(path_wide.as_ptr()),
            PCWSTR(parameters.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        Err(crate::i18n::tf(
            "Windows could not launch the installer (code {}).",
            &[&(result.0 as isize)],
        ))
    } else {
        Ok(())
    }
}

/// Opens a release page in the browser; only the GitHub hosts are accepted.
fn open_release_page(url: &str) -> Result<(), String> {
    parse_https_url(url)?;
    let url_wide = wide(url);
    let result = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(url_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        Err(crate::i18n::tf("Windows could not open '{}'.", &[&url]))
    } else {
        Ok(())
    }
}

pub fn run_manual_update_check() -> bool {
    start(
        false,
        true,
        Box::new(|| Event::Checked(check_for_update(), true)),
    )
}

fn run_automatic_update_check() {
    let _ = start(
        true,
        true,
        Box::new(|| Event::Checked(check_for_update(), false)),
    );
}

/// Once per launch: sweeps leftovers of earlier updates, then runs the automatic check when
/// enabled and keeps repeating it. Without a check the worker is not flagged as checking, so the
/// menu stays usable.
pub fn run_startup_work(check_for_updates: bool) {
    schedule_checks(check_for_updates);
    let _ = start(
        true,
        check_for_updates,
        Box::new(move || {
            startup_event(
                check_for_updates,
                remove_stale_update_files,
                check_for_update,
            )
        }),
    );
}

/// Announces an update that an automatic check found. The prompt opens only when the user
/// clicks the notification: a dialog nobody asked for would hold back every capture.
fn announce(update: UpdateInfo) {
    let installed = runs_from_installation();
    match crate::settings::Settings::load() {
        Ok(settings) if should_announce(&settings, &update.version, installed) => {}
        Ok(_) => return,
        Err(error) => {
            crate::diagnostics::record("update preferences", &error.to_string());
            return;
        }
    }
    let version = update.version.clone();
    let shown = crate::tray::show_update_offer(update);
    announced(shown, uptime());
    if shown
        && !installed
        && let Err(error) = crate::settings::Settings::mark_update_announced(&version)
    {
        crate::diagnostics::record("update preferences", &error.to_string());
    }
}

/// Asks what to do about `update` and carries out the answer.
fn prompt(owner: HWND, update: UpdateInfo) {
    let installed = runs_from_installation();
    let _open = PromptOpen::new();
    let choice = loop {
        let choice = crate::ui::ask_for_update(owner, &update.version, installed);
        if !matches!(choice, Ok(UpdateChoice::ReleasePage)) {
            break choice;
        }
        if let Err(error) = open_release_page(&update.release_url) {
            crate::ui::error(
                owner,
                crate::i18n::t("Could not open the release page"),
                &error,
            );
        } else if !installed {
            // The portable copy is replaced by hand from that page.
            return;
        }
        // The question comes back for the answer after the release notes.
    };
    match choice {
        Ok(UpdateChoice::Install) => {
            let inline = report_update_status(
                owner,
                crate::i18n::t("Downloading and verifying the installer…"),
                UpdateStatus::Busy,
            );
            crate::tray::set_update_activity(Some(crate::i18n::t(
                "isolmaSS · Downloading update…",
            )));
            if !inline {
                crate::tray::show_update_notification(
                    crate::i18n::t("Downloading update"),
                    crate::i18n::t(
                        "Verifying the signed installer. isolmaSS restarts after installation.",
                    ),
                );
            }
            request_download(update);
        }
        Ok(UpdateChoice::SkipVersion) => {
            if let Err(error) = crate::settings::Settings::skip_update_version(&update.version) {
                crate::ui::error(
                    owner,
                    crate::i18n::t("Could not skip this version"),
                    &error.to_string(),
                );
            } else {
                report_update_status(
                    owner,
                    crate::i18n::t("This version was skipped."),
                    UpdateStatus::Idle,
                );
            }
        }
        Ok(UpdateChoice::Later | UpdateChoice::ReleasePage) => {
            report_update_status(
                owner,
                crate::i18n::t("Not installed. You can check again at any time."),
                UpdateStatus::Idle,
            );
        }
        Err(error) => {
            report_update_status(
                owner,
                crate::i18n::t("Could not open the update options. Try again."),
                UpdateStatus::Idle,
            );
            crate::ui::error(
                owner,
                crate::i18n::t("Could not open the update window"),
                &error.to_string(),
            );
        }
    }
}

fn handle_event(owner: HWND, event: Event, allow_install: bool) {
    match event {
        Event::Checked(Ok(Some(update)), true) => {
            report_update_version(
                owner,
                crate::i18n::t("Version {} is ready"),
                &update.version,
                UpdateStatus::Idle,
            );
            prompt(owner, update);
        }
        Event::Checked(Ok(Some(update)), false) => announce(update),
        Event::Checked(Ok(None), true) => {
            // Settings shows this after the version.
            let status = crate::i18n::t("up to date");
            if !report_update_status(owner, status, UpdateStatus::Idle) {
                crate::tray::show_update_notification(
                    crate::i18n::t("isolmaSS is up to date"),
                    &crate::i18n::tf(
                        "isolmaSS {} is the latest version.",
                        &[&env!("CARGO_PKG_VERSION")],
                    ),
                );
            }
        }
        Event::Checked(Ok(None), false) => {}
        Event::Checked(Err(error), manual) => {
            crate::diagnostics::record("update", &error);
            if manual {
                report_update_status(
                    owner,
                    crate::i18n::t("Could not check for updates. Try again."),
                    UpdateStatus::Idle,
                );
                crate::ui::error(owner, crate::i18n::t("Update check failed"), &error);
            }
        }
        Event::Downloaded(Ok(path)) => {
            stage_ready(path);
            if allow_install {
                if crate::pin::has_unsaved() {
                    crate::tray::show_update_notification(
                        crate::i18n::t("Update ready"),
                        crate::i18n::t(
                            "A pinned screenshot could not be saved. Save or close it to install.",
                        ),
                    );
                }
                return;
            }
            let message = crate::i18n::t("Verified. Close Settings to install.");
            if report_update_status(owner, message, UpdateStatus::Ready) {
                crate::ui::info(
                    owner,
                    crate::i18n::t("Update ready"),
                    crate::i18n::t(
                        "The signed installer is ready. Close Settings; isolmaSS will install and reopen.",
                    ),
                );
            } else {
                crate::tray::show_update_notification(
                    crate::i18n::t("Update ready"),
                    crate::i18n::t("Finish the open capture to install."),
                );
            }
        }
        Event::Downloaded(Err(error)) => {
            report_update_status(
                owner,
                download_failure_status(error.kind),
                UpdateStatus::Idle,
            );
            crate::ui::error(
                owner,
                crate::i18n::t("Could not install the update"),
                &error.message,
            );
        }
    }
}

/// Called by UI loops without a borrowed window state, but not by the editor: nothing may open
/// over it. `allow_install` is true only in the main loop while no capture waits.
///
/// Returns true once the installer runs. It waits for this process to end, so the caller must
/// quit right away, without opening anything that was requested meanwhile.
pub fn poll(owner: HWND, allow_install: bool) -> bool {
    match next_step(uptime()) {
        Step::Busy => return false,
        Step::Check => {
            run_automatic_update_check();
            return false;
        }
        Step::Download(update) => {
            let _ = start(
                false,
                false,
                Box::new(move || Event::Downloaded(download_update(&update))),
            );
            return false;
        }
        Step::Offer(update) => {
            // Settings can be minimized or behind the window the user clicked from.
            if unsafe { IsWindowVisible(owner) }.as_bool() {
                crate::ui::bring_to_front(owner);
            }
            prompt(owner, update);
        }
        Step::Event(event) => {
            crate::tray::set_update_activity(None);
            handle_event(owner, event, allow_install);
        }
        Step::Idle => {}
    }
    // The installer's exit request would cut an upload or a save short, or take the only copy of
    // an image along; wait like for an open editor.
    let busy =
        crate::toast::upload_in_flight() || crate::pin::saving() || crate::pin::has_unsaved();
    let Some(path) = take_ready(allow_install && !busy) else {
        return false;
    };
    crate::tray::show_update_notification(
        crate::i18n::t("Installing update"),
        crate::i18n::t("isolmaSS closes, installs the verified version and reopens."),
    );
    match launch_installer(&path) {
        Ok(()) => true,
        Err(error) => {
            crate::ui::error(
                owner,
                crate::i18n::t("Could not start the installer"),
                &error,
            );
            remove_staged_update(&path);
            false
        }
    }
}
