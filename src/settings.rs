use crate::annotation::ToolKind;
use crate::hotkey::HotkeyConfig;
use crate::i18n::LanguagePreference;
use crate::save::default_save_directory;
use crate::theme::ThemePreference;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

pub const PRESET_COLORS: [[u8; 4]; 8] = [
    [49, 49, 224, 255],   // Red (#E03131)
    [7, 103, 247, 255],   // Orange (#F76707)
    [25, 196, 252, 255],  // Yellow (#FCC419)
    [68, 158, 47, 255],   // Green (#2F9E44)
    [194, 113, 25, 255],  // Blue (#1971C2)
    [181, 54, 156, 255],  // Purple (#9C36B5)
    [255, 255, 255, 255], // White (#FFFFFF)
    [41, 37, 33, 255],    // Black (#212529)
];

fn default_true() -> bool {
    true
}

fn default_jpeg_quality() -> u8 {
    90
}

pub(crate) const DEFAULT_MAGNIFIER_ZOOM: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SaveFormat {
    #[default]
    Png,
    Jpeg,
}

impl SaveFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// Persistent application settings model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: HotkeyConfig,
    pub save_directory: PathBuf,
    pub default_color: [u8; 4],
    pub last_custom_color: [u8; 4],
    pub default_thickness: i32,
    #[serde(default = "default_true")]
    pub enable_window_snap: bool,
    #[serde(default = "default_true")]
    pub close_after_action: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default = "default_true")]
    pub notify_after_save: bool,
    /// Copy in the editor also saves the screenshot, so that it is among the recent captures.
    #[serde(default)]
    pub save_copies: bool,
    /// How many times the magnifier enlarges the pixels: 4, 8 or 12, and 0 while it is off. Older
    /// files without the key mean the default.
    pub magnifier_zoom: u8,
    #[serde(default)]
    pub save_format: SaveFormat,
    #[serde(default = "default_jpeg_quality")]
    pub jpeg_quality: u8,
    #[serde(default = "default_true")]
    pub check_updates_automatically: bool,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    /// The newest version a portable copy has announced; it is announced only once.
    #[serde(default)]
    pub announced_update_version: Option<String>,
    /// The newest Worker code an upload card has announced; it is announced only once.
    #[serde(default)]
    pub announced_worker_version: Option<u64>,
    #[serde(default)]
    pub cloud_url: Option<String>,
    #[serde(default)]
    pub theme_preference: ThemePreference,
    #[serde(default)]
    pub language: LanguagePreference,
    pub last_tool: ToolKind,
    /// New text gets a filled box behind it; older files without the key mean off.
    pub text_background: bool,
    /// Starting with Windows was offered or switched on once; it is not offered again.
    pub startup_offered: bool,
    /// Stored values that this version cannot read, such as a tool of a newer one, by setting.
    /// They go back into the file until the user chooses something else.
    #[serde(skip)]
    pub(crate) unread: Map<String, Value>,
    /// The settings that the user changed in this copy since it was saved, by their names in the
    /// file. For these an `unread` value is replaced, also by the default.
    #[serde(skip)]
    pub(crate) chosen: BTreeSet<&'static str>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: HotkeyConfig::default(),
            save_directory: default_save_directory(),
            default_color: PRESET_COLORS[0], // Default vibrant red
            last_custom_color: PRESET_COLORS[5],
            default_thickness: 4,
            enable_window_snap: true,
            close_after_action: true,
            start_with_windows: false,
            notify_after_save: true,
            save_copies: false,
            magnifier_zoom: DEFAULT_MAGNIFIER_ZOOM,
            save_format: SaveFormat::Png,
            jpeg_quality: default_jpeg_quality(),
            check_updates_automatically: true,
            skipped_update_version: None,
            announced_update_version: None,
            announced_worker_version: None,
            cloud_url: None,
            theme_preference: ThemePreference::System,
            language: LanguagePreference::System,
            last_tool: ToolKind::default(),
            text_background: false,
            startup_offered: false,
            unread: Map::new(),
            chosen: BTreeSet::new(),
        }
    }
}

/// The settings as the JSON object of the file, without the values this version cannot read.
fn to_fields(settings: &Settings) -> std::io::Result<Map<String, Value>> {
    Ok(serde_json::from_value(serde_json::to_value(settings)?)?)
}

fn from_fields(fields: &Map<String, Value>) -> std::io::Result<Settings> {
    let settings: Settings = serde_json::from_value(Value::Object(fields.clone()))?;
    settings.validate()?;
    Ok(settings)
}

impl Settings {
    /// Canonical path to settings file: `%APPDATA%\isolmaSS\settings.json`.
    pub fn config_path() -> Option<PathBuf> {
        crate::hotkey::settings_path()
    }

    /// Loads settings, returning a user-visible warning when recovery was required. The warning
    /// is in the diagnostics already: a notification can stay unseen.
    pub fn load_with_warning() -> std::io::Result<(Self, Option<String>)> {
        let loaded = Self::load_or_recover()?;
        if let Some(warning) = &loaded.1 {
            crate::diagnostics::record("settings recovery", warning);
        }
        Ok(loaded)
    }

