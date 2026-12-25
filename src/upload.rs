//! Upload of a flattened selection to the user's own Worker. The editor only
//! encodes the image ([`prepare`]); sending happens on a background thread
//! owned by the upload toast ([`crate::toast`]), so the editor closes at once.
use crate::capture::Rect;
use crate::cloudflare_oauth::WORKER_VERSION;
use crate::cloudflare_setup::{
    self, Answer, CloudCredentials, Failure, LimitWarning, LinkTerms, MAX_UPLOAD_BYTES,
    RequestBody, UploadProgress,
};
use crate::pin::PinImage;
use crate::save::save_buffer_to_image;
use crate::settings::{SaveFormat, Settings};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

pub mod card;
mod glue;
pub mod options;
pub use glue::{delete, open_link, send};

/// Posted to the toast when the result of its request is ready.
pub const WM_UPLOAD_DONE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 41;
/// Posted to the toast while the file is written: WPARAM is the share of the
/// body already sent in per-mille.
pub const WM_UPLOAD_PROGRESS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 42;

/// The encoded screenshot on disk; removed when the last owner drops it.
struct TemporaryScreenshot {
    path: PathBuf,
    /// Open without delete sharing: a failed upload's card can stay for days, and no sweep
    /// of old files, by this or another process, may remove its image.
    hold: Option<std::fs::File>,
    /// Leaves the file to the sweep of old files when the last owner is gone.
    keep: AtomicBool,
}

impl TemporaryScreenshot {
    /// Takes over the encoded file at `path`.
    fn own(path: PathBuf) -> Self {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_GENERIC_READ, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
        };
        let hold = std::fs::File::options()
            // The attributes include the time of the last change, which `keep_for_the_sweep` sets.
            .access_mode((FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES).0)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)
            .ok();
        Self {
            path,
            hold,
            keep: AtomicBool::new(false),
        }
    }

    /// Leaves the file to the sweep of old files, which goes by the time of the last change:
    /// the file stays for a full day from now, however long the card was open.
    fn keep_for_the_sweep(&self) {
        self.keep.store(true, Ordering::Release);
        if let Some(hold) = &self.hold {
            // Without the new time the file is still there, only not for as long.
            let _ = hold.set_modified(SystemTime::now());
        }
    }
}

impl Drop for TemporaryScreenshot {
    fn drop(&mut self) {
        // Windows does not delete the file while it is held.
        self.hold = None;
        if *self.keep.get_mut() {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            crate::diagnostics::record("temporary upload cleanup", &error.to_string());
        }
    }
}

/// An encoded screenshot and the credentials to send it. Cheap to clone; the
/// file lives until the toast and every in-flight attempt are done with it.
#[derive(Clone)]
pub struct Prepared {
    file: Arc<TemporaryScreenshot>,
    bytes: u64,
    format: SaveFormat,
    /// The image is a JPEG because the PNG was too large to upload.
    converted: bool,
    credentials: CloudCredentials,
    /// The expiry chosen for this upload, in seconds.
    expires_in: Option<u64>,
    /// The screenshots folder of the settings the image was prepared with.
    save_directory: PathBuf,
}

impl Prepared {
    /// This upload with what the user chose for it alone. The password stays in memory, where
    /// every further attempt finds it: neither the settings nor the stored keys change.
    pub fn with_options(mut self, options: options::ShareOptions) -> Self {
        if options.password.is_some() {
            self.credentials.share_password = options.password;
        }
        self.expires_in = options.expires_in;
        self
    }

    /// Takes the keys that are stored now, for another attempt: the connection may have been
    /// repaired since the last one. The password and the expiry of this upload stay.
    pub fn renew_keys(&mut self) {
        if let Ok(stored) = cloudflare_setup::load_credentials(&self.credentials.origin) {
            self.credentials.upload_token = stored.upload_token;
            self.credentials.admin_token = stored.admin_token;
        }
    }

    /// The encoded image on disk, there for as long as this value or a clone of it lives.
    pub fn path(&self) -> &Path {
        &self.file.path
    }

    /// File extension of the encoded image, without the dot.
    pub fn extension(&self) -> &'static str {
        self.format.extension()
    }

    /// The upload card of this image.
    pub fn card(&self) -> card::Card {
        card::Card::new(self.credentials.share_password.is_some(), self.converted)
    }

    /// Copies the encoded image into the screenshots folder, named like any saved screenshot.
    pub fn save(&self) -> Result<PathBuf, String> {
        crate::save::save_encoded(self.path(), &self.save_directory, self.format)
    }

    /// [`Self::save`] for a card that goes away without the user having decided about its
    /// image. If that fails, the encoded file outlives this value and stays in the staging
    /// folder for another day.
    pub fn rescue(&self) -> Result<PathBuf, String> {
        self.keep_for_the_sweep();
        let saved = self.save()?;
        self.file.keep.store(false, Ordering::Release);
        Ok(saved)
    }

    /// Lets the encoded file outlive this value and the process, for a day from now.
    pub fn keep_for_the_sweep(&self) {
        self.file.keep_for_the_sweep();
    }
}

/// The image of a pin that goes away with the session, encoded in the staging folder. The file
/// stays there for a day, also when the process ends, until the image is safe elsewhere.
pub struct StagedImage {
    file: TemporaryScreenshot,
    save_directory: PathBuf,
    format: SaveFormat,
}

impl StagedImage {
    pub fn new(staging: &Path, image: &PinImage) -> Result<Self, String> {
        let (file, _) = encode(
            staging,
            &image.pixels,
            image.width,
            image.height,
            &Rect::new(0, 0, image.width, image.height),
            image.format,
            image.jpeg_quality,
        )?;
        file.keep_for_the_sweep();
        Ok(Self {
            file,
            save_directory: image.save_directory.clone(),
            format: image.format,
        })
    }

