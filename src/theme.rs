//! Design tokens: the single source for colors, metrics and typography
//! across settings, toolbar and overlay chrome. Neutrals, geometry and
//! typography follow Windows 11 Fluent; the accent is the isolmaSS brand
//! amber (with its ink).
//!
//! The light/dark choice follows Windows unless the user picks one. A Windows
//! contrast theme replaces both with its own colors. These system settings, the
//! Windows accent color and the text size are read once and cached until
//! [`invalidate_theme_cache`] runs (window procs call it from `WM_SETTINGCHANGE`).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};

/// Current system theme, derived from `AppsUseLightTheme`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Light,
    Dark,
}
/// User-selected appearance. System tracks the Windows app theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

// 0 = follow Windows, 1 = light, 2 = dark.
static PREFERENCE: AtomicU8 = AtomicU8::new(0);

pub fn set_preference(preference: ThemePreference) {
    let value = match preference {
        ThemePreference::System => 0,
        ThemePreference::Light => 1,
        ThemePreference::Dark => 2,
    };
    PREFERENCE.store(value, Ordering::Release);
    set_app_mode(value);
}

// ---------------------------------------------------------------------------
// Native dark controls — the uxtheme entry points Explorer, Notepad and the
// Windows shell use so scroll bars, combo boxes, edits, list boxes and popup
// menus render in the system dark style. They are exported by ordinal only
// (stable since Windows 10 1809); a missing export keeps the light controls.
// ---------------------------------------------------------------------------

type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type AllowDarkModeForWindow = unsafe extern "system" fn(HWND, i32) -> i32;
type FlushMenuThemes = unsafe extern "system" fn();
type RefreshImmersiveColorPolicyState = unsafe extern "system" fn();

struct UxTheme {
    set_preferred_app_mode: Option<SetPreferredAppMode>,
    allow_dark_mode_for_window: Option<AllowDarkModeForWindow>,
    flush_menu_themes: Option<FlushMenuThemes>,
    refresh_immersive_color_policy_state: Option<RefreshImmersiveColorPolicyState>,
}

/// Resolves the uxtheme ordinals from `library`; every entry point is `None` when
/// the library cannot be loaded.
fn load_uxtheme(library: windows::core::PCWSTR) -> UxTheme {
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let Ok(module) = (unsafe { LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32) })
    else {
        crate::diagnostics::record("theme", "uxtheme.dll could not be loaded");
        return UxTheme {
            set_preferred_app_mode: None,
            allow_dark_mode_for_window: None,
            flush_menu_themes: None,
            refresh_immersive_color_policy_state: None,
        };
    };
    let ordinal = |number: usize| unsafe {
        GetProcAddress(module, windows::core::PCSTR(number as *const u8))
    };
    // SAFETY: the ordinals' signatures are fixed by the shipped uxtheme ABI.
    unsafe {
        UxTheme {
            set_preferred_app_mode: ordinal(135).map(|f| std::mem::transmute(f)),
            allow_dark_mode_for_window: ordinal(133).map(|f| std::mem::transmute(f)),
            flush_menu_themes: ordinal(136).map(|f| std::mem::transmute(f)),
            refresh_immersive_color_policy_state: ordinal(104).map(|f| std::mem::transmute(f)),
        }
    }
}

fn uxtheme() -> &'static UxTheme {
    use std::sync::LazyLock;
    static API: LazyLock<UxTheme> =
        LazyLock::new(|| load_uxtheme(windows::core::w!("uxtheme.dll")));
    &API
}

/// 0 follows Windows (AllowDark), 1 forces light, 2 forces dark.
fn set_app_mode(preference: u8) {
    set_app_mode_with(uxtheme(), preference);
}

/// [`set_app_mode`] through the given entry points; a missing one keeps the light controls.
fn set_app_mode_with(api: &UxTheme, preference: u8) {
    const ALLOW_DARK: i32 = 1;
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    if let Some(set_mode) = api.set_preferred_app_mode {
        let mode = match preference {
            1 => FORCE_LIGHT,
            2 => FORCE_DARK,
            _ => ALLOW_DARK,
        };
        unsafe {
            set_mode(mode);
            if let Some(flush) = api.flush_menu_themes {
                flush();
            }
        }
    }
}

