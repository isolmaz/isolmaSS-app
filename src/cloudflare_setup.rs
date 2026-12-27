//! Per-installation Cloudflare connection. Upload credentials never enter settings.json.
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HLOCAL, LocalFree};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB,
    CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::{PCWSTR, w};

/// The longest answer that is read. The longest one the app asks for is the list of all Workers
/// in an account, which can be a few hundred.
const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
const CREDENTIAL_FILE: &str = "cloud-credentials.bin";
#[derive(Clone, Serialize, Deserialize)]
pub struct CloudCredentials {
    pub origin: String,
    pub upload_token: String,
    pub admin_token: String,
    pub share_password: Option<String>,
    /// Cloudflare account and script name, kept so the Worker can be updated.
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub worker_name: Option<String>,
}

pub fn valid_cloud_origin(origin: &str) -> bool {
    let Some(host) = origin.strip_prefix("https://") else {
        return false;
    };
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host.is_ascii()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && host.split('.').all(|part| {
            !part.is_empty() && part.len() <= 63 && !part.starts_with('-') && !part.ends_with('-')
        })
        && host == host.to_ascii_lowercase()
}

pub fn generate_token() -> Result<String, String> {
    let mut random = [0u8; 32];
    unsafe {
        BCryptGenRandom(
            BCRYPT_ALG_HANDLE::default(),
            &mut random,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    }
    .ok()
    .map_err(|error| crate::i18n::tf("Windows could not generate a secure key: {}", &[&error]))?;
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut token = String::with_capacity(43);
    for part in random.chunks(3) {
        let word = ((part[0] as usize) << 16)
            | ((part.get(1).copied().unwrap_or(0) as usize) << 8)
            | part.get(2).copied().unwrap_or(0) as usize;
        token.push(ALPHABET[(word >> 18) & 63] as char);
        token.push(ALPHABET[(word >> 12) & 63] as char);
        if part.len() > 1 {
            token.push(ALPHABET[(word >> 6) & 63] as char);
        }
        if part.len() > 2 {
            token.push(ALPHABET[word & 63] as char);
        }
    }
    Ok(token)
}

fn credential_path() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|root| root.join("isolmaSS").join(CREDENTIAL_FILE))
        .ok_or_else(|| {
            crate::i18n::t("%LOCALAPPDATA% is unavailable; the upload keys cannot be protected.")
                .to_string()
        })
}

fn valid_token(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Whether the Worker takes `password` for an image.
pub fn valid_image_password(password: &str) -> bool {
    password.chars().count() >= 12
        && password.len() <= 128
        && !password.chars().any(char::is_control)
}

struct ProtectedBlob(CRYPT_INTEGER_BLOB);
impl Drop for ProtectedBlob {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(self.0.pbData.cast()));
            }
        }
    }
}

fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr().cast_mut(),
    };
    let mut result = ProtectedBlob(CRYPT_INTEGER_BLOB::default());
    unsafe {
        CryptProtectData(
            &input,
            w!("isolmaSS Cloudflare credentials"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut result.0,
        )
    }
    .map_err(|error| {
        crate::i18n::tf(
            "Windows could not protect the Cloudflare keys: {}",
            &[&error],
        )
    })?;
    let len = result.0.cbData as usize;
    if result.0.pbData.is_null() || len > 65536 {
        return Err(crate::i18n::t("Windows returned an invalid protected key.").to_string());
    }
    Ok(unsafe { std::slice::from_raw_parts(result.0.pbData, len) }.to_vec())
}
fn unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr().cast_mut(),
    };
    let mut result = ProtectedBlob(CRYPT_INTEGER_BLOB::default());
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut result.0,
        )
    }
    .map_err(|error| {
        crate::i18n::tf(
            "The Cloudflare keys could not be opened for this Windows user: {}",
            &[&error],
        )
    })?;
    let len = result.0.cbData as usize;
    if result.0.pbData.is_null() || len > 65536 {
        return Err(crate::i18n::t("The protected Cloudflare keys are invalid.").to_string());
    }
    Ok(unsafe { std::slice::from_raw_parts(result.0.pbData, len) }.to_vec())
}

pub fn save_credentials(credentials: &CloudCredentials) -> Result<(), String> {
    if !valid_cloud_origin(&credentials.origin)
        || !valid_token(&credentials.upload_token)
        || !valid_token(&credentials.admin_token)
        || credentials.upload_token == credentials.admin_token
        || credentials
            .share_password
            .as_ref()
            .is_some_and(|password| !valid_image_password(password))
        || credentials
            .account_id
            .as_ref()
            .is_some_and(|id| id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        || credentials.worker_name.as_ref().is_some_and(|name| {
            name.is_empty()
                || name.len() > 63
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
    {
        return Err(
            crate::i18n::t("The Cloudflare address, keys or image password is invalid.")
                .to_string(),
        );
    }
    let plain = serde_json::to_vec(credentials).map_err(|error| error.to_string())?;
    write_protected(&credential_path()?, &plain)
}

fn write_protected(path: &Path, plain: &[u8]) -> Result<(), String> {
    let ciphertext = protect(plain)?;
    let parent = path
        .parent()
        .ok_or_else(|| crate::i18n::t("The key file has no folder.").to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| crate::i18n::tf("Could not create the key folder: {}", &[&error]))?;
    let temporary = parent.join(format!(
        ".cloud-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos()
    ));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| {
                crate::i18n::tf("Could not prepare the protected keys: {}", &[&error])
            })?;
        file.write_all(&ciphertext)
            .and_then(|()| file.sync_all())
            .map_err(|error| crate::i18n::tf("Could not save the protected keys: {}", &[&error]))?;
        drop(file);
        use std::os::windows::ffi::OsStrExt;
        let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|error| crate::i18n::tf("Could not activate the Cloudflare keys: {}", &[&error]))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// Stores the keys of a Worker that this computer was just paired with. Only the key file that
/// they replace holds the password for new uploads, so it is taken over from there, whichever
/// Worker that file belongs to. False: it could not be read, and new uploads have none.
pub fn save_pairing(credentials: &CloudCredentials) -> Result<bool, String> {
    let password = stored_password();
    let known = password.is_ok();
    save_credentials(&CloudCredentials {
        share_password: password.unwrap_or_default(),
        ..credentials.clone()
    })?;
    Ok(known)
}

/// The password for new uploads, `None` when the user has set none. An error means that there
/// is no key file, or that it cannot be read.
pub fn stored_password() -> Result<Option<String>, String> {
    let password = read_key_file()?.share_password;
    if password
        .as_deref()
        .is_some_and(|password| !valid_image_password(password))
    {
        return Err(crate::i18n::t("The protected key file is damaged.").to_string());
    }
    Ok(password)
}

pub fn load_credentials(origin: &str) -> Result<CloudCredentials, String> {
    let data = read_key_file()?;
    if data.origin != origin {
        return Err(crate::i18n::t(
            "The Cloudflare address changed. Connect this computer again before uploading.",
        )
        .to_string());
    }
    Ok(data)
}

fn read_key_file() -> Result<CloudCredentials, String> {
    let path = credential_path()?;
    let bytes = std::fs::read(path)
        .map_err(|error| crate::i18n::tf("Cloudflare setup is not complete: {}", &[&error]))?;
    if bytes.len() > 65536 || bytes.is_empty() {
        return Err(crate::i18n::t("The protected key file has an invalid size.").to_string());
    }
    let plain = unprotect(&bytes)?;
    serde_json::from_slice(&plain)
        .map_err(|_| crate::i18n::t("The protected key file is damaged.").to_string())
}

pub fn forget_credentials() -> Result<(), String> {
    remove_secret(credential_path()?)
}

fn remove_secret(path: PathBuf) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(crate::i18n::tf(
            "Could not delete the protected keys: {}",
            &[&error],
        )),
    }
}

/// A WinHTTP connection or request handle, used and closed only by the thread that opened
/// it. WinHTTP does not allow another thread to close a handle that a synchronous call is
/// using, so cancelling a request only sets a flag, which the sending thread checks between
/// its calls before it closes its own handle.
struct InternetHandle(*mut c_void);
impl Drop for InternetHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

#[derive(Clone, Copy)]
pub enum RequestBody<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

/// Receives `(bytes sent, total bytes)` while a file body is being written.
pub type UploadProgress<'a> = Option<&'a (dyn Fn(u64, u64) + Sync)>;

/// The largest body the app sends, which is also the highest per-image limit a Worker
/// accepts in its settings.
pub const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;

/// Where a request connects: a Cloudflare host over HTTPS, or the plain-HTTP loopback
/// server of the tests.
#[derive(Clone, Copy)]
struct Endpoint<'a> {
    host: &'a str,
    port: u16,
    flags: WINHTTP_OPEN_REQUEST_FLAGS,
}

impl<'a> Endpoint<'a> {
    fn https(host: &'a str) -> Self {
        Self {
            host,
            port: INTERNET_DEFAULT_HTTPS_PORT,
            flags: WINHTTP_FLAG_SECURE,
        }
    }
}

/// What an upload asks of its link; `None` leaves it as the Worker does by itself.
#[derive(Clone, Copy, Default)]
pub struct LinkTerms<'a> {
    pub password: Option<&'a str>,
    /// Seconds until the link ends.
    pub expires_in: Option<u64>,
}

/// One request, apart from the server it goes to.
#[derive(Clone, Copy)]
struct Request<'a> {
    path: &'a str,
    method: &'a str,
    bearer: Option<&'a str>,
    content_type: Option<&'a str>,
    link: LinkTerms<'a>,
    body: RequestBody<'a>,
    progress: UploadProgress<'a>,
    /// Set from another thread to stop the request before its body is out, and to end the
    /// attempts to repeat it.
    cancel: Option<&'a AtomicBool>,
}

