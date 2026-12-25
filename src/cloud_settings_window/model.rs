//! The Cloudflare window without its controls: the limits and the values the Worker accepts,
//! what saving them deletes, the loaded part of the image list, the status after loading and
//! what closing the window means while something runs.
use crate::cloudflare_setup::LimitWarning;
use serde_json::{Map, Value};

/// A number of the Limits tab.
pub struct Limit {
    /// The Worker's name for the setting.
    pub field: &'static str,
    /// The stored value of one shown unit. Storage is in decimal megabytes because the
    /// Worker's free-plan ceiling is 800,000,000 bytes.
    pub unit: u64,
    /// The stored values the Worker accepts, as in `SETTINGS` of `cloudflare/worker.mjs`.
    range: (u64, u64),
}

const fn limit(field: &'static str, unit: u64, min: u64, max: u64) -> Limit {
    Limit {
        field,
        unit,
        range: (min, max),
    }
}

pub const LIMITS: [Limit; 7] = [
    limit("max_active", 1, 1, 5000),
    limit("daily_upload_limit", 1, 1, 1000),
    limit("daily_view_limit", 1, 1, 20_000),
    limit("max_image_bytes", 1024 * 1024, 1024, 10 * 1024 * 1024),
    limit("max_storage_bytes", 1_000_000, 1_048_576, 800_000_000),
    limit("retention_days", 1, 1, 3650),
    limit("warning_percent", 1, 1, 100),
];

pub fn limit_labels() -> [&'static str; LIMITS.len()] {
    [
        crate::i18n::t("Latest images kept"),
        crate::i18n::t("Daily uploads"),
        crate::i18n::t("View warning (daily)"),
        crate::i18n::t("Image size (MB)"),
        crate::i18n::t("Total storage (MB)"),
        crate::i18n::t("Retention (days)"),
        crate::i18n::t("Warn/stop at (%)"),
    ]
}

impl Limit {
    /// The lowest and the highest number the user can enter.
    fn shown_range(&self) -> (u64, u64) {
        let (min, max) = self.range;
        (min.div_ceil(self.unit), max / self.unit)
    }
}

/// The settings for the Worker from the texts of the limit fields, or the first field it would
/// refuse, with the numbers it accepts.
pub fn read_limits(texts: &[String; LIMITS.len()]) -> Result<Map<String, Value>, (usize, String)> {
    let mut settings = Map::new();
    for (index, (limit, text)) in LIMITS.iter().zip(texts).enumerate() {
        let (min, max) = limit.shown_range();
        let number = text
            .parse::<u64>()
            .ok()
            .filter(|number| (min..=max).contains(number))
            .ok_or_else(|| {
                let label = limit_labels()[index];
                let message = crate::i18n::tf(
                    "“{}” must be a whole number from {} to {}.",
                    &[&label, &min, &max],
                );
                (index, message)
            })?;
        settings.insert(limit.field.into(), (number * limit.unit).into());
    }
    Ok(settings)
}

/// An image in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub id: String,
    pub url: String,
    created_at: i64,
}

/// The loaded part of the Worker's image list, newest first.
#[derive(Default)]
pub struct ImageList {
    images: Vec<Image>,
    /// Where the next page starts, as the Worker says.
    next_offset: Option<u64>,
    /// How many images the Worker stores.
    total: u64,
}

impl ImageList {
    /// An empty list for the `total` images of the Worker.
    pub fn new(total: u64) -> Self {
        Self {
            total,
            ..Self::default()
        }
    }