/// Re-reads Windows' light/dark colour policy and drops the cached menu themes,
/// so native popup menus (the tray menu) follow a live theme flip while the
/// preference is System. Forced light or dark leaves the menus as they are.
/// Call it when `WM_SETTINGCHANGE` names "ImmersiveColorSet"
/// ([`is_color_setting_change`]).
pub fn refresh_native_menus() {
    let preference = PREFERENCE.load(Ordering::Acquire);
    if preference != 0 {
        return;
    }
    if let Some(refresh) = uxtheme().refresh_immersive_color_policy_state {
        // SAFETY: ordinal 104 takes no arguments and returns nothing.
        unsafe { refresh() };
    }
    set_app_mode(preference);
}

/// True when the `lparam` of `WM_SETTINGCHANGE` names the "ImmersiveColorSet"
/// area, i.e. the Windows light/dark colours changed. The shell passes the
/// area as a NUL-terminated wide string, or null for unrelated changes.
pub fn is_color_setting_change(lparam: LPARAM) -> bool {
    const AREA: &str = "ImmersiveColorSet";
    if lparam.0 == 0 {
        return false;
    }
    let text = lparam.0 as *const u16;
    let mut length = 0;
    for unit in AREA.encode_utf16() {
        // SAFETY: the loop stops at the first mismatch, and a NUL terminator
        // never matches a letter, so nothing past the string end is read.
        if unsafe { *text.add(length) } != unit {
            return false;
        }
        length += 1;
    }
    unsafe { *text.add(length) == 0 }
}

/// Gives a standard control the native light or dark visual style. Edits and
/// combo boxes use the common-file-dialog class, everything else Explorer's.
pub fn apply_control_theme(control: HWND, dark: bool, input: bool) {
    apply_control_theme_with(uxtheme(), control, dark, input);
}

/// [`apply_control_theme`] through the given entry points; without the per-window dark
/// switch the control still gets its visual style class.
fn apply_control_theme_with(api: &UxTheme, control: HWND, dark: bool, input: bool) {
    use windows::Win32::UI::Controls::SetWindowTheme;
    use windows::core::w;
    if let Some(allow) = api.allow_dark_mode_for_window {
        unsafe {
            allow(control, dark as i32);
        }
    }
    let class = match (dark, input) {
        (true, true) => w!("DarkMode_CFD"),
        (true, false) => w!("DarkMode_Explorer"),
        (false, _) => w!("Explorer"),
    };
    if let Err(error) = unsafe { SetWindowTheme(control, class, windows::core::PCWSTR::null()) } {
        log_once(
            &CONTROL_THEME_LOGGED,
            &format!("SetWindowTheme failed: {error}"),
        );
    }
}
static CONTROL_THEME_LOGGED: AtomicBool = AtomicBool::new(false);

/// The full color set for one theme.
#[derive(Clone, Copy, PartialEq)]
pub struct Tokens {
    /// Solid page background (visible only when the Mica backdrop is unavailable).
    pub page: COLORREF,
    pub card: COLORREF,
    pub stroke: COLORREF,
    pub text: COLORREF,
    pub text_secondary: COLORREF,
    pub text_disabled: COLORREF,
    /// Brand amber for fills: primary buttons, toggles, pills, progress.
    pub accent: COLORREF,
    /// `accent` under the pointer and while pressed.
    pub accent_hover: COLORREF,
    pub accent_pressed: COLORREF,
    /// Readable text color on top of `accent` fills.
    pub accent_text: COLORREF,
    /// Accent for text, glyphs and thin strokes drawn on `page`/`card`;
    /// plain amber is too light for that on the light theme.
    pub accent_ink: COLORREF,
    /// Subtle accent-derived tint for selected/checked surfaces.
    pub accent_tint: COLORREF,
    pub control_fill: COLORREF,
    pub control_hover: COLORREF,
    /// Ghost and toolbar buttons under the pointer, and while pressed.
    pub subtle_hover: COLORREF,
    pub subtle_pressed: COLORREF,
    /// Background and text of the selected item in a list.
    pub selection: COLORREF,
    pub selection_text: COLORREF,
    /// Failure text and glyphs on `page`/`card`.
    pub critical: COLORREF,
    /// Inner stroke of the focus visual; contrasts with `text`, the outer stroke.
    pub focus_inner: COLORREF,
}