    /// Moves the image to the screenshots folder. If that does not take it, the file stays.
    pub fn save(self) -> Result<PathBuf, String> {
        let saved = crate::save::save_encoded(&self.file.path, &self.save_directory, self.format)?;
        self.discard();
        Ok(saved)
    }

    /// Removes the file: the image is saved elsewhere.
    pub fn discard(self) {
        self.file.keep.store(false, Ordering::Release);
    }
}

#[derive(Deserialize)]
struct UploadReceipt {
    id: String,
    url: String,
    /// Workers before version 6 send neither this nor the warning.
    version: Option<u64>,
    /// When the link ends; from version 7.
    expires_at: Option<i64>,
    #[serde(default)]
    warning: LimitWarning,
}

/// What became of the expiry that the user chose for an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// The link ends at this Unix time.
    At(i64),
    /// The Worker is too old for it: the image stays as long as any other.
    Ignored,
}

/// A stored image, and what the Worker's answer says besides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uploaded {
    pub url: String,
    /// `None` when the user chose no expiry.
    pub expiry: Option<Expiry>,
    /// The limits that are near.
    pub warning: LimitWarning,
    /// The app brings newer code for the Worker.
    pub worker_update: bool,
}

/// `%TEMP%\isolmaSS\upload`, where encoded screenshots wait for their upload card.
pub fn staging_directory() -> PathBuf {
    std::env::temp_dir().join("isolmaSS").join("upload")
}

/// Encodes the already-flattened editor selection to a private temporary file. A PNG that is
/// too large for any Worker is encoded as JPEG instead; if that is too large as well, the
/// editor gets the error while the capture is still open.
pub fn prepare(
    pixels: &[u8],
    width: i32,
    height: i32,
    selection: &Rect,
    settings: &Settings,
) -> Result<Prepared, String> {
    prepare_within(
        &staging_directory(),
        MAX_UPLOAD_BYTES,
        pixels,
        width,
        height,
        selection,
        settings,
    )
}

/// [`prepare`] with `directory` as the staging folder and `limit` as the largest upload.
fn prepare_within(
    directory: &Path,
    limit: u64,
    pixels: &[u8],
    width: i32,
    height: i32,
    selection: &Rect,
    settings: &Settings,
) -> Result<Prepared, String> {
    let origin = settings.cloud_url.as_deref().ok_or_else(|| {
        crate::i18n::t("Connect Cloudflare in Settings > Sharing before uploading.").to_string()
    })?;
    let credentials = cloudflare_setup::load_credentials(origin)?;
    let encode_as = |format| {
        encode(
            directory,
            pixels,
            width,
            height,
            selection,
            format,
            settings.jpeg_quality,
        )
    };
    let mut format = settings.save_format;
    let (mut file, mut bytes) = encode_as(format)?;
    let converted = format == SaveFormat::Png && bytes > limit;
    if converted {
        format = SaveFormat::Jpeg;
        (file, bytes) = encode_as(format)?;
    }
    if bytes > limit {
        return Err(cloudflare_setup::too_large_message(bytes));
    }
    Ok(Prepared {
        file: Arc::new(file),
        bytes,
        format,
        converted,
        credentials,
        expires_in: None,
        save_directory: settings.save_directory.clone(),
    })
}

/// Encodes the selection to a new file in `directory` and returns it with its size.
fn encode(
    directory: &Path,
    pixels: &[u8],
    width: i32,
    height: i32,
    selection: &Rect,
    format: SaveFormat,
    jpeg_quality: u8,
) -> Result<(TemporaryScreenshot, u64), String> {
    let unique = cloudflare_setup::generate_token()?;
    let output = directory.join(format!("isolmass-upload-{unique}.{}", format.extension()));
    std::fs::create_dir_all(directory)
        .map_err(crate::save::describe)
        .and_then(|_| {
            save_buffer_to_image(
                pixels,
                width,
                height,
                selection,
                &output,
                format,
                jpeg_quality,
            )
        })
        .map(TemporaryScreenshot::own)
        .and_then(|file| {
            let size = std::fs::metadata(&file.path).map_err(crate::save::describe)?;
            Ok((file, size.len()))
        })
        .map_err(|error| {
            crate::i18n::tf("Could not prepare the screenshot for upload: {}", &[&error])
        })
}

/// Why an upload brought no link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFailure {
    pub reason: String,
    /// The Worker may have stored the image all the same.
    pub maybe_stored: bool,
}

/// The shape of [`cloudflare_setup::upload_request`]: origin, bearer token, content type,
/// password and expiry, image file, progress callback and cancel flag; the answer back.
type UploadRequest<'a> = dyn FnMut(
        &str,
        &str,
        &str,
        LinkTerms<'_>,
        &Path,
        UploadProgress<'_>,
        &AtomicBool,
    ) -> Result<Answer, Failure>
    + 'a;