impl Request<'_> {
    fn cancelled(&self) -> bool {
        self.cancel
            .is_some_and(|cancel| cancel.load(Ordering::Acquire))
    }

    /// Fails once the request was cancelled. This is not asked any more when the whole
    /// body is out: an image may be stored by then, and only the answer tells its link.
    fn check_cancelled(&self) -> Result<(), Failure> {
        if !self.cancelled() {
            return Ok(());
        }
        Err(match self.body {
            RequestBody::File(_) => crate::i18n::t("Upload cancelled"),
            RequestBody::Bytes(_) => crate::i18n::t("The Cloudflare operation was cancelled."),
        }
        .to_string()
        .into())
    }
}

/// The answer to a request.
#[derive(Debug)]
pub struct Answer {
    pub status: u32,
    pub body: Vec<u8>,
    /// The server said in how many seconds to try again (`Retry-After`).
    pub retry_after: bool,
    /// The server had the whole body of the request before it answered.
    pub complete: bool,
}

impl Answer {
    fn into_parts(self) -> (u32, Vec<u8>) {
        (self.status, self.body)
    }

    /// Whether the image of an upload that got this answer instead of a link may be online all
    /// the same. The Worker answers 507 without storing anything; any other server error can
    /// come from it, or from Cloudflare in front of it, after the image was stored.
    pub fn maybe_stored(&self) -> bool {
        self.complete && self.status != 507 && (500..=599).contains(&self.status)
    }
}

/// Performs one HTTPS request to exactly the configured Worker origin; redirects
/// and credential forwarding to other hosts are forbidden.
#[allow(clippy::too_many_arguments)]
pub fn api_request(
    origin: &str,
    path: &str,
    method: &str,
    bearer: &str,
    content_type: Option<&str>,
    password: Option<&str>,
    body: RequestBody<'_>,
    progress: UploadProgress<'_>,
) -> Result<(u32, Vec<u8>), String> {
    let request = Request {
        path,
        method,
        bearer: Some(bearer),
        content_type,
        link: LinkTerms {
            password,
            expires_in: None,
        },
        body,
        progress,
        cancel: None,
    };
    worker_request(origin, &request)
        .map(Answer::into_parts)
        .map_err(|failure| failure.message)
}

/// What the Worker of `credentials` says about itself; `None` while it does not answer.
/// Setting `cancel` ends the attempts to reach it.
pub fn worker_state(
    credentials: &CloudCredentials,
    cancel: &AtomicBool,
) -> Option<serde_json::Value> {
    let request = Request {
        path: "/api/setup",
        method: "POST",
        bearer: Some(&credentials.admin_token),
        content_type: None,
        link: LinkTerms::default(),
        body: RequestBody::Bytes(&[]),
        progress: None,
        cancel: Some(cancel),
    };
    let answer = worker_request(&credentials.origin, &request).ok()?;
    if answer.status != 200 {
        return None;
    }
    serde_json::from_slice(&answer.body).ok()
}

/// Sends an image file to the Worker's upload endpoint, with the checks of
/// [`api_request`]. Setting `cancel` stops it while the image is still being sent.
pub fn upload_request(
    origin: &str,
    bearer: &str,
    content_type: &str,
    link: LinkTerms<'_>,
    image: &Path,
    progress: UploadProgress<'_>,
    cancel: &AtomicBool,
) -> Result<Answer, Failure> {
    let request = Request {
        path: "/api/upload",
        method: "POST",
        bearer: Some(bearer),
        content_type: Some(content_type),
        link,
        body: RequestBody::File(image),
        progress,
        cancel: Some(cancel),
    };
    worker_request(origin, &request)
}

fn worker_request(origin: &str, request: &Request<'_>) -> Result<Answer, Failure> {
    if !valid_cloud_origin(origin)
        || !request.path.starts_with("/api/")
        || request.path.contains("..")
        || request.path.contains(['#', '\\', '\r', '\n'])
        || !matches!(request.method, "GET" | "POST" | "PUT" | "DELETE")
        || !request.bearer.is_some_and(valid_token)
    {
        return Err(
            crate::i18n::t("The Cloudflare request has an invalid address or key.")
                .to_string()
                .into(),
        );
    }
    https_request(Endpoint::https(&origin[8..]), request)
}

/// Names of the Workers the app creates start with this.
pub const WORKER_PREFIX: &str = "isolmass-share-";

/// Whether `name` has the form of the names the app gives its Workers.
pub fn is_app_worker(name: &str) -> bool {
    name.len() <= 63
        && name.strip_prefix(WORKER_PREFIX).is_some_and(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// Whether the app may call `path` at a Cloudflare host: the OAuth token endpoints, the
/// management API and, as the only deletion, a single Worker with a name the app gives,
/// together with its storage.
fn allowed_control_target(host: &str, path: &str, method: &str) -> bool {
    if path.contains(['#', '\\', '\r', '\n']) || path.contains("..") {
        return false;
    }
    match (host, method) {
        ("dash.cloudflare.com", "POST") => matches!(path, "/oauth2/token" | "/oauth2/revoke"),
        ("api.cloudflare.com", "GET" | "POST" | "PUT") => path.starts_with("/client/v4/"),
        ("api.cloudflare.com", "DELETE") => path
            .strip_prefix("/client/v4/accounts/")
            .and_then(|rest| rest.strip_suffix("?force=true"))
            .and_then(|rest| rest.split_once("/workers/scripts/"))
            .is_some_and(|(account, worker)| alphanumeric(account) && is_app_worker(worker)),
        _ => false,
    }
}

fn alphanumeric(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Fixed Cloudflare OAuth and management hosts; never send an OAuth bearer to
/// the user-configured screenshot origin or follow a redirect to another host.
/// Setting `cancel` stops the request before it is out and ends the attempts to repeat it.
pub fn control_request(
    host: &str,
    path: &str,
    method: &str,
    bearer: Option<&str>,
    content_type: Option<&str>,
    body: RequestBody<'_>,
    cancel: Option<&AtomicBool>,
) -> Result<(u32, Vec<u8>), Failure> {
    if !allowed_control_target(host, path, method)
        || bearer.is_some_and(|value| {
            value.is_empty()
                || value.len() > 4096
                || !value.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'+' | b'/' | b'=')
                })
        })
    {
        return Err(
            crate::i18n::t("Invalid Cloudflare API target or access token.")
                .to_string()
                .into(),
        );
    }
    let request = Request {
        path,
        method,
        bearer,
        content_type,
        link: LinkTerms::default(),
        body,
        progress: None,
        cancel,
    };
    https_request(Endpoint::https(host), &request).map(Answer::into_parts)
}

/// Why a request got no answer.
#[derive(Debug, Default)]
pub struct Failure {
    pub message: String,
    /// A transport failure where repeating the request cannot duplicate its effect.
    pub retryable: bool,
    /// The host name could not be resolved.
    pub unresolved: bool,
    /// The connection broke while the body was being written: the server never had all
    /// of it, but may have refused it.
    pub cut_off: bool,
    /// The whole body was sent, so the request may have taken effect.
    pub delivered: bool,
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            ..Self::default()
        }
    }
}
impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.message
    }
}

const NAME_NOT_RESOLVED: u32 = 12007;

fn unresolved(error: &windows::core::Error) -> bool {
    error.code() == windows::core::HRESULT::from_win32(NAME_NOT_RESOLVED)
}

/// Network hiccups (Wi-Fi roaming, VPN reconnects, a slow DNS answer) are
/// common on laptops; such failures are retried a few times before surfacing.
fn transient(error: &windows::core::Error) -> bool {
    const TIMEOUT: u32 = 12002;
    const CANNOT_CONNECT: u32 = 12029;
    const CONNECTION_ERROR: u32 = 12030;
    const INVALID_SERVER_RESPONSE: u32 = 12152;
    [
        TIMEOUT,
        NAME_NOT_RESOLVED,
        CANNOT_CONNECT,
        CONNECTION_ERROR,
        INVALID_SERVER_RESPONSE,
    ]
    .iter()
    .any(|&code| error.code() == windows::core::HRESULT::from_win32(code))
}

fn https_request(endpoint: Endpoint<'_>, request: &Request<'_>) -> Result<Answer, Failure> {
    const ATTEMPTS: u32 = 4;
    let mut attempt = 1;
    loop {
        match https_attempt(endpoint, request) {
            Ok(response) => return Ok(response),
            Err(failure) if failure.retryable && attempt < ATTEMPTS && !request.cancelled() => {
                crate::diagnostics::record(
                    "cloudflare network",
                    &format!("attempt {attempt} failed, retrying: {}", failure.message),
                );
                if failure.unresolved {
                    // A DNS server failure (e.g. an unreachable IPv6 resolver)
                    // is cached by Windows; drop that entry so the retry asks again.
                    flush_dns_entry(endpoint.host);
                }
                std::thread::sleep(std::time::Duration::from_millis(400 * attempt as u64));
                attempt += 1;
            }
            Err(failure) if failure.unresolved => {
                return Err(Failure {
                    message: crate::i18n::tf(
                        "{} Your computer could not resolve {}. Try again in a few seconds; if it persists, check the DNS servers of your network adapter (especially unreachable IPv6 DNS addresses).",
                        &[&failure.message, &endpoint.host],
                    ),
                    ..failure
                });
            }
            Err(failure) if failure.cut_off => {
                return refusal(endpoint, request).ok_or(failure);
            }
            Err(failure) => return Err(failure),
        }
    }
}

