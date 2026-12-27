//! Browser-based Cloudflare consent and installation into the selected user's own account.
//! OAuth access tokens stay in memory and are revoked after use; only Worker-specific keys
//! enter Windows DPAPI.
use crate::cloudflare_setup::{
    self, CloudCredentials, Failure, RequestBody, WORKER_PREFIX, is_app_worker,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

const CLIENT_ID: &str = "aab1858e7c76bac3d9a341eef60d0bea";
const REQUIRED_SCOPES: &str = "memberships.read workers-scripts.write";
const REDIRECT_URI: &str = "http://127.0.0.1:38481/oauth/callback";
const CALLBACK_PORT: u16 = 38481;
const MAX_ACCOUNTS: usize = 200;
const WORKER_SOURCE: &str = include_str!("../cloudflare/worker.mjs");
/// Must equal `WORKER_VERSION` in `cloudflare/worker.mjs` (checked by a test).
pub const WORKER_VERSION: u64 = 7;
/// Per-account rate-limit namespace for share-link views (60 per IP per minute).
const VIEW_LIMITER: &str = "4917";

#[derive(Debug, Clone)]
pub struct Account {
    pub id: String,
    pub name: String,
}

pub struct Authorization {
    pub access_token: AccessToken,
    pub accounts: Vec<Account>,
}

/// An OAuth access token. Dropping it revokes it at Cloudflare, so it ends with the one task
/// it was issued for, however that ends. This runs on a thread of its own, because
/// nothing depends on the outcome: a token that cannot be revoked expires by itself.
pub struct AccessToken(String);

impl AccessToken {
    /// One without the form of a token, which is not revoked, for the tests of other modules.
    #[cfg(test)]
    pub(crate) fn invalid() -> Self {
        Self(String::new())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `token` has the shape of a Cloudflare OAuth bearer token.
fn valid_access_token(token: &str) -> bool {
    (20..=4096).contains(&token.len())
        && token.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'+' | b'/' | b'=')
        })
}

impl Drop for AccessToken {
    fn drop(&mut self) {
        let token = std::mem::take(&mut self.0);
        if !valid_access_token(&token) {
            return;
        }
        let started = std::thread::Builder::new()
            .name("isolmass-oauth-revoke".into())
            .spawn(move || {
                if let Err(problem) = revoke(&token) {
                    crate::diagnostics::record("cloudflare token revocation", &problem);
                }
            });
        if let Err(error) = started {
            crate::diagnostics::record("cloudflare token revocation", &error.to_string());
        }
    }
}

fn revoke(token: &str) -> Result<(), String> {
    let (status, _) = cloudflare_setup::control_request(
        "dash.cloudflare.com",
        "/oauth2/revoke",
        "POST",
        None,
        Some("application/x-www-form-urlencoded"),
        RequestBody::Bytes(revocation_form(token).as_bytes()),
        None,
    )?;
    if status == 200 {
        Ok(())
    } else {
        Err(format!("HTTP {status}"))
    }
}

/// The revocation request of a public client (RFC 7009), which names itself but has no secret.
fn revocation_form(token: &str) -> String {
    format!(
        "client_id={CLIENT_ID}&token={}&token_type_hint=access_token",
        percent_encode(token)
    )
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let word = ((part[0] as usize) << 16)
            | ((part.get(1).copied().unwrap_or(0) as usize) << 8)
            | part.get(2).copied().unwrap_or(0) as usize;
        result.push(ALPHABET[(word >> 18) & 63] as char);
        result.push(ALPHABET[(word >> 12) & 63] as char);
        if part.len() > 1 {
            result.push(ALPHABET[(word >> 6) & 63] as char);
        }
        if part.len() > 2 {
            result.push(ALPHABET[word & 63] as char);
        }
    }
    result
}

fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    let mut digest = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) }
        .ok()
        .map_err(|error| {
            crate::i18n::tf("Windows could not create the PKCE digest: {}", &[&error])
        })?;
    Ok(digest)
}

/// The S256 code challenge of a PKCE verifier (RFC 7636).
fn code_challenge(verifier: &str) -> Result<String, String> {
    Ok(base64url(&sha256(verifier.as_bytes())?))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(
                char::from_digit((byte >> 4) as u32, 16)
                    .unwrap()
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit((byte & 15) as u32, 16)
                    .unwrap()
                    .to_ascii_uppercase(),
            );
        }
    }
    out
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
fn percent_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(crate::i18n::t("Malformed Cloudflare callback.").into());
            }
            let high =
                hex(bytes[index + 1]).ok_or(crate::i18n::t("Malformed Cloudflare callback."))?;
            let low =
                hex(bytes[index + 2]).ok_or(crate::i18n::t("Malformed Cloudflare callback."))?;
            out.push(high << 4 | low);
            index += 3;
        } else {
            out.push(if bytes[index] == b'+' {
                b' '
            } else {
                bytes[index]
            });
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| crate::i18n::t("Malformed Cloudflare callback.").into())
}

/// Also used to tell a refusal apart from other callback errors, so compare it whole.
fn consent_denied_message() -> String {
    crate::i18n::t("Cloudflare permission was not granted; nothing was connected.").into()
}

fn parse_callback(request: &str, expected_state: &str) -> Result<Option<String>, String> {
    let mut lines = request.split("\r\n");
    let first = lines
        .next()
        .ok_or(crate::i18n::t("Missing Cloudflare callback."))?;
    let mut parts = first.split_whitespace();
    if parts.next() != Some("GET") {
        return Err(crate::i18n::t("Invalid Cloudflare callback method.").into());
    }
    let target = parts
        .next()
        .ok_or(crate::i18n::t("Invalid Cloudflare callback path."))?;
    if parts.next() != Some("HTTP/1.1") || parts.next().is_some() {
        return Err(crate::i18n::t("Invalid Cloudflare callback request.").into());
    }
    let host = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("Host").then(|| value.trim())
    });
    if host != Some("127.0.0.1:38481") {
        return Err(crate::i18n::t("Cloudflare callback host does not match.").into());
    }
    let (path, query) = target
        .split_once('?')
        .ok_or(crate::i18n::t("Cloudflare did not return a response."))?;
    if path != "/oauth/callback" {
        return Err(crate::i18n::t("Unrecognized Cloudflare callback path.").into());
    }
    let mut state = None;
    let mut code = None;
    let mut denied = false;
    for pair in query.split('&') {
        let (key, value) = pair
            .split_once('=')
            .ok_or(crate::i18n::t("Malformed Cloudflare callback."))?;
        match key {
            "state" if state.is_none() => state = Some(percent_decode(value)?),
            "code" if code.is_none() => code = Some(percent_decode(value)?),
            "error" if !denied => denied = true,
            "state" | "code" | "error" => {
                return Err(crate::i18n::t("Duplicate OAuth parameter.").into());
            }
            _ => {}
        }
    }
    let state = state.ok_or(crate::i18n::t(
        "Cloudflare did not return a request identifier.",
    ))?;
    if !constant_equal(state.as_bytes(), expected_state.as_bytes()) {
        return Err(crate::i18n::t("Cloudflare callback did not match this request.").into());
    }
    if denied {
        return Err(consent_denied_message());
    }
    let code = code.ok_or(crate::i18n::t(
        "Cloudflare did not return an authorization code.",
    ))?;
    if code.is_empty()
        || code.len() > 4096
        || !code.is_ascii()
        || code.chars().any(char::is_control)
    {
        return Err(crate::i18n::t("Cloudflare returned an invalid authorization code.").into());
    }
    Ok(Some(code))
}