/// Sends the prepared screenshot through `request`, the HTTPS call to the Worker
/// ([`send`] passes [`cloudflare_setup::upload_request`]), and returns its share link with
/// what the Worker reports about itself. `version` asks the Worker for its version, which a
/// refusal can depend on.
fn send_with(
    prepared: &Prepared,
    progress: UploadProgress<'_>,
    cancel: &AtomicBool,
    request: &mut UploadRequest<'_>,
    version: &mut dyn FnMut() -> Option<u64>,
) -> Result<Uploaded, SendFailure> {
    let type_name = match prepared.format {
        SaveFormat::Png => "image/png",
        SaveFormat::Jpeg => "image/jpeg",
    };
    let origin = prepared.credentials.origin.as_str();
    let answer = request(
        origin,
        &prepared.credentials.upload_token,
        type_name,
        LinkTerms {
            password: prepared.credentials.share_password.as_deref(),
            expires_in: prepared.expires_in,
        },
        prepared.path(),
        progress,
        cancel,
    )
    .map_err(|failure| SendFailure {
        reason: failure.message,
        maybe_stored: failure.delivered,
    })?;
    if answer.status != 201 {
        return Err(SendFailure {
            reason: cloudflare_setup::upload_rejection(&answer, prepared.bytes, version),
            maybe_stored: answer.maybe_stored(),
        });
    }
    read_receipt(prepared, &answer.body).map_err(|reason| SendFailure {
        reason,
        maybe_stored: true,
    })
}

/// The Worker's answer to the stored upload `prepared`.
fn read_receipt(prepared: &Prepared, body: &[u8]) -> Result<Uploaded, String> {
    let origin = prepared.credentials.origin.as_str();
    let receipt: UploadReceipt = serde_json::from_slice(body).map_err(|_| {
        crate::i18n::t("Cloudflare returned an invalid upload response.").to_string()
    })?;
    if !is_share_link(origin, &receipt.url) || receipt.url != format!("{origin}/i/{}", receipt.id) {
        return Err(crate::i18n::t(
            "Cloudflare returned a link that does not belong to this installation.",
        )
        .to_string());
    }
    Ok(Uploaded {
        url: receipt.url,
        expiry: prepared
            .expires_in
            .map(|_| receipt.expires_at.map_or(Expiry::Ignored, Expiry::At)),
        warning: receipt.warning,
        worker_update: receipt.version < Some(WORKER_VERSION),
    })
}

/// The shape of [`cloudflare_setup::api_request`]: origin, path, method, bearer token,
/// content type, image password, body and progress callback; the status and body back.
type ApiRequest<'a> = dyn FnMut(
        &str,
        &str,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        RequestBody<'_>,
        UploadProgress<'_>,
    ) -> Result<(u32, Vec<u8>), String>
    + 'a;

/// Deletes the image behind `url`, a link [`send_with`] returned for `prepared`, through
/// `request` ([`delete`] passes [`cloudflare_setup::api_request`]). An image the Worker no
/// longer has counts as deleted.
fn delete_with(prepared: &Prepared, url: &str, request: &mut ApiRequest<'_>) -> Result<(), String> {
    let id = url.rsplit_once('/').map_or(url, |(_, id)| id);
    let (status, body) = request(
        &prepared.credentials.origin,
        &format!("/api/images/{id}"),
        "DELETE",
        &prepared.credentials.admin_token,
        None,
        None,
        RequestBody::Bytes(&[]),
        None,
    )?;
    match status {
        200..=299 | 404 => Ok(()),
        _ => Err(cloudflare_setup::rejection(status, &body)),
    }
}

/// The link of this session's last upload, for the tray menu.
static LAST_LINK: Mutex<Option<String>> = Mutex::new(None);

fn last_link_slot() -> MutexGuard<'static, Option<String>> {
    LAST_LINK.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn last_link() -> Option<String> {
    last_link_slot().clone()
}

pub fn remember_link(url: &str) {
    *last_link_slot() = Some(url.to_owned());
}

/// Stops offering `url`, whose image was deleted.
pub fn forget_link(url: &str) {
    let mut last = last_link_slot();
    if last.as_deref() == Some(url) {
        *last = None;
    }
}

/// Stops offering a link of the Worker at `origin`, which was deleted with all its images.
pub fn forget_links_of(origin: &str) {
    let mut last = last_link_slot();
    if last
        .as_deref()
        .is_some_and(|url| is_share_link(origin, url))
    {
        *last = None;
    }
}

/// True for `<origin>/i/<32-character id>`: the only links the app copies or
/// opens, so a compromised response cannot send the user elsewhere.
pub fn is_share_link(origin: &str, url: &str) -> bool {
    cloudflare_setup::valid_cloud_origin(origin)
        && url
            .strip_prefix(origin)
            .and_then(|rest| rest.strip_prefix("/i/"))
            .is_some_and(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            })
}

