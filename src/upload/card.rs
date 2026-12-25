//! The upload card without its window: what it shows and offers in each phase, what a click
//! on its close button means, what follows from the result of a request, and how several
//! cards share the screen. `toast.rs` draws the card and carries out what is decided here.
use super::{Expiry, SendFailure, Uploaded};
use crate::cloudflare_setup::{LimitWarning, local_date_time};
use std::path::PathBuf;
use windows::Win32::Foundation::RECT;

/// How long a card that needs nothing more from the user stays.
const DONE_MS: u32 = 7000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    /// `permille` is the share of the file already sent, once the first
    /// chunk is out; 1000 means the response is awaited.
    Uploading {
        permille: Option<u16>,
    },
    /// The image is online. `problem` is why it could not be deleted.
    Uploaded {
        url: String,
        copied: bool,
        problem: Option<String>,
    },
    Deleting {
        url: String,
        /// The upload was cancelled after its image was stored, so the image is taken back.
        withdrawal: bool,
    },
    Deleted,
    Failed {
        problem: Problem,
        reason: String,
    },
    /// The image of a failed upload is in the screenshots folder, as `name`.
    Saved {
        name: String,
    },
}

/// What went wrong on a failed card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    Upload,
    /// The user closed the card while it was uploading.
    Cancel,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Close,
    Copy,
    Open,
    Delete,
    Retry,
    Save,
}

/// What the window does after the result of a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// The card shows its new phase, coming back if it was closed.
    Show,
    /// The closed card's image did reach the Worker: delete it.
    Delete(String),
    /// The closed card has nothing left to do.
    Close,
}

/// What a click on the close button does.
#[derive(Debug, PartialEq, Eq)]
pub enum Closing {
    Now,
    /// The card holds the only copy of the screenshot, so the user confirms first.
    AfterConfirmation,
    /// The card leaves the screen, but its window waits for the result of the request that
    /// is running and stopped where it can be.
    AfterRequest,
}

