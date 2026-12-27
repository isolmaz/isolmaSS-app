//! The password and the expiry of a single upload without their dialog
//! (`cloud_settings_window/upload_options.rs`): which expiries it offers, what it says about
//! them and which passwords it takes.
use serde_json::Value;

/// The first version of the Worker that takes an expiry with an upload.
const EXPIRY_VERSION: u64 = 7;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// What the user chose for one upload; `None` stands for what applies to every upload. It has
/// no `Debug`, so that the password cannot get into a message.
#[derive(Clone, Default)]
pub struct ShareOptions {
    pub password: Option<String>,
    /// Seconds from the upload to the end of the link.
    pub expires_in: Option<u64>,
}

/// Which expiries the Worker takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// The Worker has not answered yet.
    Asking,
    /// Any up to its retention, in days.
    Within(u64),
    /// The Worker would ignore an expiry.
    WorkerTooOld,
    Unanswered,
}

impl Offer {
    /// What follows from the statistics of the Worker, `None` when it did not send them.
    pub fn read(stats: Option<&Value>) -> Self {
        let Some(stats) = stats else {
            return Self::Unanswered;
        };
        // A Worker that names no version is older still.
        if stats["worker_version"].as_u64() < Some(EXPIRY_VERSION) {
            return Self::WorkerTooOld;
        }
        stats["settings"]["retention_days"]
            .as_u64()
            .map_or(Self::Unanswered, Self::Within)
    }

    /// The choices of the dialog, each with its [`ShareOptions::expires_in`]: the usual expiry
    /// first, then the shorter ones.
    pub fn choices(self) -> Vec<(String, Option<u64>)> {
        let (usual, retention) = match self {
            Self::Within(1) => (crate::i18n::t("As usual: after 1 day").to_owned(), DAY),
            Self::Within(days) => (
                crate::i18n::tf("As usual: after {} days", &[&days]),
                days.saturating_mul(DAY),
            ),
            _ => (crate::i18n::t("As usual").to_owned(), 0),
        };
        let mut choices = vec![(usual, None)];
        for (label, seconds) in [
            (crate::i18n::t("After 1 hour"), HOUR),
            (crate::i18n::t("After 1 day"), DAY),
            (crate::i18n::t("After 7 days"), 7 * DAY),
            (crate::i18n::t("After 30 days"), 30 * DAY),
        ] {
            if seconds < retention {
                choices.push((label.to_owned(), Some(seconds)));
            }
        }
        choices
    }

    /// The line below the choices.
    pub fn note(self) -> &'static str {
        match self {
            Self::Asking => crate::i18n::t("Asking your Worker which expiries it takes…"),
            Self::Within(_) => crate::i18n::t(
                "The link and the image are deleted then, or earlier when newer images push it out.",
            ),
            Self::WorkerTooOld => crate::i18n::t(
                "Your Worker is too old for an expiry of its own. Choose Update Worker in Settings › Manage.",
            ),
            Self::Unanswered => {
                crate::i18n::t("Your Worker did not answer, so only the usual expiry is available.")
            }
        }
    }
}

/// Why a password cannot be used.
pub fn password_refusal() -> &'static str {
    crate::i18n::t(
        "The password needs at least 12 characters and at most 128 UTF-8 bytes; leave it empty for the usual setting.",
    )
}