/// The NUL-terminated UTF-16 form of `url` for the shell, only for `https://` links:
/// the shell would run any other scheme (`file:`, `ms-settings:`) just as readily.
fn browser_target(url: &str) -> Result<Vec<u16>, String> {
    if !url.starts_with("https://") {
        return Err(crate::i18n::t("Invalid link.").to_string());
    }
    Ok(url.encode_utf16().chain(Some(0)).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::settings::test_env::{Sandbox, TempDir, lock};
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    /// Serializes the tests that change the last link.
    pub(crate) static LAST_LINK_LOCK: Mutex<()> = Mutex::new(());

    const ORIGIN: &str = "https://isolmass-share-abc.example.workers.dev";
    const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

    fn credentials(password: Option<&str>) -> CloudCredentials {
        CloudCredentials {
            origin: ORIGIN.to_string(),
            upload_token: cloudflare_setup::generate_token().expect("token"),
            admin_token: cloudflare_setup::generate_token().expect("token"),
            share_password: password.map(str::to_string),
            account_id: None,
            worker_name: None,
        }
    }

    fn connected(format: SaveFormat) -> Settings {
        Settings {
            cloud_url: Some(ORIGIN.to_string()),
            save_format: format,
            jpeg_quality: 70,
            ..Settings::default()
        }
    }

    /// BGRA pixels of a screen capture.
    fn pixels(width: i32, height: i32) -> Vec<u8> {
        (0..width * height * 4)
            .map(|index| (index * 5) as u8)
            .collect()
    }

    #[test]
    fn share_links_are_limited_to_the_installation() {
        let id = "A".repeat(32);
        assert!(is_share_link(ORIGIN, &format!("{ORIGIN}/i/{id}")));
        assert!(!is_share_link(ORIGIN, &format!("{ORIGIN}/i/{id}x")));
        assert!(!is_share_link(
            ORIGIN,
            &format!("https://evil.example/i/{id}")
        ));
        assert!(!is_share_link(ORIGIN, &format!("{ORIGIN}/x/{id}")));
        assert!(!is_share_link(
            ORIGIN,
            &format!("{ORIGIN}/i/{}", "A/".repeat(16))
        ));
        assert!(!is_share_link(
            "http://isolmass-share-abc.example.workers.dev",
            &format!("http://isolmass-share-abc.example.workers.dev/i/{id}")
        ));
    }

    #[test]
    fn only_https_links_reach_the_shell() {
        let wide = browser_target("https://example.com/i/ü").expect("https link");
        assert_eq!(wide.last(), Some(&0), "NUL-terminated for the shell");
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            "https://example.com/i/ü"
        );
        for url in [
            "http://example.com",
            "HTTPS://example.com",
            "file:///C:/Windows/System32/cmd.exe",
            "ms-settings:",
            "",
        ] {
            assert_eq!(
                browser_target(url).unwrap_err(),
                crate::i18n::t("Invalid link."),
                "{url:?}"
            );
        }
    }

    #[test]
    fn prepare_encodes_the_selection_into_a_file_owned_by_the_prepared_upload() {
        let _sandbox = Sandbox::new("upload_prepare");
        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        let prepared = prepare(
            &pixels(8, 6),
            8,
            6,
            &Rect::new(1, 1, 5, 4),
            &connected(SaveFormat::Png),
        )
        .expect("prepare");

        let path = prepared.path().to_owned();
        assert_eq!(prepared.extension(), "png");
        assert_eq!(path.parent(), Some(staging_directory().as_path()));
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with("isolmass-upload-") && name.ends_with(".png"),
            "{name}"
        );
        let bytes = std::fs::read(&path).expect("encoded file");
        assert_eq!(&bytes[..8], PNG_SIGNATURE);
        assert_eq!(prepared.bytes, bytes.len() as u64);
        assert_eq!(prepared.format, SaveFormat::Png);
        assert_eq!(prepared.credentials.origin, ORIGIN);

        // The toast and an in-flight attempt share the file; the last one deletes it.
        let attempt = prepared.clone();
        drop(prepared);
        assert!(path.exists(), "still owned by the running attempt");
        drop(attempt);
        assert!(!path.exists(), "removed with the last owner");
    }

    #[test]
    fn prepare_follows_the_configured_save_format() {
        let _sandbox = Sandbox::new("upload_prepare_jpeg");
        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        let prepared = prepare(
            &pixels(8, 6),
            8,
            6,
            &Rect::new(0, 0, 8, 6),
            &connected(SaveFormat::Jpeg),
        )
        .expect("prepare");
        let path = prepared.path().to_owned();
        assert!(path.extension().is_some_and(|extension| extension == "jpg"));
        assert_eq!(&std::fs::read(&path).unwrap()[..2], [0xFF, 0xD8]);
        assert_eq!(prepared.format, SaveFormat::Jpeg);
        assert_eq!(prepared.extension(), "jpg");
    }

    /// Pixels that a PNG cannot compress, like a photo at its worst.
    fn noise(width: i32, height: i32) -> Vec<u8> {
        let mut state = 0x2545_f491u32;
        (0..width * height * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as u8
            })
            .collect()
    }

    #[test]
    fn a_png_that_is_too_large_to_upload_becomes_a_jpeg() {
        let sandbox = Sandbox::new("upload_convert");
        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        let (width, height) = (200, 200);
        let capture = noise(width, height);
        // A folder of its own: other tests use the real one at the same time.
        let staging = sandbox.path().join("staging");
        let staged = || std::fs::read_dir(&staging).expect("staging folder").count();
        let within = |limit, format| {
            prepare_within(
                &staging,
                limit,
                &capture,
                width,
                height,
                &Rect::new(0, 0, width, height),
                &connected(format),
            )
        };
        let png = within(u64::MAX, SaveFormat::Png).expect("no limit").bytes;
        let jpeg = within(u64::MAX, SaveFormat::Jpeg).expect("no limit").bytes;
        assert!(jpeg < png, "{jpeg} < {png}");

        let exact = within(png, SaveFormat::Png).expect("a PNG at the limit");
        assert_eq!(exact.format, SaveFormat::Png);
        assert!(!exact.converted);

        let converted = within(png - 1, SaveFormat::Png).expect("a JPEG instead");
        assert_eq!(converted.format, SaveFormat::Jpeg);
        assert_eq!(converted.bytes, jpeg, "with the configured quality");
        assert!(converted.converted, "the card says so");
        assert_eq!(&std::fs::read(converted.path()).unwrap()[..2], [0xFF, 0xD8]);
        assert_eq!(staged(), 2, "the refused PNG is deleted");

        // A capture that does not fit as JPEG either is refused while the editor is open.
        for format in [SaveFormat::Png, SaveFormat::Jpeg] {
            assert_eq!(
                within(jpeg - 1, format).err(),
                Some(cloudflare_setup::too_large_message(jpeg))
            );
        }
        drop((exact, converted));
        assert_eq!(staged(), 0, "no refused or finished upload stays");
    }

    #[test]
    fn an_owned_image_survives_every_sweep_until_its_last_owner_is_gone() {
        let dir = TempDir::new("upload_hold");
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"image").unwrap();
        let owned = TemporaryScreenshot::own(path.clone());
        assert!(
            std::fs::remove_file(&path).is_err(),
            "nobody else can delete the only copy"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"image",
            "readable meanwhile"
        );
        drop(owned);
        assert!(!path.exists());
    }

    #[test]
    fn saving_copies_the_image_and_a_failed_rescue_keeps_the_encoded_file() {
        let _state = crate::save::recent::isolated();
        let dir = TempDir::new("upload_save");
        let mut upload = prepared(&dir, SaveFormat::Jpeg, None, b"encoded image");
        let encoded = upload.path().to_owned();
        let saved = upload.save().expect("a copy in the screenshots folder");
        assert_eq!(saved.parent(), Some(upload.save_directory.as_path()));
        assert_eq!(saved.extension().unwrap(), "jpg");
        assert_eq!(std::fs::read(&saved).unwrap(), b"encoded image");
        assert!(encoded.exists(), "the upload can still be tried again");

        // The folder's name is taken by a file: neither saving nor rescuing works.
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"x").unwrap();
        upload.save_directory = blocked;
        assert!(upload.save().is_err());
        // The card was open for days, longer than the sweep lets a file live.
        let day = Duration::from_secs(24 * 60 * 60);
        std::fs::File::options()
            .access_mode(windows::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES.0)
            .open(&encoded)
            .and_then(|file| file.set_modified(SystemTime::now() - 3 * day))
            .expect("an old file");
        assert!(upload.rescue().is_err());
        drop(upload);
        let changed = std::fs::metadata(&encoded).and_then(|kept| kept.modified());
        let changed = changed.expect("left for the sweep instead of being lost");
        assert!(changed + day > SystemTime::now() + day / 2, "from now on");

        let upload = prepared(&dir, SaveFormat::Png, None, b"encoded image");
        assert!(upload.rescue().is_ok());
        let encoded = upload.path().to_owned();
        drop(upload);
        assert!(!encoded.exists(), "the saved copy replaces it");
    }

    #[test]
    fn a_pin_is_rescued_into_the_screenshots_folder_or_stays_in_the_staging_one() {
        let _state = crate::save::recent::isolated();
        let dir = TempDir::new("upload_pin_rescue");
        let staging = dir.path().join("staging");
        let mut image = PinImage {
            pixels: vec![200; 4 * 2 * 4],
            width: 4,
            height: 2,
            origin: (0, 0),
            format: SaveFormat::Jpeg,
            jpeg_quality: 90,
            save_directory: dir.path().join("shots"),
        };
        let files = |folder: &Path| -> Vec<PathBuf> {
            let files = std::fs::read_dir(folder).expect("the folder");
            files.map(|file| file.unwrap().path()).collect()
        };
        let staged = StagedImage::new(&staging, &image).expect("a staged image");
        let saved = staged.save().expect("a screenshot");
        assert_eq!(files(&image.save_directory), std::slice::from_ref(&saved));
        assert_eq!(saved.extension().unwrap(), "jpg");
        assert!(files(&staging).is_empty(), "the saved copy replaces it");

        // The folder's name is taken by a file.
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"x").unwrap();
        image.save_directory = blocked.clone();
        let staged = StagedImage::new(&staging, &image).expect("a staged image");
        assert!(staged.save().is_err());
        assert_eq!(files(&staging).len(), 1, "a file for a day");
        assert!(StagedImage::new(&blocked, &image).is_err());
    }

    #[test]
    fn the_card_knows_about_the_password_and_the_conversion() {
        let dir = TempDir::new("upload_card");
        let plain = prepared(&dir, SaveFormat::Png, None, b"image");
        assert_eq!(plain.card(), card::Card::new(false, false));
        let protected = prepared(
            &dir,
            SaveFormat::Png,
            Some("correct horse battery"),
            b"image",
        );
        assert_eq!(protected.card(), card::Card::new(true, false));
        let converted = Prepared {
            converted: true,
            ..plain
        };
        assert_eq!(converted.card(), card::Card::new(false, true));
    }

    #[test]
    fn prepare_needs_a_matching_cloudflare_connection() {
        let _sandbox = Sandbox::new("upload_prepare_missing");
        let selection = Rect::new(0, 0, 8, 6);
        let mut settings = connected(SaveFormat::Png);

        settings.cloud_url = None;
        assert_eq!(
            prepare(&pixels(8, 6), 8, 6, &selection, &settings).err(),
            Some(
                crate::i18n::t("Connect Cloudflare in Settings > Sharing before uploading.")
                    .to_string()
            )
        );

        settings.cloud_url = Some(ORIGIN.to_string());
        let error = prepare(&pixels(8, 6), 8, 6, &selection, &settings)
            .err()
            .expect("no keys stored yet");
        assert!(
            error.starts_with("Cloudflare setup is not complete: "),
            "{error}"
        );

        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        settings.cloud_url = Some("https://other.example.workers.dev".to_string());
        assert_eq!(
            prepare(&pixels(8, 6), 8, 6, &selection, &settings).err(),
            Some(
                crate::i18n::t(
                    "The Cloudflare address changed. Connect this computer again before uploading."
                )
                .to_string()
            )
        );
    }

    #[test]
    fn prepare_reports_an_unusable_selection() {
        let _sandbox = Sandbox::new("upload_prepare_invalid");
        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        let error = prepare(
            &pixels(8, 6),
            8,
            6,
            &Rect::new(2, 2, 2, 2),
            &connected(SaveFormat::Png),
        )
        .err()
        .expect("empty selection");
        assert_eq!(
            error,
            crate::i18n::tf(
                "Could not prepare the screenshot for upload: {}",
                &[&crate::i18n::t(
                    "The screenshot selection is empty or invalid."
                )]
            )
        );
    }

    #[test]
    fn the_temporary_screenshot_is_deleted_quietly() {
        let dir = TempDir::new("upload_cleanup");
        let file = dir.path().join("shot.png");
        std::fs::write(&file, b"image").unwrap();
        drop(TemporaryScreenshot::own(file.clone()));
        assert!(!file.exists());
        // Already gone: nothing to report.
        drop(TemporaryScreenshot::own(file));
        // Not deletable (a folder): the failure is recorded, the folder stays.
        let folder = dir.path().join("folder.png");
        std::fs::create_dir(&folder).unwrap();
        drop(TemporaryScreenshot::own(folder.clone()));
        assert!(folder.is_dir());
    }

    /// A prepared upload of `content` as a file below `dir`, which is saved in its folder
    /// `shots`.
    pub(crate) fn prepared(
        dir: &TempDir,
        format: SaveFormat,
        password: Option<&str>,
        content: &[u8],
    ) -> Prepared {
        let name = cloudflare_setup::generate_token().expect("a unique name");
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        Prepared {
            file: Arc::new(TemporaryScreenshot::own(path)),
            bytes: content.len() as u64,
            format,
            converted: false,
            credentials: credentials(password),
            expires_in: None,
            save_directory: dir.path().join("shots"),
        }
    }

    /// `send_with` for tests that neither watch nor cancel the upload.
    fn send_plainly(
        upload: &Prepared,
        request: &mut UploadRequest<'_>,
    ) -> Result<Uploaded, SendFailure> {
        send_with(upload, None, &AtomicBool::new(false), request, &mut || None)
    }

    /// The Worker's answer to an image that was sent in full.
    fn replied(status: u32, body: impl Into<Vec<u8>>) -> Result<Answer, Failure> {
        Ok(Answer {
            status,
            body: body.into(),
            retry_after: false,
            complete: true,
        })
    }

    fn receipt(origin: &str, id: &str, url_id: &str) -> Vec<u8> {
        format!(r#"{{"id":"{id}","url":"{origin}/i/{url_id}"}}"#).into_bytes()
    }

    #[test]
    fn send_posts_the_file_with_the_upload_key_and_returns_the_share_link() {
        let dir = TempDir::new("upload_send");
        let id = "A1".repeat(16);
        for (format, expected_type) in [
            (SaveFormat::Png, "image/png"),
            (SaveFormat::Jpeg, "image/jpeg"),
        ] {
            let upload = prepared(
                &dir,
                format,
                Some("correct horse battery"),
                b"encoded image",
            );
            let reported = Mutex::new(Vec::new());
            let progress = |sent: u64, total: u64| lock(&reported).push((sent, total));
            let cancel = AtomicBool::new(true);
            let mut seen = None;
            let uploaded = send_with(
                &upload,
                Some(&progress),
                &cancel,
                &mut |origin, bearer, content_type, link, image, progress, cancel| {
                    seen = Some((
                        (origin.to_string(), bearer.to_string()),
                        content_type.to_string(),
                        link.password.map(str::to_string),
                        std::fs::read(image).unwrap(),
                        cancel.load(Ordering::Acquire),
                    ));
                    progress.expect("the progress callback is passed on")(13, 26);
                    replied(201, receipt(ORIGIN, &id, &id))
                },
                &mut || None,
            )
            .expect("share link");

            assert_eq!(uploaded.url, format!("{ORIGIN}/i/{id}"));
            let (target, type_name, password, body, cancelled) =
                seen.expect("the request was made");
            assert_eq!(
                target,
                (ORIGIN.to_string(), upload.credentials.upload_token.clone())
            );
            assert_eq!(type_name, expected_type);
            assert_eq!(password.as_deref(), Some("correct horse battery"));
            assert_eq!(
                body, b"encoded image",
                "the screenshot is sent from its file"
            );
            assert!(cancelled, "the card's cancel flag reaches the request");
            assert_eq!(*lock(&reported), [(13, 26)]);
        }
    }

    #[test]
    fn send_reports_network_failures_unchanged() {
        let dir = TempDir::new("upload_offline");
        let upload = prepared(&dir, SaveFormat::Png, None, b"image");
        // Only an image that was sent in full can be online without a link.
        for delivered in [false, true] {
            let failure = send_plainly(&upload, &mut |_, _, _, link, _, progress, _| {
                assert_eq!(link.password, None, "no image password configured");
                assert_eq!(link.expires_in, None, "nor an expiry");
                assert!(progress.is_none());
                Err(Failure {
                    message: "offline".to_string(),
                    delivered,
                    ..Failure::default()
                })
            })
            .unwrap_err();
            assert_eq!(
                failure,
                SendFailure {
                    reason: "offline".to_string(),
                    maybe_stored: delivered,
                }
            );
        }
    }

    #[test]
    fn send_explains_rejections() {
        let _sandbox = Sandbox::new("upload_rejected");
        let dir = TempDir::new("upload_rejected_file");
        let upload = prepared(&dir, SaveFormat::Png, None, &vec![0; 1_500_000]);
        let answered = |status: u32, body: &[u8]| {
            send_plainly(&upload, &mut |_, _, _, _, _, _, _| replied(status, body)).unwrap_err()
        };
        let rejected = |status: u32, body: &[u8]| {
            let failure = answered(status, body);
            assert!(!failure.maybe_stored, "a refused image is not online");
            failure.reason
        };
        assert!(rejected(401, b"{}").contains("no longer matches your Worker"));
        let too_large = rejected(413, b"");
        assert!(
            too_large.contains("(1.5 MB)"),
            "the size of the capture is reported: {too_large}"
        );
        assert_eq!(
            rejected(403, br#"{"error":"Forbidden here"}"#),
            "Forbidden here"
        );
        assert!(rejected(507, b"{}").contains("storage is full"));
        // Any other server error can come after the image was stored.
        for status in [500, 502, 503, 504, 522] {
            let failure = answered(status, b"");
            assert!(failure.maybe_stored, "{status}");
            assert!(failure.reason.contains("temporarily unavailable"));
        }
    }

    #[test]
    fn a_429_without_an_end_is_explained_by_the_version_of_the_worker() {
        let _sandbox = Sandbox::new("upload_limit_cause");
        let dir = TempDir::new("upload_limit_cause_file");
        let upload = prepared(&dir, SaveFormat::Png, None, b"image");
        let refused = |version: Option<u64>| {
            let failure = send_with(
                &upload,
                None,
                &AtomicBool::new(false),
                &mut |_, _, _, _, _, _, _| {
                    replied(429, br#"{"error":"Upload limit reached."}"#.as_slice())
                },
                &mut || version,
            )
            .unwrap_err();
            assert!(!failure.maybe_stored);
            failure.reason
        };
        for unclear in [refused(None), refused(Some(3))] {
            assert!(unclear.contains("upload limit is reached"), "{unclear}");
            assert!(unclear.contains("storage is full"), "{unclear}");
        }
        let storage = refused(Some(4));
        assert!(!storage.contains("upload limit"), "{storage}");
        assert!(storage.contains("storage is full"), "{storage}");
    }

    #[test]
    fn send_accepts_only_this_installations_links() {
        let dir = TempDir::new("upload_receipt");
        let upload = prepared(&dir, SaveFormat::Png, None, b"image");
        let answer = |body: Vec<u8>| {
            let failure = send_plainly(&upload, &mut |_, _, _, _, _, _, _| {
                replied(201, body.clone())
            })
            .unwrap_err();
            assert!(failure.maybe_stored, "the Worker did accept the image");
            failure.reason
        };
        let id = "B2".repeat(16);
        assert_eq!(
            answer(b"not json".to_vec()),
            crate::i18n::t("Cloudflare returned an invalid upload response.")
        );
        let foreign =
            crate::i18n::t("Cloudflare returned a link that does not belong to this installation.");
        assert_eq!(
            answer(receipt("https://evil.example.com", &id, &id)),
            foreign,
            "another origin"
        );
        assert_eq!(
            answer(receipt(ORIGIN, &id, &"C3".repeat(16))),
            foreign,
            "the link must name the id of the receipt"
        );
    }

    #[test]
    fn the_receipt_tells_near_limits_and_whether_the_worker_code_is_older() {
        let dir = TempDir::new("upload_receipt_state");
        let upload = prepared(&dir, SaveFormat::Png, None, b"image");
        let id = "C4".repeat(16);
        let url = format!("{ORIGIN}/i/{id}");
        let answer = |extra: &str| {
            let body = format!(r#"{{"id":"{id}","url":"{url}"{extra}}}"#).into_bytes();
            send_plainly(&upload, &mut |_, _, _, _, _, _, _| {
                replied(201, body.clone())
            })
            .expect("a stored image")
        };
        let expected = |storage: bool, worker_update: bool| Uploaded {
            url: url.clone(),
            expiry: None,
            warning: LimitWarning {
                storage,
                ..LimitWarning::default()
            },
            worker_update,
        };
        assert_eq!(answer(""), expected(false, true), "a Worker before 6");
        let quiet = r#""warning":{"uploads":false,"views":false,"storage":false}"#;
        let near = r#""warning":{"uploads":false,"views":false,"storage":true}"#;
        assert_eq!(
            answer(&format!(r#","version":{WORKER_VERSION},{near}"#)),
            expected(true, false)
        );
        let newer = WORKER_VERSION + 1;
        assert_eq!(
            answer(&format!(r#","version":{newer},{quiet},"later":1"#)),
            expected(false, false),
            "a Worker that a newer app installed"
        );
    }

    /// What the user chose in the dialog for one upload.
    fn chosen(password: Option<&str>, expires_in: Option<u64>) -> options::ShareOptions {
        options::ShareOptions {
            password: password.map(str::to_string),
            expires_in,
        }
    }

    #[test]
    fn a_retried_upload_keeps_the_password_and_the_expiry_that_were_chosen_for_it() {
        const USUAL: &str = "the usual password";
        const OWN: &str = "correct horse battery";
        let dir = TempDir::new("upload_options");
        let sent = |password: Option<&str>, expires_in: Option<u64>| {
            let usual = prepared(&dir, SaveFormat::Png, Some(USUAL), b"image");
            let upload = usual.with_options(chosen(password, expires_in));
            let mut terms = Vec::new();
            for _ in 0..2 {
                // The card starts every attempt with a clone.
                let attempt = upload.clone();
                let failure = send_plainly(&attempt, &mut |_, _, _, link, _, _, _| {
                    terms.push((link.password.map(str::to_string), link.expires_in));
                    replied(503, "{}")
                })
                .unwrap_err();
                assert!(!failure.reason.contains(OWN), "{}", failure.reason);
            }
            terms
        };
        let own = (Some(OWN.to_string()), Some(3600));
        assert_eq!(sent(Some(OWN), Some(3600)), [own.clone(), own]);
        let usual = (Some(USUAL.to_string()), None);
        assert_eq!(
            sent(None, None),
            [usual.clone(), usual],
            "an empty password means the usual one"
        );
    }

    #[test]
    fn the_password_of_one_upload_is_stored_nowhere() {
        const OWN: &str = "correct horse battery";
        let sandbox = Sandbox::new("upload_options_stored");
        cloudflare_setup::save_credentials(&credentials(None)).expect("store the keys");
        let settings = connected(SaveFormat::Png);
        settings
            .save_to_path(&sandbox.settings_file())
            .expect("save the settings");
        let upload = prepare(&pixels(8, 6), 8, 6, &Rect::new(0, 0, 8, 6), &settings)
            .expect("prepare")
            .with_options(chosen(Some(OWN), None));
        assert_eq!(upload.card(), card::Card::new(true, false));
        send_plainly(&upload, &mut |_, _, _, _, _, _, _| replied(500, "")).unwrap_err();
        let stored = cloudflare_setup::load_credentials(ORIGIN).expect("the keys");
        assert_eq!(stored.share_password, None, "the next upload has none");
        let settings = std::fs::read_to_string(sandbox.settings_file()).expect("settings");
        assert!(!settings.contains(OWN));
    }

    #[test]
    fn another_attempt_after_a_repair_uses_the_new_keys_and_keeps_the_options() {
        const OWN: &str = "correct horse battery";
        let _sandbox = Sandbox::new("upload_renewed_keys");
        let dir = TempDir::new("upload_renewed_keys_image");
        let mut upload = prepared(&dir, SaveFormat::Png, None, b"image")
            .with_options(chosen(Some(OWN), Some(3600)));
        let sent = |upload: &Prepared| {
            let mut seen = None;
            send_plainly(upload, &mut |_, bearer, _, link, _, _, _| {
                let password = link.password.map(str::to_string);
                seen = Some((bearer.to_string(), password, link.expires_in));
                replied(401, "{}")
            })
            .unwrap_err();
            seen.expect("a request")
        };
        let first = sent(&upload);
        upload.renew_keys();
        assert_eq!(sent(&upload), first, "no other keys are stored");

        let repaired = credentials(Some("the usual password"));
        assert_ne!(repaired.upload_token, first.0);
        cloudflare_setup::save_credentials(&repaired).expect("store the keys");
        upload.renew_keys();
        assert_eq!(
            sent(&upload),
            (repaired.upload_token, Some(OWN.to_string()), Some(3600))
        );
    }

    #[test]
    fn the_receipt_tells_whether_the_worker_took_the_expiry() {
        let dir = TempDir::new("upload_expiry");
        let id = "E5".repeat(16);
        let url = format!("{ORIGIN}/i/{id}");
        let expiry = |expires_in: Option<u64>, extra: &str| {
            let upload = prepared(&dir, SaveFormat::Png, None, b"image")
                .with_options(chosen(None, expires_in));
            let body = format!(r#"{{"id":"{id}","url":"{url}"{extra}}}"#).into_bytes();
            send_plainly(&upload, &mut |_, _, _, _, _, _, _| {
                replied(201, body.clone())
            })
            .expect("a stored image")
            .expiry
        };
        let taken = r#","version":7,"expires_at":1800000000"#;
        assert_eq!(expiry(Some(3600), taken), Some(Expiry::At(1_800_000_000)));
        // An older Worker stores the image without a word about the header it does not know.
        let old = r#","version":6"#;
        assert_eq!(expiry(Some(3600), old), Some(Expiry::Ignored));
        for answer in [taken, old] {
            assert_eq!(expiry(None, answer), None, "nothing was chosen");
        }
    }

    #[test]
    fn deleting_asks_the_admin_api_for_the_uploaded_image() {
        let _sandbox = Sandbox::new("upload_delete");
        let dir = TempDir::new("upload_delete_file");
        let upload = prepared(&dir, SaveFormat::Png, None, b"image");
        let id = "D4".repeat(16);
        let url = format!("{ORIGIN}/i/{id}");
        let mut asked = Vec::new();
        let mut delete = |status: u32, body: &[u8]| {
            delete_with(
                &upload,
                &url,
                &mut |origin, path, method, bearer, content_type, password, _, _| {
                    assert_eq!((content_type, password), (None, None));
                    asked.push([origin, path, method, bearer].map(str::to_string));
                    Ok((status, body.to_vec()))
                },
            )
        };
        assert_eq!(delete(200, br#"{"deleted":true}"#), Ok(()));
        assert_eq!(
            delete(404, br#"{"error":"Image not found."}"#),
            Ok(()),
            "an image that is already gone needs no deletion"
        );
        let refused = delete(401, b"{}").unwrap_err();
        assert!(refused.contains("Repair connection"), "{refused}");
        let expected = [
            ORIGIN,
            &format!("/api/images/{id}"),
            "DELETE",
            &upload.credentials.admin_token,
        ]
        .map(str::to_string);
        assert_eq!(asked, vec![expected; 3]);

        assert_eq!(
            delete_with(&upload, &url, &mut |_, _, _, _, _, _, _, _| {
                Err("offline".to_string())
            }),
            Err("offline".to_string())
        );
    }

    #[test]
    fn the_last_link_is_offered_until_its_image_is_deleted() {
        let _last_link = lock(&LAST_LINK_LOCK);
        let (first, second) = (format!("{ORIGIN}/i/1"), format!("{ORIGIN}/i/2"));
        remember_link(&first);
        remember_link(&second);
        assert_eq!(last_link().as_deref(), Some(second.as_str()));
        forget_link(&first);
        assert_eq!(
            last_link().as_deref(),
            Some(second.as_str()),
            "deleting an older image leaves the last link alone"
        );
        forget_link(&second);
        assert_eq!(last_link(), None);

        let shared = format!("{ORIGIN}/i/{}", "a".repeat(32));
        remember_link(&shared);
        forget_links_of("https://other.example.workers.dev");
        assert_eq!(last_link().as_deref(), Some(shared.as_str()));
        forget_links_of(ORIGIN);
        assert_eq!(last_link(), None, "its Worker is gone");
    }
}