fn constant_equal(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (&a, &b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

/// The app icon as a favicon, matching the share pages served by the Worker.
const CALLBACK_ICON: &str = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%20256%20256%22%20fill%3D%22none%22%3E%3Crect%20x%3D%2216%22%20y%3D%2216%22%20width%3D%22224%22%20height%3D%22224%22%20rx%3D%2252%22%20fill%3D%22%23F59E0B%22%2F%3E%3Cpath%20d%3D%22M184%20104V76C184%2064.9543%20175.046%2056%20164%2056H76C64.9543%2056%2056%2064.9543%2056%2076V164C56%20175.046%2064.9543%20184%2076%20184H104%22%20stroke%3D%22%23141413%22%20stroke-width%3D%2222%22%20stroke-linecap%3D%22round%22%20stroke-linejoin%3D%22round%22%2F%3E%3Cpath%20d%3D%22M120%20120L210%20150L168%20168L150%20210L120%20120Z%22%20fill%3D%22%23FFFFFF%22%20stroke%3D%22%23141413%22%20stroke-width%3D%2212%22%20stroke-linejoin%3D%22round%22%2F%3E%3C%2Fsvg%3E";
const CALLBACK_CHECK: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>"#;
const CALLBACK_CROSS: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>"#;
/// Windows 11 look shared with the Worker's share pages: Segoe UI Variable, Fluent
/// neutrals in light and dark, an 8 px card and amber only as the accent.
const CALLBACK_CSS: &str = r#":root{--bg:#F3F3F3;--card:#FFFFFF;--fg:#1A1A1A;--muted:#5D5D5D;--line:#E5E5E5;--accent:#F59E0B;--ink:#141413}@media (prefers-color-scheme:dark){:root{--bg:#202020;--card:#2B2B2B;--fg:#FFFFFF;--muted:#C5C5C5;--line:#3A3A3A}}*{box-sizing:border-box}body{margin:0;min-height:100dvh;display:flex;flex-direction:column;background:var(--bg);color:var(--fg);font:16px/1.5 "Segoe UI Variable Text","Segoe UI",system-ui,sans-serif}main{margin:auto}.card{width:min(26rem,100% - 2rem);padding:2rem;background:var(--card);border:1px solid var(--line);border-radius:8px;box-shadow:0 2px 4px rgba(0,0,0,.08)}.glyph{display:grid;place-items:center;width:2.5rem;height:2.5rem;margin-bottom:1rem;border-radius:8px;background:var(--accent);color:var(--ink)}h1{margin:0 0 .5rem;font-size:1.25rem;font-weight:600;line-height:1.3}.note{margin:0;color:var(--muted)}footer{padding:1rem;text-align:center;color:var(--muted);font-size:.875rem}"#;

fn callback_reply(socket: &mut TcpStream, accepted: bool) {
    use crate::i18n::t;
    let (title, heading, note, glyph) = if accepted {
        (
            t("Connecting"),
            t("Permission granted"),
            t("You can close this tab and return to isolmaSS."),
            CALLBACK_CHECK,
        )
    } else {
        (
            t("Stopped"),
            t("Could not connect"),
            t("Check the error message in the app."),
            CALLBACK_CROSS,
        )
    };
    let html = format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><meta name=\"robots\" content=\"noindex\"><title>isolmaSS · {title}</title><link rel=\"icon\" type=\"image/svg+xml\" href=\"{CALLBACK_ICON}\"><style>{CALLBACK_CSS}</style></head><body><main class=\"card\"><div class=\"glyph\">{glyph}</div><h1>{heading}</h1><p class=\"note\">{note}</p></main><footer>isolmaSS</footer></body></html>",
        lang = crate::i18n::code(),
    );
    let status = if accepted {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        html.len()
    );
    let _ = socket
        .write_all(head.as_bytes())
        .and_then(|()| socket.write_all(html.as_bytes()));
}

/// Reads one HTTP request head (bounded to 8 KiB and 5 seconds) and leaves the
/// socket blocking for the reply. `None` means the connection carried no usable
/// request.
fn read_request(socket: &mut TcpStream, cancel: &AtomicBool) -> Option<Vec<u8>> {
    socket.set_nonblocking(true).ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut bytes = vec![0u8; 8192];
    let mut length = 0;
    while length < bytes.len() {
        match socket.read(&mut bytes[length..]) {
            Ok(0) => break,
            Ok(count) => {
                length += count;
                if bytes[..length].windows(4).any(|part| part == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) =>
            {
                if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
    if length == 0 {
        return None;
    }
    socket.set_nonblocking(false).ok()?;
    socket
        .set_write_timeout(Some(Duration::from_secs(5)))
        .ok()?;
    bytes.truncate(length);
    Some(bytes)
}

fn callback(listener: &TcpListener, state: &str, cancel: &AtomicBool) -> Result<String, String> {
    // Signing up, verifying e-mail or completing 2FA can take several minutes.
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::i18n::t("The Cloudflare connection was cancelled.").into());
        }
        if Instant::now() >= deadline {
            return Err(crate::i18n::t("The Cloudflare sign-in timed out. Connect again.").into());
        }
        match listener.accept() {
            Ok((mut socket, peer)) => {
                if !peer.ip().is_loopback() {
                    continue;
                }
                // Browsers open speculative connections that send nothing, and a
                // Windows socket accepted from a non-blocking listener is itself
                // non-blocking. A quiet or broken connection is skipped instead of
                // failing the login; the real redirect arrives on another one.
                let Some(request) = read_request(&mut socket, cancel) else {
                    continue;
                };
                let parsed = std::str::from_utf8(&request)
                    .map_err(|_| crate::i18n::t("Malformed Cloudflare callback.").to_string())
                    .and_then(|text| parse_callback(text, state));
                callback_reply(&mut socket, parsed.as_ref().is_ok_and(Option::is_some));
                match parsed {
                    Ok(Some(code)) => return Ok(code),
                    Err(error) if error == consent_denied_message() => return Err(error),
                    _ => continue, // Noise from another local process cannot cancel a valid login.
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25))
            }
            Err(error) => {
                return Err(crate::i18n::tf(
                    "Could not receive the Cloudflare sign-in: {}",
                    &[&error],
                ));
            }
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    expires_in: u64,
    /// Space-separated scopes actually granted; users may deselect optional ones.
    #[serde(default)]
    scope: Option<String>,
}

fn cloudflare_json(
    host: &str,
    path: &str,
    method: &str,
    token: Option<&str>,
    body: Option<&Value>,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let encoded = body
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|error| error.to_string())?;
    let (status, bytes) = cloudflare_setup::control_request(
        host,
        path,
        method,
        token,
        body.map(|_| "application/json"),
        RequestBody::Bytes(encoded.as_deref().unwrap_or_default()),
        Some(cancel),
    )?;
    api_result(status, &bytes)
}

/// The `result` of a successful Cloudflare API answer.
fn api_result(status: u32, bytes: &[u8]) -> Result<Value, String> {
    let response: Value = serde_json::from_slice(bytes)
        .map_err(|_| crate::i18n::tf("Cloudflare API HTTP {}: invalid JSON.", &[&status]))?;
    if !(200..300).contains(&status) || response["success"] != true {
        return Err(format!("Cloudflare API {}.", api_error(status, bytes)));
    }
    Ok(response["result"].clone())
}

pub fn authorize(cancel: &AtomicBool) -> Result<Authorization, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, CALLBACK_PORT)).map_err(|error| {
        crate::i18n::tf(
            "Could not open local port 38481 for the Cloudflare callback: {}",
            &[&error],
        )
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let verifier = cloudflare_setup::generate_token()?;
    let state = cloudflare_setup::generate_token()?;
    let challenge = code_challenge(&verifier)?;
    let url = format!(
        "https://dash.cloudflare.com/oauth2/auth?client_id={CLIENT_ID}&response_type=code&redirect_uri={}&scope={}&code_challenge={challenge}&code_challenge_method=S256&state={state}",
        percent_encode(REDIRECT_URI),
        percent_encode(REQUIRED_SCOPES)
    );
    let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    let launched = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if launched.0 as isize <= 32 {
        return Err(
            crate::i18n::t("Could not open the Cloudflare sign-in page in the browser.").into(),
        );
    }
    let code = callback(&listener, &state, cancel)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::i18n::t("The Cloudflare connection was cancelled.").into());
    }
    let form = format!(
        "grant_type=authorization_code&client_id={CLIENT_ID}&code={}&redirect_uri={}&code_verifier={verifier}",
        percent_encode(&code),
        percent_encode(REDIRECT_URI)
    );
    let (status, bytes) = cloudflare_setup::control_request(
        "dash.cloudflare.com",
        "/oauth2/token",
        "POST",
        None,
        Some("application/x-www-form-urlencoded"),
        RequestBody::Bytes(form.as_bytes()),
        Some(cancel),
    )?;
    if status != 200 {
        return Err(crate::i18n::tf(
            "Could not start the Cloudflare OAuth session (HTTP {}).",
            &[&status],
        ));
    }
    let issued: TokenResponse = serde_json::from_slice(&bytes).map_err(|_| {
        crate::i18n::t("Cloudflare returned an invalid OAuth response.").to_string()
    })?;
    if !issued.token_type.eq_ignore_ascii_case("Bearer")
        || issued.expires_in < 60
        || !valid_access_token(&issued.access_token)
    {
        return Err(crate::i18n::t("Cloudflare returned an invalid access token.").into());
    }
    // From here on every way out revokes the token, unless the caller takes it over.
    let access_token = AccessToken(issued.access_token);
    let token = access_token.as_str();
    if let Some(granted) = issued.scope.as_deref() {
        let missing: Vec<&str> = REQUIRED_SCOPES
            .split(' ')
            .filter(|scope| !granted.split(' ').any(|given| given == *scope))
            .collect();
        if !missing.is_empty() {
            return Err(crate::i18n::tf(
                "The required permissions were not granted on the Cloudflare consent screen ({}). Connect again and approve all permissions.",
                &[&missing.join(", ")],
            ));
        }
    }
    let accounts = list_accounts(token, cancel)?;
    let accounts = authorized_accounts(token, accounts, cancel)?;
    Ok(Authorization {
        access_token,
        accounts,
    })
}