/// Converts `#RRGGBB` to the GDI `0x00BBGGRR` layout.
pub(crate) const fn rgb(hex: u32) -> COLORREF {
    COLORREF(((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff))
}

/// Brand amber, identical in both themes.
pub const BRAND_AMBER: COLORREF = rgb(0xF59E0B);
/// `BRAND_AMBER` as B, G, R, A bytes for the overlay's pixel buffers.
pub const BRAND_AMBER_BGRA: [u8; 4] = [0x0B, 0x9E, 0xF5, 0xFF];
/// `BRAND_INK` as B, G, R, A bytes: selection outlines and redaction fill.
pub const BRAND_INK_BGRA: [u8; 4] = [0x13, 0x14, 0x14, 0xFF];
/// Background behind selected characters while editing overlay text.
pub const TEXT_SELECTION: COLORREF = rgb(0xFDE3A7);
/// Brand ink: the warm near-black of the app icon.
pub const BRAND_INK: COLORREF = rgb(0x141413);
const ACCENT_HOVER: COLORREF = rgb(0xF7AD33);
const ACCENT_PRESSED: COLORREF = rgb(0xD98A06);

// Cached theme: 0 = unread, 1 = light, 2 = dark.
static THEME: AtomicU8 = AtomicU8::new(0);
// Cached contrast theme switch: 0 = unread, 1 = off, 2 = on.
static CONTRAST: AtomicU8 = AtomicU8::new(0);
// Cached text size in percent; 0 = unread.
static TEXT_SCALE: AtomicU32 = AtomicU32::new(0);
static REGISTRY_FALLBACK_LOGGED: AtomicBool = AtomicBool::new(false);
// One-shot diagnostics flags for the backdrop/DWM helpers below.
static BACKDROP_CHECK_LOGGED: AtomicBool = AtomicBool::new(false);
static DWM_DARK_LOGGED: AtomicBool = AtomicBool::new(false);
static DWM_BACKDROP_LOGGED: AtomicBool = AtomicBool::new(false);

fn read_dword(subkey: &str, value: &str) -> Option<u32> {
    use std::ffi::c_void;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let subkey: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let value: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            windows::core::PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    (status.0 == 0).then_some(data)
}

/// Where Windows keeps the apps light/dark switch, under `HKEY_CURRENT_USER`.
const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// Reads `AppsUseLightTheme` under `subkey`; the light theme when it is missing.
fn apps_use_light_theme(subkey: &str) -> bool {
    read_dword(subkey, "AppsUseLightTheme")
        .map(|value| value != 0)
        .unwrap_or_else(|| {
            log_once(
                &REGISTRY_FALLBACK_LOGGED,
                "AppsUseLightTheme is unavailable; using the light theme",
            );
            true
        })
}

/// Returns the cached system theme, reading `AppsUseLightTheme` on first use.
pub fn theme() -> Theme {
    match PREFERENCE.load(Ordering::Acquire) {
        1 => return Theme::Light,
        2 => return Theme::Dark,
        _ => {}
    }
    match THEME.load(Ordering::Acquire) {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => {
            let light = apps_use_light_theme(PERSONALIZE_KEY);
            let known = if light { 1 } else { 2 };
            THEME.store(known, Ordering::Release);
            if light { Theme::Light } else { Theme::Dark }
        }
    }
}

/// The full token set for the current theme.
pub fn tokens() -> Tokens {
    if high_contrast() {
        contrast_tokens(&SystemColors::read())
    } else {
        tokens_for(theme())
    }
}

/// Whether native controls take their dark style. A contrast theme brings its own controls.
pub fn dark_controls() -> bool {
    !high_contrast() && theme() == Theme::Dark
}

/// The full token set for an explicit theme (used by paint code that must
/// stay consistent for the whole frame even if the system flips mid-paint).
/// Neutrals are the standard Windows 11 Fluent values; only the accent is brand.
pub const fn tokens_for(theme: Theme) -> Tokens {
    match theme {
        Theme::Light => Tokens {
            page: rgb(0xF3F3F3),
            card: rgb(0xFBFBFB),
            stroke: rgb(0xE5E5E5),
            text: rgb(0x1A1A1A),
            text_secondary: rgb(0x5D5D5D),
            text_disabled: rgb(0xA0A0A0),
            accent: BRAND_AMBER,
            accent_hover: ACCENT_HOVER,
            accent_pressed: ACCENT_PRESSED,
            accent_text: BRAND_INK,
            accent_ink: rgb(0xB45309),
            accent_tint: rgb(0xFEF3DC),
            control_fill: rgb(0xFFFFFF),
            control_hover: rgb(0xF9F9F9),
            subtle_hover: rgb(0xF0F0F0),
            subtle_pressed: rgb(0xEAEAEA),
            selection: rgb(0xF0F0F0),
            selection_text: rgb(0x1A1A1A),
            critical: rgb(0xC42B1C),
            focus_inner: rgb(0xFFFFFF),
        },
        Theme::Dark => Tokens {
            page: rgb(0x202020),
            card: rgb(0x2B2B2B),
            stroke: rgb(0x3A3A3A),
            text: rgb(0xFFFFFF),
            text_secondary: rgb(0xC5C5C5),
            text_disabled: rgb(0x787878),
            accent: BRAND_AMBER,
            accent_hover: ACCENT_HOVER,
            accent_pressed: ACCENT_PRESSED,
            accent_text: BRAND_INK,
            accent_ink: rgb(0xFBBF24),
            accent_tint: rgb(0x3D3220),
            control_fill: rgb(0x2D2D2D),
            control_hover: rgb(0x323232),
            subtle_hover: rgb(0x383838),
            subtle_pressed: rgb(0x333333),
            selection: rgb(0x383838),
            selection_text: rgb(0xFFFFFF),
            critical: rgb(0xFF99A4),
            focus_inner: rgb(0x1A1A1A),
        },
    }
}

// ---------------------------------------------------------------------------
// Contrast themes (Windows Settings › Accessibility).
// ---------------------------------------------------------------------------

/// Whether a Windows contrast theme is on.
pub fn high_contrast() -> bool {
    match CONTRAST.load(Ordering::Acquire) {
        1 => false,
        2 => true,
        _ => {
            let on = read_high_contrast();
            CONTRAST.store(if on { 2 } else { 1 }, Ordering::Release);
            on
        }
    }
}

fn read_high_contrast() -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut info = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// The Windows colors that a contrast theme sets.
#[derive(Clone, Copy)]
struct SystemColors {
    window: COLORREF,
    window_text: COLORREF,
    highlight: COLORREF,
    highlight_text: COLORREF,
    hot_light: COLORREF,
    gray_text: COLORREF,
}

impl SystemColors {
    fn read() -> Self {
        use windows::Win32::Graphics::Gdi::{
            COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
            COLOR_WINDOWTEXT, GetSysColor,
        };
        let color = |index| COLORREF(unsafe { GetSysColor(index) });
        Self {
            window: color(COLOR_WINDOW),
            window_text: color(COLOR_WINDOWTEXT),
            highlight: color(COLOR_HIGHLIGHT),
            highlight_text: color(COLOR_HIGHLIGHTTEXT),
            hot_light: color(COLOR_HOTLIGHT),
            gray_text: color(COLOR_GRAYTEXT),
        }
    }
}

/// The contrast ratio that WCAG asks of text.
const TEXT_CONTRAST: f64 = 4.5;

/// Relative luminance of a color as WCAG defines it: 0 for black, 1 for white.
fn luminance(color: COLORREF) -> f64 {
    let channel = |value: u32| {
        let value = f64::from(value & 0xff) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.0) + 0.7152 * channel(color.0 >> 8) + 0.0722 * channel(color.0 >> 16)
}

/// WCAG contrast ratio between two colors, from 1 to 21.
pub(crate) fn contrast(a: COLORREF, b: COLORREF) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The token set of a contrast theme: every surface is the window color, every text and outline
/// its text color, and selected or primary surfaces are the theme's selection pair.
fn contrast_tokens(colors: &SystemColors) -> Tokens {
    // A theme guarantees that its selection color is readable behind the selection text, not that
    // it can be read on the window itself.
    let ink = [colors.highlight, colors.hot_light]
        .into_iter()
        .find(|ink| contrast(*ink, colors.window) >= TEXT_CONTRAST)
        .unwrap_or(colors.window_text);
    Tokens {
        page: colors.window,
        card: colors.window,
        stroke: colors.window_text,
        text: colors.window_text,
        text_secondary: colors.window_text,
        text_disabled: colors.gray_text,
        accent: colors.highlight,
        accent_hover: colors.highlight,
        accent_pressed: colors.highlight,
        accent_text: colors.highlight_text,
        accent_ink: ink,
        accent_tint: colors.window,
        control_fill: colors.window,
        control_hover: colors.window,
        subtle_hover: colors.window,
        subtle_pressed: colors.window,
        selection: colors.highlight,
        selection_text: colors.highlight_text,
        critical: colors.window_text,
        focus_inner: colors.window,
    }
}

// ---------------------------------------------------------------------------
// Accent color (Windows Settings › Personalization).
// ---------------------------------------------------------------------------

/// Where Windows keeps its accent color, under `HKEY_CURRENT_USER`.
const ACCENT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
// Cached accent color for the light and the dark theme.
static ACCENT: Mutex<Option<[COLORREF; 2]>> = Mutex::new(None);

/// The accent color for the light and the dark theme from the `AccentPalette` under `subkey`: eight
/// RGBA shades from light to dark. A shade that is missing is the one of an unchanged Windows.
fn accent_shades(subkey: &str) -> [COLORREF; 2] {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
    let subkey = windows::core::HSTRING::from(subkey);
    let mut palette = [0u8; 32];
    let mut size = palette.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey,
            windows::core::w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(palette.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let known = if status.0 == 0 { size as usize } else { 0 };
    let shade = |index: usize, default| match palette[..known].get(index * 4..index * 4 + 3) {
        Some(&[red, green, blue]) => COLORREF(u32::from_le_bytes([red, green, blue, 0])),
        _ => default,
    };
    [shade(4, rgb(0x0067C0)), shade(1, rgb(0x4CC2FF))]
}

/// The `usual` color for text on `fill`, or the `other` one where nobody could read it.
fn ink_on(fill: COLORREF, usual: COLORREF, other: COLORREF) -> COLORREF {
    if contrast(usual, fill) >= TEXT_CONTRAST {
        usual
    } else {
        other
    }
}

/// The accent color that the user chose in Windows, in the shade for this theme, and the color of
/// text on it.
pub fn accent() -> (COLORREF, COLORREF) {
    let [light, dark] = *ACCENT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(|| accent_shades(ACCENT_KEY));
    let (white, black) = (rgb(0xFFFFFF), rgb(0x000000));
    match theme() {
        Theme::Light => (light, ink_on(light, white, black)),
        Theme::Dark => (dark, ink_on(dark, black, white)),
    }
}

// ---------------------------------------------------------------------------
// Text size (Windows Settings › Accessibility).
// ---------------------------------------------------------------------------

/// Where Windows keeps its text size setting, under `HKEY_CURRENT_USER`.
const ACCESSIBILITY_KEY: &str = r"Software\Microsoft\Accessibility";

/// Reads the text size in percent under `subkey`: 100 when it is missing, and never outside the
/// range that Windows offers.
fn text_size(subkey: &str) -> u32 {
    read_dword(subkey, "TextScaleFactor")
        .unwrap_or(100)
        .clamp(100, 225)
}

/// The Windows text size in percent.
fn text_scale() -> u32 {
    match TEXT_SCALE.load(Ordering::Acquire) {
        0 => {
            let scale = text_size(ACCESSIBILITY_KEY);
            TEXT_SCALE.store(scale, Ordering::Release);
            scale
        }
        known => known,
    }
}

/// The DPI at which a dialog lays itself out and draws, so that text and everything around it
/// follow the Windows text size: `dpi` enlarged by it, but only as far as a dialog of `width`
/// design pixels still fits into `room` device pixels.
pub fn text_dpi(dpi: u32, width: i32, room: i32) -> u32 {
    enlarged_dpi(dpi, text_scale(), width, room)
}

fn enlarged_dpi(dpi: u32, percent: u32, width: i32, room: i32) -> u32 {
    let widest = (room.max(0) * 96 / width) as u32;
    (dpi * percent / 100).min(widest).max(dpi)
}

// ---------------------------------------------------------------------------
// Typography — Segoe UI Variable pixel sizes and weights (GDI takes pixels).
// Body text and semibold section labels, as in Windows 11 dialogs.
// ---------------------------------------------------------------------------
pub const FONT_BODY_PX: i32 = 14;
pub const FONT_WEIGHT_SECTION: i32 = 600;

/// The modern Windows 11 UI face, with a Windows 10 fallback.
///
/// GDI silently substitutes a different face when the requested one is not
/// installed, so the choice is probed once and cached: asking for
/// "Segoe UI Variable Text" on Windows 10 would otherwise fall back to an
/// arbitrary default instead of the classic Segoe UI.
pub fn ui_face() -> &'static str {
    use std::sync::LazyLock;
    static FACE: LazyLock<&'static str> = LazyLock::new(|| {
        const MODERN: &str = "Segoe UI Variable Text";
        const CLASSIC: &str = "Segoe UI";
        pick_face(MODERN, CLASSIC, face_installed)
    });
    *FACE
}