/// Asks once more, without the image, why an upload was cut off. A server that refuses an
/// upload may answer and close the connection while the image is still being sent, and
/// Windows drops an answer that was not read before the connection was reset. The Worker
/// checks the key and the daily limit before the image and never stores an empty body, so
/// this can only repeat a refusal; `None` when there is none.
fn refusal(endpoint: Endpoint<'_>, request: &Request<'_>) -> Option<Answer> {
    if !matches!(request.body, RequestBody::File(_)) {
        return None;
    }
    let question = Request {
        body: RequestBody::Bytes(&[]),
        progress: None,
        ..*request
    };
    https_attempt(endpoint, &question)
        .ok()
        .filter(|answer| !matches!(answer.status, 200..=299 | 400))
        .map(|answer| Answer {
            complete: false,
            ..answer
        })
}

/// Removes one host from the Windows DNS client cache, including a cached
/// failure. `DnsFlushResolverCacheEntry_W` is exported by dnsapi.dll on every
/// supported Windows version but is not in the SDK headers, so it is bound at
/// run time; if it is missing the retry simply waits for the cache instead.
fn flush_dns_entry(host: &str) {
    use std::sync::LazyLock;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    type Flush = unsafe extern "system" fn(PCWSTR) -> i32;
    static FLUSH: LazyLock<Option<Flush>> = LazyLock::new(|| unsafe {
        let module = LoadLibraryExW(w!("dnsapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(module, windows::core::s!("DnsFlushResolverCacheEntry_W"))
            .map(|function| std::mem::transmute::<_, Flush>(function))
    });
    if let Some(flush) = *FLUSH {
        let name = wide(host);
        unsafe {
            flush(PCWSTR(name.as_ptr()));
        }
    }
}

/// One WinHTTP session for the process: proxy discovery runs once and
/// keep-alive connections to the Worker and the Cloudflare API are reused,
/// which makes repeated uploads noticeably faster. WinHTTP sessions are
/// thread-safe.
fn session() -> Result<*mut c_void, String> {
    use std::sync::OnceLock;
    static SESSION: OnceLock<usize> = OnceLock::new();
    if let Some(&handle) = SESSION.get() {
        return Ok(handle as *mut c_void);
    }
    let agent = wide(&format!("isolmaSS/{}", env!("CARGO_PKG_VERSION")));
    let handle = unsafe {
        WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if handle.is_null() {
        return Err(crate::i18n::tf(
            "Could not start WinHTTP: {}",
            &[&windows::core::Error::from_win32()],
        ));
    }
    // Resolve, connect, send and receive limits; uploads over slow uplinks and
    // Worker cold starts need more headroom than a JSON API call.
    if let Err(error) = unsafe { WinHttpSetTimeouts(handle, 10_000, 10_000, 30_000, 30_000) } {
        unsafe {
            let _ = WinHttpCloseHandle(handle);
        }
        return Err(crate::i18n::tf(
            "Could not set Cloudflare request timeouts: {}",
            &[&error],
        ));
    }
    match SESSION.set(handle as usize) {
        Ok(()) => Ok(handle),
        // Another thread won the race; keep its session and close ours.
        Err(_) => {
            unsafe {
                let _ = WinHttpCloseHandle(handle);
            }
            Ok(*SESSION.get().expect("session was just set") as *mut c_void)
        }
    }
}

fn https_attempt(endpoint: Endpoint<'_>, request: &Request<'_>) -> Result<Answer, Failure> {
    request.check_cancelled()?;
    let mut file;
    let mut bytes;
    let (source, size) = match request.body {
        RequestBody::File(path) => {
            file = std::fs::File::open(path).map_err(|error| {
                crate::i18n::tf("Could not read the screenshot file: {}", &[&error])
            })?;
            let size = file
                .metadata()
                .map_err(|error| {
                    crate::i18n::tf("Could not read the screenshot size: {}", &[&error])
                })?
                .len();
            (&mut file as &mut dyn Read, size)
        }
        RequestBody::Bytes(content) => {
            bytes = content;
            (&mut bytes as &mut dyn Read, content.len() as u64)
        }
    };
    if size > MAX_UPLOAD_BYTES {
        return Err(match request.body {
            RequestBody::File(_) => too_large_message(size),
            RequestBody::Bytes(_) => {
                crate::i18n::t("The screenshot or setup request exceeds the allowed size.")
                    .to_string()
            }
        }
        .into());
    }
    let session = session()?;
    let host_wide = wide(endpoint.host);
    let connection = InternetHandle(unsafe {
        WinHttpConnect(session, PCWSTR(host_wide.as_ptr()), endpoint.port, 0)
    });
    if connection.0.is_null() {
        return Err(crate::i18n::tf(
            "Cannot reach the Cloudflare server: {}",
            &[&windows::core::Error::from_win32()],
        )
        .into());
    }
    let path_wide = wide(request.path);
    let method_wide = wide(request.method);
    let handle = InternetHandle(unsafe {
        WinHttpOpenRequest(
            connection.0,
            PCWSTR(method_wide.as_ptr()),
            PCWSTR(path_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            endpoint.flags,
        )
    });
    if handle.0.is_null() {
        return Err(crate::i18n::tf(
            "Could not create the Cloudflare request: {}",
            &[&windows::core::Error::from_win32()],
        )
        .into());
    }
    unsafe {
        WinHttpSetOption(
            Some(handle.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
    }
    .map_err(|error| crate::i18n::tf("Could not disable Cloudflare redirects: {}", &[&error]))?;
    let headers: Vec<u16> = request_headers(request)?.encode_utf16().collect();
    // Nothing has reached the application yet when the connection itself fails,
    // so this stage is safe to repeat for every method.
    unsafe { WinHttpSendRequest(handle.0, Some(&headers), None, 0, size as u32, 0) }.map_err(
        |error| Failure {
            retryable: transient(&error),
            unresolved: unresolved(&error),
            message: crate::i18n::tf(
                "Could not reach Cloudflare; check your internet connection: {}",
                &[&error],
            ),
            ..Failure::default()
        },
    )?;
    match write_body(&handle, request, source, size) {
        Ok(()) => read_answer(&handle, request).map_err(|failure| Failure {
            delivered: true,
            ..failure
        }),
        // An answer that is already there says more than the broken connection.
        Err(failure) if failure.cut_off => read_answer(&handle, request)
            .map(|answer| Answer {
                complete: false,
                ..answer
            })
            .map_err(|_| failure),
        Err(failure) => Err(failure),
    }
}

/// The header lines of `request`: the accepted answer, the bearer token, the content type
/// and the terms of the link.
fn request_headers(request: &Request<'_>) -> Result<String, String> {
    let mut headers = String::from("Accept: application/json\r\n");
    if let Some(bearer) = request.bearer {
        headers.push_str(&format!("Authorization: Bearer {bearer}\r\n"));
    }
    if let Some(content_type) = request.content_type {
        let multipart = content_type
            .strip_prefix("multipart/form-data; boundary=isolmass-")
            .is_some_and(|boundary| {
                (16..=64).contains(&boundary.len())
                    && boundary
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            });
        if !multipart
            && !matches!(
                content_type,
                "application/json"
                    | "application/x-www-form-urlencoded"
                    | "image/png"
                    | "image/jpeg"
            )
        {
            return Err(crate::i18n::t("Unsupported Cloudflare content type.").to_string());
        }
        headers.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    if let Some(seconds) = request.link.expires_in {
        headers.push_str(&format!("X-Image-Expires-In: {seconds}\r\n"));
    }
    if let Some(password) = request.link.password {
        if !valid_image_password(password) {
            return Err(crate::i18n::t("Invalid image password.").to_string());
        }
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut value = String::with_capacity((password.len() * 4).div_ceil(3));
        for part in password.as_bytes().chunks(3) {
            let word = ((part[0] as usize) << 16)
                | ((part.get(1).copied().unwrap_or(0) as usize) << 8)
                | part.get(2).copied().unwrap_or(0) as usize;
            value.push(ALPHABET[(word >> 18) & 63] as char);
            value.push(ALPHABET[(word >> 12) & 63] as char);
            if part.len() > 1 {
                value.push(ALPHABET[(word >> 6) & 63] as char);
            }
            if part.len() > 2 {
                value.push(ALPHABET[word & 63] as char);
            }
        }
        headers.push_str("X-Image-Password: ");
        headers.push_str(&value);
        headers.push_str("\r\n");
    }
    Ok(headers)
}

/// Writes the `size` bytes of `source`, the body of `request`, unless it is cancelled
/// before the last of them.
fn write_body(
    handle: &InternetHandle,
    request: &Request<'_>,
    source: &mut dyn Read,
    size: u64,
) -> Result<(), Failure> {
    let mut buffer = [0u8; 64 * 1024];
    let mut reporter = ProgressReporter::new(request.progress, size);
    let mut sent = 0u64;
    while sent < size {
        request.check_cancelled()?;
        let length = (size - sent).min(buffer.len() as u64) as usize;
        let piece = &mut buffer[..length];
        source.read_exact(piece).map_err(|error| {
            crate::i18n::tf("Could not read the screenshot file: {}", &[&error])
        })?;
        let mut written = 0;
        unsafe {
            WinHttpWriteData(
                handle.0,
                Some(piece.as_ptr().cast()),
                length as u32,
                &mut written,
            )
        }
        .map_err(|error| Failure {
            message: match request.body {
                RequestBody::File(_) => {
                    crate::i18n::tf("Could not send the screenshot: {}", &[&error])
                }
                RequestBody::Bytes(_) => {
                    crate::i18n::tf("Could not send data to Cloudflare: {}", &[&error])
                }
            },
            cut_off: true,
            ..Failure::default()
        })?;
        if written as usize != length {
            return Err(Failure {
                message: crate::i18n::t(
                    "The Cloudflare connection closed before the upload finished.",
                )
                .to_string(),
                cut_off: true,
                ..Failure::default()
            });
        }
        sent += length as u64;
        reporter.sent(sent);
    }
    Ok(())
}

/// A numeric value from the head of an answer, such as its status.
fn query_number(handle: &InternetHandle, query: u32) -> windows::core::Result<u32> {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            query | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut value as *mut u32).cast()),
            &mut size,
            &mut index,
        )
    }?;
    Ok(value)
}

/// Whether an answer names a time to try again. WinHTTP refuses to read `Retry-After` as a number,
/// and the header can also hold a date.
fn has_retry_after(handle: &InternetHandle) -> bool {
    let mut size = 0u32;
    let mut index = 0u32;
    let result = unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_CUSTOM,
            w!("Retry-After"),
            None,
            &mut size,
            &mut index,
        )
    };
    // Without a buffer, a header that is there is reported as one that does not fit.
    result.is_err_and(|error| error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult())
}

/// Waits for the answer to a request that was sent in full.
fn read_answer(handle: &InternetHandle, request: &Request<'_>) -> Result<Answer, Failure> {
    // A request that was delivered may already have taken effect; only reads
    // are repeated after a lost response.
    unsafe { WinHttpReceiveResponse(handle.0, std::ptr::null_mut()) }.map_err(|error| Failure {
        retryable: request.method == "GET" && transient(&error),
        message: crate::i18n::tf("Cloudflare did not respond: {}", &[&error]),
        ..Failure::default()
    })?;
    let status = query_number(handle, WINHTTP_QUERY_STATUS_CODE).map_err(|error| {
        crate::i18n::tf("Could not read the Cloudflare status code: {}", &[&error])
    })?;
    let retry_after = has_retry_after(handle);
    let mut buffer = [0u8; 64 * 1024];
    let mut data = Vec::new();
    loop {
        let mut available = 0u32;
        unsafe { WinHttpQueryDataAvailable(handle.0, &mut available) }.map_err(|error| {
            crate::i18n::tf("Could not read the Cloudflare response: {}", &[&error])
        })?;
        if available == 0 {
            break;
        }
        if data.len().saturating_add(available as usize) > MAX_ANSWER_BYTES {
            return Err(
                crate::i18n::t("The Cloudflare response exceeds the safe size limit.")
                    .to_string()
                    .into(),
            );
        }
        let mut remaining = available as usize;
        while remaining > 0 {
            let mut count = 0u32;
            let limit = remaining.min(buffer.len());
            unsafe {
                WinHttpReadData(
                    handle.0,
                    buffer.as_mut_ptr().cast(),
                    limit as u32,
                    &mut count,
                )
            }
            .map_err(|error| crate::i18n::tf("Could not read Cloudflare data: {}", &[&error]))?;
            if count == 0 {
                return Err(crate::i18n::t("The Cloudflare response ended early.")
                    .to_string()
                    .into());
            }
            data.extend_from_slice(&buffer[..count as usize]);
            remaining -= count as usize;
        }
    }
    // The text of an error is shown and logged.
    let password = request.link.password.filter(|_| status >= 400);
    if request.bearer.into_iter().chain(password).any(|value| {
        data.windows(value.len())
            .any(|part| part == value.as_bytes())
    }) {
        return Err(crate::i18n::t(
            "The Cloudflare response contained key material and was ignored.",
        )
        .to_string()
        .into());
    }
    Ok(Answer {
        status,
        body: data,
        retry_after,
        complete: true,
    })
}

/// Why the administrator API of the Worker gave no result.
#[derive(Debug)]
pub struct AdminFailure {
    pub message: String,
    /// This computer has no key that the Worker takes, so it has to be paired again.
    pub unpaired: bool,
}
impl From<String> for AdminFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            unpaired: false,
        }
    }
}
impl From<Failure> for AdminFailure {
    fn from(failure: Failure) -> Self {
        failure.message.into()
    }
}