/// The line or lines under the title.
#[derive(Debug, PartialEq, Eq)]
pub enum Detail {
    Line(String),
    /// Shortened in the middle, so that the distinctive end of the link stays readable.
    Link(String),
    /// The reason of a failure, over as many lines as it needs.
    Problem(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Content {
    /// Segoe Fluent Icons code point.
    pub glyph: u16,
    pub title: String,
    pub detail: Detail,
    /// One line each, below the detail.
    pub notes: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Card {
    phase: Phase,
    /// The image is in the screenshots folder too.
    saved: bool,
    /// Closed by the user while a request was running.
    dismissed: bool,
    /// A failed attempt left open whether the Worker has the image.
    maybe_stored: bool,
    password: bool,
    converted: bool,
    /// What the Worker made of the expiry that the user chose for this upload.
    expiry: Option<Expiry>,
    /// The limits that the Worker reported as near.
    warning: LimitWarning,
    /// The user should hear that a Worker update is available.
    worker_update: bool,
}

impl Card {
    /// The card of an upload that starts now. `password`: the link asks for the image
    /// password; `converted`: the image is a JPEG because the PNG was too large.
    pub fn new(password: bool, converted: bool) -> Self {
        Self {
            phase: Phase::Uploading { permille: None },
            saved: false,
            dismissed: false,
            maybe_stored: false,
            password,
            converted,
            expiry: None,
            warning: LimitWarning::default(),
            worker_update: false,
        }
    }

    /// The upload is tried again.
    pub fn restart(&mut self) {
        self.phase = Phase::Uploading { permille: None };
    }

    /// Records the share of the file that was sent; true when the card changes.
    pub fn progressed(&mut self, sent: u16) -> bool {
        match &mut self.phase {
            Phase::Uploading { permille } if permille.is_none_or(|current| sent > current) => {
                *permille = Some(sent);
                true
            }
            _ => false,
        }
    }

    /// The result of the upload. A failed card stays until the user decides about it.
    pub fn sent(&mut self, result: Result<Uploaded, SendFailure>) -> Next {
        match result {
            Ok(Uploaded { url, .. }) if self.dismissed => {
                self.phase = Phase::Deleting {
                    url: url.clone(),
                    withdrawal: true,
                };
                Next::Delete(url)
            }
            Ok(uploaded) => {
                self.expiry = uploaded.expiry;
                self.warning = uploaded.warning;
                self.worker_update = uploaded.worker_update;
                self.phase = Phase::Uploaded {
                    url: uploaded.url,
                    copied: false,
                    problem: None,
                };
                Next::Show
            }
            Err(failure) => {
                self.maybe_stored |= failure.maybe_stored;
                if self.dismissed {
                    return self.cancelled();
                }
                self.phase = Phase::Failed {
                    problem: Problem::Upload,
                    reason: failure.reason,
                };
                Next::Show
            }
        }
    }

    /// The upload that the user cancelled by closing the card has ended without a link. The
    /// card comes back when it holds the only copy of the screenshot, or when the image may be
    /// online.
    fn cancelled(&mut self) -> Next {
        if self.saved && !self.maybe_stored {
            return Next::Close;
        }
        self.dismissed = false;
        self.phase = Phase::Failed {
            problem: Problem::Cancel,
            reason: if self.maybe_stored {
                String::new()
            } else {
                crate::i18n::t("The screenshot is not uploaded, and it is not saved anywhere else.")
                    .to_string()
            },
        };
        Next::Show
    }

    /// The user wants the uploaded image deleted: its link, `None` when there is none.
    pub fn delete(&mut self) -> Option<String> {
        let url = self.link()?.to_owned();
        self.phase = Phase::Deleting {
            url: url.clone(),
            withdrawal: false,
        };
        Some(url)
    }

    /// The result of deleting the image behind `url`. A card that was closed comes back
    /// when the image is still online, or when it was the only copy of a cancelled upload.
    pub fn deleted(&mut self, url: String, result: Result<(), String>) -> Next {
        let withdrawal = matches!(
            self.phase,
            Phase::Deleting {
                withdrawal: true,
                ..
            }
        );
        match result {
            Ok(()) if withdrawal => self.cancelled(),
            Ok(()) if self.dismissed => Next::Close,
            Ok(()) => {
                self.phase = Phase::Deleted;
                Next::Show
            }
            Err(reason) => {
                self.dismissed = false;
                self.phase = Phase::Uploaded {
                    url,
                    copied: false,
                    problem: Some(reason),
                };
                Next::Show
            }
        }
    }

    /// The result of saving the image of a failed upload on the user's request.
    pub fn saved(&mut self, result: Result<PathBuf, String>) {
        self.phase = match result {
            Ok(path) => {
                self.saved = true;
                Phase::Saved {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                }
            }
            Err(reason) => Phase::Failed {
                problem: Problem::Save,
                reason,
            },
        };
    }

    /// The image was saved without the user asking, because the app is ending.
    pub fn rescued(&mut self) {
        self.saved = true;
    }

    /// Whether the link reached the clipboard.
    pub fn set_copied(&mut self, done: bool) {
        if let Phase::Uploaded { copied, .. } = &mut self.phase {
            *copied = done;
        }
    }

    /// The link of the uploaded image while it is online and not being deleted.
    pub fn link(&self) -> Option<&str> {
        match &self.phase {
            Phase::Uploaded { url, .. } => Some(url),
            _ => None,
        }
    }

    /// Whether the upload can be tried again.
    pub fn retryable(&self) -> bool {
        matches!(self.phase, Phase::Failed { .. } | Phase::Saved { .. })
    }

    /// Whether the screenshot exists nowhere but in this card. Closing the card during the
    /// upload does not give it up yet.
    pub fn holds_only_copy(&self) -> bool {
        !self.saved
            && matches!(
                self.phase,
                Phase::Uploading { .. }
                    | Phase::Failed { .. }
                    | Phase::Deleting {
                        withdrawal: true,
                        ..
                    }
            )
    }

    /// What to say before the user gives up the only copy of the screenshot.
    pub fn discard_question(&self) -> &'static str {
        if self.maybe_stored {
            crate::i18n::t(
                "It is not saved on this computer, and it is not certain that it reached your Worker. Check Cloudflare › Images first.",
            )
        } else {
            crate::i18n::t("It was not uploaded, and it is not saved anywhere else.")
        }
    }

    /// The text of a failed card: `reason`, and on a line of its own that the image may be
    /// online.
    fn explained(&self, reason: &str) -> String {
        if !self.maybe_stored {
            return reason.to_owned();
        }
        let warning = crate::i18n::t(
            "The image may have reached your Worker all the same. Check Cloudflare › Images.",
        );
        if reason.is_empty() {
            warning.to_owned()
        } else {
            format!("{reason}\n{warning}")
        }
    }

    pub fn closing(&self) -> Closing {
        match self.phase {
            Phase::Uploading { .. } | Phase::Deleting { .. } => Closing::AfterRequest,
            _ if self.holds_only_copy() => Closing::AfterConfirmation,
            _ => Closing::Now,
        }
    }

    /// The user closed the card while a request was running.
    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }

    /// Milliseconds after which the card closes by itself, or `None` when it waits for a
    /// request or for the user.
    pub fn auto_close_ms(&self) -> Option<u32> {
        match self.phase {
            // The image stays online longer than the user asked for.
            Phase::Uploaded { .. } if self.expiry == Some(Expiry::Ignored) => None,
            Phase::Uploaded { problem: None, .. } | Phase::Deleted | Phase::Saved { .. } => {
                Some(DONE_MS)
            }
            _ => None,
        }
    }

    /// The progress bar of an open card with a running request: the share sent in per-mille,
    /// or `None` for a moving segment while there is no share to show.
    pub fn bar(&self) -> Option<Option<u16>> {
        match self.phase {
            _ if self.dismissed => None,
            Phase::Uploading { permille } => Some(permille.filter(|&sent| sent < 1000)),
            Phase::Deleting { .. } => Some(None),
            _ => None,
        }
    }

    /// The buttons, from right to left.
    pub fn buttons(&self) -> &'static [Action] {
        match self.phase {
            Phase::Uploading { .. } | Phase::Deleting { .. } | Phase::Deleted => &[Action::Close],
            Phase::Uploaded { .. } => &[Action::Close, Action::Open, Action::Copy, Action::Delete],
            Phase::Failed { .. } if !self.saved => &[Action::Close, Action::Retry, Action::Save],
            Phase::Failed { .. } | Phase::Saved { .. } => &[Action::Close, Action::Retry],
        }
    }