/// `preferred` when `installed` reports it, otherwise `fallback`.
pub(crate) fn pick_face(
    preferred: &'static str,
    fallback: &'static str,
    installed: fn(&str) -> bool,
) -> &'static str {
    if installed(preferred) {
        preferred
    } else {
        fallback
    }
}

/// Creates a DPI-aware Segoe UI Variable font for native dialogs. The owner
/// must delete the returned GDI handle when its window closes.
pub fn create_ui_font(dpi: u32, pixels: i32, weight: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
        OUT_DEFAULT_PRECIS,
    };
    let face: Vec<u16> = ui_face().encode_utf16().chain(Some(0)).collect();
    unsafe {
        CreateFontW(
            -(pixels * dpi as i32 / 96),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            windows::core::PCWSTR(face.as_ptr()),
        )
    }
}

/// True when `face` resolves to itself on this system. GDI returns the
/// substituted face name, which is the only reliable installation probe.
pub fn face_installed(face: &str) -> bool {
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateFontW, DEFAULT_CHARSET,
        DEFAULT_PITCH, DeleteDC, DeleteObject, FW_NORMAL, GetTextFaceW, HGDIOBJ,
        OUT_DEFAULT_PRECIS, SelectObject,
    };
    let name: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return false;
        }
        let font = CreateFontW(
            -12,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            windows::core::PCWSTR(name.as_ptr()),
        );
        if font.is_invalid() {
            let _ = DeleteDC(dc);
            return false;
        }
        let previous = SelectObject(dc, HGDIOBJ(font.0));
        let mut buffer = [0u16; 64];
        let length = GetTextFaceW(dc, Some(&mut buffer));
        if !previous.is_invalid() {
            SelectObject(dc, previous);
        }
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(dc);
        // GetTextFaceW counts the terminator and returns 0 on failure: no name at
        // all can never be an installed face.
        let selected =
            String::from_utf16_lossy(&buffer[..(length.max(1) as usize - 1).min(buffer.len())]);
        !selected.is_empty() && selected.eq_ignore_ascii_case(face)
    }
}