/// Memberships list every account the user belongs to, but the consent page
/// grants Workers access only to the accounts picked there. Each candidate is
/// probed in parallel with a harmless read of its Workers subdomain: `200`/`404`
/// mean the token may manage Workers there, `401`/`403` mean it may not.
/// Accounts whose probe fails for network reasons are kept rather than hidden.
fn authorized_accounts(
    token: &str,
    accounts: Vec<Account>,
    cancel: &AtomicBool,
) -> Result<Vec<Account>, String> {
    const MAX_PROBES: usize = 25;
    if accounts.len() <= 1 || accounts.len() > MAX_PROBES {
        return Ok(accounts);
    }
    let verdicts: Vec<bool> = std::thread::scope(|scope| {
        let probes: Vec<_> = accounts
            .iter()
            .map(|account| {
                scope.spawn(move || {
                    match cloudflare_setup::control_request(
                        "api.cloudflare.com",
                        &account_path(account, "subdomain"),
                        "GET",
                        Some(token),
                        None,
                        RequestBody::Bytes(&[]),
                        Some(cancel),
                    ) {
                        Ok((status, _)) => !matches!(status, 401 | 403),
                        Err(_) => true,
                    }
                })
            })
            .collect();
        probes
            .into_iter()
            .map(|probe| probe.join().unwrap_or(true))
            .collect()
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::i18n::t("The Cloudflare connection was cancelled.").into());
    }
    let usable: Vec<Account> = accounts
        .into_iter()
        .zip(verdicts)
        .filter_map(|(account, usable)| usable.then_some(account))
        .collect();
    if usable.is_empty() {
        return Err(crate::i18n::t("None of the authorized accounts give you Workers access. Connect again and pick an account where you can use Workers on the Cloudflare consent page; if it persists, make sure the app's OAuth client is public.").into());
    }
    Ok(usable)
}

fn list_accounts(token: &str, cancel: &AtomicBool) -> Result<Vec<Account>, String> {
    let mut accounts = Vec::new();
    for page in 1..=MAX_ACCOUNTS / 50 {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::i18n::t("The Cloudflare connection was cancelled.").into());
        }
        let result = cloudflare_json(
            "api.cloudflare.com",
            &format!("/client/v4/memberships?per_page=50&page={page}&status=accepted"),
            "GET",
            Some(token),
            None,
            cancel,
        )?;
        let rows = result.as_array().ok_or(crate::i18n::t(
            "Could not read the Cloudflare account list.",
        ))?;
        for row in rows {
            let Some(id) = row["account"]["id"].as_str() else {
                continue;
            };
            let Some(name) = row["account"]["name"].as_str() else {
                continue;
            };
            if id.len() == 32
                && id.bytes().all(|byte| byte.is_ascii_hexdigit())
                && !accounts.iter().any(|account: &Account| account.id == id)
            {
                let safe_name = !name.is_empty()
                    && name.len() <= 100
                    && !name.chars().any(|character| {
                        character.is_control()
                            || matches!(character, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    });
                accounts.push(Account {
                    id: id.to_ascii_lowercase(),
                    name: if safe_name {
                        name.into()
                    } else {
                        crate::i18n::t("Cloudflare account").into()
                    },
                });
            }
        }
        if rows.len() < 50 {
            break;
        }
        if page == MAX_ACCOUNTS / 50 {
            return Err(crate::i18n::t("There are more than 200 Cloudflare accounts; the list limit for safe account selection was exceeded.").into());
        }
    }
    if accounts.is_empty() {
        return Err(
            crate::i18n::t("No Cloudflare account can be used with this permission.").into(),
        );
    }
    Ok(accounts)
}

fn account_path(account: &Account, suffix: &str) -> String {
    format!("/client/v4/accounts/{}/workers/{suffix}", account.id)
}

/// The account's workers.dev subdomain, and whether this call registered it.
fn ensure_subdomain(
    token: &str,
    account: &Account,
    cancel: &AtomicBool,
) -> Result<(String, bool), String> {
    let path = account_path(account, "subdomain");
    let (status, bytes) = cloudflare_setup::control_request(
        "api.cloudflare.com",
        &path,
        "GET",
        Some(token),
        None,
        RequestBody::Bytes(&[]),
        Some(cancel),
    )?;
    if status == 200 {
        let response: Value = serde_json::from_slice(&bytes)
            .map_err(|_| crate::i18n::t("Could not read the Cloudflare subdomain."))?;
        if response["success"] != true {
            return Err(
                crate::i18n::t("Access to the Cloudflare Workers subdomain was denied.").into(),
            );
        }
        return subdomain(&response["result"]["subdomain"]).map(|name| (name, false));
    }
    if status != 404 {
        return Err(crate::i18n::tf(
            "Could not check the Cloudflare Workers subdomain ({}).{}",
            &[
                &api_error(status, &bytes),
                &if status == 403 {
                    crate::i18n::t(
                        " You may lack Workers access in the chosen account, or the app's OAuth client may be private to its own account; try another account.",
                    )
                } else {
                    ""
                },
            ],
        ));
    }
    for _ in 0..3 {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::i18n::t("Cloudflare setup was cancelled.").into());
        }
        let name = format!("isolmass-{}", random_label(10)?);
        let result = cloudflare_json(
            "api.cloudflare.com",
            &path,
            "PUT",
            Some(token),
            Some(&json!({"subdomain": name})),
            cancel,
        );
        if let Ok(response) = result {
            return subdomain(&response["subdomain"]).map(|name| (name, true));
        }
        if let Err(error) = result
            && !error.contains("HTTP 409")
        {
            return Err(error);
        }
    }
    Err(
        crate::i18n::t("Cloudflare could not provide a free workers.dev subdomain; try again.")
            .into(),
    )
}

fn subdomain(value: &Value) -> Result<String, String> {
    let name = value.as_str().ok_or(crate::i18n::t(
        "Cloudflare returned an invalid Workers subdomain.",
    ))?;
    if name.is_empty()
        || name.len() > 63
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || name.starts_with('-')
        || name.ends_with('-')
    {
        return Err(crate::i18n::t("Cloudflare returned an invalid Workers subdomain.").into());
    }
    Ok(name.to_string())
}

fn random_label(length: usize) -> Result<String, String> {
    let token = cloudflare_setup::generate_token()?;
    let label: String = token
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(length)
        .collect();
    if label.len() != length {
        return Err(crate::i18n::t(
            "Windows could not generate a valid Cloudflare resource name; try again.",
        )
        .into());
    }
    Ok(label.to_ascii_lowercase())
}

fn random_worker_name() -> Result<String, String> {
    Ok(format!("{WORKER_PREFIX}{}", random_label(12)?))
}

fn vacant_worker(token: &str, account: &Account, cancel: &AtomicBool) -> Result<String, String> {
    for _ in 0..3 {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::i18n::t("Cloudflare setup was cancelled.").into());
        }
        let name = random_worker_name()?;
        let path = account_path(account, &format!("scripts/{name}"));
        let (status, _) = cloudflare_setup::control_request(
            "api.cloudflare.com",
            &path,
            "GET",
            Some(token),
            None,
            RequestBody::Bytes(&[]),
            Some(cancel),
        )?;
        if status == 404 {
            return Ok(name);
        }
        if status != 200 {
            return Err(crate::i18n::tf(
                "Could not check existing Worker names (HTTP {}).",
                &[&status],
            ));
        }
    }
    Err(crate::i18n::t("No free Worker name was found; try again.").into())
}

