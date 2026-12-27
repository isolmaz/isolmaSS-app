//! The Cloudflare window without its controls: the limits and the values the Worker accepts,
//! what saving them deletes, the loaded part of the image list, the questions before a Worker
//! is replaced, deleted or left, what the page says about the connection and what closing the
//! window means while something runs.
use crate::cloudflare_oauth::{Account, ExistingWorker, WORKER_VERSION};
use crate::cloudflare_setup::{LimitWarning, decimal_separator, local_date_time};
use serde_json::{Map, Value};

/// A number that the user sets under Limits.
pub struct Limit {
    /// The Worker's name for the setting.
    pub field: &'static str,
    /// The stored value of one shown unit. Storage is in decimal megabytes because the
    /// Worker's free-plan ceiling is 800,000,000 bytes.
    pub unit: u64,
    /// The stored values the Worker accepts, as in `SETTINGS` of `cloudflare/worker.mjs`.
    range: (u64, u64),
}

pub const LIMITS: [Limit; 7] = [
    Limit {
        field: "max_active",
        unit: 1,
        range: (1, 5000),
    },
    Limit {
        field: "retention_days",
        unit: 1,
        range: (1, 3650),
    },
    Limit {
        field: "daily_upload_limit",
        unit: 1,
        range: (1, 1000),
    },
    Limit {
        field: "daily_view_limit",
        unit: 1,
        range: (1, 20_000),
    },
    Limit {
        field: "max_storage_bytes",
        unit: 1_000_000,
        range: (1_048_576, 800_000_000),
    },
    Limit {
        field: "max_image_bytes",
        unit: 1024 * 1024,
        range: (1024, 10 * 1024 * 1024),
    },
    Limit {
        field: "warning_percent",
        unit: 1,
        range: (1, 100),
    },
];

pub fn limit_labels() -> [&'static str; LIMITS.len()] {
    [
        crate::i18n::t("Latest images kept"),
        crate::i18n::t("Retention (days)"),
        crate::i18n::t("Daily uploads"),
        crate::i18n::t("Daily views"),
        crate::i18n::t("Total storage (MB)"),
        crate::i18n::t("Image size (MB)"),
        crate::i18n::t("Warn/stop at (%)"),
    ]
}

/// What the statistics say about each limit, empty where nothing is counted.
pub fn usage(stats: &Value) -> [String; LIMITS.len()] {
    let now = |used: &dyn std::fmt::Display| crate::i18n::tf("now {}", &[used]);
    let today = |field: &str| crate::i18n::tf("today {}", &[&count(&stats["daily"], field)]);
    [
        now(&count(&stats["images"], "active")),
        String::new(),
        today("uploads"),
        today("views"),
        now(&megabytes(count(&stats["images"], "stored_bytes"))),
        String::new(),
        String::new(),
    ]
}

/// Which of the limits are near.
pub fn near(warning: LimitWarning) -> [bool; LIMITS.len()] {
    LIMITS.map(|limit| match limit.field {
        "daily_upload_limit" => warning.uploads,
        "daily_view_limit" => warning.views,
        "max_storage_bytes" => warning.storage,
        _ => false,
    })
}

/// A number in the JSON of the Worker.
pub fn count(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}

/// Decimal megabytes, as storage is counted, to a tenth.
fn megabytes(bytes: u64) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}{}{}", tenths / 10, decimal_separator(), tenths % 10)
}

/// How many images the Worker stores and how large they are.
pub fn stored_text(stats: &Value) -> String {
    let images = &stats["images"];
    let size = megabytes(count(images, "stored_bytes"));
    match count(images, "active") {
        0 => crate::i18n::t("No images yet").to_owned(),
        1 => crate::i18n::tf("1 image · {} MB", &[&size]),
        active => crate::i18n::tf("{} images · {} MB", &[&active, &size]),
    }
}

/// What the Worker counted this month.
pub fn month_text(stats: &Value) -> String {
    let month = &stats["monthly"];
    let uploads = match count(month, "uploads") {
        1 => crate::i18n::t("1 upload").to_owned(),
        uploads => crate::i18n::tf("{} uploads", &[&uploads]),
    };
    format!("{uploads} · {}", views_text(month))
}

/// How many views there were, of an image or of all of them.
fn views_text(counted: &Value) -> String {
    match count(counted, "views") {
        1 => crate::i18n::t("1 view").to_owned(),
        views => crate::i18n::tf("{} views", &[&views]),
    }
}

impl Limit {
    /// The lowest and the highest number the user can enter.
    fn shown_range(&self) -> (u64, u64) {
        let (min, max) = self.range;
        (min.div_ceil(self.unit), max / self.unit)
    }

    /// The text of the field for the stored value `stored`. One between two units gets a decimal:
    /// the Worker takes any number of bytes, and isolmaSS before 0.8.1 counts storage in MiB.
    pub fn shown(&self, stored: u64) -> String {
        if stored.is_multiple_of(self.unit) {
            return (stored / self.unit).to_string();
        }
        let tenths = (stored.saturating_mul(10).saturating_add(self.unit / 2) / self.unit).max(1);
        format!("{}{}{}", tenths / 10, decimal_separator(), tenths % 10)
    }