// ---------------------------------------------------------------------------
// Metrics — compact Fluent layout grid, all values in 96-DPI pixels.
// ---------------------------------------------------------------------------
/// Visible corner radius of controls: buttons, edits, toolbar buttons.
pub const RADIUS_CONTROL: i32 = 4;
/// Visible corner radius of overlays: flyouts, panels, tooltips and toasts.
pub const RADIUS_OVERLAY: i32 = 8;

// ---------------------------------------------------------------------------
// Cache control — live theme, contrast and text size changes.
// ---------------------------------------------------------------------------

/// Drops the cached system settings so the next read asks Windows again.
pub fn invalidate_theme_cache() {
    THEME.store(0, Ordering::Release);
    CONTRAST.store(0, Ordering::Release);
    TEXT_SCALE.store(0, Ordering::Release);
    *ACCENT.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

// ---------------------------------------------------------------------------
// Window backdrop — dark title bars and Mica.
// ---------------------------------------------------------------------------

/// System backdrop type values passed with [`DWMWA_SYSTEMBACKDROP_TYPE`].
/// `BACKDROP_NONE` keeps the solid frame; `BACKDROP_MICA` enables Mica.
pub const BACKDROP_NONE: i32 = 1;
pub const BACKDROP_MICA: i32 = 2;
/// `DWMWA_SYSTEMBACKDROP_TYPE` — Windows 11, build 22621+.
pub const DWMWA_SYSTEMBACKDROP_TYPE: i32 = 38;
/// `DWMWA_USE_IMMERSIVE_DARK_MODE` — Windows 10 2004+, build 18985+.
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: i32 = 20;
/// The same attribute under its pre-2004 number.
const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_2004: i32 = 19;

/// Records `message` only the first time `flag` is raised; returns whether it did.
fn log_once(flag: &AtomicBool, message: &str) -> bool {
    let first = flag
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok();
    if first {
        crate::diagnostics::record("theme", message);
    }
    first
}

/// True when the OS understands [`DWMWA_SYSTEMBACKDROP_TYPE`] (Windows 11
/// 22H2+, build 22621). A registry read failure assumes "not supported".
pub fn backdrop_supported() -> bool {
    backdrop_supported_for(read_build_number())
}

/// The Windows build number from the registry, if it can be read.
pub(crate) fn read_build_number() -> Option<u32> {
    use std::ffi::c_void;
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    let subkey: Vec<u16> = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let value: Vec<u16> = "CurrentBuildNumber".encode_utf16().chain(Some(0)).collect();
    let mut data = [0u16; 32];
    let mut size = std::mem::size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            windows::core::PCWSTR(subkey.as_ptr()),
            windows::core::PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    (status.0 == 0)
        .then(|| {
            let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
            String::from_utf16(&data[..end])
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
        })
        .flatten()
}

/// The backdrop attribute needs build 22621; an unknown build assumes no support.
fn backdrop_supported_for(build: Option<u32>) -> bool {
    match build {
        Some(build) => build >= 22621,
        None => {
            log_once(
                &BACKDROP_CHECK_LOGGED,
                "CurrentBuildNumber is unavailable; assuming no system backdrop",
            );
            false
        }
    }
}

/// One `DwmSetWindowAttribute` call with a 4-byte payload; `false` when DWM
/// rejected the attribute.
unsafe fn set_window_attribute<T>(hwnd: HWND, attribute: i32, value: &T) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(attribute),
            std::ptr::from_ref(value).cast(),
            std::mem::size_of::<T>() as u32,
        )
        .is_ok()
    }
}