    pub fn get(&self, index: usize) -> Option<&Image> {
        self.images.get(index)
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn set_total(&mut self, total: u64) {
        self.total = total;
    }

    /// Where to go on loading, `None` when everything is listed. The Worker names a next page
    /// after every full one, even when nothing is left for it.
    pub fn more(&self) -> Option<u64> {
        self.next_offset.filter(|&offset| offset < self.total)
    }

    /// The Worker stores no image at all.
    pub fn nothing_stored(&self) -> bool {
        self.images.is_empty() && self.more().is_none()
    }

    /// Adds a page of the list and returns its records that are new. An upload moves the
    /// images of the next page down, so a page can repeat some. Links that do not belong to
    /// `origin` are left out: they must never be opened or copied.
    pub fn append<'a>(&mut self, page: &'a Value, origin: &str) -> Vec<&'a Value> {
        let mut added = Vec::new();
        for record in page["images"].as_array().into_iter().flatten() {
            let (Some(id), Some(url)) = (record["id"].as_str(), record["url"].as_str()) else {
                continue;
            };
            if !crate::upload::is_share_link(origin, url)
                || self.images.iter().any(|image| image.id == id)
            {
                continue;
            }
            self.images.push(Image {
                id: id.to_owned(),
                url: url.to_owned(),
                created_at: record["created_at"].as_i64().unwrap_or(0),
            });
            added.push(record);
        }
        self.next_offset = page["next_offset"].as_u64();
        added
    }

    /// Takes a deleted image out and returns where it was. The pages that are not loaded yet
    /// move up by one with it.
    pub fn remove(&mut self, id: &str) -> Option<usize> {
        let index = self.images.iter().position(|image| image.id == id)?;
        self.images.remove(index);
        self.total = self.total.saturating_sub(1);
        self.next_offset = self.next_offset.map(|offset| offset.saturating_sub(1));
        Some(index)
    }

    /// What saving `settings` deletes at once, `None` when that is nothing. `retention_days`
    /// is the stored retention and `now` the Unix time. A lower storage limit is not among
    /// it: the Worker then refuses uploads, but keeps its images.
    pub fn deletion_warning(
        &self,
        settings: &Map<String, Value>,
        retention_days: u64,
        now: i64,
    ) -> Option<String> {
        let number = |field: &str| settings.get(field).and_then(Value::as_u64);
        let mut effects = Vec::new();
        if let Some(kept) = number("max_active").filter(|&kept| kept < self.total) {
            effects.push(crate::i18n::tf(
                "Only the latest {} images are kept. Older images deleted now, with their links: {}.",
                &[&kept, &(self.total - kept)],
            ));
        }
        if let Some(days) = number("retention_days")
            .filter(|&days| self.holds_older_than(days, now, days < retention_days))
        {
            effects.push(if days == 1 {
                crate::i18n::t("Images older than 1 day are deleted now, with their links.")
                    .to_owned()
            } else {
                crate::i18n::tf(
                    "Images older than {} days are deleted now, with their links.",
                    &[&days],
                )
            });
        }
        if effects.is_empty() {
            return None;
        }
        effects.push(crate::i18n::t("This cannot be undone.").to_owned());
        Some(effects.join("\n\n"))
    }

    /// Whether an image is older than `days`. `otherwise` is the answer for images that are not
    /// loaded: those are older than all that are.
    fn holds_older_than(&self, days: u64, now: i64, otherwise: bool) -> bool {
        let oldest = now.saturating_sub_unsigned(days * 86_400);
        self.images.iter().any(|image| image.created_at <= oldest)
            || (self.more().is_some() && otherwise)
    }
}

/// The limits that the statistics report as near.
pub fn limit_warning(stats: &Value) -> LimitWarning {
    serde_json::from_value(stats["warning"].clone()).unwrap_or_default()
}

/// The status line once everything is loaded.
pub fn loaded_status(outdated: bool, nothing_stored: bool, warning: LimitWarning) -> String {
    let status = if outdated {
        crate::i18n::t("A Worker update is available. Press Update Worker.")
    } else if nothing_stored {
        crate::i18n::t("Connected · No images uploaded yet.")
    } else {
        crate::i18n::t("Connected · Statistics are up to date.")
    };
    match warning.text() {
        Some(near) => format!("{near}\r\n{status}"),
        None => status.to_owned(),
    }
}

/// What the window's background thread is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// Loads statistics or images.
    Load,
    /// Waits for the consent in the browser.
    SignIn,
    /// Changes something in the cloud: the Worker, its settings or an image.
    Change,
}