    pub fn content(&self) -> Content {
        const UPLOAD: u16 = 0xe898;
        const DONE: u16 = 0xe73e;
        const DELETE: u16 = 0xe74d;
        const FAILURE: u16 = 0xe783;
        let link = |url: &str| Detail::Link(url.trim_start_matches("https://").to_string());
        let (glyph, title, detail) = match &self.phase {
            Phase::Uploading { permille } => (
                UPLOAD,
                match permille {
                    None => crate::i18n::t("Uploading…").to_string(),
                    Some(1000..) => crate::i18n::t("Finishing…").to_string(),
                    Some(sent) => crate::i18n::tf("Uploading… {}%", &[&(sent / 10)]),
                },
                Detail::Line(
                    crate::i18n::t("Sending to the Worker in your Cloudflare account").to_string(),
                ),
            ),
            Phase::Uploaded {
                problem: Some(reason),
                ..
            } => (
                FAILURE,
                crate::i18n::t("Could not delete the image").to_string(),
                Detail::Problem(reason.clone()),
            ),
            Phase::Uploaded { url, copied, .. } => (
                DONE,
                if *copied {
                    crate::i18n::t("Uploaded · link copied").to_string()
                } else {
                    crate::i18n::t("Uploaded").to_string()
                },
                link(url),
            ),
            Phase::Deleting { url, .. } => (
                DELETE,
                crate::i18n::t("Deleting image…").to_string(),
                link(url),
            ),
            Phase::Deleted => (
                DONE,
                crate::i18n::t("Image deleted").to_string(),
                Detail::Line(crate::i18n::t("Its link no longer works.").to_string()),
            ),
            Phase::Failed { problem, reason } => (
                FAILURE,
                match problem {
                    Problem::Upload => crate::i18n::t("Upload failed"),
                    Problem::Cancel => crate::i18n::t("Upload cancelled"),
                    Problem::Save => crate::i18n::t("Save failed"),
                }
                .to_string(),
                Detail::Problem(self.explained(reason)),
            ),
            Phase::Saved { name } => (
                DONE,
                crate::i18n::t("Screenshot saved").to_string(),
                Detail::Line(name.clone()),
            ),
        };
        let mut notes = Vec::new();
        if matches!(self.phase, Phase::Uploading { .. }) || matches!(detail, Detail::Link(_)) {
            if self.password {
                notes.push(crate::i18n::t("Password-protected link").to_string());
            }
            match self.expiry {
                Some(Expiry::At(time)) => notes.push(crate::i18n::tf(
                    "Link expires {}",
                    &[&local_date_time(time)],
                )),
                Some(Expiry::Ignored) => notes.push(
                    crate::i18n::t("Expiry not applied: update your Worker first").to_string(),
                ),
                None => {}
            }
            if self.converted {
                notes.push(crate::i18n::tf(
                    "JPEG instead of PNG: the PNG was over {} MB",
                    &[&(super::MAX_UPLOAD_BYTES / (1024 * 1024))],
                ));
            }
            notes.extend(self.warning.text());
            if self.worker_update {
                notes.push(
                    crate::i18n::t("Worker update available · Settings › Sharing").to_string(),
                );
            }
        }
        Content {
            glyph,
            title,
            detail,
            notes,
        }
    }