/// Applies the dark title bar and (when requested and supported) the Mica
/// backdrop to `hwnd`. Attribute failures are recorded once through
/// diagnostics instead of being swallowed; the window keeps its default look.
///
/// # Safety
/// `hwnd` must be a valid window handle.
pub unsafe fn apply_window_theme(hwnd: HWND, dark: bool, mica: bool) {
    unsafe {
        // Immersive dark mode is a BOOL (0/1) carried as a u32: attribute 20
        // on modern builds, 19 before Windows 10 2004.
        let dark_value: u32 = if dark { 1 } else { 0 };
        let dark_set = set_window_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_value)
            || set_window_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_2004, &dark_value);
        if !dark_set {
            log_once(
                &DWM_DARK_LOGGED,
                "DwmSetWindowAttribute failed for the immersive dark mode attribute",
            );
        }
        let backdrop = if mica && backdrop_supported() {
            BACKDROP_MICA
        } else {
            BACKDROP_NONE
        };
        if !set_window_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop) {
            log_once(
                &DWM_BACKDROP_LOGGED,
                "DwmSetWindowAttribute failed for the system backdrop attribute",
            );
        }
        // The window's own scroll bar.
        apply_control_theme(hwnd, dark, false);
        let _ = windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
            hwnd,
            Some(theme_child),
            windows::Win32::Foundation::LPARAM(dark as isize),
        );
    }
}

/// Native scroll bars, edits, combo and list boxes follow the window theme;
/// owner-drawn buttons and labels paint themselves from the tokens.
unsafe extern "system" fn theme_child(
    child: HWND,
    dark: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let mut class = [0u16; 64];
    let length =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(child, &mut class) };
    let name = String::from_utf16_lossy(&class[..length.max(0) as usize]).to_ascii_lowercase();
    let dark = dark.0 != 0;
    if matches!(name.as_str(), "edit" | "combobox") {
        apply_control_theme(child, dark, true);
    } else if matches!(name.as_str(), "listbox" | "combolbox") || name.starts_with("isolmass_") {
        // Our own containers carry WS_VSCROLL/WS_HSCROLL bars.
        apply_control_theme(child, dark, false);
    }
    true.into()
}

#[cfg(test)]
pub(crate) mod tests;