    /// A missing file yields defaults, and so does a single value that cannot be
    /// used. A file that is not a JSON object at all is preserved once under the
    /// cross-process settings lock and then reset to defaults. Every other
    /// read error (sharing violation, permissions, AV lock) is propagated
    /// unchanged and never causes a write over the existing file.
    fn load_or_recover() -> std::io::Result<(Self, Option<String>)> {
        let Some(path) = Self::config_path() else {
            return Ok((
                Self::default(),
                Some(
                    crate::i18n::t(
                        "Settings could not be loaded because %APPDATA% is unavailable.",
                    )
                    .to_string(),
                ),
            ));
        };

        match Self::load_from_path(&path) {
            Ok(settings) => Ok((settings, None)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok((Self::default(), None))
            }
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                let _lock = crate::instance::SettingsLock::acquire()?;
                // Single fixed backup name: repeated loads can never accumulate
                // more than one preserved copy.
                let backup = path.with_extension("corrupt.json");
                std::fs::copy(&path, &backup).map_err(|copy_error| {
                    std::io::Error::new(
                        copy_error.kind(),
                        crate::i18n::tf(
                            "The settings file is damaged ({}) and could not be backed up: {}",
                            &[&error, &copy_error],
                        ),
                    )
                })?;
                remove_legacy_backups(&backup);
                let defaults = Self::default();
                defaults.save_to_path(&path).map_err(|save_error| {
                    std::io::Error::new(
                        save_error.kind(),
                        crate::i18n::tf(
                            "The settings file is damaged. A copy is at {}, but resetting the settings failed: {}",
                            &[&backup.display(), &save_error],
                        ),
                    )
                })?;
                Ok((
                    defaults,
                    Some(crate::i18n::tf(
                        "Settings were invalid and have been reset. The original was preserved at {}.",
                        &[&backup.display()],
                    )),
                ))
            }
            Err(error) => Err(error),
        }
    }

    /// Loads settings for a caller that has nobody to show a recovery warning to.
    pub fn load() -> std::io::Result<Self> {
        Self::load_with_warning().map(|(settings, _)| settings)
    }

    /// Saves settings through a same-directory temporary file and an atomic replacement.
    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        self.validate()?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "settings path has no parent directory",
                )
            })?;
        std::fs::create_dir_all(parent)?;

        let json = serde_json::to_vec_pretty(&self.to_stored()?)?;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let temp_path = parent.join(format!(".settings-{}-{unique}.tmp", std::process::id()));

        let result = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)?;
            file.write_all(&json)?;
            file.sync_all()?;
            drop(file);

            use std::os::windows::ffi::OsStrExt;
            let source: Vec<u16> = temp_path.as_os_str().encode_wide().chain(Some(0)).collect();
            let destination: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            unsafe {
                MoveFileExW(
                    PCWSTR(source.as_ptr()),
                    PCWSTR(destination.as_ptr()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            }
            .map_err(std::io::Error::other)
        })();

        if result.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        result
    }

    /// Loads settings from an arbitrary path on disk.
    pub fn load_from_path(path: &Path) -> std::io::Result<Self> {
        let mut content = String::new();
        std::fs::File::open(path)?
            .take(65_537)
            .read_to_string(&mut content)?;
        if content.len() > 65_536 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                crate::i18n::t("The settings file is larger than 64 KiB."),
            ));
        }
        let stored = serde_json::from_str(&content)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        Self::from_stored(stored)
    }

    /// Reads the stored values. One that this version cannot use costs only its own setting: that
    /// takes its default, and the value is kept in `unread`, like settings this version does not
    /// know.
    fn from_stored(stored: Map<String, Value>) -> std::io::Result<Self> {
        let mut unread = Map::new();
        let mut settings = match from_fields(&stored) {
            Ok(settings) => settings,
            Err(_) => {
                let mut usable = Map::new();
                for (key, value) in &stored {
                    usable.insert(key.clone(), value.clone());
                    if from_fields(&usable).is_err() {
                        usable.remove(key);
                        unread.insert(key.clone(), value.clone());
                    }
                }
                report_unusable(&unread);
                from_fields(&usable)?
            }
        };
        let known = to_fields(&settings)?;
        unread.extend(
            stored
                .into_iter()
                .filter(|(key, _)| !known.contains_key(key)),
        );
        settings.unread = unread;
        Ok(settings)
    }

    /// The content of the file: the settings, and what `unread` keeps for settings that still
    /// have their default.
    fn to_stored(&self) -> std::io::Result<Map<String, Value>> {
        let mut fields = to_fields(self)?;
        let defaults = to_fields(&Self::default())?;
        for (key, value) in &self.unread {
            if fields.get(key) == defaults.get(key) {
                fields.insert(key.clone(), value.clone());
            }
        }
        Ok(fields)
    }

    pub fn validate(&self) -> std::io::Result<()> {
        let problem = if !(1..=64).contains(&self.default_thickness) {
            Some(crate::i18n::t(
                "The line width must be between 1 and 64 pixels.",
            ))
        } else if !matches!(self.magnifier_zoom, 0 | 4 | 8 | 12) {
            Some(crate::i18n::t("The magnifier must be off, 4×, 8× or 12×."))
        } else if !(1..=100).contains(&self.jpeg_quality) {
            Some(crate::i18n::t(
                "The JPEG quality must be between 1 and 100.",
            ))
        } else if !self.save_directory.is_absolute()
            || self.save_directory.to_string_lossy().contains('\0')
        {
            Some(crate::i18n::t(
                "The screenshots folder must be a full path that starts with a drive or a network share.",
            ))
        } else if !self.hotkey.is_valid() {
            Some(crate::i18n::t(
                "The shortcut is not supported. Record another one.",
            ))
        } else if !valid_version(&self.skipped_update_version)
            || !valid_version(&self.announced_update_version)
        {
            Some(crate::i18n::t(
                "The remembered update version is not valid.",
            ))
        } else if self
            .cloud_url
            .as_ref()
            .is_some_and(|url| !crate::cloudflare_setup::valid_cloud_origin(url))
        {
            Some(crate::i18n::t(
                "The Cloudflare address must be https:// and a host name, with nothing after it.",
            ))
        } else {
            None
        };
        match problem {
            Some(message) => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                message,
            )),
            None => Ok(()),
        }
    }

    /// Merge only editor preferences into the latest configuration, once per session.
    pub fn save_editor_preferences(&self) -> std::io::Result<()> {
        Self::change_stored(|latest| {
            latest.default_color = self.default_color;
            latest.last_custom_color = self.last_custom_color;
            latest.default_thickness = self.default_thickness;
            latest.last_tool = self.last_tool;
            latest.text_background = self.text_background;
        })
    }

    /// Update dismissal merges into the latest on-disk preferences under the settings lock.
    pub fn skip_update_version(version: &str) -> std::io::Result<()> {
        Self::change_stored(|latest| latest.skipped_update_version = Some(version.to_owned()))
    }

    /// Remembers that a portable copy announced `version`.
    pub fn mark_update_announced(version: &str) -> std::io::Result<()> {
        Self::change_stored(|latest| latest.announced_update_version = Some(version.to_owned()))
    }

    /// Whether the user still has to hear that `version` of the Worker code is available:
    /// true once, because it is remembered as announced.
    pub fn announce_worker_version(version: u64) -> std::io::Result<bool> {
        let _lock = crate::instance::SettingsLock::acquire()?;
        if Self::load()?.announced_worker_version >= Some(version) {
            return Ok(false);
        }
        Self::change_stored(|latest| latest.announced_worker_version = Some(version))?;
        Ok(true)
    }

    /// Whether to offer Start with Windows: once, and only while it is off.
    pub fn startup_offer_due(&self) -> bool {
        !self.start_with_windows && !self.startup_offered
    }

    /// Offers Start with Windows with `show`, which tells whether the user could see it. An offer
    /// that was not shown stays due.
    pub fn offer_startup(&mut self, show: impl FnOnce() -> bool) -> std::io::Result<()> {
        if !show() {
            return Ok(());
        }
        self.startup_offered = true;
        Self::change_stored(|latest| latest.startup_offered = true)
    }

    fn change_stored(change: impl FnOnce(&mut Self)) -> std::io::Result<()> {
        let _lock = crate::instance::SettingsLock::acquire()?;
        let path = Self::config_path().ok_or_else(no_config_path)?;
        let mut latest = match Self::load_from_path(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        change(&mut latest);
        latest.save_to_path(&path)
    }

    /// Takes over the values that others write straight to the file while this copy is in use:
    /// the Cloudflare window its address, the update prompt and the upload card the versions they
    /// dealt with, the startup offer that it was made, a newer version what this one cannot read.
    /// A file that is missing or was just reset says nothing about them, so they stay as they are.
    pub fn adopt_stored_elsewhere(&mut self) -> std::io::Result<()> {
        if !Self::config_path().map_or(Ok(false), |path| path.try_exists())? {
            return Ok(());
        }
        let (stored, warning) = Self::load_with_warning()?;
        if warning.is_none() {
            self.cloud_url = stored.cloud_url;
            self.skipped_update_version = stored.skipped_update_version;
            self.announced_update_version = stored.announced_update_version;
            self.announced_worker_version = stored.announced_worker_version;
            self.startup_offered = stored.startup_offered || stored.start_with_windows;
            self.unread = stored.unread;
        }
        Ok(())
    }

    /// Saves the choices of a Settings window over the stored file, keeping what others stored
    /// there meanwhile. When the file cannot be read, nothing is saved: a stale Cloudflare
    /// address must not replace the stored one.
    pub fn save_merged(&mut self) -> std::io::Result<()> {
        let _lock = crate::instance::SettingsLock::acquire()?;
        self.adopt_stored_elsewhere()?;
        self.unread
            .retain(|key, _| !self.chosen.contains(key.as_str()));
        // Whoever switched it on once needs no offer after switching it off again.
        self.startup_offered |= self.start_with_windows;
        self.save()?;
        self.chosen.clear();
        Ok(())
    }

    /// A Cloudflare connection change merges into the latest on-disk preferences under
    /// the settings lock.
    pub fn save_cloud_url(url: Option<String>) -> std::io::Result<()> {
        let _lock = crate::instance::SettingsLock::acquire()?;
        let path = Self::config_path().ok_or_else(no_config_path)?;
        Self::set_cloud_url_at(&path, url)
    }

    fn set_cloud_url_at(path: &Path, url: Option<String>) -> std::io::Result<()> {
        let mut latest = match Self::load_from_path(path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        latest.cloud_url = url;
        latest.save_to_path(path)
    }

    fn save_to_config_path(&self, path: Option<&std::path::Path>) -> std::io::Result<()> {
        self.save_to_path(path.ok_or_else(no_config_path)?)
    }

    /// Saves settings to disk as formatted JSON.
    pub fn save(&self) -> std::io::Result<()> {
        let _lock = crate::instance::SettingsLock::acquire()?;
        // Existence check lives only on this user-initiated path: validate()
        // runs on every overlay open and save_directory may be a UNC location.
        // An inaccessible folder is skipped, never treated as an error here.
        if let Ok(metadata) = std::fs::metadata(&self.save_directory)
            && metadata.is_file()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                crate::i18n::t("The screenshots folder is a file. Choose a folder."),
            ));
        }
        let path = Self::config_path();
        self.save_to_config_path(path.as_deref())
    }
}