    /// The text of the field for the Worker's `settings`, empty when they do not have the value.
    pub fn text(&self, settings: &Value) -> String {
        let stored = settings[self.field].as_u64();
        stored.map_or_else(String::new, |stored| self.shown(stored))
    }

    /// Whether `text` stands for the value in the Worker's `settings`.
    pub fn shows(&self, settings: &Value, text: &str) -> bool {
        let entered = text.parse::<u64>().ok();
        let entered = entered.map(|number| number.saturating_mul(self.unit));
        self.text(settings) == text
            || (entered.is_some() && entered == settings[self.field].as_u64())
    }

    /// The stored value among the Worker's `settings`, if the field still shows it as `text`.
    fn unchanged(&self, settings: &Value, text: &str) -> Option<u64> {
        let (min, max) = self.range;
        settings[self.field]
            .as_u64()
            .filter(|&stored| (min..=max).contains(&stored) && self.shown(stored) == text)
    }
}

/// Whether a limit field has another value than `stored`.
pub fn limits_changed(texts: &[String; LIMITS.len()], stored: &Value) -> bool {
    let mut fields = LIMITS.iter().zip(texts);
    fields.any(|(limit, text)| !limit.shows(stored, text))
}

/// The settings for the Worker from the texts of the limit fields, or the first field it would
/// refuse, with the numbers it accepts. A field that still shows its value in `stored`, the
/// settings the Worker has now, keeps that value exactly.
pub fn read_limits(
    texts: &[String; LIMITS.len()],
    stored: &Value,
) -> Result<Map<String, Value>, (usize, String)> {
    let mut settings = Map::new();
    for (index, (limit, text)) in LIMITS.iter().zip(texts).enumerate() {
        let (min, max) = limit.shown_range();
        let entered = || {
            let number = text.parse::<u64>().ok()?;
            (min..=max).contains(&number).then(|| number * limit.unit)
        };
        let value = limit
            .unchanged(stored, text)
            .or_else(entered)
            .ok_or_else(|| {
                let label = limit_labels()[index];
                let message = crate::i18n::tf(
                    "“{}” must be a whole number from {} to {}.",
                    &[&label, &min, &max],
                );
                (index, message)
            })?;
        settings.insert(limit.field.into(), value.into());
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

    /// How many images there are, and how many of them are listed when that is not all.
    pub fn status(&self) -> String {
        match (self.len(), self.more()) {
            (0, None) => String::new(),
            (1, None) => crate::i18n::t("1 image").to_owned(),
            (listed, None) => crate::i18n::tf("{} images", &[&listed]),
            (listed, Some(_)) => crate::i18n::tf("{} of {} images", &[&listed, &self.total]),
        }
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
    /// move up by one with it, and the tray menu stops offering its link.
    pub fn remove(&mut self, id: &str) -> Option<usize> {
        let index = self.images.iter().position(|image| image.id == id)?;
        crate::upload::forget_link(&self.images.remove(index).url);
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
            let deleted = self.total - kept;
            effects.push(if kept == 1 {
                crate::i18n::tf(
                    "Only the latest image is kept. Older images deleted now, with their links: {}.",
                    &[&deleted],
                )
            } else {
                crate::i18n::tf(
                    "Only the latest {} images are kept. Older images deleted now, with their links: {}.",
                    &[&kept, &deleted],
                )
            });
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

/// What the window knows about the connection of this computer.
#[derive(Clone, Copy, Default)]
pub struct Status<'a> {
    /// The Worker is deleted, and only the connection of this computer to it is left.
    pub deleted: bool,
    /// This computer has no key that the Worker takes.
    pub broken: bool,
    /// The last try to load the statistics failed.
    pub unreachable: bool,
    /// The Worker runs older code than the app bundles.
    pub outdated: bool,
    /// The statistics have been loaded at least once.
    pub loaded: bool,
    /// What went wrong last, empty when nothing did.
    pub problem: &'a str,
    pub warning: LimitWarning,
}

/// The main button of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Main {
    Repair,
    Retry,
    Update,
}

/// What the page says before its groups, and which of those show.
#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub title: &'static str,
    /// What is wrong, empty when nothing is.
    pub alert: String,
    /// What to know before the main button is pressed, empty without one.
    pub note: &'static str,
    pub main: Option<Main>,
    /// Whether the groups with the images and the limits show.
    pub numbers: bool,
    /// Whether the group with the password for new uploads shows.
    pub password: bool,
}

pub fn head(status: Status) -> Head {
    if status.deleted {
        return Head {
            title: crate::i18n::t("Worker deleted"),
            alert: status.problem.to_owned(),
            note: "",
            main: None,
            numbers: false,
            password: false,
        };
    }
    if status.broken {
        return Head {
            title: crate::i18n::t("The connection needs a repair"),
            alert: status.problem.to_owned(),
            note: crate::i18n::t(
                "This computer has no valid key for your Worker.\nIn the browser, allow the account that owns this address.",
            ),
            main: Some(Main::Repair),
            numbers: false,
            password: false,
        };
    }
    if status.unreachable {
        return Head {
            title: crate::i18n::t("Could not reach the Worker"),
            alert: status.problem.to_owned(),
            note: "",
            main: Some(Main::Retry),
            numbers: status.loaded,
            password: true,
        };
    }
    let problem = (!status.problem.is_empty()).then(|| status.problem.to_owned());
    let alerts: Vec<String> = problem.into_iter().chain(status.warning.text()).collect();
    let (note, main) = if status.outdated {
        let note = crate::i18n::t(
            "A Worker update is available.\nIn the browser, allow the account that owns this address.",
        );
        (note, Some(Main::Update))
    } else {
        ("", None)
    };
    Head {
        title: crate::i18n::t("Connected"),
        alert: alerts.join("\n"),
        note,
        main,
        numbers: true,
        password: true,
    }
}

/// An image in the list: when it was uploaded, and on a second line what else is known about it.
pub fn image_label(record: &Value) -> String {
    let time = |field: &str| record[field].as_i64().map(local_date_time);
    let size = count(record, "size_bytes") as f64 / 1024.0;
    let mut parts = vec![format!("{size:.0} KB"), views_text(record)];
    let protected = &record["password_protected"];
    if protected.as_i64() == Some(1) || protected.as_bool() == Some(true) {
        parts.push(crate::i18n::t("password").to_owned());
    }
    if let Some(end) = time("expires_at") {
        parts.push(crate::i18n::tf("expires {}", &[&end]));
    }
    let created = time("created_at").unwrap_or_default();
    format!("{created}\n{}", parts.join(" · "))
}

/// An account in the choice of the guided setup. Two accounts can have the same name.
pub fn account_label(account: &Account) -> String {
    let id = crate::i18n::tf("Account ID …{}", &[&&account.id[24..]]);
    format!("{}\n{id}", account.name)
}

/// The last entry in the choice of the Worker.
pub fn new_worker_label() -> String {
    format!(
        "{}\n{}",
        crate::i18n::t("Create a new Worker"),
        crate::i18n::t("Existing ones stay as they are")
    )
}

/// The entry of a Worker in the choice of the guided setup.
pub fn worker_label(worker: &ExistingWorker) -> String {
    let mut date = worker.changed.split('T').next().unwrap_or("").split('-');
    let (Some(year), Some(month), Some(day)) = (date.next(), date.next(), date.next()) else {
        return worker.name.clone();
    };
    let date = match crate::i18n::current() {
        crate::i18n::Language::Turkish => format!("{day}.{month}.{year}"),
        crate::i18n::Language::English => format!("{year}-{month}-{day}"),
    };
    let changed = crate::i18n::tf("last changed {}", &[&date]);
    format!("{}\n{changed}", worker.name)
}

/// What to ask before the bundled version replaces the code of `worker`; `None` when it is
/// known not to be older than that code.
pub fn replace_question(worker: &ExistingWorker) -> Option<String> {
    match worker.version {
        Some(version) if version <= WORKER_VERSION => None,
        Some(version) => Some(crate::i18n::tf(
            "The Worker {} has version {}, but this isolmaSS brings the older version {}. Its images and settings stay, but what only the newer version can do stops working. To avoid that, choose Cancel and update isolmaSS first.",
            &[&worker.name, &version, &WORKER_VERSION],
        )),
        None => Some(crate::i18n::tf(
            "The version of the Worker {} could not be read. Its code is replaced with version {}, even if it is newer. Its images and settings stay.",
            &[&worker.name, &WORKER_VERSION],
        )),
    }
}

/// What to know before a pairing on a computer that cannot read the password for new uploads,
/// which no Worker holds.
fn password_warning() -> &'static str {
    crate::i18n::t(
        "If you use a password for new uploads, set it again afterwards in the Cloudflare window: this computer cannot read it, and until then new uploads have none.",
    )
}