/// The password typed into the dialog, `None` for an empty field, or why it cannot be used.
pub fn read_password(text: String) -> Result<Option<String>, &'static str> {
    if text.is_empty() {
        Ok(None)
    } else if crate::cloudflare_setup::valid_image_password(&text) {
        Ok(Some(text))
    } else {
        Err(password_refusal())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{LanguagePreference, TEST_LANGUAGE_LOCK, set_preference};
    use crate::settings::test_env::lock;
    use serde_json::json;

    fn stats(version: u64, retention_days: u64) -> Value {
        json!({"worker_version": version, "settings": {"retention_days": retention_days}})
    }

    /// The expiries that `offer` has besides the usual one.
    fn shorter(offer: Offer) -> Vec<Option<u64>> {
        let choices = offer.choices();
        assert_eq!(choices[0].1, None, "the usual expiry comes first");
        choices[1..].iter().map(|(_, seconds)| *seconds).collect()
    }

    #[test]
    fn every_expiry_is_shorter_than_the_retention_of_the_worker() {
        for (days, expected) in [
            (1, vec![HOUR]),
            (2, vec![HOUR, DAY]),
            (7, vec![HOUR, DAY]),
            (30, vec![HOUR, DAY, 7 * DAY]),
            (31, vec![HOUR, DAY, 7 * DAY, 30 * DAY]),
            (3650, vec![HOUR, DAY, 7 * DAY, 30 * DAY]),
        ] {
            let offer = Offer::read(Some(&stats(EXPIRY_VERSION, days)));
            assert_eq!(offer, Offer::Within(days));
            let expected: Vec<_> = expected.into_iter().map(Some).collect();
            assert_eq!(shorter(offer), expected, "{days} days");
        }
    }

    #[test]
    fn an_expiry_is_offered_only_by_a_worker_that_applies_it() {
        let too_old = Offer::read(Some(&stats(EXPIRY_VERSION - 1, 30)));
        assert_eq!(too_old, Offer::WorkerTooOld);
        let unversioned = json!({"settings": {"retention_days": 30}});
        assert_eq!(Offer::read(Some(&unversioned)), Offer::WorkerTooOld);
        let newer = Offer::read(Some(&stats(EXPIRY_VERSION + 1, 30)));
        assert_eq!(newer, Offer::Within(30));
        assert_eq!(Offer::read(None), Offer::Unanswered);
        let strange = json!({"worker_version": EXPIRY_VERSION});
        assert_eq!(Offer::read(Some(&strange)), Offer::Unanswered);
        for offer in [Offer::Asking, Offer::WorkerTooOld, Offer::Unanswered] {
            assert!(shorter(offer).is_empty(), "{offer:?}");
        }
    }

    #[test]
    fn the_bundled_worker_takes_an_expiry() {
        let bundled = stats(crate::cloudflare_oauth::WORKER_VERSION, 30);
        assert_eq!(Offer::read(Some(&bundled)), Offer::Within(30));
        assert!(include_str!("../../cloudflare/worker.mjs").contains("'X-Image-Expires-In'"));
    }

    #[test]
    fn the_dialog_names_the_usual_expiry_and_says_why_there_is_no_other() {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        let usual = [Offer::Within(1), Offer::Within(30), Offer::WorkerTooOld]
            .map(|offer| offer.choices().remove(0).0);
        let notes = [
            Offer::Asking,
            Offer::Within(30),
            Offer::WorkerTooOld,
            Offer::Unanswered,
        ]
        .map(Offer::note);
        set_preference(LanguagePreference::System);
        assert_eq!(
            usual,
            [
                "As usual: after 1 day",
                "As usual: after 30 days",
                "As usual"
            ]
        );
        assert!(notes[0].starts_with("Asking"), "{}", notes[0]);
        assert!(notes[1].contains("deleted"), "{}", notes[1]);
        assert!(notes[2].contains("Update Worker"), "{}", notes[2]);
        assert!(notes[3].contains("did not answer"), "{}", notes[3]);
    }

    #[test]
    fn a_password_is_taken_as_the_worker_takes_it_and_an_empty_one_means_the_usual() {
        let read = |text: &str| read_password(text.to_owned());
        assert_eq!(read(""), Ok(None));
        for text in [
            "exactly12chr",
            "correct horse battery",
            "ü".repeat(64).as_str(),
        ] {
            assert_eq!(read(text), Ok(Some(text.to_owned())));
        }
        for text in [
            "elevenchars",
            "correct\thorse battery",
            "ü".repeat(65).as_str(),
        ] {
            assert!(read(text).is_err(), "{text:?}");
        }
    }
}
