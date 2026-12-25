//! What the tray decides on its own: the meaning of a click on a notification, how a refused
//! capture and a command that waits are explained and when a missing icon is tried again. The
//! shell and window calls that carry it out live in `tray.rs`, which needs a live desktop.
use crate::updater::UpdateInfo;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{WINDOW_EX_STYLE, WS_EX_TOOLWINDOW};

/// What a click on a notification does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NoticeAction {
    /// Show the saved screenshot in its folder.
    ShowFile(PathBuf),
    /// Open the prompt for this update.
    OfferUpdate(UpdateInfo),
    /// Ask whether to start with Windows.
    OfferStartup,
}

static CLICK_ACTION: Mutex<Option<NoticeAction>> = Mutex::new(None);

fn click_action() -> MutexGuard<'static, Option<NoticeAction>> {
    match CLICK_ACTION.lock() {
        Ok(action) => action,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Remembers what a click on the notification shown now does. The shell does not say which
/// notification was clicked, so every one replaces the action of the one before it, also when
/// it has none itself.
pub(super) fn notice_shown(action: Option<NoticeAction>) {
    *click_action() = action;
}

/// Takes the action of the notification that was clicked.
pub(super) fn notice_clicked() -> Option<NoticeAction> {
    click_action().take()
}

/// How the user learns why a capture did not start.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Nothing is in the way any more, or it is the tray menu the user is looking at.
    Silent,
    /// Bring the window that waits for the user to the front.
    Raise(HWND),
    /// No window can be brought forward; a notification says it.
    Notify,
}

/// Explains a refused capture. `suspended` tells that a window of the app holds captures back,
/// `waiting` which one it is.
pub(super) fn refusal(suspended: bool, menu_open: bool, waiting: Option<HWND>) -> Refusal {
    match waiting {
        _ if !suspended || menu_open => Refusal::Silent,
        Some(window) => Refusal::Raise(window),
        None => Refusal::Notify,
    }
}

/// What the app is doing when the user gives a command.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Busy {
    /// The editor or another window is open. The main loop runs commands once it has closed.
    pub window: bool,
    /// A capture is under way.
    pub capture: bool,
    pub upload: bool,
    pub save: bool,
}

/// The title and the text that tell the user why a command waits; `None` when it runs at once.
/// `quits` marks the command to quit, which also waits for work in the background.
pub(super) fn delay(quits: bool, busy: Busy) -> Option<(&'static str, &'static str)> {
    if !quits {
        return busy.window.then(|| {
            (
                crate::i18n::t("Close the open window first"),
                crate::i18n::t("isolmaSS does this as soon as its open window is closed."),
            )
        });
    }
    let reason = if busy.window || busy.capture {
        crate::i18n::t("isolmaSS will quit after the current capture or window closes.")
    } else if busy.upload {
        crate::i18n::t("isolmaSS will quit after the upload finishes.")
    } else if busy.save {
        crate::i18n::t("isolmaSS will quit after the screenshot is saved.")
    } else {
        return None;
    };
    Some((crate::i18n::t("Quit requested"), reason))
}

/// Whether a top-level window of the app is the one that waits for the user. A modal dialog
/// disables its owner, so only the innermost one is enabled; the editor, pins and the upload
/// card are tool windows.
pub(super) fn waits_for_user(visible: bool, enabled: bool, ex_style: WINDOW_EX_STYLE) -> bool {
    visible && enabled && !ex_style.contains(WS_EX_TOOLWINDOW)
}

/// Milliseconds before the next try to show the tray icon after `failures` failed tries in a
/// row: one second at first, doubling up to a minute.
pub(super) fn icon_retry_delay(failures: u32) -> u32 {
    const LONGEST: u32 = 60_000;
    (500u32 << failures.clamp(1, 7)).min(LONGEST)
}