/// Script-upload body. A new Worker declares its Durable Object migration; an
/// update of an existing Worker must not repeat it. The view rate limiter is
/// optional so an account that rejects the binding still gets a working Worker.
/// Logs and traces are off: Cloudflare's invocation logs would store the request
/// headers, and with them image passwords and the addresses of viewers.
fn multipart(
    upload_token: &str,
    admin_token: &str,
    limiter: bool,
    new_worker: bool,
) -> Result<(String, Vec<u8>), String> {
    let boundary = format!("isolmass-{}", cloudflare_setup::generate_token()?);
    let mut bindings = vec![
        json!({"type":"durable_object_namespace", "name":"STORE", "class_name":"ShareStore"}),
        json!({"type":"secret_text", "name":"UPLOAD_TOKEN", "text":upload_token}),
        json!({"type":"secret_text", "name":"ADMIN_TOKEN", "text":admin_token}),
    ];
    if limiter {
        bindings.push(json!({
            "type":"ratelimit",
            "name":"VIEW_LIMITER",
            "namespace_id":VIEW_LIMITER,
            "simple":{"limit":60, "period":60}
        }));
    }
    let mut metadata = json!({
        "main_module": "worker.mjs",
        "compatibility_date": "2026-09-24",
        "bindings": bindings,
        "observability": {"enabled": false, "traces": {"enabled": false}},
    });
    if new_worker {
        // Script-upload API shape (SingleStepMigration), not wrangler's `[[migrations]]` list.
        metadata["migrations"] = json!({"new_tag":"v1", "new_sqlite_classes":["ShareStore"]});
    }
    let encoded = serde_json::to_vec(&metadata).map_err(|error| error.to_string())?;
    let mut body = Vec::with_capacity(WORKER_SOURCE.len() + encoded.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json\r\n\r\n").as_bytes());
    body.extend_from_slice(&encoded);
    body.extend_from_slice(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"worker.mjs\"; filename=\"worker.mjs\"\r\nContent-Type: application/javascript+module\r\n\r\n").as_bytes());
    body.extend_from_slice(WORKER_SOURCE.as_bytes());
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

/// The status and body the Cloudflare management API answers with.
type Reply = Result<(u32, Vec<u8>), Failure>;

/// One call to the Cloudflare management API: method, path, content type and body.
type ApiCall<'a> = dyn FnMut(&str, &str, Option<&str>, &[u8]) -> Reply + 'a;

/// The real [`ApiCall`], authorized by `token`. Only reads get a `cancel` flag: what the
/// other calls change in the account has to be known.
fn api_call(
    token: &str,
    cancel: Option<&AtomicBool>,
) -> impl FnMut(&str, &str, Option<&str>, &[u8]) -> Reply {
    move |method: &str, path: &str, content_type: Option<&str>, body: &[u8]| {
        cloudflare_setup::control_request(
            "api.cloudflare.com",
            path,
            method,
            Some(token),
            content_type,
            RequestBody::Bytes(body),
            cancel,
        )
    }
}

/// Why a Worker script was not uploaded or not deleted.
#[derive(Debug)]
struct ScriptFailure {
    reason: String,
    /// Cloudflare may have done it all the same.
    maybe_done: bool,
}

/// Uploads the Worker script with the view rate limiter, and once more without it when
/// Cloudflare finds that request invalid. After any other failure, such as a busy server, the
/// Worker would lose its limiter for no reason.
fn upload_script(
    account: &Account,
    worker: &str,
    credentials: &CloudCredentials,
    new_worker: bool,
    call: &mut ApiCall<'_>,
) -> Result<(), ScriptFailure> {
    let path = account_path(account, &format!("scripts/{worker}"));
    let mut refused: Option<String> = None;
    loop {
        let limiter = refused.is_none();
        let (content_type, body) = multipart(
            &credentials.upload_token,
            &credentials.admin_token,
            limiter,
            new_worker,
        )
        .map_err(|reason| ScriptFailure {
            reason,
            maybe_done: false,
        })?;
        let (status, bytes) =
            call("PUT", &path, Some(&content_type), &body).map_err(|failure| ScriptFailure {
                reason: failure.message,
                maybe_done: failure.delivered,
            })?;
        if (200..300).contains(&status)
            && serde_json::from_slice::<Value>(&bytes).is_ok_and(|value| value["success"] == true)
        {
            if let Some(reason) = refused {
                crate::diagnostics::record(
                    "cloudflare worker",
                    &format!("rate limiter binding refused, installed without it: {reason}"),
                );
            }
            return Ok(());
        }
        let reason = api_error(status, &bytes);
        if status != 400 || !limiter {
            return Err(ScriptFailure {
                reason: crate::i18n::tf("Cloudflare rejected the Worker upload ({}).", &[&reason]),
                maybe_done: !(400..500).contains(&status),
            });
        }
        refused = Some(reason);
    }
}

/// Whether Cloudflare says that a script is not in the account, with the code from
/// <https://developers.cloudflare.com/workers/observability/errors/>. A 404 without it can mean
/// something else and says nothing about the script.
fn script_missing(status: u32, bytes: &[u8]) -> bool {
    const WORKER_NOT_FOUND: u64 = 10007;
    status == 404
        && serde_json::from_slice::<Value>(bytes).is_ok_and(|answer| {
            answer["errors"]
                .as_array()
                .is_some_and(|errors| errors.iter().any(|error| error["code"] == WORKER_NOT_FOUND))
        })
}

/// Deletes a Worker script. Cloudflare keeps a script whose Durable Object namespace is in use
/// unless the deletion is forced, which removes the storage with it. A script that is not in
/// the account counts as deleted.
fn remove_script(
    account: &Account,
    worker: &str,
    call: &mut ApiCall<'_>,
) -> Result<(), ScriptFailure> {
    let path = account_path(account, &format!("scripts/{worker}?force=true"));
    let (status, bytes) = call("DELETE", &path, None, &[]).map_err(|failure| ScriptFailure {
        reason: failure.message,
        maybe_done: failure.delivered,
    })?;
    // A deletion is answered without a body.
    let refused = serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["success"] == false);
    if script_missing(status, &bytes) || ((200..300).contains(&status) && !refused) {
        return Ok(());
    }
    Err(ScriptFailure {
        reason: crate::i18n::tf(
            "Cloudflare did not delete the Worker ({}).",
            &[&api_error(status, &bytes)],
        ),
        maybe_done: status == 404 || !(400..500).contains(&status),
    })
}

/// Opens the workers.dev address of a Worker.
fn enable_address(account: &Account, worker: &str, call: &mut ApiCall<'_>) -> Result<(), String> {
    let path = account_path(account, &format!("scripts/{worker}/subdomain"));
    let body = br#"{"enabled":true,"previews_enabled":false}"#;
    let result = call("POST", &path, Some("application/json"), body)
        .map_err(String::from)
        .and_then(|(status, bytes)| api_result(status, &bytes));
    match result {
        Ok(result) if result["enabled"] == true => Ok(()),
        Ok(_) => Err(crate::i18n::t(
            "Cloudflare did not enable the workers.dev address of the Worker.",
        )
        .into()),
        Err(error) => Err(crate::i18n::tf(
            "The workers.dev address of the Worker could not be enabled: {}",
            &[&error],
        )),
    }
}

/// Creates the Worker named `worker` and opens its address. When that does not work out, the
/// Worker is deleted again: this computer would forget its keys, and every new attempt would
/// leave another one in the account.
fn create_worker(
    account: &Account,
    worker: &str,
    credentials: &CloudCredentials,
    call: &mut ApiCall<'_>,
) -> Result<(), String> {
    let reason = match upload_script(account, worker, credentials, true, call) {
        Ok(()) => match enable_address(account, worker, call) {
            Ok(()) => return Ok(()),
            Err(reason) => reason,
        },
        Err(failure) if failure.maybe_done => failure.reason,
        Err(failure) => return Err(failure.reason),
    };
    let rest = if remove_script(account, worker, call).is_ok() {
        crate::i18n::t("The unfinished Worker was removed again; you can try once more.")
            .to_string()
    } else {
        crate::i18n::tf(
            "The unfinished Worker {} could not be removed. It holds no images; you can delete it in the Cloudflare dashboard.",
            &[&worker],
        )
    };
    Err(format!("{reason}\n\n{rest}"))
}

/// A Worker of the app in an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingWorker {
    pub name: String,
    /// When it was changed last, as Cloudflare writes it (RFC 3339, UTC); may be empty.
    pub changed: String,
    /// The version of its code, `None` when the code does not tell.
    pub version: Option<u64>,
}

/// What Cloudflare holds under the name of a Worker.
#[derive(Debug, PartialEq, Eq)]
enum Deployed {
    Missing,
    /// Something was not found, but Cloudflare does not say that it is the Worker.
    Unclear(String),
    /// The version of the code, `None` when it does not tell.
    Code(Option<u64>),
}

/// The version that a Worker's source states. The first versions of the app's Worker state
/// none and count as 1; a source that is not the app's Worker has no version.
fn source_version(source: &str) -> Option<u64> {
    source
        .split("WORKER_VERSION")
        .skip(1)
        .find_map(|rest| {
            let value = rest.trim_start().strip_prefix('=')?.trim_start();
            let digits = value.bytes().take_while(u8::is_ascii_digit).count();
            value[..digits].parse().ok()
        })
        .or_else(|| source.contains("ShareStore").then_some(1))
}

/// Reads the code of `worker`. An answer that is no code leaves the version open, so that the
/// user is asked before the code is replaced.
fn deployed(account: &Account, worker: &str, call: &mut ApiCall<'_>) -> Deployed {
    let path = account_path(account, &format!("scripts/{worker}/content/v2"));
    match call("GET", &path, None, &[]) {
        Ok((status, bytes)) if script_missing(status, &bytes) => Deployed::Missing,
        Ok((404, bytes)) => Deployed::Unclear(api_error(404, &bytes)),
        Ok((200, bytes)) => Deployed::Code(source_version(&String::from_utf8_lossy(&bytes))),
        _ => Deployed::Code(None),
    }
}