/// The administrator request of `credentials` with the JSON `body`. `cancel` can stop only one
/// that reads: a change is what the user asked for, so closing the window does not undo it.
fn admin_request<'a>(
    credentials: &'a CloudCredentials,
    path: &'a str,
    method: &'a str,
    body: Option<&'a [u8]>,
    cancel: &'a AtomicBool,
) -> Request<'a> {
    Request {
        path,
        method,
        bearer: Some(&credentials.admin_token),
        content_type: body.map(|_| "application/json"),
        link: LinkTerms::default(),
        body: RequestBody::Bytes(body.unwrap_or_default()),
        progress: None,
        cancel: (method == "GET").then_some(cancel),
    }
}

/// Calls the administrator API of the Worker at `origin` and returns its JSON. Setting
/// `cancel` stops a request that reads before it is out and ends the attempts to repeat it.
pub fn admin_json(
    origin: &str,
    path: &str,
    method: &str,
    value: Option<&serde_json::Value>,
    cancel: &AtomicBool,
) -> Result<serde_json::Value, AdminFailure> {
    let credentials = load_credentials(origin).map_err(|message| AdminFailure {
        message,
        unpaired: true,
    })?;
    let encoded = value
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|error| error.to_string())?;
    let request = admin_request(&credentials, path, method, encoded.as_deref(), cancel);
    let (status, body) = worker_request(origin, &request)?.into_parts();
    admin_answer(status, &body)
}

fn admin_answer(status: u32, body: &[u8]) -> Result<serde_json::Value, AdminFailure> {
    if !(200..300).contains(&status) {
        return Err(AdminFailure {
            message: rejection(status, body),
            unpaired: status == 401,
        });
    }
    serde_json::from_slice(body).map_err(|_| {
        crate::i18n::tf("Cloudflare sent an invalid response (HTTP {}).", &[&status]).into()
    })
}

/// Hands the number of bytes written so far to the caller of a file upload, at
/// most about every 100 ms or percent of the body, and always for the last byte.
struct ProgressReporter<'a> {
    callback: UploadProgress<'a>,
    total: u64,
    reported: u64,
    last: std::time::Instant,
}

impl<'a> ProgressReporter<'a> {
    fn new(callback: UploadProgress<'a>, total: u64) -> Self {
        Self {
            callback,
            total,
            reported: 0,
            last: std::time::Instant::now(),
        }
    }

    fn sent(&mut self, sent: u64) {
        let Some(callback) = self.callback else {
            return;
        };
        if progress_due(sent, self.reported, self.total, self.last.elapsed()) {
            callback(sent, self.total);
            self.reported = sent;
            self.last = std::time::Instant::now();
        }
    }
}

fn progress_due(sent: u64, reported: u64, total: u64, elapsed: std::time::Duration) -> bool {
    sent >= total
        || elapsed >= std::time::Duration::from_millis(100)
        || (sent - reported) * 100 >= total
}

/// What a Worker's error response means for the user.
#[derive(Debug, PartialEq, Eq)]
pub enum WorkerFailure {
    /// The Worker no longer accepts this computer's key (401).
    Reconnect,
    /// The capture, of this many bytes, is over the Worker's per-image limit.
    TooLarge(u64),
    /// The daily upload limit is used up.
    DailyLimit,
    /// The Worker's storage is full (507).
    StorageFull,
    /// One of these two; the Worker does not say which.
    DailyLimitOrStorage,
    /// A server error, or an answer that is not the Worker's JSON.
    Unavailable,
    /// An error the app has no wording for: the server's own text.
    Other(String),
}

/// The text of the Worker's own JSON error, `None` when the answer is something else, such as
/// an error page of Cloudflare.
fn worker_error(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let text: String = value
        .get("error")?
        .as_str()?
        .chars()
        .filter(|character| !character.is_control())
        .take(240)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// The limits that have reached the warning level, as a Worker reports them with its
/// statistics and, from version 6, with every stored image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LimitWarning {
    pub uploads: bool,
    pub views: bool,
    pub storage: bool,
}

impl LimitWarning {
    /// One line that names those limits, `None` when there are none.
    pub fn text(self) -> Option<String> {
        let reached: Vec<&str> = [
            (self.uploads, crate::i18n::t("uploads")),
            (self.views, crate::i18n::t("views")),
            (self.storage, crate::i18n::t("storage")),
        ]
        .into_iter()
        .filter_map(|(reached, name)| reached.then_some(name))
        .collect();
        (!reached.is_empty())
            .then(|| crate::i18n::tf("Near or at a limit: {}", &[&reached.join(", ")]))
    }
}

/// Sorts a non-success answer. `upload_bytes` is the size of the capture when
/// the request was an upload; size and limit statuses only mean that there.
pub fn classify_worker_failure(
    status: u32,
    body: &[u8],
    upload_bytes: Option<u64>,
) -> WorkerFailure {
    let text = worker_error(body);
    let size_message = |text: &str| {
        let text = text.to_ascii_lowercase();
        ["exceeds", "too large", "size limit"]
            .iter()
            .any(|word| text.contains(word))
    };
    match (status, upload_bytes) {
        (401, _) => WorkerFailure::Reconnect,
        (507, _) => WorkerFailure::StorageFull,
        (413, Some(bytes)) => WorkerFailure::TooLarge(bytes),
        (400, Some(bytes)) if text.as_deref().is_some_and(size_message) => {
            WorkerFailure::TooLarge(bytes)
        }
        (429, Some(_)) => WorkerFailure::DailyLimit,
        (500..=599, _) => WorkerFailure::Unavailable,
        _ => text.map_or(WorkerFailure::Unavailable, WorkerFailure::Other),
    }
}