/// What to know after such a pairing.
pub fn password_reminder() -> &'static str {
    crate::i18n::t(
        "New uploads have no password: anyone with the link can open the image. If you used a password before, set it again in the Cloudflare window.",
    )
}

/// The note next to the existing Workers of the account. `password_known`: this computer can
/// read the password for new uploads, or that there is none.
pub fn reconnect_note(password_known: bool) -> String {
    let note = crate::i18n::t(
        "Reconnecting keeps the Worker's images, links and settings and gives it new keys for this computer. Another computer that uses the same Worker loses access to it.",
    );
    if password_known {
        note.to_owned()
    } else {
        format!("{note} {}", password_warning())
    }
}

/// What to ask before this computer gets new keys for its Worker; `password_known` as for
/// [`reconnect_note`].
pub fn repair_question(worker: &str, password_known: bool) -> String {
    let question = crate::i18n::tf(
        "The Worker {} gets new keys, which are stored on this computer. Its images, links and settings stay.\n\nA Worker accepts the keys of one computer only: another computer that uses this Worker loses access to it.",
        &[&worker],
    );
    if password_known {
        question
    } else {
        format!("{question}\n\n{}", password_warning())
    }
}

/// What to ask before the Worker is deleted. `images` is how many it stores, if that is known.
pub fn delete_question(worker: &str, images: Option<u64>) -> String {
    let mut parts = vec![crate::i18n::tf(
        "The Worker {} is deleted from your Cloudflare account, with all its images, settings and statistics. Every link to them stops working permanently.",
        &[&worker],
    )];
    if let Some(images) = images {
        parts.push(crate::i18n::tf("Images stored now: {}", &[&images]));
    }
    parts.push(crate::i18n::t("This cannot be undone.").to_owned());
    parts.push(
        crate::i18n::t("Cloudflare asks for your permission in the browser first.").to_owned(),
    );
    parts.join("\n\n")
}