/// The Workers of the app in `account`, the one that was changed last first.
fn list_workers(account: &Account, call: &mut ApiCall<'_>) -> Result<Vec<ExistingWorker>, String> {
    let (status, bytes) = call("GET", &account_path(account, "scripts"), None, &[])?;
    let result = api_result(status, &bytes)?;
    let scripts = result.as_array().ok_or(crate::i18n::t(
        "Could not read the list of Workers in the Cloudflare account.",
    ))?;
    let mut workers = Vec::new();
    for script in scripts {
        let Some(name) = script["id"].as_str().filter(|name| is_app_worker(name)) else {
            continue;
        };
        let version = match deployed(account, name, call) {
            // Deleted since the list was made.
            Deployed::Missing => continue,
            Deployed::Unclear(_) => None,
            Deployed::Code(version) => version,
        };
        workers.push(ExistingWorker {
            name: name.to_owned(),
            changed: script["modified_on"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            version,
        });
    }
    workers.sort_by(|left, right| right.changed.cmp(&left.changed));
    Ok(workers)
}

/// The Workers of the app that `account` already has.
pub fn existing_workers(
    token: &str,
    account: &Account,
    cancel: &AtomicBool,
) -> Result<Vec<ExistingWorker>, String> {
    list_workers(account, &mut api_call(token, Some(cancel)))
}

/// A Worker that this computer is paired with. `ready` is false when its address did not
/// answer yet with the bundled version; the pairing is still valid.
pub struct Installed {
    pub credentials: CloudCredentials,
    pub ready: bool,
    /// The Worker is new, so it has the default limits.
    pub created: bool,
}

/// Creates a Worker in `account` and waits until its address answers. Setting `cancel` stops
/// before the Worker is created, which returns `None`; afterwards it only ends the wait,
/// because the Worker then exists and this computer holds its only keys.
pub fn install(
    token: &str,
    account: &Account,
    cancel: &AtomicBool,
) -> Result<Option<Installed>, String> {
    if account.id.len() != 32 || !account.id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(crate::i18n::t("Invalid Cloudflare account ID.").into());
    }
    let place = ensure_subdomain(token, account, cancel).and_then(|(subdomain, created)| {
        Ok((subdomain, created, vacant_worker(token, account, cancel)?))
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let (subdomain, created, worker) = place?;
    let credentials = CloudCredentials {
        origin: format!("https://{worker}.{subdomain}.workers.dev"),
        upload_token: cloudflare_setup::generate_token()?,
        admin_token: cloudflare_setup::generate_token()?,
        // `cloudflare_setup::save_pairing` takes over the one of this computer.
        share_password: None,
        account_id: Some(account.id.clone()),
        worker_name: Some(worker.clone()),
    };
    create_worker(account, &worker, &credentials, &mut api_call(token, None))?;
    // A new workers.dev name needs DNS/TLS propagation (minutes for a brand-new
    // account subdomain). Asking too early also plants a negative DNS cache
    // entry in Windows, so a fresh subdomain gets a head start.
    let deadline = Instant::now() + Duration::from_secs(if created { 150 } else { 90 });
    if created {
        wait(Duration::from_secs(8), cancel);
    }
    let ready = await_ready(&credentials, deadline, cancel);
    Ok(Some(Installed {
        credentials,
        ready,
        created: true,
    }))
}

/// Waits until the Worker answers at its address with the bundled version and takes the keys
/// in `credentials`; false when it did not by `deadline` or `cancel` was set.
fn await_ready(credentials: &CloudCredentials, deadline: Instant, cancel: &AtomicBool) -> bool {
    loop {
        let ready = cloudflare_setup::worker_state(credentials, cancel).is_some_and(|state| {
            state["status"] == "ready"
                && state["origin"] == credentials.origin.as_str()
                && state["version"] == WORKER_VERSION
        });
        if ready || cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return ready;
        }
        wait(Duration::from_secs(3), cancel);
    }
}

fn wait(duration: Duration, cancel: &AtomicBool) {
    let end = Instant::now() + duration;
    while Instant::now() < end && !cancel.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Cloudflare's first error, shortened and stripped of control characters so it
/// can be shown in a dialog.
fn api_error(status: u32, bytes: &[u8]) -> String {
    let first = serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| value["errors"].as_array()?.first().cloned());
    let code = first.as_ref().and_then(|error| error["code"].as_u64());
    let message: Option<String> = first
        .as_ref()
        .and_then(|error| error["message"].as_str())
        .map(|text| {
            text.chars()
                .filter(|character| !character.is_control())
                .take(200)
                .collect()
        });
    match (code, message) {
        (Some(code), Some(message)) => {
            crate::i18n::tf("HTTP {}, code {}: {}", &[&status, &code, &message])
        }
        (Some(code), None) => crate::i18n::tf("HTTP {}, code {}", &[&status, &code]),
        (None, Some(message)) => format!("HTTP {status}: {message}"),
        (None, None) => format!("HTTP {status}"),
    }
}

/// The `<subdomain>` of a `https://<worker>.<subdomain>.workers.dev` origin.
fn workers_dev_subdomain(origin: &str) -> Option<&str> {
    let host = origin
        .strip_prefix("https://")?
        .strip_suffix(".workers.dev")?;
    let (_, subdomain) = host.split_once('.')?;
    (!subdomain.is_empty() && !subdomain.contains('.')).then_some(subdomain)
}

/// The authorized account that holds this computer's Worker. A workers.dev address names its
/// account through the subdomain, which also works when the token may not read scripts; any
/// other address is matched by the script name.
fn find_worker_account(
    token: &str,
    accounts: &[Account],
    worker: &str,
    origin: &str,
    cancel: &AtomicBool,
) -> Result<Account, String> {
    let expected = workers_dev_subdomain(origin);
    let mut failure = None;
    for account in accounts {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::i18n::t("The Cloudflare connection was cancelled.").into());
        }
        let suffix = match expected {
            Some(_) => "subdomain".to_string(),
            None => format!("scripts/{worker}"),
        };
        let (status, bytes) = cloudflare_setup::control_request(
            "api.cloudflare.com",
            &account_path(account, &suffix),
            "GET",
            Some(token),
            None,
            RequestBody::Bytes(&[]),
            Some(cancel),
        )?;
        let holds = status == 200
            && match expected {
                Some(expected) => serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|value| value["result"]["subdomain"] == expected),
                None => true,
            };
        if holds {
            return Ok(account.clone());
        }
        if !matches!(status, 200 | 401 | 403 | 404) {
            failure = Some(api_error(status, &bytes));
        }
    }
    if let Some(error) = failure {
        return Err(crate::i18n::tf(
            "Could not look up this computer's Worker on Cloudflare ({}).",
            &[&error],
        ));
    }
    let names: Vec<&str> = accounts
        .iter()
        .map(|account| account.name.as_str())
        .collect();
    Err(crate::i18n::tf(
        "This computer's Worker ({}) is not in the accounts allowed on the Cloudflare page ({}). Try again and allow the account that owns it.",
        &[
            &origin.strip_prefix("https://").unwrap_or(origin),
            &names.join(", "),
        ],
    ))
}

/// This computer's connection to its Worker, as far as it is known without working keys.
#[derive(Clone)]
pub struct Paired {
    pub origin: String,
    pub worker: String,
    account_id: Option<String>,
}

impl Paired {
    /// The connection to `origin` with what is stored about it. Without a stored name the
    /// address tells it; `None` for an address that does not.
    pub fn new(origin: &str, stored: Option<CloudCredentials>) -> Option<Self> {
        let (name, account_id) = match stored {
            Some(stored) => (stored.worker_name, stored.account_id),
            None => (None, None),
        };
        let worker = name.or_else(|| {
            let label = origin.strip_prefix("https://")?.split('.').next()?;
            label.starts_with(WORKER_PREFIX).then(|| label.to_owned())
        })?;
        Some(Self {
            origin: origin.to_owned(),
            worker,
            account_id,
        })
    }

    /// The account of the Worker: the stored one, or the authorized account that holds it.
    fn locate(
        &self,
        token: &str,
        accounts: &[Account],
        cancel: &AtomicBool,
    ) -> Result<Account, String> {
        let stored = self
            .account_id
            .as_deref()
            .and_then(|id| accounts.iter().find(|account| account.id == id));
        match stored {
            Some(account) => Ok(account.clone()),
            None => find_worker_account(token, accounts, &self.worker, &self.origin, cancel),
        }
    }
}