/// Sorts the refusal of an upload of `bytes`. Workers before version 6 answer 429 both to the
/// used-up daily limit and to storage at the level that stops uploads. From version 4 on only
/// the daily limit, which ends by itself, comes with `Retry-After`; before that neither does,
/// so such an answer is explained by the `version` of the Worker, which is asked only then.
fn classify_refused_upload(
    answer: &Answer,
    bytes: u64,
    version: impl FnOnce() -> Option<u64>,
) -> WorkerFailure {
    if answer.status != 429 || answer.retry_after || worker_error(&answer.body).is_none() {
        classify_worker_failure(answer.status, &answer.body, Some(bytes))
    } else if version() >= Some(4) {
        WorkerFailure::StorageFull
    } else {
        WorkerFailure::DailyLimitOrStorage
    }
}

/// The localized, actionable text for `failure`. `reset` formats the local time
/// at which the daily upload counter restarts; it is only called when needed.
pub fn worker_failure_message(failure: WorkerFailure, reset: impl FnOnce() -> String) -> String {
    match failure {
        WorkerFailure::Reconnect => crate::i18n::t(
            "This computer's key no longer matches your Worker. Choose Repair connection in Settings › Manage.",
        )
        .to_string(),
        WorkerFailure::TooLarge(bytes) => crate::i18n::tf(
            "This capture ({} MB) is larger than your Worker's per-image limit. Switch to JPEG in Settings › Copying and saving or raise the limit in Cloudflare › Limits.",
            &[&megabytes(bytes, decimal_separator())],
        ),
        WorkerFailure::DailyLimit => crate::i18n::tf(
            "Today's upload limit is reached. It resets at {}, or raise it in Cloudflare › Limits.",
            &[&reset()],
        ),
        WorkerFailure::StorageFull => crate::i18n::t(
            "Your Worker's storage is full. Delete images in Cloudflare › Images or shorten retention.",
        )
        .to_string(),
        WorkerFailure::DailyLimitOrStorage => crate::i18n::tf(
            "Today's upload limit is reached, or your Worker's storage is full. The limit resets at {}; raise it in Cloudflare › Limits, or delete images in Cloudflare › Images.",
            &[&reset()],
        ),
        WorkerFailure::Unavailable => {
            crate::i18n::t("Cloudflare is temporarily unavailable. Try again in a minute.")
                .to_string()
        }
        WorkerFailure::Other(text) => text,
    }
}

/// The message for a non-success answer to anything but an upload; the status stays in the
/// diagnostics log because most answers are shown without it.
pub fn rejection(status: u32, body: &[u8]) -> String {
    record_status(status);
    worker_failure_message(
        classify_worker_failure(status, body, None),
        local_reset_time,
    )
}

/// [`rejection`] for an upload of `bytes`. `version` asks the Worker for its version.
pub fn upload_rejection(
    answer: &Answer,
    bytes: u64,
    version: impl FnOnce() -> Option<u64>,
) -> String {
    record_status(answer.status);
    worker_failure_message(
        classify_refused_upload(answer, bytes, version),
        local_reset_time,
    )
}

fn record_status(status: u32) {
    crate::diagnostics::record("cloudflare response", &format!("HTTP {status}"));
}

/// Why an image of `bytes` cannot go to any Worker: it is over [`MAX_UPLOAD_BYTES`], which
/// no Worker setting raises.
pub fn too_large_message(bytes: u64) -> String {
    crate::i18n::tf(
        "This capture is {} MB even as JPEG, and an upload can be at most {} MB. Select a smaller region, or choose JPEG as the format in Settings › Copying and saving and lower its quality there.",
        &[
            &megabytes(bytes, decimal_separator()),
            &(MAX_UPLOAD_BYTES / (1024 * 1024)),
        ],
    )
}

/// The decimal separator of the interface language.
pub fn decimal_separator() -> char {
    if crate::i18n::current() == crate::i18n::Language::Turkish {
        ','
    } else {
        '.'
    }
}

/// Rounded up to a tenth of a MiB, so a capture never reads as smaller than it is.
fn megabytes(bytes: u64, separator: char) -> String {
    let tenths = (bytes * 10).div_ceil(1024 * 1024).max(1);
    format!("{}{separator}{}", tenths / 10, tenths % 10)
}

/// The next 00:00 UTC after `now` (Unix seconds), when the Worker's daily counters restart.
fn next_utc_midnight(now: u64) -> u64 {
    (now / 86_400 + 1) * 86_400
}

/// The next daily reset as a local `HH:MM` clock time.
fn local_reset_time() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    local_clock_time(next_utc_midnight(now))
}

fn local_clock_time(unix_seconds: u64) -> String {
    match local_time(unix_seconds) {
        Some(local) => format!("{:02}:{:02}", local.wHour, local.wMinute),
        None => "00:00 UTC".to_string(),
    }
}

/// Local `DD.MM.YYYY HH:MM` (Turkish) or `YYYY-MM-DD HH:MM` for a Unix timestamp; empty for one
/// that Windows cannot tell.
pub fn local_date_time(unix_seconds: i64) -> String {
    let Some(local) = u64::try_from(unix_seconds).ok().and_then(local_time) else {
        return String::new();
    };
    let clock = format!("{:02}:{:02}", local.wHour, local.wMinute);
    let (year, month, day) = (local.wYear, local.wMonth, local.wDay);
    match crate::i18n::current() {
        crate::i18n::Language::Turkish => format!("{day:02}.{month:02}.{year:04} {clock}"),
        crate::i18n::Language::English => format!("{year:04}-{month:02}-{day:02} {clock}"),
    }
}