fn no_config_path() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::NotFound,
        crate::i18n::t("Settings cannot be saved because %APPDATA% is unavailable."),
    )
}

/// Logs which settings fell back to their default. Once is enough: the file is read for every
/// capture.
fn report_unusable(unread: &Map<String, Value>) {
    static REPORTED: std::sync::Once = std::sync::Once::new();
    REPORTED.call_once(|| {
        let names: Vec<&str> = unread.keys().map(String::as_str).collect();
        let message = format!(
            "Defaults replace stored values this version cannot use: {}",
            names.join(", ")
        );
        crate::diagnostics::record("settings", &message);
    });
}

/// Whether a remembered release version is absent or a dotted number of sane length.
fn valid_version(version: &Option<String>) -> bool {
    version.as_ref().is_none_or(|version| {
        version.len() <= 32
            && version
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

/// Deletes the timestamped `settings.corrupt-*` copies that older versions left next to
/// the fixed `backup`, so only the newest preserved copy remains. A copy that cannot be
/// deleted is logged and left alone.
fn remove_legacy_backups(backup: &Path) {
    let directory = backup.parent().unwrap_or(Path::new("."));
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("settings.corrupt-")
        {
            continue;
        }
        if let Err(error) = std::fs::remove_file(entry.path()) {
            crate::diagnostics::record(
                "settings recovery",
                &format!("Could not delete an older backup: {error}"),
            );
        }
    }
}

pub use crate::settings_window::show_settings_dialog;

#[cfg(test)]
pub(crate) mod test_env;

#[cfg(test)]
mod tests {
    use super::test_env::Sandbox;
    use super::*;
    use std::io::ErrorKind;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn older_settings_keep_saved_values_and_fill_new_preferences() {
        let legacy_json = serde_json::json!({
            "hotkey": HotkeyConfig::from_str("Ctrl+Alt+K").expect("supported shortcut"),
            "save_directory": r"C:\Capture Archive",
            "default_color": [23, 45, 67, 255],
            "default_thickness": 11,
        });
        let loaded: Settings = serde_json::from_value(legacy_json).expect("legacy settings");
        assert_eq!(loaded.hotkey.description, "Ctrl+Alt+K");
        assert_eq!(loaded.save_directory, PathBuf::from(r"C:\Capture Archive"));
        assert_eq!(loaded.default_color, [23, 45, 67, 255]);
        assert_eq!(loaded.default_thickness, 11);
        assert_eq!(loaded.theme_preference, ThemePreference::System);
        assert_eq!(loaded.skipped_update_version, None);
        assert_eq!(loaded.magnifier_zoom, 8);
        assert!(loaded.enable_window_snap && loaded.close_after_action);
        loaded.validate().expect("migrated settings remain usable");
    }

    #[test]
    fn cloud_connection_requires_exact_secure_origin() {
        let mut settings = Settings {
            cloud_url: Some("https://screens.example.workers.dev".into()),
            ..Settings::default()
        };
        settings.validate().expect("secure Worker origin");
        for origin in [
            "http://screens.example.workers.dev",
            "https://screens.example.workers.dev/path",
            "https://screens.example.workers.dev/?token=secret",
            "https://user@screens.example.workers.dev",
            "https://screens.example.workers.dev:443",
            "https://screens.example.workers.dev#fragment",
        ] {
            settings.cloud_url = Some(origin.into());
            assert!(settings.validate().is_err(), "invalid origin: {origin}");
        }
    }

    #[test]
    fn cloud_url_change_keeps_every_other_stored_value() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "isolmass_unit_test_cloud_url_{}_{unique}",
            std::process::id()
        ));
        let path = root.join("settings.json");

        // A fresh installation gets defaults plus the new address.
        let origin = "https://screens.example.workers.dev".to_string();
        Settings::set_cloud_url_at(&path, Some(origin.clone())).expect("create settings");
        assert_eq!(
            Settings::load_from_path(&path).unwrap().cloud_url,
            Some(origin.clone())
        );

        let stored = Settings {
            hotkey: HotkeyConfig::from_str("Ctrl+Shift+K").expect("supported shortcut"),
            default_thickness: 9,
            start_with_windows: true,
            skipped_update_version: Some("1.2.3".into()),
            cloud_url: Some(origin.clone()),
            ..Settings::default()
        };
        stored.save_to_path(&path).expect("store settings");

        // Connecting a different Worker and disconnecting both leave the rest untouched.
        let other = "https://other.example.workers.dev".to_string();
        Settings::set_cloud_url_at(&path, Some(other.clone())).expect("switch Worker");
        let switched = Settings::load_from_path(&path).unwrap();
        assert_eq!(switched.cloud_url, Some(other));
        assert_eq!(
            Settings {
                cloud_url: stored.cloud_url.clone(),
                ..switched
            },
            stored
        );

        Settings::set_cloud_url_at(&path, None).expect("disconnect");
        let disconnected = Settings::load_from_path(&path).unwrap();
        assert_eq!(disconnected.cloud_url, None);
        assert_eq!(
            Settings {
                cloud_url: stored.cloud_url.clone(),
                ..disconnected
            },
            stored
        );
        std::fs::remove_dir_all(&root).expect("remove settings test directory");
    }

    #[test]
    fn test_settings_save_to_path_roundtrip_and_error() {
        let mut defaults = Settings::default();
        defaults.last_custom_color = [17, 83, 209, 255];
        defaults.default_color = defaults.last_custom_color;
        let unique_suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let temp_root = std::env::temp_dir().join(format!(
            "isolmass_unit_test_settings_{}_{}",
            std::process::id(),
            unique_suffix
        ));
        let temp_file = temp_root.join("roundtrip").join("settings.json");

        defaults
            .save_to_path(&temp_file)
            .expect("save_to_path should create the parent directory");
        let loaded = Settings::load_from_path(&temp_file).expect("load_from_path should succeed");
        assert_eq!(loaded, defaults);

        let blocker = temp_root.join("parent_blocker");
        std::fs::write(&blocker, b"not a directory").expect("create parent blocker");
        let blocked_parent = blocker.join("missing");
        let expected_error = std::fs::create_dir_all(&blocked_parent)
            .expect_err("create_dir_all should fail below a file");
        let save_error = defaults
            .save_to_path(&blocked_parent.join("settings.json"))
            .expect_err("save_to_path should propagate the create_dir_all error");
        assert_eq!(save_error.kind(), expected_error.kind());
        assert_eq!(save_error.raw_os_error(), expected_error.raw_os_error());

        let missing_path_error = defaults
            .save_to_config_path(None)
            .expect_err("a missing config path should prevent saving");
        assert_eq!(missing_path_error.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(missing_path_error.to_string(), no_config_path().to_string());

        std::fs::write(&temp_file, " ".repeat(65_537)).unwrap();
        assert!(Settings::load_from_path(&temp_file).is_err());
        assert!(crate::hotkey::HotkeyConfig::from_str("Ctrl+A+B").is_none());
        std::fs::remove_dir_all(&temp_root).expect("remove settings test directory");
    }

    /// Every field set away from its default, saving into the sandbox.
    fn custom_settings(sandbox: &Sandbox) -> Settings {
        Settings {
            hotkey: HotkeyConfig::from_str("Ctrl+Shift+K").expect("supported shortcut"),
            save_directory: sandbox.path().join("Shots"),
            default_color: [1, 2, 3, 255],
            last_custom_color: [4, 5, 6, 255],
            default_thickness: 9,
            enable_window_snap: false,
            close_after_action: false,
            start_with_windows: true,
            notify_after_save: false,
            save_copies: true,
            magnifier_zoom: 12,
            save_format: SaveFormat::Jpeg,
            jpeg_quality: 60,
            check_updates_automatically: false,
            skipped_update_version: Some("1.2.3".into()),
            announced_update_version: Some("1.2.2".into()),
            announced_worker_version: Some(4),
            cloud_url: Some("https://screens.example.workers.dev".into()),
            theme_preference: ThemePreference::Light,
            language: LanguagePreference::Turkish,
            last_tool: ToolKind::Arrow,
            text_background: true,
            startup_offered: true,
            unread: Map::new(),
            chosen: BTreeSet::new(),
        }
    }

    /// Writes `content` as the stored settings file of the sandbox.
    fn write_stored(sandbox: &Sandbox, content: &[u8]) -> PathBuf {
        let path = sandbox.settings_file();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let loaded: Settings = serde_json::from_str("{}").expect("an empty object");
        assert_eq!(loaded.jpeg_quality, 90);
        assert!(loaded.enable_window_snap && loaded.close_after_action);
        assert!(loaded.notify_after_save && loaded.check_updates_automatically);
        assert!(!loaded.save_copies);
        assert_eq!(loaded.save_format, SaveFormat::Png);
        assert_eq!(loaded, Settings::default());
    }

    #[test]
    fn the_magnifier_is_off_or_has_one_of_three_zooms() {
        let mut settings = Settings::default();
        let accepted: Vec<u8> = (0..=u8::MAX)
            .filter(|&zoom| {
                settings.magnifier_zoom = zoom;
                settings.validate().is_ok()
            })
            .collect();
        assert_eq!(accepted, [0, 4, 8, 12]);
    }

    #[test]
    fn settings_live_in_the_roaming_folder() {
        let sandbox = Sandbox::new("settings_location");
        assert_eq!(Settings::config_path(), Some(sandbox.settings_file()));
        sandbox.remove_appdata();
        assert_eq!(Settings::config_path(), None);
    }

    #[test]
    fn a_new_installation_loads_defaults_without_writing_anything() {
        let sandbox = Sandbox::new("settings_new");
        assert_eq!(
            Settings::load_with_warning().unwrap(),
            (Settings::default(), None)
        );
        assert_eq!(Settings::load().unwrap(), Settings::default());
        assert!(!sandbox.settings_file().exists());
    }

    #[test]
    fn without_a_roaming_folder_defaults_load_with_a_warning() {
        let sandbox = Sandbox::new("settings_no_appdata");
        sandbox.remove_appdata();
        assert_eq!(
            Settings::load_with_warning().unwrap(),
            (
                Settings::default(),
                Some(
                    crate::i18n::t(
                        "Settings could not be loaded because %APPDATA% is unavailable."
                    )
                    .to_string()
                )
            )
        );
    }

    #[test]
    fn saved_settings_load_back_unchanged() {
        let sandbox = Sandbox::new("settings_roundtrip");
        let settings = custom_settings(&sandbox);
        settings.save().expect("save");
        assert_eq!(
            Settings::load_with_warning().unwrap(),
            (settings.clone(), None)
        );
        assert_eq!(Settings::load().unwrap(), settings);

        let changed = Settings {
            default_thickness: 3,
            ..settings
        };
        changed.save().expect("a second save replaces the file");
        assert_eq!(Settings::load().unwrap(), changed);
        assert_eq!(
            names(sandbox.settings_file().parent().unwrap()),
            ["settings.json"],
            "no temporary file is left"
        );
    }

    #[test]
    fn saving_refuses_a_save_folder_that_is_a_file_and_a_missing_profile() {
        let sandbox = Sandbox::new("settings_save_refused");
        let mut settings = custom_settings(&sandbox);
        let file = sandbox.path().join("not-a-folder");
        std::fs::write(&file, b"x").unwrap();
        settings.save_directory = file;
        let error = settings.save().expect_err("a file cannot hold screenshots");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(!sandbox.settings_file().exists(), "nothing was written");

        // A folder that does not exist (yet) is fine; screenshots create it on demand.
        settings.save_directory = sandbox.path().join("later");
        settings.save().expect("a missing folder is allowed");

        sandbox.remove_appdata();
        let error = settings.save().expect_err("no roaming folder");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert_eq!(
            error.to_string(),
            "Settings cannot be saved because %APPDATA% is unavailable."
        );
    }

    #[test]
    fn the_settings_path_needs_a_folder_to_live_in() {
        let error = Settings::default()
            .save_to_path(Path::new("settings.json"))
            .expect_err("a bare file name has no folder");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);

        let sandbox = Sandbox::new("settings_replace_folder");
        let path = sandbox.path().join("settings.json");
        std::fs::create_dir(&path).unwrap();
        Settings::default()
            .save_to_path(&path)
            .expect_err("a folder cannot be replaced by a file");
        assert!(path.is_dir());
        assert_eq!(
            names(sandbox.path()),
            ["settings.json"],
            "the failed save left no temporary file"
        );
    }

    #[test]
    fn invalid_settings_are_preserved_once_then_reset() {
        let sandbox = Sandbox::new("settings_corrupt");
        let path = write_stored(&sandbox, b"{ not json");
        let backup = path.with_extension("corrupt.json");

        let (settings, warning) = Settings::load_with_warning().expect("recovered");
        assert_eq!(settings, Settings::default());
        assert_eq!(
            warning,
            Some(crate::i18n::tf(
                "Settings were invalid and have been reset. The original was preserved at {}.",
                &[&backup.display()]
            ))
        );
        assert_eq!(std::fs::read(&backup).unwrap(), b"{ not json");
        assert_eq!(
            Settings::load_from_path(&path).unwrap(),
            Settings::default()
        );

        // A later corruption replaces the single backup instead of adding another.
        write_stored(&sandbox, br#"["png"]"#);
        let (settings, warning) = Settings::load_with_warning().expect("recovered again");
        assert_eq!(settings, Settings::default());
        assert!(warning.is_some());
        assert_eq!(std::fs::read(&backup).unwrap(), br#"["png"]"#);
        assert_eq!(
            names(path.parent().unwrap()),
            ["settings.corrupt.json", "settings.json"]
        );

        // `load` recovers the same way and hands back only the settings.
        write_stored(&sandbox, b"42");
        assert_eq!(Settings::load().unwrap(), Settings::default());
        assert_eq!(std::fs::read(&backup).unwrap(), b"42");
    }

    /// Stores `settings` with some values replaced, as another version or a hand edit does.
    fn store_with(sandbox: &Sandbox, settings: &Settings, values: &[(&str, Value)]) {
        let mut stored = serde_json::to_value(settings).unwrap();
        for (key, value) in values {
            stored[*key] = value.clone();
        }
        write_stored(sandbox, &serde_json::to_vec(&stored).unwrap());
    }

    fn stored_value(sandbox: &Sandbox, key: &str) -> Value {
        let content = std::fs::read(sandbox.settings_file()).unwrap();
        serde_json::from_slice::<Value>(&content).unwrap()[key].clone()
    }

    #[test]
    fn a_value_that_cannot_be_used_costs_only_its_own_setting() {
        let sandbox = Sandbox::new("settings_fallback");
        let stored = custom_settings(&sandbox);
        let defaults = to_fields(&Settings::default()).unwrap();
        for (key, value) in [
            // From a newer version.
            ("last_tool", serde_json::json!("laser")),
            ("save_format", serde_json::json!("avif")),
            ("theme_preference", serde_json::json!("sepia")),
            ("language", serde_json::json!("german")),
            ("close_after_action", serde_json::json!("ask")),
            // Out of range or damaged by hand.
            ("default_thickness", serde_json::json!(1000)),
            ("magnifier_zoom", serde_json::json!(5)),
            ("jpeg_quality", serde_json::json!(0)),
            ("save_directory", serde_json::json!("shots")),
            ("hotkey", serde_json::json!({ "vk": 1 })),
            ("cloud_url", serde_json::json!("http://a.example.com")),
        ] {
            store_with(&sandbox, &stored, &[(key, value)]);
            let (loaded, warning) = Settings::load_with_warning().expect(key);
            assert_eq!(warning, None, "{key}: nothing is reset");
            let mut expected = to_fields(&stored).unwrap();
            expected.insert(key.into(), defaults[key].clone());
            assert_eq!(to_fields(&loaded).unwrap(), expected, "{key}");
        }
        assert_eq!(
            names(sandbox.settings_file().parent().unwrap()),
            ["settings.json"],
            "no backup is needed"
        );
    }

    #[test]
    fn a_file_with_the_capture_delay_of_older_versions_loads_without_a_loss() {
        let sandbox = Sandbox::new("settings_old_delay");
        let stored = custom_settings(&sandbox);
        // Older versions refused more than 5000.
        for delay in [0, 3000, 6000] {
            let old = [("capture_delay_ms", serde_json::json!(delay))];
            store_with(&sandbox, &stored, &old);
            let (mut loaded, warning) = Settings::load_with_warning().expect("an old file");
            assert_eq!(warning, None, "{delay}");
            let expected = to_fields(&stored).unwrap();
            assert_eq!(to_fields(&loaded).unwrap(), expected, "{delay}");

            loaded.save_merged().expect("save");
            let (saved, warning) = Settings::load_with_warning().expect("the saved file");
            assert_eq!(warning, None, "{delay}");
            assert_eq!(to_fields(&saved).unwrap(), expected, "{delay}");
        }
        assert_eq!(
            names(sandbox.settings_file().parent().unwrap()),
            ["settings.json"],
            "nothing was reset"
        );
    }

    #[test]
    fn values_of_a_newer_version_survive_a_save() {
        let sandbox = Sandbox::new("settings_newer");
        let newer = [
            ("last_tool", serde_json::json!("laser")),
            ("save_format", serde_json::json!("avif")),
            ("scroll_capture", serde_json::json!({ "speed": 3 })),
        ];
        store_with(&sandbox, &custom_settings(&sandbox), &newer);

        // Settings writes a copy it took over earlier, the editor merges into the file.
        let mut open = Settings {
            unread: Map::new(),
            ..Settings::load().unwrap()
        };
        open.default_thickness = 21;
        open.save_merged().expect("save");
        Settings::skip_update_version("4.0").expect("merge");
        for (key, value) in &newer {
            assert_eq!(stored_value(&sandbox, key), *value, "{key}");
        }
        assert_eq!(stored_value(&sandbox, "default_thickness"), 21);

        // What the user chooses here counts, and leaves the other values alone.
        open.save_format = SaveFormat::Jpeg;
        open.save_merged().expect("save");
        assert_eq!(stored_value(&sandbox, "save_format"), "jpeg");
        assert_eq!(stored_value(&sandbox, "last_tool"), "laser");
        assert_eq!(Settings::load().unwrap().save_format, SaveFormat::Jpeg);
    }

    #[test]
    fn choosing_the_default_replaces_a_value_of_a_newer_version() {
        let sandbox = Sandbox::new("settings_chosen_default");
        let newer = [
            ("last_tool", serde_json::json!("laser")),
            ("save_format", serde_json::json!("avif")),
        ];
        store_with(&sandbox, &custom_settings(&sandbox), &newer);
        let mut open = Settings::load().unwrap();
        assert_eq!(open.save_format, SaveFormat::Png);
        open.save_merged().expect("save without a choice");
        assert_eq!(stored_value(&sandbox, "save_format"), "avif");

        open.chosen.insert("save_format");
        open.save_merged().expect("save");
        assert_eq!(stored_value(&sandbox, "save_format"), "png");
        assert_eq!(stored_value(&sandbox, "last_tool"), "laser");

        // The choice was for that value, not for one that a newer version stores later.
        store_with(&sandbox, &custom_settings(&sandbox), &newer);
        open.save_merged().expect("save");
        assert_eq!(stored_value(&sandbox, "save_format"), "avif");
    }

    #[test]
    fn starting_with_windows_is_offered_once_and_not_to_those_who_know_it() {
        let _sandbox = Sandbox::new("settings_startup_offer");
        let mut settings = Settings::default();
        assert!(settings.startup_offer_due());
        let mut outdated = settings.clone();
        // An offer that nobody saw stays due.
        for seen in [false, true] {
            settings.offer_startup(|| seen).expect("noted");
            assert_eq!(settings.startup_offer_due(), !seen);
            assert_eq!(Settings::load().unwrap().startup_offer_due(), !seen);
        }

        // A window that was open meanwhile does not bring the offer back.
        outdated.save_merged().expect("save");
        assert!(!Settings::load().unwrap().startup_offer_due());

        // Switched on without an offer, then off again.
        let mut chosen = Settings {
            start_with_windows: true,
            ..Settings::default()
        };
        chosen.save().expect("a file of an older version");
        assert!(!Settings::load().unwrap().startup_offer_due());
        chosen.start_with_windows = false;
        chosen.save_merged().expect("switched off");
        assert!(!Settings::load().unwrap().startup_offer_due());
    }

    #[test]
    fn recovery_deletes_the_older_timestamped_backups() {
        let sandbox = Sandbox::new("settings_legacy_backups");
        let path = write_stored(&sandbox, b"{ not json");
        let directory = path.parent().unwrap();
        std::fs::write(directory.join("settings.corrupt-1700000000.json"), b"old").unwrap();
        std::fs::write(directory.join("settings.corrupt-1700000500.json"), b"older").unwrap();
        std::fs::write(directory.join("settings.keep.json"), b"unrelated").unwrap();

        Settings::load_with_warning().expect("recovered");

        assert_eq!(
            names(directory),
            [
                "settings.corrupt.json",
                "settings.json",
                "settings.keep.json"
            ],
            "only the newest backup and unrelated files remain"
        );
        assert_eq!(
            std::fs::read(directory.join("settings.corrupt.json")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn an_older_backup_that_cannot_be_deleted_is_left_and_the_rest_still_go() {
        let sandbox = Sandbox::new("settings_legacy_stuck");
        let directory = sandbox.settings_file().parent().unwrap().to_path_buf();
        std::fs::create_dir_all(directory.join("settings.corrupt-1.json")).unwrap();
        std::fs::write(directory.join("settings.corrupt-2.json"), b"old").unwrap();

        remove_legacy_backups(&directory.join("settings.corrupt.json"));

        assert_eq!(
            names(&directory),
            ["settings.corrupt-1.json"],
            "the undeletable entry stays, the deletable copy is gone"
        );
    }

    #[test]
    fn cleaning_backups_in_a_missing_folder_does_nothing() {
        let sandbox = Sandbox::new("settings_legacy_missing");
        let missing = sandbox.settings_file().parent().unwrap().join("absent");
        remove_legacy_backups(&missing.join("settings.corrupt.json"));
        assert!(!missing.exists());
    }

    #[test]
    fn unreadable_settings_are_reported_and_never_overwritten() {
        let sandbox = Sandbox::new("settings_unreadable");
        let path = sandbox.settings_file();
        std::fs::create_dir_all(&path).unwrap();
        for result in [
            Settings::load_with_warning().map(|loaded| loaded.0),
            Settings::load(),
        ] {
            let error = result.expect_err("a folder cannot be read as settings");
            assert!(
                !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::InvalidData),
                "{error:?}"
            );
        }
        assert!(path.is_dir());
        assert_eq!(names(path.parent().unwrap()), ["settings.json"]);
    }

    #[test]
    fn recovery_stops_when_the_original_cannot_be_preserved() {
        let sandbox = Sandbox::new("settings_no_backup");
        let path = write_stored(&sandbox, b"{ broken");
        std::fs::create_dir(path.with_extension("corrupt.json")).unwrap();
        let error = Settings::load_with_warning().expect_err("no backup, no reset");
        assert!(
            error.to_string().contains("is damaged (")
                && error.to_string().contains("could not be backed up"),
            "{error}"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"{ broken",
            "the original stays"
        );
    }

    #[test]
    fn recovery_reports_a_reset_that_fails_after_preserving_the_original() {
        let sandbox = Sandbox::new("settings_reset_fails");
        let path = write_stored(&sandbox, b"{ broken");
        // Like a virus scanner: the file may be read but not replaced.
        let _scanner = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let backup = path.with_extension("corrupt.json");
        let error = Settings::load_with_warning().expect_err("the reset cannot replace the file");
        assert!(
            error
                .to_string()
                .contains(&format!("A copy is at {}, but resetting", backup.display())),
            "{error}"
        );
        assert_eq!(std::fs::read(&backup).unwrap(), b"{ broken");
        assert_eq!(std::fs::read(&path).unwrap(), b"{ broken");
        assert_eq!(
            names(path.parent().unwrap()),
            ["settings.corrupt.json", "settings.json"],
            "the failed reset left no temporary file"
        );
    }

    #[test]
    fn skipping_an_update_changes_only_the_skipped_version() {
        let sandbox = Sandbox::new("settings_skip");
        Settings::skip_update_version("2.0").expect("fresh installation");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                skipped_update_version: Some("2.0".into()),
                ..Settings::default()
            }
        );

        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        Settings::skip_update_version("2.0.1").expect("merge");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                skipped_update_version: Some("2.0.1".into()),
                ..stored
            }
        );
    }

    #[test]
    fn announcing_an_update_changes_only_the_announced_version() {
        let sandbox = Sandbox::new("settings_announce");
        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        Settings::mark_update_announced("2.0.1").expect("merge");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                announced_update_version: Some("2.0.1".into()),
                ..stored
            }
        );
    }

    #[test]
    fn each_worker_version_is_announced_once() {
        let sandbox = Sandbox::new("settings_announce_worker");
        assert!(
            Settings::announce_worker_version(5).unwrap(),
            "nothing is stored yet"
        );
        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        assert!(Settings::announce_worker_version(6).unwrap());
        assert!(!Settings::announce_worker_version(6).unwrap(), "repeated");
        assert!(!Settings::announce_worker_version(5).unwrap(), "older");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                announced_worker_version: Some(6),
                ..stored
            }
        );
        assert!(Settings::announce_worker_version(7).unwrap(), "newer");
    }

    #[test]
    fn a_cloudflare_change_survives_settings_closed_without_saving_and_a_later_save() {
        let sandbox = Sandbox::new("settings_merge");
        let first = "https://first.example.workers.dev".to_string();
        let mut in_use = Settings {
            cloud_url: None,
            skipped_update_version: None,
            announced_update_version: None,
            ..custom_settings(&sandbox)
        };
        in_use.save().unwrap();

        // Connected from Settings without another change: the copy in use follows the file.
        Settings::save_cloud_url(Some(first.clone())).unwrap();
        in_use.adopt_stored_elsewhere().expect("follow the file");
        assert_eq!(in_use.cloud_url, Some(first.clone()));

        // Even a window opened from an outdated copy keeps the stored address and versions.
        Settings::skip_update_version("3.0.0").unwrap();
        Settings::mark_update_announced("3.0.1").unwrap();
        assert!(Settings::announce_worker_version(6).unwrap());
        let mut edited = Settings {
            cloud_url: None,
            default_thickness: 21,
            ..in_use.clone()
        };
        edited.save_merged().expect("save");
        let expected = Settings {
            cloud_url: Some(first),
            skipped_update_version: Some("3.0.0".into()),
            announced_update_version: Some("3.0.1".into()),
            announced_worker_version: Some(6),
            default_thickness: 21,
            ..in_use.clone()
        };
        assert_eq!(edited, expected, "the window hands back what it saved");
        assert_eq!(Settings::load().unwrap(), expected);

        // Disconnecting is not undone by a copy that still has the address.
        Settings::save_cloud_url(None).unwrap();
        edited.save_merged().expect("save");
        assert_eq!(edited.cloud_url, None);
        assert_eq!(Settings::load().unwrap().cloud_url, None);
    }

    #[test]
    fn a_save_keeps_its_own_values_when_the_file_has_none_to_offer() {
        let sandbox = Sandbox::new("settings_merge_reset");
        let mut settings = custom_settings(&sandbox);
        let original = settings.clone();
        settings.save_merged().expect("no file yet");
        assert_eq!(Settings::load().unwrap(), original);

        let path = write_stored(&sandbox, b"{ broken");
        settings
            .save_merged()
            .expect("the broken file is set aside");
        assert_eq!(settings, original, "defaults do not disconnect the Worker");
        assert_eq!(Settings::load().unwrap(), original);
        assert_eq!(
            std::fs::read(path.with_extension("corrupt.json")).unwrap(),
            b"{ broken"
        );

        sandbox.remove_appdata();
        settings.adopt_stored_elsewhere().expect("nothing to adopt");
        assert_eq!(settings, original);
        assert_eq!(
            settings
                .save_merged()
                .expect_err("no roaming folder")
                .kind(),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn a_save_that_cannot_read_the_stored_file_leaves_it_alone() {
        let sandbox = Sandbox::new("settings_merge_locked");
        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        let mut stale = Settings {
            cloud_url: None,
            ..stored.clone()
        };
        // Another program has the file open without sharing it.
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(sandbox.settings_file())
            .unwrap();
        stale.save_merged().expect_err("the file cannot be read");
        drop(holder);
        assert_eq!(Settings::load().unwrap(), stored);
    }

    #[test]
    fn a_cloudflare_connection_change_keeps_the_rest_of_the_stored_settings() {
        let sandbox = Sandbox::new("settings_cloud");
        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        let other = "https://other.example.workers.dev".to_string();
        Settings::save_cloud_url(Some(other.clone())).expect("connect");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                cloud_url: Some(other),
                ..stored.clone()
            }
        );
        Settings::save_cloud_url(None).expect("disconnect");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                cloud_url: None,
                ..stored
            }
        );
    }

    fn editor_session() -> Settings {
        Settings {
            default_color: [9, 8, 7, 255],
            last_custom_color: [6, 5, 4, 255],
            default_thickness: 12,
            last_tool: ToolKind::Rectangle,
            text_background: true,
            ..Settings::default()
        }
    }

    #[test]
    fn editor_preferences_merge_into_the_latest_stored_settings() {
        let sandbox = Sandbox::new("settings_editor");
        let session = editor_session();
        session
            .save_editor_preferences()
            .expect("fresh installation");
        assert_eq!(Settings::load().unwrap(), session);

        // The Settings window saved other values while the editor was open.
        let stored = custom_settings(&sandbox);
        stored.save().unwrap();
        session.save_editor_preferences().expect("merge");
        assert_eq!(
            Settings::load().unwrap(),
            Settings {
                default_color: session.default_color,
                last_custom_color: session.last_custom_color,
                default_thickness: session.default_thickness,
                last_tool: session.last_tool,
                text_background: session.text_background,
                ..stored
            }
        );
    }

    #[test]
    fn merges_never_touch_an_invalid_file_or_guess_a_missing_location() {
        let sandbox = Sandbox::new("settings_merge_errors");
        let operations: [(&str, &dyn Fn() -> std::io::Result<()>); 3] = [
            ("editor preferences", &|| {
                editor_session().save_editor_preferences()
            }),
            ("skipped version", &|| Settings::skip_update_version("3.1")),
            ("cloud url", &|| {
                Settings::save_cloud_url(Some("https://screens.example.workers.dev".into()))
            }),
        ];
        let path = write_stored(&sandbox, b"{ broken");
        for (name, operation) in &operations {
            let error = operation().expect_err(name);
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{name}");
            assert_eq!(
                std::fs::read(&path).unwrap(),
                b"{ broken",
                "{name} left the file alone"
            );
        }
        assert_eq!(names(path.parent().unwrap()), ["settings.json"]);

        sandbox.remove_appdata();
        for (name, operation) in &operations {
            let error = operation().expect_err(name);
            assert_eq!(error.kind(), ErrorKind::NotFound, "{name}");
        }
    }

    #[test]
    fn validation_names_the_setting_that_is_out_of_range() {
        let sandbox = Sandbox::new("settings_validate");
        custom_settings(&sandbox)
            .validate()
            .expect("a complete, valid file");

        type Damage = fn(&mut Settings);
        let broken: [(&str, Damage); 13] = [
            ("line width", |s| s.default_thickness = 0),
            ("line width", |s| s.default_thickness = 65),
            ("magnifier", |s| s.magnifier_zoom = 5),
            ("JPEG quality", |s| s.jpeg_quality = 0),
            ("JPEG quality", |s| s.jpeg_quality = 101),
            ("screenshots folder", |s| {
                s.save_directory = PathBuf::from("shots")
            }),
            ("screenshots folder", |s| {
                s.save_directory = PathBuf::from("C:\\a\0b")
            }),
            ("shortcut", |s| s.hotkey.vk = 0x4C),
            ("update version", |s| {
                s.skipped_update_version = Some("1.2.x".into())
            }),
            ("update version", |s| {
                s.skipped_update_version = Some("9".repeat(33))
            }),
            ("update version", |s| {
                s.announced_update_version = Some("v1.2.3".into())
            }),
            ("Cloudflare address", |s| {
                s.cloud_url = Some("http://a.example.com".into())
            }),
            ("Cloudflare address", |s| {
                s.cloud_url = Some("https://a.example.com/x".into())
            }),
        ];
        for (setting, damage) in broken {
            let mut settings = custom_settings(&sandbox);
            damage(&mut settings);
            let error = settings.validate().expect_err(setting);
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{setting}");
            assert!(error.to_string().contains(setting), "{setting}: {error}");
            assert_eq!(
                settings
                    .save()
                    .expect_err("an unusable value is not stored")
                    .to_string(),
                error.to_string()
            );
        }
        assert!(!sandbox.settings_file().exists());
    }
}