/// Finds the paired Worker in the authorized accounts. `None`: `cancel` was set.
pub fn find_paired(
    token: &str,
    accounts: &[Account],
    paired: &Paired,
    cancel: &AtomicBool,
) -> Result<Option<(Account, ExistingWorker)>, String> {
    let account = paired.locate(token, accounts, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let account = account?;
    let found = worker_to_repair(&account, &paired.worker, &mut api_call(token, Some(cancel)));
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    found.map(|worker| Some((account, worker)))
}

/// The Worker `worker` of `account`, or why it cannot be repaired.
fn worker_to_repair(
    account: &Account,
    worker: &str,
    call: &mut ApiCall<'_>,
) -> Result<ExistingWorker, String> {
    match deployed(account, worker, call) {
        Deployed::Missing => Err(crate::i18n::tf(
            "The Worker {} is no longer in the Cloudflare account “{}”. Choose Disconnect, then connect again to set up a new one.",
            &[&worker, &account.name],
        )),
        Deployed::Unclear(reason) => Err(crate::i18n::tf(
            "Could not look up this computer's Worker on Cloudflare ({}).",
            &[&reason],
        )),
        Deployed::Code(version) => Ok(ExistingWorker {
            name: worker.to_owned(),
            changed: String::new(),
            version,
        }),
    }
}

/// Opens the address of an existing Worker and then replaces its code with the bundled version
/// and its keys with those in `credentials`. In this order a Worker whose address cannot be
/// opened keeps the keys that other computers have.
fn replace_worker(
    account: &Account,
    worker: &str,
    credentials: &CloudCredentials,
    call: &mut ApiCall<'_>,
) -> Result<(), String> {
    let opened = workers_dev_subdomain(&credentials.origin).is_some();
    if opened {
        enable_address(account, worker, call)?;
    }
    upload_script(account, worker, credentials, false, call).map_err(|failure| {
        let rest = if failure.maybe_done {
            crate::i18n::t(
                "The Worker may have new keys already. Its images and settings are unchanged; try once more to finish.",
            )
        } else if opened {
            crate::i18n::t(
                "The Worker keeps its code, keys, images and settings, but its workers.dev address is switched on.",
            )
        } else {
            crate::i18n::t("The Worker was not changed.")
        };
        format!("{}\n\n{rest}", failure.reason)
    })
}

/// Pairs this computer with an existing Worker: it gets the bundled code and new keys, and
/// keeps its address, images and settings. Every other computer that uses it loses access.
/// `paired` is the connection that this computer already has to it. Setting `cancel` stops
/// before the Worker is changed, which returns `None`; afterwards it only ends the wait.
pub fn reconnect(
    token: &str,
    account: &Account,
    worker: &str,
    paired: Option<&Paired>,
    cancel: &AtomicBool,
) -> Result<Option<Installed>, String> {
    let origin = match paired {
        Some(paired) => Ok(paired.origin.clone()),
        None => ensure_subdomain(token, account, cancel)
            .map(|(subdomain, _)| format!("https://{worker}.{subdomain}.workers.dev")),
    };
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let credentials = CloudCredentials {
        origin: origin?,
        upload_token: cloudflare_setup::generate_token()?,
        admin_token: cloudflare_setup::generate_token()?,
        // `cloudflare_setup::save_pairing` takes over the one of this computer.
        share_password: None,
        account_id: Some(account.id.clone()),
        worker_name: Some(worker.to_owned()),
    };
    replace_worker(account, worker, &credentials, &mut api_call(token, None))?;
    let deadline = Instant::now() + Duration::from_secs(90);
    let ready = await_ready(&credentials, deadline, cancel);
    Ok(Some(Installed {
        credentials,
        ready,
        created: false,
    }))
}

/// Deletes the Worker `worker` for the user, who learns what is left when that fails.
fn withdraw_worker(account: &Account, worker: &str, call: &mut ApiCall<'_>) -> Result<(), String> {
    remove_script(account, worker, call).map_err(|failure| {
        let rest = if failure.maybe_done {
            crate::i18n::t(
                "It is not known whether the Worker was deleted. This computer stays connected to it; choose Delete Worker again to make sure.",
            )
        } else {
            crate::i18n::t(
                "The Worker and its images are still there, and this computer stays connected to it.",
            )
        };
        format!("{}\n\n{rest}", failure.reason)
    })
}

/// Deletes the paired Worker with all its images. False: `cancel` was set before that.
pub fn delete_worker(
    token: &str,
    accounts: &[Account],
    paired: &Paired,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let account = paired.locate(token, accounts, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    withdraw_worker(&account?, &paired.worker, &mut api_call(token, None)).map(|()| true)
}

/// Replaces the code of this computer's existing Worker with the bundled
/// version, keeping its name, address, keys, images and settings. Setting `cancel` stops
/// before the code is replaced, which returns `None`; afterwards it only ends the wait for
/// the new version.
pub fn update_worker(
    token: &str,
    accounts: &[Account],
    credentials: &CloudCredentials,
    cancel: &AtomicBool,
) -> Result<Option<CloudCredentials>, String> {
    let paired = Paired::new(&credentials.origin, Some(credentials.clone())).ok_or(
        crate::i18n::t("Could not determine this connection's Worker name."),
    )?;
    let account = paired.locate(token, accounts, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let account = account?;
    let mut updated = credentials.clone();
    updated.account_id = Some(account.id.clone());
    updated.worker_name = Some(paired.worker.clone());
    upload_script(
        &account,
        &paired.worker,
        &updated,
        false,
        &mut api_call(token, None),
    )
    .map_err(|failure| failure.reason)?;
    // The new code is live within seconds; confirm the version it reports.
    for attempt in 0..10 {
        let live = cloudflare_setup::worker_state(&updated, cancel)
            .is_some_and(|state| state["version"].as_u64() == Some(WORKER_VERSION));
        if live || cancel.load(Ordering::Relaxed) {
            return Ok(Some(updated));
        }
        if attempt < 9 {
            wait(Duration::from_secs(2), cancel);
        }
    }
    Err(crate::i18n::t("The Worker was updated but the new version is not answering yet; press Refresh in a few seconds.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_worker_reports_the_expected_version() {
        assert!(WORKER_SOURCE.contains(&format!("const WORKER_VERSION = {WORKER_VERSION};")));
    }

    #[test]
    fn the_code_challenge_matches_the_example_of_rfc_7636() {
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").as_deref(),
            Ok("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        );
    }

    #[test]
    fn a_token_is_revoked_as_an_access_token_of_this_public_client() {
        assert_eq!(
            revocation_form("ab+c/d=.~"),
            format!("client_id={CLIENT_ID}&token=ab%2Bc%2Fd%3D.~&token_type_hint=access_token")
        );
    }

    #[test]
    fn only_well_formed_oauth_tokens_are_accepted_and_revoked() {
        assert!(valid_access_token("aB09-_.~+/=123456789"));
        assert!(!valid_access_token(""));
        assert!(!valid_access_token("too-short-token-123"));
        assert!(!valid_access_token(&"a".repeat(4097)));
        assert!(!valid_access_token("contains spaces and invalid chars"));
        assert!(!valid_access_token("has-newline-12345678\n"));
        // Dropping an empty or invalid token must return without spawning a network call.
        drop(AccessToken(String::new()));
        drop(AccessToken("short".into()));
    }

    /// The metadata part of a script-upload body.
    fn metadata(body: &[u8]) -> Value {
        let text = std::str::from_utf8(body).expect("a text body");
        let (head, rest) = text.split_once("\r\n\r\n").expect("a part head");
        assert!(head.contains("name=\"metadata\""), "{head}");
        let (json, _) = rest.split_once("\r\n--").expect("the end of the part");
        serde_json::from_str(json).expect("JSON metadata")
    }

    /// The binding called `name`, null when there is none.
    fn binding(metadata: &Value, name: &str) -> Value {
        metadata["bindings"]
            .as_array()
            .and_then(|all| all.iter().find(|binding| binding["name"] == name))
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn the_app_deploys_the_worker_as_the_wrangler_configuration_does() {
        let config: Value = serde_json::from_str(include_str!("../cloudflare/wrangler.jsonc"))
            .expect("a configuration without comments");
        let (content_type, body) = multipart("upload-key", "admin-key", true, true).unwrap();
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .expect("a boundary");
        let text = std::str::from_utf8(&body).unwrap();
        assert!(text.ends_with(&format!("\r\n--{boundary}--\r\n")));
        assert!(text.contains(WORKER_SOURCE), "the script itself");

        let sent = metadata(&body);
        assert_eq!(sent["main_module"], "worker.mjs");
        assert_eq!(sent["compatibility_date"], config["compatibility_date"]);
        let store = &config["durable_objects"]["bindings"][0];
        assert_eq!(binding(&sent, "STORE")["type"], "durable_object_namespace");
        assert_eq!(binding(&sent, "STORE")["name"], store["name"]);
        assert_eq!(binding(&sent, "STORE")["class_name"], store["class_name"]);
        let limiter = &config["ratelimits"][0];
        assert_eq!(binding(&sent, "VIEW_LIMITER")["type"], "ratelimit");
        for key in ["name", "namespace_id", "simple"] {
            assert_eq!(binding(&sent, "VIEW_LIMITER")[key], limiter[key], "{key}");
        }
        let step = &config["migrations"][0];
        assert_eq!(sent["migrations"]["new_tag"], step["tag"]);
        assert_eq!(
            sent["migrations"]["new_sqlite_classes"],
            step["new_sqlite_classes"]
        );
        let secrets = config["secrets"]["required"].as_array().expect("secrets");
        assert_eq!(secrets.len(), 2);
        for (name, key) in [("UPLOAD_TOKEN", "upload-key"), ("ADMIN_TOKEN", "admin-key")] {
            assert!(secrets.iter().any(|secret| secret == name), "{name}");
            assert_eq!(binding(&sent, name)["type"], "secret_text");
            assert_eq!(binding(&sent, name)["text"], key);
        }
        // Invocation logs would keep image passwords and viewer addresses.
        assert_eq!(sent["observability"]["enabled"], false);
        assert_eq!(sent["observability"]["traces"]["enabled"], false);
        assert_eq!(sent["observability"], config["observability"]);
    }

    #[test]
    fn only_a_new_worker_declares_its_storage_and_an_update_turns_logs_off_too() {
        let (_, body) = multipart("upload-key", "admin-key", false, false).unwrap();
        let update = metadata(&body);
        assert_eq!(update.get("migrations"), None);
        assert_eq!(binding(&update, "VIEW_LIMITER"), Value::Null);
        assert_eq!(update["observability"]["enabled"], false);
    }

    fn reply(status: u32, body: &str) -> Reply {
        Ok((status, body.as_bytes().to_vec()))
    }

    fn lost(delivered: bool) -> Reply {
        Err(Failure {
            message: "timed out".into(),
            delivered,
            ..Failure::default()
        })
    }

    const DONE: &str = r#"{"success":true,"result":{"enabled":true}}"#;
    const REFUSED: &str = r#"{"success":false,"errors":[{"code":1,"message":"No."}]}"#;
    const MISSING: &str = r#"{"success":false,"errors":[{"code":10007,"message":"This Worker does not exist on your account."}]}"#;
    const WORKER: &str = "isolmass-share-abc";

    /// Answers each call from `replies`, in order, and notes the calls: the method with the
    /// end of the path, and whether an uploaded script had the rate limiter.
    struct Cloudflare {
        replies: std::vec::IntoIter<Reply>,
        calls: Vec<String>,
    }

    impl Cloudflare {
        fn new(replies: Vec<Reply>) -> Self {
            Self {
                replies: replies.into_iter(),
                calls: Vec::new(),
            }
        }

        fn answer(&mut self, method: &str, path: &str, body: &[u8]) -> Reply {
            let (_, target) = path.split_once("/workers/scripts").expect("a script path");
            let target = target.trim_start_matches('/');
            let limiter = method == "PUT" && binding(&metadata(body), "VIEW_LIMITER").is_object();
            let note = if limiter { " limited" } else { "" };
            self.calls.push(format!("{method} {target}{note}"));
            self.replies.next().expect("no further call")
        }
    }

    fn place() -> (Account, CloudCredentials) {
        let account = Account {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "Example".into(),
        };
        let credentials = CloudCredentials {
            origin: format!("https://{WORKER}.example.workers.dev"),
            upload_token: "u".repeat(43),
            admin_token: "a".repeat(43),
            share_password: None,
            account_id: None,
            worker_name: None,
        };
        (account, credentials)
    }

    #[test]
    fn the_rate_limiter_is_given_up_only_when_cloudflare_finds_the_request_invalid() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_limiter");
        let (account, credentials) = place();
        let limited = format!("PUT {WORKER} limited");
        let unlimited = format!("PUT {WORKER}");
        let upload = |replies: Vec<Reply>| {
            let mut cloudflare = Cloudflare::new(replies);
            let outcome = upload_script(
                &account,
                WORKER,
                &credentials,
                false,
                &mut |method, path, _, body| cloudflare.answer(method, path, body),
            );
            (outcome, cloudflare.calls)
        };

        let (outcome, calls) = upload(vec![reply(200, DONE)]);
        assert!(outcome.is_ok());
        assert_eq!(calls, std::slice::from_ref(&limited));

        let (outcome, calls) = upload(vec![reply(400, REFUSED), reply(200, DONE)]);
        assert!(outcome.is_ok());
        assert_eq!(calls, [limited.clone(), unlimited.clone()]);

        let (outcome, calls) = upload(vec![reply(400, REFUSED), reply(400, REFUSED)]);
        let failure = outcome.unwrap_err();
        assert!(failure.reason.contains("No."), "{}", failure.reason);
        assert!(!failure.maybe_done);
        assert_eq!(calls, [limited.clone(), unlimited]);

        for (answer, maybe_done) in [
            (reply(401, REFUSED), false),
            (reply(403, REFUSED), false),
            (reply(429, REFUSED), false),
            (reply(500, REFUSED), true),
            (reply(503, "<html>busy</html>"), true),
            (reply(200, "not JSON"), true),
            (lost(true), true),
            (lost(false), false),
        ] {
            let name = format!("{answer:?}");
            let (outcome, calls) = upload(vec![answer]);
            assert_eq!(outcome.unwrap_err().maybe_done, maybe_done, "{name}");
            assert_eq!(
                calls,
                std::slice::from_ref(&limited),
                "{name}: no second upload"
            );
        }
    }

    #[test]
    fn a_worker_whose_address_cannot_be_opened_does_not_stay_in_the_account() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_withdraw");
        let (account, credentials) = place();
        let create = |replies: Vec<Reply>| {
            let mut cloudflare = Cloudflare::new(replies);
            let outcome = create_worker(
                &account,
                WORKER,
                &credentials,
                &mut |method, path, _, body| cloudflare.answer(method, path, body),
            );
            (outcome, cloudflare.calls)
        };
        let uploaded = format!("PUT {WORKER} limited");
        let opened = format!("POST {WORKER}/subdomain");
        let removed = format!("DELETE {WORKER}?force=true");

        let (outcome, calls) = create(vec![reply(200, DONE), reply(200, DONE)]);
        assert_eq!(outcome, Ok(()));
        assert_eq!(calls, [uploaded.clone(), opened.clone()]);

        const CLOSED: &str = r#"{"success":true,"result":{"enabled":false}}"#;
        for answer in [reply(403, REFUSED), reply(200, CLOSED), lost(true)] {
            let (outcome, calls) = create(vec![reply(200, DONE), answer, reply(200, DONE)]);
            let error = outcome.unwrap_err();
            assert!(error.contains("workers.dev"), "{error}");
            assert!(error.contains("was removed again"), "{error}");
            assert_eq!(calls, [uploaded.clone(), opened.clone(), removed.clone()]);
        }

        // An upload without a clear answer may have created the Worker; a refused one has not.
        let (outcome, calls) = create(vec![lost(true), reply(404, MISSING)]);
        assert!(outcome.unwrap_err().contains("was removed again"));
        assert_eq!(calls, [uploaded.clone(), removed.clone()]);
        let (outcome, calls) = create(vec![reply(403, REFUSED)]);
        assert!(!outcome.unwrap_err().contains("removed"));
        assert_eq!(calls, std::slice::from_ref(&uploaded));

        // The user learns the name of a Worker that stays behind.
        let (outcome, calls) = create(vec![reply(200, DONE), lost(true), lost(false)]);
        let error = outcome.unwrap_err();
        assert!(error.contains(WORKER), "{error}");
        assert!(error.contains("could not be removed"), "{error}");
        assert_eq!(calls, [uploaded, opened, removed]);
    }

    #[test]
    fn the_version_of_a_deployed_worker_is_read_from_its_code() {
        assert_eq!(source_version(WORKER_SOURCE), Some(WORKER_VERSION));
        for (source, version) in [
            (
                "--b\r\n\r\nconst WORKER_VERSION = 12;\nclass ShareStore",
                Some(12),
            ),
            ("var WORKER_VERSION=3,x=1;", Some(3)),
            (
                "json({version: WORKER_VERSION}); var WORKER_VERSION = 5;",
                Some(5),
            ),
            ("export class ShareStore extends DurableObject {}", Some(1)),
            ("export default { fetch() {} }", None),
            ("", None),
        ] {
            assert_eq!(source_version(source), version, "{source}");
        }
    }

    #[test]
    fn an_account_lists_only_the_workers_of_the_app_with_the_version_of_each() {
        let (account, _) = place();
        let list = |replies: Vec<Reply>| {
            let mut cloudflare = Cloudflare::new(replies);
            let outcome = list_workers(&account, &mut |method, path, _, body| {
                cloudflare.answer(method, path, body)
            });
            (outcome, cloudflare.calls)
        };
        let scripts = r#"{"success":true,"result":[
            {"id":"someones-web-shop","modified_on":"2026-12-01T10:00:00Z"},
            {"id":"isolmass-share-older","modified_on":"2026-01-05T10:00:00Z"},
            {"id":"isolmass-share-newest","modified_on":"2026-11-05T10:00:00Z"},
            {"id":"isolmass-share-gone","modified_on":"2026-10-05T10:00:00Z"},
            {"id":"isolmass-share-unclear","modified_on":"2026-03-05T10:00:00Z"},
            {"id":"isolmass-share-unread"},
            {"id":"isolmass-share-my-own-tool"},
            {"modified_on":"2026-12-02T10:00:00Z"}
        ]}"#;
        let (outcome, calls) = list(vec![
            reply(200, scripts),
            reply(200, "const WORKER_VERSION = 4;"),
            reply(200, "const WORKER_VERSION = 9;"),
            reply(404, MISSING),
            reply(404, REFUSED),
            reply(403, REFUSED),
        ]);
        let worker = |name: &str, changed: &str, version| ExistingWorker {
            name: name.into(),
            changed: changed.into(),
            version,
        };
        assert_eq!(
            outcome,
            Ok(vec![
                worker("isolmass-share-newest", "2026-11-05T10:00:00Z", Some(9)),
                worker("isolmass-share-unclear", "2026-03-05T10:00:00Z", None),
                worker("isolmass-share-older", "2026-01-05T10:00:00Z", Some(4)),
                worker("isolmass-share-unread", "", None),
            ])
        );
        assert_eq!(
            calls,
            [
                "GET ",
                "GET isolmass-share-older/content/v2",
                "GET isolmass-share-newest/content/v2",
                "GET isolmass-share-gone/content/v2",
                "GET isolmass-share-unclear/content/v2",
                "GET isolmass-share-unread/content/v2",
            ]
        );

        assert_eq!(
            list(vec![reply(200, r#"{"success":true,"result":[]}"#)]).0,
            Ok(Vec::new())
        );
        // Setup tells that it could not look instead of claiming that there is none.
        for answer in [
            reply(403, REFUSED),
            reply(200, DONE),
            reply(200, "not JSON"),
            lost(false),
        ] {
            let name = format!("{answer:?}");
            assert!(list(vec![answer]).0.is_err(), "{name}");
        }
    }

    #[test]
    fn a_repair_calls_a_worker_gone_only_when_cloudflare_says_so() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_repair");
        let (account, _) = place();
        let find = |answer: Reply| {
            let mut cloudflare = Cloudflare::new(vec![answer]);
            worker_to_repair(&account, WORKER, &mut |method, path, _, body| {
                cloudflare.answer(method, path, body)
            })
        };
        let gone = find(reply(404, MISSING)).unwrap_err();
        assert!(gone.contains("no longer in the Cloudflare account"));
        for unclear in [reply(404, REFUSED), reply(404, "<html>Not found</html>")] {
            let error = find(unclear).unwrap_err();
            assert!(error.contains("Could not look up"), "{error}");
        }
        let version = |answer: Reply| find(answer).map(|worker| worker.version);
        assert_eq!(
            version(reply(200, "const WORKER_VERSION = 4;")),
            Ok(Some(4))
        );
        assert_eq!(version(reply(403, REFUSED)), Ok(None), "the user is asked");
    }

    #[test]
    fn a_reconnected_worker_keeps_its_storage_and_changes_only_when_its_address_is_open() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_reconnect");
        let (account, credentials) = place();
        let replace = |credentials: &CloudCredentials, replies: Vec<Reply>| {
            let mut cloudflare = Cloudflare::new(replies);
            let mut sent = Vec::new();
            let outcome = replace_worker(
                &account,
                WORKER,
                credentials,
                &mut |method, path, _, body| {
                    if method == "PUT" {
                        sent = body.to_vec();
                    }
                    cloudflare.answer(method, path, body)
                },
            );
            (outcome, cloudflare.calls, sent)
        };
        let opened = format!("POST {WORKER}/subdomain");
        let uploaded = format!("PUT {WORKER} limited");

        let (outcome, calls, body) =
            replace(&credentials, vec![reply(200, DONE), reply(200, DONE)]);
        assert_eq!(outcome, Ok(()));
        assert_eq!(calls, [opened.clone(), uploaded.clone()]);
        let sent = metadata(&body);
        assert_eq!(sent.get("migrations"), None, "the stored images stay");
        for (name, key) in [
            ("UPLOAD_TOKEN", &credentials.upload_token),
            ("ADMIN_TOKEN", &credentials.admin_token),
        ] {
            assert_eq!(binding(&sent, name)["text"], key.as_str());
        }

        let (outcome, calls, _) = replace(&credentials, vec![reply(403, REFUSED)]);
        assert!(outcome.unwrap_err().contains("workers.dev"));
        assert_eq!(calls, std::slice::from_ref(&opened), "no new keys");

        for (answer, expected) in [
            (reply(403, REFUSED), "address is switched on"),
            (lost(true), "may have new keys"),
        ] {
            let (outcome, calls, _) = replace(&credentials, vec![reply(200, DONE), answer]);
            let error = outcome.unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert!(!error.contains("was not changed"), "{error}");
            // Unlike a new Worker, this one is never removed after a failure.
            assert_eq!(calls, [opened.clone(), uploaded.clone()]);
        }

        // An address of the user's own domain is not a workers.dev address to be opened.
        let own = CloudCredentials {
            origin: "https://share.example.com".into(),
            ..credentials.clone()
        };
        let (outcome, calls, _) = replace(&own, vec![reply(200, DONE)]);
        assert_eq!(outcome, Ok(()));
        assert_eq!(calls, [uploaded]);
        let (outcome, _, _) = replace(&own, vec![reply(403, REFUSED)]);
        assert!(outcome.unwrap_err().contains("was not changed"));
    }

    #[test]
    fn a_failed_deletion_tells_whether_the_worker_may_be_gone() {
        let _sandbox = crate::settings::test_env::Sandbox::new("cloud_delete");
        let (account, _) = place();
        let delete = |answer: Reply| {
            let mut cloudflare = Cloudflare::new(vec![answer]);
            let outcome = withdraw_worker(&account, WORKER, &mut |method, path, _, body| {
                cloudflare.answer(method, path, body)
            });
            assert_eq!(cloudflare.calls, [format!("DELETE {WORKER}?force=true")]);
            outcome
        };
        for answer in [
            reply(200, ""),
            reply(204, ""),
            reply(200, r#"{"success":true,"result":null}"#),
            reply(404, MISSING),
        ] {
            assert_eq!(delete(answer), Ok(()));
        }
        for (answer, expected) in [
            (reply(401, REFUSED), "still there"),
            (reply(403, REFUSED), "still there"),
            (reply(429, REFUSED), "still there"),
            (lost(false), "still there"),
            (reply(200, REFUSED), "not known"),
            (reply(404, REFUSED), "not known"),
            (reply(404, "<html>Not found</html>"), "not known"),
            (reply(502, "<html>busy</html>"), "not known"),
            (lost(true), "not known"),
        ] {
            let name = format!("{answer:?}");
            let error = delete(answer).unwrap_err();
            assert!(error.contains(expected), "{name}: {error}");
            assert!(error.contains("stays connected"), "{name}: {error}");
        }
    }

    #[test]
    fn a_connection_names_its_worker_even_without_its_keys() {
        let (_, mut credentials) = place();
        let origin = credentials.origin.clone();
        let unkeyed = Paired::new(&origin, None).expect("the name is in the address");
        assert_eq!(unkeyed.worker, WORKER);
        assert_eq!(unkeyed.origin, origin);
        assert!(Paired::new("https://share.example.com", None).is_none());

        credentials.worker_name = Some("isolmass-share-named".into());
        let own = Paired::new("https://share.example.com", Some(credentials)).expect("a name");
        assert_eq!(own.worker, "isolmass-share-named");
    }

    #[test]
    fn the_account_that_is_stored_with_the_connection_is_used_when_it_is_authorized() {
        let (account, mut credentials) = place();
        credentials.account_id = Some(account.id.clone());
        let paired = Paired::new(&credentials.origin.clone(), Some(credentials)).expect("a name");
        let other = Account {
            id: "f".repeat(32),
            name: "Other".into(),
        };
        let found = paired
            .locate("token", &[other, account.clone()], &AtomicBool::new(false))
            .expect("found without a request");
        assert_eq!(found.id, account.id);
    }

    #[test]
    fn the_worker_account_is_named_by_the_workers_dev_subdomain() {
        assert_eq!(
            workers_dev_subdomain("https://isolmass-share-abc.isolmaz-ai.workers.dev"),
            Some("isolmaz-ai")
        );
        for origin in [
            "https://share.example.com",
            "http://isolmass-share-abc.isolmaz-ai.workers.dev",
            "https://isolmaz-ai.workers.dev",
            "https://a.b.c.workers.dev",
            "https://isolmass-share-abc..workers.dev",
        ] {
            assert_eq!(workers_dev_subdomain(origin), None, "{origin}");
        }
    }

    #[test]
    fn oauth_callback_rejects_wrong_state_and_duplicate_parameters() {
        let line =
            "GET /oauth/callback?state=correct&code=abc HTTP/1.1\r\nHost: 127.0.0.1:38481\r\n\r\n";
        assert_eq!(
            parse_callback(line, "correct").unwrap().as_deref(),
            Some("abc")
        );
        assert!(parse_callback(line, "wrong").is_err());
        assert!(parse_callback("GET /oauth/callback?state=correct&state=correct&code=abc HTTP/1.1\r\nHost: 127.0.0.1:38481\r\n\r\n", "correct").is_err());
        assert!(
            parse_callback(
                "GET /oauth/callback?state=correct&code=abc HTTP/1.1\r\nHost: bad.test\r\n\r\n",
                "correct"
            )
            .is_err()
        );
    }

    #[test]
    fn denied_consent_is_recognized_in_every_language() {
        let _lock = crate::i18n::TEST_LANGUAGE_LOCK.lock().unwrap();
        let line = "GET /oauth/callback?state=correct&error=access_denied HTTP/1.1\r\nHost: 127.0.0.1:38481\r\n\r\n";
        for language in [
            crate::i18n::LanguagePreference::English,
            crate::i18n::LanguagePreference::Turkish,
        ] {
            crate::i18n::set_preference(language);
            let error = parse_callback(line, "correct").unwrap_err();
            assert_eq!(error, consent_denied_message());
        }
        crate::i18n::set_preference(crate::i18n::LanguagePreference::System);
    }
}