    /// What a screen reader says when the card shows a result. The link itself is left out:
    /// spelled out, it says less than the title.
    pub fn announcement(&self) -> String {
        let content = self.content();
        let mut parts = vec![content.title];
        match content.detail {
            Detail::Line(text) | Detail::Problem(text) => parts.push(text),
            Detail::Link(_) => {}
        }
        parts.extend(content.notes);
        parts.join(". ")
    }
}

/// Whether this Windows `build` can leave a window out of screen captures (version 2004).
/// Older ones would capture an empty box in its place, which is no better than the card.
pub fn excludable_from_capture(build: Option<u32>) -> bool {
    build.is_some_and(|build| build >= 19041)
}

/// The place of one card on its monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// The window handle's value.
    pub window: isize,
    /// Where the left edge of the card rests.
    pub left: i32,
    /// The work area of the card's monitor.
    pub work: RECT,
    /// The distance to the edges of the work area.
    pub margin: i32,
    /// The distance to the card below.
    pub gap: i32,
    pub height: i32,
    /// False for a closed card whose window still waits for a request.
    pub shown: bool,
    /// Where the lower edge of the card rests.
    pub bottom: i32,
}

/// Stacks the shown cards of each monitor upwards from the bottom of its work area, the
/// oldest lowest, and returns those that move. Cards that no longer fit lie over each other
/// at the top rather than off the screen.
pub fn restack(cards: &mut [Slot]) -> Vec<Slot> {
    let mut moved = Vec::new();
    for index in 0..cards.len() {
        let mut slot = cards[index];
        if !slot.shown {
            continue;
        }
        let below: i32 = cards[..index]
            .iter()
            .filter(|other| other.shown && other.work == slot.work)
            .map(|other| other.height + slot.gap)
            .sum();
        let bottom = (slot.work.bottom - slot.margin - below).max(slot.work.top + slot.height);
        if bottom != slot.bottom {
            slot.bottom = bottom;
            cards[index] = slot;
            moved.push(slot);
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{LanguagePreference, TEST_LANGUAGE_LOCK, set_preference};
    use crate::settings::test_env::lock;

    const URL: &str = "https://share.example.workers.dev/i/1";

    fn stored() -> Result<Uploaded, SendFailure> {
        Ok(Uploaded {
            url: URL.to_string(),
            ..Uploaded::default()
        })
    }

    fn failure(maybe_stored: bool) -> Result<Uploaded, SendFailure> {
        Err(SendFailure {
            reason: "No connection.".to_string(),
            maybe_stored,
        })
    }

    fn uploaded() -> Card {
        let mut card = Card::new(false, false);
        assert_eq!(card.sent(stored()), Next::Show);
        card
    }

    fn failed() -> Card {
        let mut card = Card::new(false, false);
        assert_eq!(card.sent(failure(false)), Next::Show);
        card
    }

    #[test]
    fn progress_only_moves_forward_and_only_while_uploading() {
        let mut card = Card::new(false, false);
        assert_eq!(card.bar(), Some(None), "nothing is sent yet");
        assert!(card.progressed(420));
        assert_eq!(card.bar(), Some(Some(420)));
        assert!(!card.progressed(420));
        assert!(!card.progressed(100));
        assert!(card.progressed(1000));
        assert_eq!(card.bar(), Some(None), "the answer is awaited");
        assert_eq!(card.auto_close_ms(), None);
        assert_eq!(card.buttons(), [Action::Close]);

        let mut card = uploaded();
        assert!(!card.progressed(900), "a late message changes nothing");
        assert_eq!(card.bar(), None);
    }

    #[test]
    fn an_uploaded_card_offers_its_link_and_closes_by_itself() {
        let mut card = uploaded();
        assert_eq!(card.link(), Some(URL));
        assert_eq!(
            card.buttons(),
            [Action::Close, Action::Open, Action::Copy, Action::Delete]
        );
        assert_eq!(card.auto_close_ms(), Some(DONE_MS));
        assert_eq!(card.closing(), Closing::Now);
        assert!(!card.holds_only_copy() && !card.retryable());

        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let before = card.content();
        card.set_copied(true);
        let after = card.content();
        set_preference(LanguagePreference::System);
        assert_eq!(before.title, "Uploaded");
        assert_eq!(after.title, "Uploaded · link copied");
        assert_eq!(
            after.detail,
            Detail::Link("share.example.workers.dev/i/1".to_string())
        );
    }

    #[test]
    fn a_failed_card_keeps_the_only_copy_until_the_user_decides() {
        let mut card = failed();
        assert_eq!(card.auto_close_ms(), None, "it never closes by itself");
        assert!(card.holds_only_copy());
        assert_eq!(card.buttons(), [Action::Close, Action::Retry, Action::Save]);
        assert_eq!(card.closing(), Closing::AfterConfirmation);
        assert_eq!(card.link(), None);

        // A save that fails changes nothing about that.
        card.saved(Err("Disk full.".to_string()));
        assert!(card.holds_only_copy());
        assert_eq!(card.closing(), Closing::AfterConfirmation);
        assert_eq!(card.auto_close_ms(), None);
        assert_eq!(
            card.content().detail,
            Detail::Problem("Disk full.".to_string())
        );

        card.saved(Ok(PathBuf::from(r"C:\Shots\Screenshot_1.png")));
        assert!(!card.holds_only_copy());
        assert_eq!(card.closing(), Closing::Now);
        assert_eq!(card.auto_close_ms(), Some(DONE_MS));
        assert_eq!(card.buttons(), [Action::Close, Action::Retry]);
        assert_eq!(
            card.content().detail,
            Detail::Line("Screenshot_1.png".to_string())
        );
    }

    #[test]
    fn a_saved_image_can_be_retried_and_needs_no_second_save() {
        let mut card = failed();
        card.saved(Ok(PathBuf::from("shot.png")));
        assert!(card.retryable());
        card.restart();
        assert!(!card.retryable(), "one upload at a time");
        assert_eq!(card.bar(), Some(None));
        assert_eq!(card.sent(failure(false)), Next::Show);
        assert_eq!(card.buttons(), [Action::Close, Action::Retry]);
        assert_eq!(card.closing(), Closing::Now, "nothing is lost");
        assert_eq!(card.auto_close_ms(), None, "the failure is still news");
    }

    #[test]
    fn an_image_saved_because_the_app_ends_is_not_the_only_copy() {
        let mut card = Card::new(false, false);
        assert!(card.holds_only_copy(), "the editor is gone already");
        card.rescued();
        assert!(!card.holds_only_copy());
    }

    #[test]
    fn closing_during_an_upload_cancels_it_and_keeps_the_only_copy() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let mut stopped = Card::new(false, false);
        assert_eq!(stopped.closing(), Closing::AfterRequest);
        stopped.dismiss();
        assert_eq!(stopped.bar(), None, "nothing moves on a closed card");
        assert!(stopped.holds_only_copy(), "the app may end meanwhile");
        assert_eq!(stopped.sent(failure(false)), Next::Show);

        // The image was stored before the upload could be stopped.
        let mut withdrawn = Card::new(false, false);
        withdrawn.dismiss();
        assert_eq!(withdrawn.sent(stored()), Next::Delete(URL.to_string()));
        assert_eq!(withdrawn.link(), None);
        assert!(withdrawn.holds_only_copy(), "the image is being deleted");
        assert_eq!(withdrawn.deleted(URL.to_string(), Ok(())), Next::Show);

        let contents = [stopped.content(), withdrawn.content()];
        set_preference(LanguagePreference::System);
        for content in contents {
            assert_eq!(content.title, "Upload cancelled");
            assert_eq!(
                content.detail,
                Detail::Problem(
                    "The screenshot is not uploaded, and it is not saved anywhere else."
                        .to_string()
                )
            );
        }
        for mut card in [stopped, withdrawn] {
            assert_eq!(card.buttons(), [Action::Close, Action::Retry, Action::Save]);
            assert_eq!(card.auto_close_ms(), None);
            assert_eq!(card.closing(), Closing::AfterConfirmation);
            card.restart();
            assert_eq!(card.sent(stored()), Next::Show);
            assert_eq!(card.link(), Some(URL), "the next attempt is not cancelled");
        }
    }

    #[test]
    fn a_cancelled_upload_of_a_saved_screenshot_just_closes() {
        let retried = || {
            let mut card = failed();
            card.saved(Ok(PathBuf::from("shot.png")));
            card.restart();
            card.dismiss();
            card
        };
        assert_eq!(retried().sent(failure(false)), Next::Close);
        let mut card = retried();
        card.sent(stored());
        assert_eq!(card.deleted(URL.to_string(), Ok(())), Next::Close);
        let mut card = retried();
        assert_eq!(card.sent(failure(true)), Next::Show, "it may be online");
        assert_eq!(card.closing(), Closing::Now);
    }

    #[test]
    fn a_failed_card_says_when_the_image_may_be_online() {
        const WARNING: &str =
            "The image may have reached your Worker all the same. Check Cloudflare › Images.";
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let refused = failed();
        let mut unclear = Card::new(false, false);
        assert_eq!(unclear.sent(failure(true)), Next::Show);
        let mut details = vec![refused.content().detail, unclear.content().detail];
        // Neither a failed save nor a refused second attempt settles the first one.
        unclear.saved(Err("Disk full.".to_string()));
        details.push(unclear.content().detail);
        unclear.restart();
        unclear.sent(failure(false));
        details.push(unclear.content().detail);
        let questions = [refused.discard_question(), unclear.discard_question()];
        set_preference(LanguagePreference::System);
        assert_eq!(
            details,
            [
                "No connection.".to_string(),
                format!("No connection.\n{WARNING}"),
                format!("Disk full.\n{WARNING}"),
                format!("No connection.\n{WARNING}"),
            ]
            .map(Detail::Problem)
        );
        assert!(questions[0].contains("was not uploaded"));
        assert!(!questions[1].contains("was not uploaded"));
        assert!(questions[1].contains("Cloudflare › Images"));
        assert_eq!(unclear.closing(), Closing::AfterConfirmation);
    }

    #[test]
    fn a_cancelled_upload_comes_back_when_the_image_may_still_be_online() {
        let mut card = Card::new(false, false);
        card.dismiss();
        assert_eq!(card.sent(failure(true)), Next::Show);
        assert_eq!(card.auto_close_ms(), None);
        assert_eq!(card.closing(), Closing::AfterConfirmation);
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let detail = card.content().detail;
        set_preference(LanguagePreference::System);
        assert_eq!(
            detail,
            Detail::Problem(
                "The image may have reached your Worker all the same. Check Cloudflare › Images."
                    .to_string()
            )
        );

        // The Worker has the image but refuses to delete it.
        let mut card = Card::new(false, false);
        card.dismiss();
        card.sent(stored());
        let refused = card.deleted(URL.to_string(), Err("Offline.".to_string()));
        assert_eq!(refused, Next::Show);
        assert_eq!(card.link(), Some(URL), "deleting can be tried again");
        assert_eq!(card.auto_close_ms(), None);
        assert_eq!(card.closing(), Closing::Now, "the next click does close it");
    }

    #[test]
    fn deleting_an_uploaded_image_reports_success_and_failure() {
        let mut card = uploaded();
        assert_eq!(card.delete().as_deref(), Some(URL));
        assert_eq!(card.delete(), None, "one deletion at a time");
        assert_eq!(card.bar(), Some(None));
        assert_eq!(card.buttons(), [Action::Close]);
        assert_eq!(card.auto_close_ms(), None);
        card.set_copied(true);
        assert_eq!(
            card.deleted(URL.to_string(), Err("Offline.".to_string())),
            Next::Show
        );
        assert_eq!(
            card.content().detail,
            Detail::Problem("Offline.".to_string())
        );
        assert!(card.buttons().contains(&Action::Delete));

        assert!(card.delete().is_some());
        assert_eq!(card.deleted(URL.to_string(), Ok(())), Next::Show);
        assert_eq!(card.link(), None);
        assert_eq!(card.buttons(), [Action::Close]);
        assert_eq!(card.auto_close_ms(), Some(DONE_MS));
        assert_eq!(failed().delete(), None, "nothing is online");
    }

    #[test]
    fn closing_during_a_deletion_waits_for_its_result() {
        let mut card = uploaded();
        card.delete();
        assert_eq!(card.closing(), Closing::AfterRequest);
        card.dismiss();
        assert_eq!(card.deleted(URL.to_string(), Ok(())), Next::Close);
    }

    #[test]
    fn the_card_says_that_a_link_is_protected_and_that_the_image_became_a_jpeg() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let mut card = Card::new(true, true);
        let expected = [
            "Password-protected link",
            "JPEG instead of PNG: the PNG was over 10 MB",
        ];
        let uploading = card.content().notes;
        card.sent(stored());
        let done = card.content().notes;
        let spoken = card.announcement();
        card.delete();
        let deleting = card.content().notes;
        card.deleted(URL.to_string(), Ok(()));
        let deleted = card.content().notes;
        set_preference(LanguagePreference::System);
        assert_eq!(uploading, expected);
        assert_eq!(done, expected);
        assert_eq!(deleting, expected);
        assert!(deleted.is_empty(), "there is no link any more");
        assert_eq!(
            spoken,
            format!("Uploaded. {}. {}", expected[0], expected[1]),
            "the announcement has everything but the link"
        );
        assert!(uploaded().content().notes.is_empty());
    }

    #[test]
    fn an_uploaded_card_names_near_limits_and_a_worker_update() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let mut card = Card::new(false, false);
        let uploading = card.content().notes;
        card.sent(Ok(Uploaded {
            url: URL.to_string(),
            warning: LimitWarning {
                uploads: true,
                views: false,
                storage: true,
            },
            worker_update: true,
            ..Uploaded::default()
        }));
        let done = card.content().notes;
        set_preference(LanguagePreference::System);
        assert!(uploading.is_empty(), "the Worker has not answered yet");
        assert_eq!(
            done,
            [
                "Near or at a limit: uploads, storage",
                "Worker update available · Settings › Sharing",
            ]
        );
        assert_eq!(card.auto_close_ms(), Some(DONE_MS), "it stays a quiet hint");
    }

    #[test]
    fn a_chosen_expiry_is_confirmed_or_the_card_stays_until_the_user_has_seen_why_not() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        const END: i64 = 1_800_000_000;
        let answered = |expiry| {
            let mut card = Card::new(false, false);
            card.sent(Ok(Uploaded {
                url: URL.to_string(),
                expiry: Some(expiry),
                ..Uploaded::default()
            }));
            card
        };
        let taken = answered(Expiry::At(END));
        let ignored = answered(Expiry::Ignored);
        let notes = [taken.content().notes, ignored.content().notes];
        let spoken = ignored.announcement();
        set_preference(LanguagePreference::System);
        assert_eq!(notes[0].len(), 1);
        assert!(notes[0][0].starts_with("Link expires 2027-01-1"));
        assert_eq!(notes[1], ["Expiry not applied: update your Worker first"]);
        assert!(spoken.contains(&notes[1][0]), "{spoken}");
        assert_eq!(taken.auto_close_ms(), Some(DONE_MS));
        assert_eq!(ignored.auto_close_ms(), None);
        assert_eq!(ignored.closing(), Closing::Now);
    }

    #[test]
    fn every_phase_has_its_own_title() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let mut card = Card::new(false, false);
        let mut titles = vec![card.content().title];
        card.progressed(425);
        titles.push(card.content().title);
        card.progressed(1000);
        titles.push(card.content().title);
        card.sent(failure(false));
        titles.push(card.content().title);
        let spoken = card.announcement();
        card.saved(Err("Disk full.".to_string()));
        titles.push(card.content().title);
        card.saved(Ok(PathBuf::from("shot.png")));
        titles.push(card.content().title);
        let mut card = uploaded();
        card.delete();
        titles.push(card.content().title);
        card.deleted(URL.to_string(), Err(String::new()));
        titles.push(card.content().title);
        card.deleted(URL.to_string(), Ok(()));
        titles.push(card.content().title);
        let mut card = Card::new(false, false);
        card.dismiss();
        card.sent(failure(true));
        titles.push(card.content().title);
        set_preference(LanguagePreference::System);
        assert_eq!(
            titles,
            [
                "Uploading…",
                "Uploading… 42%",
                "Finishing…",
                "Upload failed",
                "Save failed",
                "Screenshot saved",
                "Deleting image…",
                "Could not delete the image",
                "Image deleted",
                "Upload cancelled",
            ]
        );
        assert_eq!(spoken, "Upload failed. No connection.");
    }

    #[test]
    fn only_windows_versions_that_can_hide_the_card_from_captures_are_asked_to() {
        assert!(excludable_from_capture(Some(19041)));
        assert!(excludable_from_capture(Some(26200)));
        assert!(!excludable_from_capture(Some(18363)));
        assert!(!excludable_from_capture(None), "an unknown version");
    }

    const WORK: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn slot(window: isize, height: i32) -> Slot {
        Slot {
            window,
            left: 1528,
            work: WORK,
            margin: 12,
            gap: 8,
            height,
            shown: true,
            bottom: i32::MIN,
        }
    }

    fn bottoms(cards: &[Slot]) -> Vec<i32> {
        cards.iter().map(|card| card.bottom).collect()
    }

    #[test]
    fn cards_stack_upwards_and_close_ranks() {
        let mut cards = vec![slot(1, 112), slot(2, 132), slot(3, 112)];
        assert_eq!(restack(&mut cards).len(), 3);
        assert_eq!(bottoms(&cards), [1028, 908, 768]);
        assert!(restack(&mut cards).is_empty(), "nothing moves twice");

        // The lowest card grows for a failure: those above it make room.
        cards[0].height = 152;
        let moved = restack(&mut cards);
        assert_eq!(moved, cards[1..]);
        assert_eq!(bottoms(&cards), [1028, 868, 728]);

        // A closed card gives its room back even while its window waits.
        cards[0].shown = false;
        restack(&mut cards);
        assert_eq!(bottoms(&cards)[1..], [1028, 888]);
    }

    #[test]
    fn each_monitor_has_its_own_stack() {
        let mut other = slot(2, 112);
        other.work = RECT {
            left: 1920,
            top: 100,
            right: 3840,
            bottom: 1180,
        };
        let mut cards = vec![slot(1, 112), other, slot(3, 112)];
        restack(&mut cards);
        assert_eq!(bottoms(&cards), [1028, 1168, 908]);
    }

    #[test]
    fn a_full_stack_never_leaves_the_screen() {
        let mut cards: Vec<Slot> = (1..=12).map(|window| slot(window, 132)).collect();
        restack(&mut cards);
        assert!(
            cards
                .iter()
                .all(|card| card.bottom - card.height >= WORK.top)
        );
        assert_eq!(
            bottoms(&cards)[7..],
            [132; 5],
            "the cards that do not fit wait at the top"
        );
    }
}