impl Task {
    /// The status while the closed window waits for the task to end, `None` when it can go at
    /// once because nobody needs the result.
    pub fn closing_status(self) -> Option<&'static str> {
        match self {
            Self::Load => None,
            Self::SignIn => Some(crate::i18n::t("Cancelling the Cloudflare sign-in…")),
            Self::Change => Some(crate::i18n::t(
                "The window closes as soon as the running Cloudflare step has ended…",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{LanguagePreference, TEST_LANGUAGE_LOCK, set_preference};
    use crate::settings::test_env::lock;
    use serde_json::json;

    const ORIGIN: &str = "https://isolmass-share-abc.example.workers.dev";
    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;
    const WORKER: &str = include_str!("../../cloudflare/worker.mjs");

    /// Runs `check` with the interface in English.
    fn in_english(check: impl FnOnce()) {
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::English);
        check();
        set_preference(LanguagePreference::System);
    }

    /// The value of a product such as `10 * 1024 * 1024` in the Worker's source.
    fn product(text: &str) -> u64 {
        text.split(" * ")
            .map(|factor| factor.replace('_', "").parse::<u64>().expect(factor))
            .product()
    }

    #[test]
    fn the_app_accepts_exactly_the_limits_the_worker_accepts() {
        let between = |from: &str, to: &str| {
            let (_, rest) = WORKER.split_once(from).expect(from);
            rest.split_once(to).expect(to).0
        };
        let storage = between("const FREE_STORAGE_BYTES = ", ";");
        let settings = between("const SETTINGS = {", "};").replace("FREE_STORAGE_BYTES", storage);
        let ranges: Vec<(&str, (u64, u64))> = settings
            .lines()
            .filter_map(|line| line.trim().split_once(": ["))
            .map(|(field, bounds)| {
                let (min, max) = bounds
                    .trim_end_matches("],")
                    .split_once(", ")
                    .expect("two bounds");
                (field, (product(min), product(max)))
            })
            .collect();
        assert_eq!(ranges.len(), LIMITS.len(), "{ranges:?}");
        for limit in &LIMITS {
            assert!(
                ranges.contains(&(limit.field, limit.range)),
                "{}: {:?} is not in {ranges:?}",
                limit.field,
                limit.range
            );
        }
    }

    fn texts(values: [&str; 7]) -> [String; 7] {
        values.map(str::to_owned)
    }

    const DEFAULTS: [&str; 7] = ["50", "20", "1000", "10", "800", "30", "90"];

    #[test]
    fn the_defaults_of_the_worker_survive_loading_and_saving() {
        let settings = read_limits(&texts(DEFAULTS)).expect("valid limits");
        assert_eq!(
            Value::Object(settings),
            json!({
                "max_active": 50, "daily_upload_limit": 20, "daily_view_limit": 1000,
                "max_image_bytes": 10_485_760, "max_storage_bytes": 800_000_000,
                "retention_days": 30, "warning_percent": 90,
            })
        );
    }

    #[test]
    fn a_limit_out_of_range_names_the_field_and_the_numbers_it_takes() {
        in_english(|| {
            let ranges = [
                (1, 5000),
                (1, 1000),
                (1, 20_000),
                (1, 10),
                (2, 800),
                (1, 3650),
                (1, 100),
            ];
            for (index, (min, max)) in ranges.into_iter().enumerate() {
                let read = |text: String| {
                    let mut fields = texts(DEFAULTS);
                    fields[index] = text;
                    read_limits(&fields)
                };
                let expected = format!(
                    "“{}” must be a whole number from {min} to {max}.",
                    limit_labels()[index]
                );
                for value in [min, max] {
                    assert!(read(value.to_string()).is_ok(), "{value} in field {index}");
                }
                for text in [
                    (min - 1).to_string(),
                    (max + 1).to_string(),
                    u64::MAX.to_string(),
                    String::new(),
                    "1.5".to_owned(),
                ] {
                    assert_eq!(read(text), Err((index, expected.clone())));
                }
            }
        });
    }

    fn id(number: usize) -> String {
        format!("{number:032}")
    }

    /// The record of image `number`, stored `age` days before [`NOW`].
    fn record(number: usize, age: i64) -> Value {
        json!({
            "id": id(number), "url": format!("{ORIGIN}/i/{}", id(number)),
            "created_at": NOW - age * DAY,
        })
    }

    fn page(records: &[Value], next_offset: Option<u64>) -> Value {
        json!({"images": records, "next_offset": next_offset})
    }

    fn ids(list: &ImageList) -> Vec<String> {
        (0..list.len())
            .filter_map(|index| list.get(index))
            .map(|image| image.id.clone())
            .collect()
    }

    #[test]
    fn pages_add_up_to_the_whole_list() {
        let mut list = ImageList::new(3);
        let first = page(&[record(1, 0), record(2, 1)], Some(2));
        assert_eq!(list.append(&first, ORIGIN).len(), 2);
        assert_eq!(list.more(), Some(2));
        // An upload moved image 2 to the second page, and one more image is stored.
        list.set_total(4);
        let second = page(&[record(2, 1), record(3, 2)], Some(4));
        let added = list.append(&second, ORIGIN);
        assert_eq!(added, [&record(3, 2)]);
        assert_eq!(ids(&list), [id(1), id(2), id(3)]);
        assert_eq!(list.get(2).unwrap().url, format!("{ORIGIN}/i/{}", id(3)));
        assert_eq!(list.more(), None, "a full last page is not followed by one");
        assert_eq!(list.total(), 4);
    }

    #[test]
    fn records_that_are_not_images_of_this_installation_are_left_out() {
        let mut list = ImageList::new(9);
        let foreign = json!({"id": id(1), "url": format!("https://evil.example/i/{}", id(1))});
        let records = [foreign, json!({"id": id(2)}), json!("text")];
        assert!(list.append(&page(&records, None), ORIGIN).is_empty());
        assert!(list.append(&json!({"error": "No."}), ORIGIN).is_empty());
        assert_eq!(list.len(), 0);
        assert!(list.nothing_stored());
    }

    #[test]
    fn a_deletion_moves_the_next_page_up() {
        let mut list = ImageList::new(4);
        list.append(&page(&[record(1, 0), record(2, 1)], Some(2)), ORIGIN);
        assert_eq!(list.remove(&id(1)), Some(0));
        assert_eq!(ids(&list), [id(2)]);
        assert_eq!(list.total(), 3);
        assert_eq!(list.more(), Some(1), "image 3 is now the second one");
        assert_eq!(list.remove(&id(1)), None, "it is gone already");
        assert_eq!(list.more(), Some(1));

        // Nothing is listed any more, but the Worker still has two images.
        assert_eq!(list.remove(&id(2)), Some(0));
        assert_eq!(list.more(), Some(0));
        assert!(!list.nothing_stored());
        list.append(&page(&[record(3, 2), record(4, 3)], None), ORIGIN);
        assert_eq!(list.remove(&id(4)), Some(1));
        assert_eq!(list.remove(&id(3)), Some(0));
        assert!(list.nothing_stored());
    }

    /// [`ImageList::deletion_warning`] for new values of the two limits that delete images.
    fn warning(list: &ImageList, kept: &str, days: &str) -> Option<String> {
        let mut fields = texts(DEFAULTS);
        fields[0] = kept.to_owned();
        fields[5] = days.to_owned();
        // The lowest storage limit, which deletes nothing.
        fields[4] = "2".to_owned();
        let settings = read_limits(&fields).expect("valid limits");
        list.deletion_warning(&settings, 30, NOW)
    }

    #[test]
    fn saving_limits_warns_only_about_images_that_go_at_once() {
        in_english(|| {
            let mut list = ImageList::new(3);
            let records = [record(1, 0), record(2, 5), record(3, 20)];
            list.append(&page(&records, None), ORIGIN);
            for (kept, days) in [("50", "30"), ("3", "21"), ("5000", "3650")] {
                assert_eq!(
                    warning(&list, kept, days),
                    None,
                    "{kept} images, {days} days"
                );
            }
            assert_eq!(
                warning(&list, "2", "30").as_deref(),
                Some(
                    "Only the latest 2 images are kept. Older images deleted now, with their links: 1.\n\n\
                     This cannot be undone."
                )
            );
            assert_eq!(
                warning(&list, "50", "20").as_deref(),
                Some(
                    "Images older than 20 days are deleted now, with their links.\n\n\
                     This cannot be undone."
                )
            );
            let both = warning(&list, "1", "1").expect("a warning");
            assert!(both.contains("Only the latest 1 images"), "{both}");
            assert!(both.contains("older than 1 day are"), "{both}");
        });
    }

    #[test]
    fn a_shorter_retention_warns_when_older_images_are_not_loaded() {
        let mut list = ImageList::new(100);
        list.append(&page(&[record(1, 0)], Some(1)), ORIGIN);
        assert!(
            warning(&list, "100", "29").is_some(),
            "the rest may be older"
        );
        assert_eq!(warning(&list, "100", "30"), None, "nothing changes");
        assert_eq!(warning(&list, "100", "31"), None);
    }

    #[test]
    fn the_status_puts_a_near_limit_first() {
        in_english(|| {
            let calm = LimitWarning::default();
            assert_eq!(
                loaded_status(false, false, calm),
                "Connected · Statistics are up to date."
            );
            assert_eq!(
                loaded_status(false, true, calm),
                "Connected · No images uploaded yet."
            );
            let stats = json!({"warning": {"uploads": true, "views": false, "storage": true}});
            assert_eq!(
                loaded_status(true, false, limit_warning(&stats)),
                "Near or at a limit: uploads, storage\r\n\
                 A Worker update is available. Press Update Worker."
            );
            assert_eq!(limit_warning(&json!({})), calm);
        });
    }

    #[test]
    fn closing_waits_only_for_what_changes_something() {
        in_english(|| {
            assert_eq!(Task::Load.closing_status(), None);
            let sign_in = Task::SignIn.closing_status().expect("a status");
            let change = Task::Change.closing_status().expect("a status");
            assert!(sign_in.starts_with("Cancelling"), "{sign_in}");
            assert!(change.contains("closes as soon as"), "{change}");
        });
    }
}