/// What to ask before this computer is disconnected from the Worker at `origin`.
/// `has_password`: a password for new uploads is stored with the keys.
pub fn disconnect_question(origin: &str, has_password: bool) -> String {
    let question = crate::i18n::tf(
        "Only the connection of this computer is removed. The Worker {} stays in your Cloudflare account, and existing links stay online until they expire.\n\nTo manage the images again later, connect and choose this Worker. To take everything offline, choose Delete Worker instead, or delete the Worker in the Cloudflare dashboard.",
        &[&origin.trim_start_matches("https://")],
    );
    if !has_password {
        return question;
    }
    let password = crate::i18n::t(
        "The password for new uploads is deleted from this computer too. Set it again after you connect again.",
    );
    format!("{question}\n\n{password}")
}

/// What opened the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opener {
    Settings,
    /// An upload that starts when the setup ends.
    Upload,
    /// An upload that asks for its password and expiry when the setup ends.
    UploadOptions,
}

impl Opener {
    /// Whether the opener goes on with the new connection when the setup ends. Closing the
    /// window during the setup (`closed`) calls off the upload that asked for it.
    pub fn goes_on(self, closed: bool) -> bool {
        self == Self::Settings || !closed
    }
}

/// The number of images a new Worker keeps, and the days it keeps them.
const DEFAULT_KEPT: u64 = 50;
const DEFAULT_RETENTION_DAYS: u64 = 30;

/// How the guided setup ended.
#[derive(Clone, Copy)]
pub struct SetupEnd {
    /// The Worker answers.
    pub ready: bool,
    /// A screenshot is uploaded next.
    pub uploads: bool,
    /// The Worker is new, so it has the default limits.
    pub created: bool,
    /// It was created without knowing whether the account already had one.
    pub unlisted: bool,
    /// The password for new uploads is as before; false when it could not be read.
    pub password_known: bool,
}

/// The message at the end of the guided setup.
pub fn ready_message(end: SetupEnd) -> String {
    let message = match (end.ready, end.uploads) {
        (true, true) => {
            crate::i18n::t("Connected. The screenshot is uploaded when you close this window.")
        }
        (true, false) => crate::i18n::t("Connected. You can now use Upload."),
        (false, true) => crate::i18n::t(
            "The Worker is installed in your account and paired with this computer. Its workers.dev address can take a few minutes to come online; the upload is tried when you close this window, and if it fails, try again shortly.",
        ),
        (false, false) => crate::i18n::t(
            "The Worker is installed in your account and paired with this computer. Its workers.dev address can take a few minutes to come online.",
        ),
    };
    let mut parts = vec![message.to_owned()];
    if !end.password_known {
        parts.push(password_reminder().to_owned());
    }
    if end.created {
        parts.push(crate::i18n::tf(
            "An image and its link are deleted after {} days, or earlier once {} newer images are uploaded. You can change both in Cloudflare › Limits.",
            &[&DEFAULT_RETENTION_DAYS, &DEFAULT_KEPT],
        ));
    }
    if end.unlisted {
        parts.push(
            crate::i18n::t(
                "The Workers in your account could not be listed, so a new one was created. If you want to use an earlier one, disconnect and connect again.",
            )
            .to_owned(),
        );
    }
    parts.join("\n\n")
}

/// What the sign-in in the browser is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Setup,
    Update,
    Repair,
    DeleteWorker,
}

impl Purpose {
    /// What the sign-in leads to, shown while the browser waits for the user; for the setup also
    /// before that.
    pub fn text(self) -> &'static str {
        match self {
            Self::Setup => crate::i18n::t(
                "Your screenshots are uploaded only to the Worker in your own Cloudflare account. Nothing is sent until you connect.",
            ),
            Self::Update => crate::i18n::t(
                "In the browser, authorize the account that holds the Worker; the address, links and images stay.",
            ),
            Self::Repair => crate::i18n::t(
                "In the browser, authorize the account that holds the Worker; it then gets new keys for this computer.",
            ),
            Self::DeleteWorker => crate::i18n::t(
                "In the browser, authorize the account that holds the Worker; it is deleted right after that.",
            ),
        }
    }
}