/// Milliseconds the notification of a capture in `delay_ms` stays on screen. Windows fades it
/// out for a while after it is removed.
pub(super) fn countdown_notice_ms(delay_ms: u32) -> u32 {
    const FADE_OUT: u32 = 700;
    delay_ms.saturating_sub(FADE_OUT).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::{lock, poison};
    use windows::Win32::UI::WindowsAndMessaging::{WS_EX_APPWINDOW, WS_EX_TOPMOST};

    fn update() -> UpdateInfo {
        UpdateInfo {
            version: "9.9.9".into(),
            download_url: String::new(),
            sha256: String::new(),
            signature_url: String::new(),
            release_url: String::new(),
        }
    }

    #[test]
    fn a_click_acts_for_the_notification_shown_last_and_only_once() {
        let _serial = lock(&crate::tray::TEST_STATE);
        let saved = NoticeAction::ShowFile(PathBuf::from(r"C:\Shots\one.png"));
        let offer = NoticeAction::OfferUpdate(update());

        notice_shown(Some(saved.clone()));
        assert_eq!(notice_clicked(), Some(saved.clone()));
        assert_eq!(notice_clicked(), None, "a second click repeats nothing");

        notice_shown(Some(saved.clone()));
        notice_shown(Some(offer.clone()));
        assert_eq!(notice_clicked(), Some(offer.clone()));

        // An upload or error message replaces the offer, so a click on it installs nothing.
        notice_shown(Some(offer));
        notice_shown(None);
        assert_eq!(notice_clicked(), None);

        poison(&CLICK_ACTION);
        notice_shown(Some(saved.clone()));
        assert_eq!(notice_clicked(), Some(saved));
        CLICK_ACTION.clear_poison();
    }

    #[test]
    fn a_refused_capture_points_to_the_window_in_the_way() {
        let window = HWND(0x1234 as *mut _);
        assert_eq!(refusal(true, false, Some(window)), Refusal::Raise(window));
        assert_eq!(refusal(true, false, None), Refusal::Notify);
        assert_eq!(refusal(true, true, Some(window)), Refusal::Silent);
        assert_eq!(
            refusal(false, false, Some(window)),
            Refusal::Silent,
            "the window closed in the meantime"
        );
    }

    #[test]
    fn a_command_that_has_to_wait_says_so() {
        let _language = lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        let idle = Busy::default();
        let window = Busy {
            window: true,
            ..idle
        };
        let capture = Busy {
            capture: true,
            ..idle
        };
        let upload = Busy {
            upload: true,
            ..idle
        };
        let save = Busy { save: true, ..idle };
        for quits in [false, true] {
            assert_eq!(delay(quits, idle), None);
            assert!(delay(quits, window).is_some());
        }
        assert_ne!(delay(false, window), delay(true, window));
        // Only quitting would cut these short.
        for busy in [capture, upload, save] {
            assert_eq!(delay(false, busy), None, "{busy:?}");
            assert!(delay(true, busy).is_some(), "{busy:?}");
        }
        assert_ne!(delay(true, upload), delay(true, save));
        // The window is what the user can do something about.
        let all = Busy {
            window: true,
            capture: true,
            upload: true,
            save: true,
        };
        assert_eq!(delay(true, all), delay(true, window));
    }

    #[test]
    fn only_the_innermost_dialog_waits_for_the_user() {
        assert!(waits_for_user(true, true, WS_EX_APPWINDOW));
        assert!(waits_for_user(true, true, WINDOW_EX_STYLE(0)));
        assert!(
            !waits_for_user(true, false, WS_EX_APPWINDOW),
            "Settings behind its own dialog"
        );
        assert!(
            !waits_for_user(false, true, WINDOW_EX_STYLE(0)),
            "the hidden tray window"
        );
        assert!(
            !waits_for_user(true, true, WS_EX_TOOLWINDOW | WS_EX_TOPMOST),
            "a pin"
        );
    }

    #[test]
    fn the_countdown_notification_is_gone_before_the_capture() {
        for delay in [1_000, 3_000, 10_000] {
            let left = delay - countdown_notice_ms(delay);
            assert!((500..delay).contains(&left), "{delay} ms: {left} ms left");
        }
        // A timer of 0 ms is raised to a default length by Windows.
        assert_eq!(countdown_notice_ms(100), 1);
    }

    #[test]
    fn a_missing_icon_is_retried_soon_and_then_every_minute() {
        assert_eq!(icon_retry_delay(1), 1_000);
        assert_eq!(icon_retry_delay(2), 2_000);
        assert_eq!(icon_retry_delay(6), 32_000);
        for failures in [7, 8, 1_000, u32::MAX] {
            assert_eq!(icon_retry_delay(failures), 60_000, "{failures}");
        }
    }
}