/// A Unix timestamp in the Windows time zone.
fn local_time(unix_seconds: u64) -> Option<windows::Win32::Foundation::SYSTEMTIME> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME counts 100 ns intervals since 1601-01-01.
    let ticks = unix_seconds
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut universal = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let converted = unsafe {
        FileTimeToSystemTime(&file_time, &mut universal).is_ok()
            && SystemTimeToTzSpecificLocalTime(None, &universal, &mut local).is_ok()
    };
    converted.then_some(local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn windows_protects_pairing_credentials() {
        let first = generate_token().expect("secure Windows random source");
        let second = generate_token().expect("secure Windows random source");
        assert_eq!(first.len(), 43);
        assert_eq!(second.len(), 43);
        assert_ne!(first, second);
        let plain = format!("pairing:{first}:{second}");
        let sealed = protect(plain.as_bytes()).expect("Windows DPAPI encryption");
        assert_ne!(sealed, plain.as_bytes());
        assert_eq!(
            unprotect(&sealed).expect("Windows DPAPI decryption"),
            plain.as_bytes()
        );
    }

    fn credentials() -> CloudCredentials {
        CloudCredentials {
            origin: "https://isolmass-share-abc.example.workers.dev".into(),
            upload_token: "u".repeat(43),
            admin_token: "a".repeat(43),
            share_password: Some("correct horse battery".into()),
            account_id: Some("0123456789abcdef0123456789abcdef".into()),
            worker_name: Some("isolmass-share-abc".into()),
        }
    }

    #[test]
    fn stored_keys_are_returned_only_for_the_address_they_belong_to() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_keys");
        let stored = credentials();
        assert!(load_credentials(&stored.origin).is_err(), "nothing stored");
        save_credentials(&stored).expect("store the keys");
        let loaded = load_credentials(&stored.origin).expect("load the keys");
        assert_eq!(loaded.upload_token, stored.upload_token);
        assert_eq!(loaded.admin_token, stored.admin_token);
        assert_eq!(loaded.share_password, stored.share_password);
        assert_eq!(loaded.account_id, stored.account_id);
        assert_eq!(loaded.worker_name, stored.worker_name);
        // An edited settings.json must not send the keys to another host.
        for other in [
            "https://isolmass-share-abd.example.workers.dev",
            "https://isolmass-share-abc.example.workers.dev.evil.example",
            "",
        ] {
            assert_eq!(
                load_credentials(other).err().as_deref(),
                Some(
                    "The Cloudflare address changed. Connect this computer again before uploading."
                ),
                "{other:?}"
            );
        }
        forget_credentials().expect("delete the keys");
        assert!(load_credentials(&stored.origin).is_err());
    }

    #[test]
    fn a_new_pairing_keeps_the_password_for_new_uploads_while_it_can_be_read() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_pairing");
        let paired = |worker: &str| CloudCredentials {
            origin: format!("https://{worker}.example.workers.dev"),
            upload_token: "n".repeat(43),
            share_password: None,
            worker_name: Some(worker.into()),
            ..credentials()
        };
        let password = |origin: &str| load_credentials(origin).expect("the keys").share_password;
        let own = paired("isolmass-share-abc");
        assert_eq!(save_pairing(&own), Ok(false), "nothing is stored");
        assert_eq!(password(&own.origin), None);
        assert_eq!(save_pairing(&own), Ok(true), "the user has set none");
        assert_eq!(password(&own.origin), None);

        save_credentials(&credentials()).expect("store a password");
        for worker in ["isolmass-share-abc", "isolmass-share-other"] {
            let next = paired(worker);
            assert_eq!(save_pairing(&next), Ok(true));
            assert_eq!(password(&next.origin), credentials().share_password);
            let stored = load_credentials(&next.origin).expect("the keys");
            assert_eq!(stored.upload_token, next.upload_token);
        }

        // Neither a damaged file nor a password that no Worker takes stops the pairing.
        let path = credential_path().expect("a path");
        std::fs::write(&path, b"damaged").expect("damage the key file");
        assert_eq!(save_pairing(&own), Ok(false));
        assert_eq!(password(&own.origin), None);
        let unusable = CloudCredentials {
            share_password: Some("short".into()),
            ..credentials()
        };
        let plain = serde_json::to_vec(&unusable).expect("JSON");
        write_protected(&path, &plain).expect("store the unusable password");
        assert_eq!(save_pairing(&own), Ok(false));
        assert_eq!(password(&own.origin), None);
    }

    #[test]
    fn keys_of_the_wrong_form_are_never_stored() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_keys_invalid");
        type Damage = fn(&mut CloudCredentials);
        let broken: [(&str, Damage); 14] = [
            ("plain HTTP", |c| c.origin = "http://a.example.com".into()),
            ("a path", |c| c.origin = "https://a.example.com/x".into()),
            ("a short upload key", |c| c.upload_token = "u".repeat(42)),
            ("a foreign character", |c| c.admin_token = "+".repeat(43)),
            ("one key for both", |c| {
                c.admin_token = c.upload_token.clone()
            }),
            ("a short password", |c| {
                c.share_password = Some("x".repeat(11))
            }),
            ("a password over 128 bytes", |c| {
                c.share_password = Some("ü".repeat(65))
            }),
            ("a control character", |c| {
                c.share_password = Some("correct horse\nbattery".into())
            }),
            ("a short account", |c| c.account_id = Some("abc".into())),
            ("an account that is not hexadecimal", |c| {
                c.account_id = Some("g".repeat(32))
            }),
            ("an empty Worker name", |c| {
                c.worker_name = Some(String::new())
            }),
            ("a long Worker name", |c| {
                c.worker_name = Some("a".repeat(64))
            }),
            ("capitals in the Worker name", |c| {
                c.worker_name = Some("Share".into())
            }),
            ("a path in the Worker name", |c| {
                c.worker_name = Some("a/b".into())
            }),
        ];
        for (name, damage) in broken {
            let mut damaged = credentials();
            damage(&mut damaged);
            assert!(save_credentials(&damaged).is_err(), "{name}");
            assert!(!credential_path().unwrap().exists(), "{name}");
        }
        // The shape an older version stored, and the limits themselves.
        let mut plain = credentials();
        plain.share_password = Some("ü".repeat(64));
        plain.account_id = None;
        plain.worker_name = None;
        save_credentials(&plain).expect("valid keys");
    }

    #[test]
    fn only_the_known_cloudflare_calls_are_allowed() {
        const OAUTH: &str = "dash.cloudflare.com";
        const API: &str = "api.cloudflare.com";
        for (host, path, method) in [
            (OAUTH, "/oauth2/token", "POST"),
            (OAUTH, "/oauth2/revoke", "POST"),
            (API, "/client/v4/memberships?page=1", "GET"),
            (API, "/client/v4/accounts/0a/workers/subdomain", "PUT"),
            (API, "/client/v4/accounts/0a/workers/scripts", "GET"),
            (
                API,
                "/client/v4/accounts/0a/workers/scripts/isolmass-share-abc123def456?force=true",
                "DELETE",
            ),
        ] {
            assert!(
                allowed_control_target(host, path, method),
                "{method} {path}"
            );
        }
        for (host, path, method) in [
            (OAUTH, "/oauth2/auth", "POST"),
            (OAUTH, "/oauth2/revoke", "GET"),
            (OAUTH, "/client/v4/memberships", "GET"),
            (API, "/oauth2/token", "POST"),
            ("share.example.com", "/client/v4/memberships", "GET"),
            (API, "/client/v4/../oauth2", "GET"),
            (API, "/client/v4/a\r\nHost: b", "GET"),
            (API, "/client/v4/memberships", "PATCH"),
            // Nothing but a single Worker of the app can be deleted.
            (API, "/client/v4/accounts/0a", "DELETE"),
            (
                API,
                "/client/v4/accounts/0a/workers/scripts/someones-web-shop?force=true",
                "DELETE",
            ),
            (
                API,
                "/client/v4/accounts/0a/workers/scripts/isolmass-share-?force=true",
                "DELETE",
            ),
            (
                API,
                "/client/v4/accounts/0a/workers/scripts/isolmass-share-abc/subdomain?force=true",
                "DELETE",
            ),
            (
                API,
                "/client/v4/accounts/0a/workers/scripts/isolmass-share-abc?force=true&x=1",
                "DELETE",
            ),
        ] {
            assert!(
                !allowed_control_target(host, path, method),
                "{method} {path}"
            );
        }
    }

    #[test]
    fn a_worker_of_the_app_is_told_by_its_whole_name() {
        assert!(is_app_worker("isolmass-share-abc123def456"));
        assert!(is_app_worker(&format!("{WORKER_PREFIX}{}", "a".repeat(48))));
        for name in [
            "isolmass-share",
            "isolmass-share-",
            "isolmass-share-Abc",
            "isolmass-share-a/b",
            "isolmass-share-a-b",
            "my-isolmass-share-abc",
            "web-shop",
            "",
            &format!("{WORKER_PREFIX}{}", "a".repeat(49)),
        ] {
            assert!(!is_app_worker(name), "{name:?}");
        }
    }

    #[test]
    fn only_keys_the_worker_refuses_ask_for_a_new_pairing() {
        let answer = |status, body: &str| admin_answer(status, body.as_bytes());
        assert_eq!(answer(200, r#"{"a":1}"#).expect("JSON")["a"], 1);
        assert!(!answer(200, "<html>").expect_err("no JSON").unpaired);
        let refused = answer(401, r#"{"error":"Administrator token required."}"#);
        assert!(refused.expect_err("refused").unpaired);
        for status in [400, 403, 404, 429, 500, 503] {
            let failure = answer(status, r#"{"error":"No."}"#).expect_err("an error");
            assert!(!failure.unpaired, "{status}");
        }
        let lost = AdminFailure::from(Failure::default());
        assert!(
            !lost.unpaired,
            "a lost connection says nothing about the keys"
        );
    }

    #[test]
    fn a_window_without_readable_keys_can_pair_again() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_unpaired");
        let failure = admin_json(
            &credentials().origin,
            "/api/stats",
            "GET",
            None,
            &AtomicBool::new(false),
        )
        .expect_err("nothing is stored");
        assert!(failure.unpaired, "{failure:?}");
    }

    #[test]
    fn a_429_without_an_end_names_both_causes_unless_the_worker_tells_them_apart() {
        const STOPPED: &str = r#"{"error":"Upload limit reached."}"#;
        let answer = |status: u32, body: &str, retry_after: bool| Answer {
            status,
            body: body.as_bytes().to_vec(),
            retry_after,
            complete: true,
        };
        let unexplained = answer(429, STOPPED, false);
        for (version, cause) in [
            (None, WorkerFailure::DailyLimitOrStorage),
            (Some(3), WorkerFailure::DailyLimitOrStorage),
            (Some(4), WorkerFailure::StorageFull),
            (Some(5), WorkerFailure::StorageFull),
        ] {
            assert_eq!(classify_refused_upload(&unexplained, 7, || version), cause);
        }
        let read = |answer: Answer| {
            classify_refused_upload(&answer, 7, || panic!("the answer tells the cause"))
        };
        assert_eq!(read(answer(429, STOPPED, true)), WorkerFailure::DailyLimit);
        assert_eq!(
            read(answer(507, STOPPED, false)),
            WorkerFailure::StorageFull
        );
        // Cloudflare's own page about the account's used-up requests, which also end at midnight.
        assert_eq!(
            read(answer(429, "<html>error code: 1027</html>", false)),
            WorkerFailure::DailyLimit
        );
    }

    #[test]
    fn closing_the_window_ends_a_read_but_never_a_change() {
        let changes = Arc::new(AtomicU64::new(0));
        let server = {
            let changes = changes.clone();
            Loopback::start(move |head, mut stream| {
                read_body(&mut stream, body_length(head));
                changes.fetch_add(1, Ordering::AcqRel);
                answer(&stream, 200, "{}");
            })
        };
        let credentials = credentials();
        let closed = AtomicBool::new(true);
        let send = |path: &str, method: &str, body: Option<&[u8]>| {
            server.send(&admin_request(&credentials, path, method, body, &closed))
        };
        send("/api/settings", "PUT", Some(b"{}")).expect("the limits are saved");
        send("/api/images/1", "DELETE", None).expect("the image is deleted");
        let failure = send("/api/stats", "GET", None).expect_err("nobody waits for it");
        assert_eq!(
            failure.message,
            crate::i18n::t("The Cloudflare operation was cancelled.")
        );
        assert_eq!(changes.load(Ordering::Acquire), 2);
    }

    #[test]
    fn a_reached_warning_level_is_named_in_one_line() {
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::English);
        let read = |json: &str| serde_json::from_str::<LimitWarning>(json).map(LimitWarning::text);
        let none = read(r#"{"uploads":false,"views":false,"storage":false}"#);
        let one = read(r#"{"uploads":true}"#);
        let all = read(r#"{"uploads":true,"views":true,"storage":true,"later":true}"#);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::System);
        assert_eq!(none.unwrap(), None);
        assert_eq!(one.unwrap().as_deref(), Some("Near or at a limit: uploads"));
        assert_eq!(
            all.unwrap().as_deref(),
            Some("Near or at a limit: uploads, views, storage")
        );
    }

    fn failure(status: u32, body: &str, upload_bytes: Option<u64>) -> WorkerFailure {
        classify_worker_failure(status, body.as_bytes(), upload_bytes)
    }

    #[test]
    fn worker_statuses_map_to_actionable_failures() {
        let sized = r#"{"error":"Image exceeds the configured size limit."}"#;
        assert_eq!(
            failure(401, r#"{"error":"Upload token required."}"#, Some(5)),
            WorkerFailure::Reconnect
        );
        assert_eq!(
            failure(401, r#"{"error":"Administrator token required."}"#, None),
            WorkerFailure::Reconnect
        );
        assert_eq!(failure(413, sized, Some(7)), WorkerFailure::TooLarge(7));
        assert_eq!(failure(400, sized, Some(7)), WorkerFailure::TooLarge(7));
        assert_eq!(
            failure(400, r#"{"error":"Invalid PNG image."}"#, Some(7)),
            WorkerFailure::Other("Invalid PNG image.".into())
        );
        assert_eq!(
            failure(429, r#"{"error":"Upload limit reached."}"#, Some(7)),
            WorkerFailure::DailyLimit
        );
        assert_eq!(
            failure(507, r#"{"error":"Free storage is full."}"#, Some(7)),
            WorkerFailure::StorageFull
        );
        assert_eq!(
            failure(
                503,
                r#"{"error":"Service temporarily unavailable."}"#,
                Some(7)
            ),
            WorkerFailure::Unavailable
        );
        assert_eq!(
            failure(502, "<html>Bad gateway</html>", Some(7)),
            WorkerFailure::Unavailable
        );
        assert_eq!(
            failure(404, "<html>Not found</html>", None),
            WorkerFailure::Unavailable
        );
        assert_eq!(failure(418, "{}", None), WorkerFailure::Unavailable);
    }

    #[test]
    fn size_and_limit_statuses_only_apply_to_uploads() {
        let sized = r#"{"error":"Request body is too large."}"#;
        assert_eq!(
            failure(413, sized, None),
            WorkerFailure::Other("Request body is too large.".into())
        );
        assert_eq!(
            failure(400, sized, None),
            WorkerFailure::Other("Request body is too large.".into())
        );
        assert_eq!(
            failure(429, r#"{"error":"Slow down."}"#, None),
            WorkerFailure::Other("Slow down.".into())
        );
    }

    #[test]
    fn server_text_loses_control_characters_and_is_capped() {
        let body = format!(r#"{{"error":"a\nb{}"}}"#, "x".repeat(300));
        let WorkerFailure::Other(text) = failure(418, &body, None) else {
            panic!("an unknown status keeps the server text");
        };
        assert!(text.starts_with("ab"));
        assert_eq!(text.chars().count(), 240);
    }

    #[test]
    fn messages_carry_the_capture_size_and_the_injected_reset_time() {
        let asked = std::cell::Cell::new(false);
        let _lock = crate::i18n::TEST_LANGUAGE_LOCK.lock().unwrap();
        crate::i18n::set_preference(crate::i18n::LanguagePreference::English);
        let limit = worker_failure_message(WorkerFailure::DailyLimit, || "03:00".to_string());
        let large = worker_failure_message(WorkerFailure::TooLarge(7_759_462), || {
            asked.set(true);
            String::new()
        });
        let reconnect = worker_failure_message(WorkerFailure::Reconnect, || {
            asked.set(true);
            String::new()
        });
        let other = worker_failure_message(WorkerFailure::Other("Nope.".into()), String::new);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::System);
        assert!(limit.contains("03:00"), "{limit}");
        assert!(large.contains("(7.4 MB)"), "{large}");
        assert!(reconnect.contains("Repair connection"), "{reconnect}");
        assert!(reconnect.contains("Settings › Manage"), "{reconnect}");
        assert_eq!(other, "Nope.");
        assert!(!asked.get(), "only the daily limit needs the reset time");
    }

    #[test]
    fn an_image_over_the_highest_limit_is_not_told_to_raise_it() {
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::English);
        let english = too_large_message(MAX_UPLOAD_BYTES + 1);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::Turkish);
        let turkish = too_large_message(MAX_UPLOAD_BYTES + 1);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::System);
        assert!(english.contains("10.1 MB"), "{english}");
        assert!(english.contains("at most 10 MB"), "{english}");
        assert!(!english.contains("Cloudflare › Limits"), "{english}");
        assert!(turkish.contains("10,1 MB"), "{turkish}");
    }

    /// A plain-HTTP server on the loopback interface that hands each connection, with the
    /// request head already read, to `serve`.
    struct Loopback {
        port: u16,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Loopback {
        fn start(serve: impl Fn(&str, TcpStream) + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let port = listener.local_addr().expect("local address").port();
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            let thread = std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
                    let mut head = Vec::new();
                    let mut byte = [0u8];
                    while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                        head.push(byte[0]);
                    }
                    serve(&String::from_utf8_lossy(&head), stream);
                }
            });
            Self {
                port,
                stop,
                thread: Some(thread),
            }
        }

        fn send(&self, request: &Request<'_>) -> Result<Answer, Failure> {
            let endpoint = Endpoint {
                host: "127.0.0.1",
                port: self.port,
                flags: WINHTTP_OPEN_REQUEST_FLAGS(0),
            };
            https_request(endpoint, request)
        }

        fn upload(
            &self,
            image: &Path,
            progress: UploadProgress<'_>,
            cancel: &AtomicBool,
        ) -> Result<Answer, Failure> {
            self.send(&Request {
                path: "/api/upload",
                method: "POST",
                bearer: None,
                content_type: Some("image/png"),
                link: LinkTerms::default(),
                body: RequestBody::File(image),
                progress,
                cancel: Some(cancel),
            })
        }

        /// A request that only reads.
        fn read(&self, cancel: &AtomicBool) -> Result<Answer, Failure> {
            self.send(&Request {
                path: "/api/stats",
                method: "GET",
                bearer: None,
                content_type: None,
                link: LinkTerms::default(),
                body: RequestBody::Bytes(&[]),
                progress: None,
                cancel: Some(cancel),
            })
        }
    }

    impl Drop for Loopback {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// The body length a request head announces; none counts as an empty body.
    fn body_length(head: &str) -> u64 {
        head.to_ascii_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Reads until `length` bytes of the body or the end of the connection have come and
    /// returns how many bytes that were.
    fn read_body(stream: &mut TcpStream, length: u64) -> u64 {
        let mut buffer = [0u8; 4096];
        let mut count = 0;
        while count < length {
            match stream.read(&mut buffer) {
                Ok(read) if read > 0 => count += read as u64,
                _ => break,
            }
        }
        count
    }

    fn answer(mut stream: &TcpStream, status: u16, body: &str) {
        let _ = write!(
            stream,
            "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }

    /// More than the socket buffers of both ends hold, so a server that stops reading
    /// leaves the upload unfinished.
    const LARGE_IMAGE: usize = 8 * 1024 * 1024;

    fn image_file(dir: &crate::settings::test_env::TempDir, bytes: usize) -> PathBuf {
        let path = dir.path().join("image.png");
        std::fs::write(&path, vec![7u8; bytes]).expect("write the image");
        path
    }

    #[test]
    fn a_refusal_sent_before_the_image_is_out_is_reported_instead_of_the_broken_connection() {
        const REFUSAL: &str = r#"{"error":"Upload limit reached."}"#;
        let dir = crate::settings::test_env::TempDir::new("cloud_refused");
        let image = image_file(&dir, LARGE_IMAGE);
        // Answers while the image is still coming and closes the connection on the rest.
        let server = Loopback::start(|head, mut stream| {
            read_body(&mut stream, body_length(head).min(1024));
            answer(&stream, 429, REFUSAL);
        });
        let refusal = server
            .upload(&image, None, &AtomicBool::new(false))
            .expect("the server's answer");
        assert_eq!(refusal.status, 429);
        assert_eq!(String::from_utf8_lossy(&refusal.body), REFUSAL);
    }

    #[test]
    fn a_server_error_leaves_open_whether_an_image_that_was_sent_in_full_is_stored() {
        let dir = crate::settings::test_env::TempDir::new("cloud_server_error");
        let status = Arc::new(AtomicU64::new(503));
        // Reads a small image to its end and answers a large one while it is still coming.
        let server = {
            let status = status.clone();
            Loopback::start(move |head, mut stream| {
                read_body(&mut stream, body_length(head).min(100_000));
                answer(&stream, status.load(Ordering::Acquire) as u16, "{}");
            })
        };
        let upload = |bytes: usize| {
            server
                .upload(&image_file(&dir, bytes), None, &AtomicBool::new(false))
                .expect("the server's answer")
        };
        assert!(upload(100_000).maybe_stored());
        let cut_off = upload(LARGE_IMAGE);
        assert_eq!(cut_off.status, 503);
        assert!(!cut_off.maybe_stored(), "the server never had all of it");
        for refusal in [429, 507] {
            status.store(refusal, Ordering::Release);
            assert!(!upload(100_000).maybe_stored(), "{refusal}");
        }
    }

    #[test]
    fn an_upload_that_was_only_cut_off_reports_the_broken_connection() {
        let dir = crate::settings::test_env::TempDir::new("cloud_cut_off");
        let image = image_file(&dir, LARGE_IMAGE);
        // Without an image the Worker has nothing to refuse but the empty body itself.
        let server = Loopback::start(|head, mut stream| {
            if body_length(head) == 0 {
                answer(&stream, 400, r#"{"error":"No screenshot was sent."}"#);
            } else {
                read_body(&mut stream, 1024);
            }
        });
        let failure = server
            .upload(&image, None, &AtomicBool::new(false))
            .expect_err("no usable answer");
        assert!(failure.cut_off, "{failure:?}");
        assert!(!failure.delivered, "the server never had the whole image");
    }

    #[test]
    fn cancelling_stops_the_image_on_its_way() {
        let dir = crate::settings::test_env::TempDir::new("cloud_cancelled");
        let image = image_file(&dir, LARGE_IMAGE);
        let received = Arc::new(AtomicU64::new(0));
        let connections = Arc::new(AtomicU64::new(0));
        let server = {
            let (received, connections) = (received.clone(), connections.clone());
            Loopback::start(move |head, mut stream| {
                connections.fetch_add(1, Ordering::AcqRel);
                received.fetch_add(read_body(&mut stream, body_length(head)), Ordering::AcqRel);
            })
        };
        let cancel = AtomicBool::new(false);
        let progress = |_: u64, _: u64| cancel.store(true, Ordering::Release);
        let failure = server
            .upload(&image, Some(&progress), &cancel)
            .expect_err("the upload was cancelled");
        assert_eq!(failure.message, crate::i18n::t("Upload cancelled"));
        assert!(!failure.delivered);
        drop(server);
        assert!(received.load(Ordering::Acquire) < LARGE_IMAGE as u64);
        assert_eq!(
            connections.load(Ordering::Acquire),
            1,
            "a cancelled upload is not tried again"
        );
    }

    #[test]
    fn a_cancelled_upload_that_was_sent_in_full_still_returns_the_answer() {
        const STORED: &str = r#"{"id":"1"}"#;
        let dir = crate::settings::test_env::TempDir::new("cloud_cancelled_late");
        let image = image_file(&dir, 100_000);
        let cancel = Arc::new(AtomicBool::new(false));
        let server = {
            let cancel = cancel.clone();
            Loopback::start(move |head, mut stream| {
                read_body(&mut stream, body_length(head));
                cancel.store(true, Ordering::Release);
                answer(&stream, 201, STORED);
            })
        };
        let receipt = server
            .upload(&image, None, &cancel)
            .expect("the answer names the stored image");
        assert_eq!(receipt.status, 201);
        assert_eq!(String::from_utf8_lossy(&receipt.body), STORED);
    }

    #[test]
    fn an_answer_lost_after_the_whole_image_was_sent_leaves_open_whether_it_was_stored() {
        let dir = crate::settings::test_env::TempDir::new("cloud_lost_answer");
        let image = image_file(&dir, 100_000);
        let server = Loopback::start(|head, mut stream| {
            read_body(&mut stream, body_length(head));
        });
        let failure = server
            .upload(&image, None, &AtomicBool::new(false))
            .expect_err("no answer came");
        assert!(failure.delivered, "{failure:?}");
        assert!(!failure.retryable, "an upload is never sent twice");
    }

    #[test]
    fn an_answer_tells_whether_the_server_named_a_time_to_try_again() {
        let server = Loopback::start(|head, mut stream| {
            let retry = if head.starts_with("GET") {
                "Retry-After: 43200\r\n"
            } else {
                ""
            };
            let _ = write!(
                stream,
                "HTTP/1.1 429 Reply\r\n{retry}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
        });
        let cancel = AtomicBool::new(false);
        assert!(server.read(&cancel).expect("an answer").retry_after);
        let post = Request {
            path: "/api/upload",
            method: "POST",
            bearer: None,
            content_type: None,
            link: LinkTerms::default(),
            body: RequestBody::Bytes(&[]),
            progress: None,
            cancel: None,
        };
        assert!(!server.send(&post).expect("an answer").retry_after);
    }

    #[test]
    fn an_upload_carries_its_password_and_expiry_only_when_they_were_chosen() {
        let heads = Arc::new(std::sync::Mutex::new(Vec::new()));
        let server = {
            let heads = heads.clone();
            Loopback::start(move |head, stream| {
                heads.lock().unwrap().push(head.to_ascii_lowercase());
                answer(&stream, 201, "{}");
            })
        };
        let mut request = Request {
            path: "/api/upload",
            method: "POST",
            bearer: None,
            content_type: Some("image/png"),
            link: LinkTerms::default(),
            body: RequestBody::Bytes(&[]),
            progress: None,
            cancel: None,
        };
        server.send(&request).expect("an answer");
        request.link = LinkTerms {
            password: Some("correct horse battery"),
            expires_in: Some(3600),
        };
        server.send(&request).expect("an answer");
        drop(server);
        let heads = heads.lock().unwrap();
        assert!(!heads[0].contains("x-image-"), "{}", heads[0]);
        assert!(heads[1].contains("x-image-expires-in: 3600\r\n"));
        assert!(heads[1].contains("x-image-password: "));
        assert!(!heads[1].contains("correct horse battery"), "encoded");
    }

    #[test]
    fn an_error_that_repeats_the_password_is_not_shown() {
        const PASSWORD: &str = "correct horse battery";
        let status = Arc::new(AtomicU64::new(400));
        let server = {
            let status = status.clone();
            Loopback::start(move |_, stream| {
                let body = format!(r#"{{"error":"Bad password {PASSWORD}."}}"#);
                answer(&stream, status.load(Ordering::Acquire) as u16, &body);
            })
        };
        let request = Request {
            path: "/api/upload",
            method: "POST",
            bearer: None,
            content_type: Some("image/png"),
            link: LinkTerms {
                password: Some(PASSWORD),
                expires_in: None,
            },
            body: RequestBody::Bytes(&[]),
            progress: None,
            cancel: None,
        };
        let failure = server.send(&request).expect_err("the text is dropped");
        assert!(!failure.message.contains(PASSWORD), "{}", failure.message);
        assert!(failure.delivered);
        // The receipt of a stored image is read, whatever words it has in common.
        status.store(201, Ordering::Release);
        assert_eq!(server.send(&request).expect("the receipt").status, 201);
    }

    #[test]
    fn a_cancelled_read_is_neither_started_nor_repeated() {
        let connections = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        // Closes the connection without an answer, which a read would normally try again.
        let server = {
            let (connections, cancel) = (connections.clone(), cancel.clone());
            Loopback::start(move |_, _| {
                connections.fetch_add(1, Ordering::AcqRel);
                cancel.store(true, Ordering::Release);
            })
        };
        server.read(&cancel).expect_err("no answer came");
        assert_eq!(connections.load(Ordering::Acquire), 1);
        let failure = server.read(&cancel).expect_err("cancelled before");
        assert_eq!(
            failure.message,
            crate::i18n::t("The Cloudflare operation was cancelled.")
        );
        drop(server);
        assert_eq!(connections.load(Ordering::Acquire), 1);
    }

    #[test]
    fn dates_are_written_as_in_the_language_of_the_interface() {
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        // Noon UTC on 15 November 2023 is the same day in every time zone up to 11 hours away.
        const NOON: i64 = 1_700_049_600;
        crate::i18n::set_preference(crate::i18n::LanguagePreference::English);
        let english = local_date_time(NOON);
        let impossible = [local_date_time(-1), local_date_time(i64::MAX)];
        crate::i18n::set_preference(crate::i18n::LanguagePreference::Turkish);
        let turkish = local_date_time(NOON);
        crate::i18n::set_preference(crate::i18n::LanguagePreference::System);
        assert!(english.starts_with("2023-11-15 "), "{english}");
        assert!(turkish.starts_with("15.11.2023 "), "{turkish}");
        assert_eq!(english[11..], turkish[11..], "the same clock time");
        assert_eq!(impossible, ["", ""]);
    }

    #[test]
    fn megabytes_round_up_to_a_tenth() {
        assert_eq!(megabytes(1, '.'), "0.1");
        assert_eq!(megabytes(1024 * 1024, ','), "1,0");
        assert_eq!(megabytes(1024 * 1024 + 1, '.'), "1.1");
        assert_eq!(megabytes(10 * 1024 * 1024, '.'), "10.0");
    }

    #[test]
    fn the_daily_reset_is_the_next_utc_midnight() {
        // 2023-11-14 22:13:20 UTC.
        assert_eq!(next_utc_midnight(1_700_000_000), 1_700_006_400);
        // Exactly at midnight the next reset is a full day away.
        assert_eq!(next_utc_midnight(1_700_006_400), 1_700_092_800);
        assert_eq!(next_utc_midnight(0), 86_400);
    }

    #[test]
    fn progress_is_due_by_time_percent_or_the_last_byte() {
        use std::time::Duration;
        let total = 10 * 1024 * 1024;
        let quick = Duration::from_millis(1);
        assert!(!progress_due(65_536, 0, total, quick));
        assert!(!progress_due(104_857, 0, total, quick));
        assert!(progress_due(104_858, 0, total, quick));
        assert!(!progress_due(65_536, 0, total, Duration::from_millis(99)));
        assert!(progress_due(65_536, 0, total, Duration::from_millis(100)));
        assert!(progress_due(total, total - 1, total, quick));
    }

    #[test]
    fn reporter_throttles_file_progress_and_ends_with_the_total() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        let total = 10 * 1024 * 1024u64;
        let (reports, last_sent, last_total) =
            (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
        let callback = |sent: u64, of: u64| {
            reports.fetch_add(1, Relaxed);
            last_sent.store(sent, Relaxed);
            last_total.store(of, Relaxed);
        };
        let mut reporter = ProgressReporter::new(Some(&callback), total);
        for chunk in 1..=160u64 {
            reporter.sent(chunk * 64 * 1024);
        }
        assert!(
            reports.load(Relaxed) < 160,
            "{} reports",
            reports.load(Relaxed)
        );
        assert_eq!(last_sent.load(Relaxed), total);
        assert_eq!(last_total.load(Relaxed), total);
    }
}