/// What the window's background thread is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// Reads the statistics with the first images, or the Workers of an account.
    Load,
    /// Reads the next images of the list, which can be used meanwhile.
    LoadMore,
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
            Self::Load | Self::LoadMore => None,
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

    const DEFAULTS: [&str; 7] = ["50", "30", "20", "1000", "800", "10", "90"];

    #[test]
    fn the_defaults_of_the_worker_survive_loading_and_saving() {
        let settings = read_limits(&texts(DEFAULTS), &Value::Null).expect("valid limits");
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
    fn a_limit_between_two_units_stays_as_it_is_until_its_field_changes() {
        let stored = json!({
            "max_active": 50, "daily_upload_limit": 20, "daily_view_limit": 1000,
            "max_image_bytes": 1_500_000, "max_storage_bytes": 524_288_000,
            "retention_days": 30, "warning_percent": 90,
        });
        let shown = || -> [String; LIMITS.len()] {
            std::array::from_fn(|index| {
                let limit = &LIMITS[index];
                limit.shown(stored[limit.field].as_u64().expect(limit.field))
            })
        };
        in_english(|| {
            let mut fields = shown();
            assert_eq!(
                fields,
                texts(["50", "30", "20", "1000", "524.3", "1.4", "90"])
            );
            let unchanged = read_limits(&fields, &stored).map(Value::Object);
            assert_eq!(unchanged, Ok(stored.clone()));
            assert!(
                !limits_changed(&fields, &stored),
                "there is nothing to save"
            );

            fields[5] = "2".to_owned();
            assert!(limits_changed(&fields, &stored));
            let changed = read_limits(&fields, &stored).expect("valid limits");
            assert_eq!(changed["max_image_bytes"], 2 * 1024 * 1024);
            assert_eq!(changed["max_storage_bytes"], 524_288_000);
            assert_eq!(LIMITS[5].shown(1024), "0.1", "never shown as nothing");

            // A stored value that the Worker would refuse is not sent back to it.
            let refused = json!({"max_storage_bytes": 900_500_000});
            fields[4] = LIMITS[4].shown(900_500_000);
            assert!(matches!(read_limits(&fields, &refused), Err((4, _))));
        });
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::Turkish);
        let turkish = shown();
        let unchanged = read_limits(&turkish, &stored).map(Value::Object);
        set_preference(LanguagePreference::System);
        assert_eq!(turkish[4], "524,3");
        assert_eq!(unchanged, Ok(stored));
    }

    #[test]
    fn a_limit_out_of_range_names_the_field_and_the_numbers_it_takes() {
        in_english(|| {
            let ranges = [
                (1, 5000),
                (1, 3650),
                (1, 1000),
                (1, 20_000),
                (2, 800),
                (1, 10),
                (1, 100),
            ];
            for (index, (min, max)) in ranges.into_iter().enumerate() {
                let read = |text: String| {
                    let mut fields = texts(DEFAULTS);
                    fields[index] = text;
                    read_limits(&fields, &Value::Null)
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

    #[test]
    fn the_link_of_a_deleted_image_is_not_offered_any_more() {
        use crate::upload::{last_link, remember_link};
        let _last_link = lock(&crate::upload::tests::LAST_LINK_LOCK);
        let mut list = ImageList::new(2);
        list.append(&page(&[record(71, 0), record(72, 1)], None), ORIGIN);
        let link = format!("{ORIGIN}/i/{}", id(71));
        remember_link(&link);
        list.remove(&id(72));
        assert_eq!(last_link(), Some(link), "another image was deleted");
        list.remove(&id(71));
        assert_eq!(last_link(), None);
    }

    /// [`ImageList::deletion_warning`] for new values of the two limits that delete images.
    fn warning(list: &ImageList, kept: &str, days: &str) -> Option<String> {
        let mut fields = texts(DEFAULTS);
        fields[0] = kept.to_owned();
        fields[1] = days.to_owned();
        // The lowest storage limit, which deletes nothing.
        fields[4] = "2".to_owned();
        let settings = read_limits(&fields, &Value::Null).expect("valid limits");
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
            assert!(both.contains("Only the latest image is kept"), "{both}");
            assert!(both.contains("with their links: 2."), "{both}");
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
    fn the_first_field_out_of_line_with_its_stored_value_makes_the_limits_worth_saving() {
        let stored = json!({"max_active": 50});
        let mut fields: [String; LIMITS.len()] =
            std::array::from_fn(|index| LIMITS[index].text(&stored));
        assert_eq!(fields, texts(["50", "", "", "", "", "", ""]));
        assert!(!limits_changed(&fields, &stored));
        for index in 0..fields.len() {
            let shown = std::mem::replace(&mut fields[index], "7".to_owned());
            assert!(limits_changed(&fields, &stored), "field {index}");
            fields[index] = shown;
        }
        fields[0] = "5".to_owned();
        assert!(limits_changed(&fields, &stored), "half of a number");
        fields[0] = "050".to_owned();
        assert!(!limits_changed(&fields, &stored), "the same number");
    }

    /// The statistics as the Worker sends them.
    fn stats(images: u64, bytes: u64) -> Value {
        json!({
            "daily": {"uploads": 2, "views": 14}, "monthly": {"uploads": 9, "views": 48},
            "images": {"active": images, "stored_bytes": bytes},
        })
    }

    #[test]
    fn the_numbers_stand_where_they_matter() {
        in_english(|| {
            let some = stats(6, 2_460_000);
            assert_eq!(stored_text(&some), "6 images · 2.5 MB");
            assert_eq!(stored_text(&stats(1, 40_000)), "1 image · 0.0 MB");
            assert_eq!(stored_text(&stats(0, 0)), "No images yet");
            assert_eq!(month_text(&some), "9 uploads · 48 views");
            let one = json!({"monthly": {"uploads": 1, "views": 1}});
            assert_eq!(month_text(&one), "1 upload · 1 view");
            let used = ["now 6", "", "today 2", "today 14", "now 2.5", "", ""];
            assert_eq!(usage(&some), used);
        });
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::Turkish);
        let some = stats(6, 2_460_000);
        let turkish = [
            stored_text(&some),
            month_text(&some),
            usage(&some)[2].clone(),
        ];
        set_preference(LanguagePreference::System);
        let expected = [
            "6 görsel · 2,5 MB",
            "9 yükleme · 48 görüntülenme",
            "bugün 2",
        ];
        assert_eq!(turkish, expected);
    }

    #[test]
    fn a_near_limit_is_marked_at_the_number_it_is_about() {
        let warning = |field: &str| limit_warning(&json!({"warning": {field: true}}));
        for (field, limit) in [
            ("uploads", "daily_upload_limit"),
            ("views", "daily_view_limit"),
            ("storage", "max_storage_bytes"),
        ] {
            let marked = near(warning(field));
            let expected = LIMITS.map(|limit_field| limit_field.field == limit);
            assert_eq!(marked, expected, "{field}");
        }
        assert_eq!(near(limit_warning(&json!({}))), [false; LIMITS.len()]);
    }

    #[test]
    fn the_page_says_what_is_wrong_and_offers_the_way_out() {
        const NEAR: LimitWarning = LimitWarning {
            uploads: true,
            views: false,
            storage: true,
        };
        const NEAR_TEXT: &str = "Near or at a limit: uploads, storage";
        let loaded = Status {
            loaded: true,
            ..Status::default()
        };
        in_english(|| {
            let fine = head(loaded);
            assert_eq!((fine.title, fine.main), ("Connected", None));
            assert_eq!((fine.alert.as_str(), fine.note), ("", ""));
            assert!(fine.numbers && fine.password);
            assert_eq!(head(Status::default()), fine, "nothing moves after loading");

            // A near limit and an update do not hide each other.
            let update = head(Status {
                outdated: true,
                warning: NEAR,
                ..loaded
            });
            assert_eq!(
                (update.title, update.main),
                ("Connected", Some(Main::Update))
            );
            assert_eq!(update.alert, NEAR_TEXT);
            assert!(update.note.starts_with("A Worker update"), "{update:?}");
            assert!(update.numbers && update.password);

            let failed = head(Status {
                problem: "It did not work.",
                warning: NEAR,
                ..loaded
            });
            assert_eq!(failed.alert, format!("It did not work.\n{NEAR_TEXT}"));
            assert_eq!(failed.main, None);

            let unreachable = Status {
                unreachable: true,
                outdated: true,
                problem: "No answer.",
                warning: NEAR,
                ..Status::default()
            };
            let head_of = head(unreachable);
            assert_eq!(head_of.title, "Could not reach the Worker");
            assert_eq!(head_of.main, Some(Main::Retry));
            assert_eq!((head_of.alert.as_str(), head_of.note), ("No answer.", ""));
            assert!(!head_of.numbers && head_of.password, "nothing was loaded");
            let before = head(Status {
                loaded: true,
                ..unreachable
            });
            assert!(before.numbers, "the numbers from before stay");

            // Without a key nothing else can be done, also when the numbers are there.
            for problem in ["", "The key file cannot be read."] {
                let broken = head(Status {
                    broken: true,
                    loaded: true,
                    problem,
                    ..unreachable
                });
                assert_eq!(broken.title, "The connection needs a repair");
                assert_eq!(broken.main, Some(Main::Repair));
                assert_eq!(broken.alert, problem);
                assert!(broken.note.contains("no valid key"), "{broken:?}");
                assert!(!broken.numbers && !broken.password);
            }

            // Of a deleted Worker only the connection to it can still be removed.
            let deleted = head(Status {
                deleted: true,
                broken: true,
                loaded: true,
                problem: "The settings cannot be written.",
                ..unreachable
            });
            assert_eq!((deleted.title, deleted.main), ("Worker deleted", None));
            assert_eq!(deleted.alert, "The settings cannot be written.");
            assert_eq!(deleted.note, "");
            assert!(!deleted.numbers && !deleted.password);
        });
    }

    #[test]
    fn the_line_under_the_list_counts_what_it_shows() {
        in_english(|| {
            let mut list = ImageList::new(3);
            list.append(&page(&[record(1, 0), record(2, 1)], Some(2)), ORIGIN);
            assert_eq!(list.status(), "2 of 3 images");
            list.append(&page(&[record(3, 2)], None), ORIGIN);
            assert_eq!(list.status(), "3 images");
            for number in [1, 2] {
                list.remove(&id(number));
            }
            assert_eq!(list.status(), "1 image");
            list.remove(&id(3));
            assert_eq!(list.status(), "", "the view says that there is none");
        });
    }

    #[test]
    fn an_image_row_tells_when_its_link_ends() {
        in_english(|| {
            let mut record = json!({
                "created_at": NOW, "expires_at": NOW + 30 * DAY, "size_bytes": 2048,
                "views": 1, "password_protected": 1,
            });
            let created = local_date_time(NOW);
            let end = local_date_time(NOW + 30 * DAY);
            assert_ne!(created, end);
            assert_eq!(
                image_label(&record),
                format!("{created}\n2 KB · 1 view · password · expires {end}")
            );
            record["views"] = json!(3);
            record["password_protected"] = json!(false);
            record["expires_at"] = Value::Null;
            assert_eq!(
                image_label(&record),
                format!("{created}\n2 KB · 3 views"),
                "a Worker that names no end"
            );
        });
    }

    fn worker(changed: &str, version: Option<u64>) -> ExistingWorker {
        ExistingWorker {
            name: "isolmass-share-abc".into(),
            changed: changed.into(),
            version,
        }
    }

    #[test]
    fn a_worker_in_the_choice_is_told_by_its_name_and_last_change() {
        let dated = worker("2026-11-05T10:00:00.123Z", None);
        in_english(|| {
            assert_eq!(
                worker_label(&dated),
                "isolmass-share-abc\nlast changed 2026-11-05"
            );
            assert_eq!(worker_label(&worker("", None)), "isolmass-share-abc");
            assert_eq!(
                new_worker_label(),
                "Create a new Worker\nExisting ones stay as they are"
            );
        });
        let _lock = lock(&TEST_LANGUAGE_LOCK);
        set_preference(LanguagePreference::Turkish);
        let turkish = worker_label(&dated);
        set_preference(LanguagePreference::System);
        assert!(turkish.contains("05.11.2026"), "{turkish}");
    }

    #[test]
    fn a_newer_worker_is_replaced_only_after_a_question() {
        in_english(|| {
            for version in [1, WORKER_VERSION - 1, WORKER_VERSION] {
                assert_eq!(replace_question(&worker("", Some(version))), None);
            }
            let newer = WORKER_VERSION + 1;
            let question = replace_question(&worker("", Some(newer))).expect("a question");
            for part in [
                "isolmass-share-abc".to_owned(),
                format!("version {newer}"),
                format!("older version {WORKER_VERSION}"),
            ] {
                assert!(question.contains(&part), "{question}");
            }
            let unknown = replace_question(&worker("", None)).expect("a question");
            assert!(unknown.contains("could not be read"), "{unknown}");
        });
    }

    #[test]
    fn a_repair_tells_that_another_computer_loses_access() {
        in_english(|| {
            let question = repair_question("isolmass-share-abc", true);
            assert!(question.contains("isolmass-share-abc"), "{question}");
            assert!(
                question.contains("another computer that uses this Worker loses access"),
                "{question}"
            );
        });
    }

    #[test]
    fn a_pairing_that_cannot_keep_the_password_says_so_before_and_after() {
        in_english(|| {
            let end = SetupEnd {
                ready: true,
                uploads: true,
                created: false,
                unlisted: false,
                password_known: true,
            };
            let texts = |password_known: bool| {
                let before = [
                    reconnect_note(password_known),
                    repair_question("isolmass-share-abc", password_known),
                ];
                let after = [true, false].map(|created| {
                    ready_message(SetupEnd {
                        created,
                        password_known,
                        ..end
                    })
                });
                (before, after)
            };
            let (before, after) = texts(true);
            for text in before.iter().chain(&after) {
                assert!(!text.contains("password"), "{text}");
            }
            let (before, after) = texts(false);
            for text in &before {
                assert!(text.contains("set it again afterwards"), "{text}");
            }
            for text in after
                .iter()
                .map(String::as_str)
                .chain([password_reminder()])
            {
                assert!(text.contains("New uploads have no password"), "{text}");
                assert!(text.contains("in the Cloudflare window"), "{text}");
            }
        });
    }

    #[test]
    fn deleting_a_worker_names_everything_that_is_lost() {
        in_english(|| {
            let known = delete_question("isolmass-share-abc", Some(42));
            for part in [
                "isolmass-share-abc",
                "all its images",
                "Every link",
                "permanently",
                "Images stored now: 42",
                "cannot be undone",
            ] {
                assert!(known.contains(part), "{part}: {known}");
            }
            let unknown = delete_question("isolmass-share-abc", None);
            assert!(!unknown.contains("Images stored now"), "{unknown}");
            assert!(unknown.contains("cannot be undone"), "{unknown}");
        });
    }

    #[test]
    fn disconnecting_tells_that_links_stay_online_and_how_to_remove_them() {
        in_english(|| {
            let question = disconnect_question(ORIGIN, false);
            assert!(!question.contains("password"), "there is none");
            let protected = disconnect_question(ORIGIN, true);
            assert!(protected.starts_with(&question), "{protected}");
            assert!(protected.contains("Set it again after"), "{protected}");
            for part in [
                "isolmass-share-abc.example.workers.dev",
                "existing links stay online until they expire",
                "connect and choose this Worker",
                "Delete Worker",
                "Cloudflare dashboard",
            ] {
                assert!(question.contains(part), "{part}: {question}");
            }
        });
    }

    #[test]
    fn the_end_of_the_setup_tells_what_happens_next() {
        in_english(|| {
            let message = |ready: bool, uploads: bool| {
                ready_message(SetupEnd {
                    ready,
                    uploads,
                    created: false,
                    unlisted: false,
                    password_known: true,
                })
            };
            let ready = message(true, true);
            assert_eq!(
                ready,
                "Connected. The screenshot is uploaded when you close this window."
            );
            let idle = message(true, false);
            assert_eq!(idle, "Connected. You can now use Upload.");
            let trying = message(false, true);
            assert!(trying.contains("tried when you close"), "{trying}");
            let waiting = message(false, false);
            assert!(waiting.ends_with("to come online."), "{waiting}");
            // The user learns that there may be another Worker with older images.
            let unlisted = ready_message(SetupEnd {
                ready: true,
                uploads: false,
                created: true,
                unlisted: true,
                password_known: true,
            });
            assert!(unlisted.starts_with(&idle), "{unlisted}");
            assert!(unlisted.contains("could not be listed"), "{unlisted}");
        });
    }

    #[test]
    fn the_end_of_the_setup_names_the_limits_of_a_new_worker() {
        in_english(|| {
            for uploads in [true, false] {
                let message = ready_message(SetupEnd {
                    ready: true,
                    uploads,
                    created: true,
                    unlisted: false,
                    password_known: false,
                });
                assert!(message.contains("deleted after 30 days"), "{message}");
                assert!(message.contains("once 50 newer images"), "{message}");
            }
        });
        for (field, default) in [
            ("max_active", DEFAULT_KEPT),
            ("retention_days", DEFAULT_RETENTION_DAYS),
        ] {
            let column = format!("{field} INTEGER NOT NULL DEFAULT {default},");
            assert!(WORKER.contains(&column), "{column}");
        }
    }

    #[test]
    fn closing_the_setup_calls_off_either_kind_of_upload_but_not_the_connection() {
        for upload in [Opener::Upload, Opener::UploadOptions] {
            assert!(upload.goes_on(false));
            assert!(!upload.goes_on(true), "{upload:?}");
        }
        assert!(Opener::Settings.goes_on(true), "it shows the new address");
    }

    #[test]
    fn the_sign_in_tells_what_follows_it() {
        in_english(|| {
            for (purpose, part) in [
                (Purpose::Setup, "Nothing is sent until you connect"),
                (Purpose::Update, "links and images stay"),
                (Purpose::Repair, "new keys"),
                (Purpose::DeleteWorker, "is deleted right after that"),
            ] {
                let text = purpose.text();
                assert!(text.contains(part), "{purpose:?}: {text}");
            }
        });
    }

    #[test]
    fn an_account_in_the_choice_is_told_from_one_with_the_same_name() {
        let account = Account {
            id: "0123456789abcdef01234567".to_owned() + "9f3a12c4",
            name: "Deniz".to_owned(),
        };
        in_english(|| assert_eq!(account_label(&account), "Deniz\nAccount ID …9f3a12c4"));
    }

    #[test]
    fn closing_waits_only_for_what_changes_something() {
        in_english(|| {
            for reading in [Task::Load, Task::LoadMore] {
                assert_eq!(reading.closing_status(), None);
            }
            let sign_in = Task::SignIn.closing_status().expect("a status");
            let change = Task::Change.closing_status().expect("a status");
            assert!(sign_in.starts_with("Cancelling"), "{sign_in}");
            assert!(change.contains("closes as soon as"), "{change}");
        });
    }
}
