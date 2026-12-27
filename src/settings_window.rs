//! Compact native settings dialog in one column: the capture shortcut and under it the settings in
//! groups, in the order in which a capture goes. The window has one height and scrolls. Every
//! change is stored at once.
use crate::drawing::{Look, text_width, with_font};
use crate::hotkey::{HotkeyConfig, PrintScreenOption};
use crate::i18n::LanguagePreference;
use crate::settings::{SaveFormat, Settings};
use crate::theme::ThemePreference;
use crate::ui::form::rows::{self, LINE, WIDTH};
use crate::ui::form::{self, combo, scale};
use crate::ui::scroll;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetMonitorInfoW, GetTextMetricsW, HBRUSH, HDC, HFONT, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    PAINTSTRUCT, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor, TEXTMETRICW,
    TRANSPARENT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, IsWindowEnabled, SetActiveWindow, SetFocus, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

mod layout;
mod shortcut;

const SETTINGS_CLASS_NAME: PCWSTR = w!("isolmaSS_SettingsClass");
/// Posted when the user is done with the combo box `wparam`: `lparam` is 1 for a choice and 0 for a
/// cancelled list. Its list is still open while Windows reports either.
const WM_SELECTION_ENDED: u32 = WM_APP + 130;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateStatus {
    Idle,
    Busy,
    Ready,
}

pub struct SettingsWindowState {
    /// The settings as they are stored; the controls show nothing else.
    settings: Settings,
    /// Whether the caller has to apply `settings`.
    saved: bool,
    /// Stores the settings: [`save_settings`], or in a test what leaves the registry alone.
    save: fn(&mut Settings) -> std::result::Result<(), String>,
    update_status: UpdateStatus,
    /// What came of the last check for updates, in English and empty before the first one, and the
    /// version that takes the place of `{}` in it.
    update_message: (&'static str, String),
    update_frame: u8,
    recording_hotkey: bool,
    original_hotkey: HotkeyConfig,
    print_screen: PrintScreenOption,
    /// The scale of everything in the window: the DPI, enlarged by the Windows text size.
    dpi: u32,
    owner: Option<HWND>,
    font: HFONT,
    small_font: HFONT,
    heading_font: HFONT,
    /// The lines between the rows, painted behind the controls.
    lines: Vec<i32>,
    page_brush: HBRUSH,
    input_brush: HBRUSH,
}

impl SettingsWindowState {
    fn new(current: &Settings, owner: Option<HWND>) -> Self {
        Self {
            settings: current.clone(),
            saved: false,
            save: save_settings,
            update_status: UpdateStatus::Idle,
            update_message: ("", String::new()),
            update_frame: 0,
            recording_hotkey: false,
            original_hotkey: current.hotkey.clone(),
            print_screen: PrintScreenOption::Hidden,
            dpi: 96,
            owner,
            font: HFONT::default(),
            small_font: HFONT::default(),
            heading_font: HFONT::default(),
            lines: Vec::new(),
            page_brush: HBRUSH::default(),
            input_brush: HBRUSH::default(),
        }
    }

    /// The settings for the caller to apply, `None` when nothing was changed.
    fn outcome(&self) -> Option<Settings> {
        self.saved.then(|| {
            let mut settings = self.settings.clone();
            // The update prompt stores a skipped version on its own.
            adopt_stored(&mut settings);
            settings
        })
    }

    fn refresh_brushes(&mut self) {
        let palette = form::palette();
        delete_objects([self.page_brush.0, self.input_brush.0]);
        unsafe {
            self.page_brush = CreateSolidBrush(palette.page);
            self.input_brush = CreateSolidBrush(palette.control);
        }
    }

    fn fonts(&self) -> [*mut std::ffi::c_void; 3] {
        [self.font.0, self.small_font.0, self.heading_font.0]
    }

    fn refresh_fonts(&mut self, hwnd: HWND) {
        let previous = self.fonts();
        let font = |(size, weight)| crate::theme::create_ui_font(self.dpi, size, weight);
        self.font = font(form::LABEL);
        self.small_font = font(form::SMALL);
        self.heading_font = font(form::HEADING);
        for id in ALL_CONTROLS {
            let font = if SMALL_TEXT_IDS.contains(id) {
                self.small_font
            } else if HEADING_IDS.contains(id) {
                self.heading_font
            } else {
                self.font
            };
            if let Some(child) = control(hwnd, *id) {
                unsafe {
                    SendMessageW(child, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                }
            }
        }
        delete_objects(previous);
    }
}

fn delete_objects<const N: usize>(objects: [*mut std::ffi::c_void; N]) {
    for object in objects.into_iter().filter(|object| !object.is_null()) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(object));
        }
    }
}

impl Drop for SettingsWindowState {
    fn drop(&mut self) {
        delete_objects(self.fonts());
        delete_objects([self.page_brush.0, self.input_brush.0]);
    }
}

const ID_BROWSE: i32 = 102;
const ID_CHECK_UPDATE: i32 = 103;
const ID_FOLDER_LABEL: i32 = 104;
/// The version, and what came of the last check for updates.
const ID_UPDATE_STATUS: i32 = 108;
const ID_UPDATE_PROGRESS: i32 = 109;
const ID_OPEN_CLOUD: i32 = 110;
const ID_CLOUD_STATUS: i32 = 111;
/// Notes under a control: what is wrong with the shortcut, and the PrintScreen
/// option of Windows.
const ID_HOTKEY_NOTE: i32 = 114;
const ID_PRINT_SCREEN_NOTE: i32 = 117;
const ID_HOTKEY_RECORD: i32 = 200;
/// Switches the PrintScreen option of Windows.
const ID_PRINT_SCREEN: i32 = 201;

/// The controls whose text is fixed apart from the language; [`fixed_text`] gives it.
/// The controls that show values are set elsewhere.
const FIXED_TEXT_IDS: [i32; 19] = [
    ID_HEADING_CAPTURE,
    ID_HEADING_SAVING,
    ID_HEADING_SHARING,
    ID_HEADING_APP,
    ID_LABEL_FOLDER,
    ID_LABEL_MAGNIFIER,
    ID_LABEL_CLOUD,
    ID_LABEL_FORMAT,
    ID_LABEL_QUALITY,
    ID_LABEL_THEME,
    ID_LABEL_LANGUAGE,
    ID_BROWSE,
    ID_CHECK_UPDATE,
    ID_WINDOW_SNAP,
    ID_CLOSE_AFTER_ACTION,
    ID_START_WITH_WINDOWS,
    ID_NOTIFY_AFTER_SAVE,
    ID_SAVE_COPIES,
    ID_CHECK_UPDATES,
];

/// The text of a control from [`FIXED_TEXT_IDS`] in the current language. A link shows only a part
/// of it, from [`link`].
fn fixed_text(id: i32) -> &'static str {
    match id {
        ID_HEADING_CAPTURE => crate::i18n::t("Capture"),
        ID_HEADING_SAVING => crate::i18n::t("Copying and saving"),
        ID_HEADING_SHARING => crate::i18n::t("Sharing"),
        ID_HEADING_APP => crate::i18n::t("App"),
        ID_LABEL_FOLDER => crate::i18n::t("Folder"),
        ID_LABEL_MAGNIFIER => crate::i18n::t("Magnifier"),
        ID_LABEL_CLOUD => crate::i18n::t("Cloudflare sharing"),
        ID_LABEL_FORMAT => crate::i18n::t("Format"),
        ID_LABEL_QUALITY => crate::i18n::t("JPEG quality"),
        ID_LABEL_THEME => crate::i18n::t("Theme"),
        ID_LABEL_LANGUAGE => crate::i18n::t("Language"),
        ID_BROWSE => crate::i18n::t("Change folder"),
        ID_CHECK_UPDATE => crate::i18n::t("Check for updates"),
        ID_WINDOW_SNAP => crate::i18n::t("Click a window to select it"),
        ID_CLOSE_AFTER_ACTION => crate::i18n::t("Close the editor after copying or saving"),
        ID_START_WITH_WINDOWS => crate::i18n::t("Start with Windows"),
        ID_NOTIFY_AFTER_SAVE => crate::i18n::t("Notify after saving"),
        ID_SAVE_COPIES => crate::i18n::t("Save copied screenshots too"),
        ID_CHECK_UPDATES => crate::i18n::t("Check for updates automatically"),
        _ => "",
    }
}

/// The text that the link `id` shows. The label of the row says what it changes; a screen reader
/// reads that from the text of the window, which contains this one.
fn link(settings: &Settings, id: i32) -> &'static str {
    match id {
        ID_BROWSE => crate::i18n::t("Change"),
        ID_CHECK_UPDATE => crate::i18n::t("Check"),
        _ if settings.cloud_url.is_some() => crate::i18n::t("Manage"),
        _ => crate::i18n::t("Connect"),
    }
}

/// Whether the link `id` does nothing for now, because an update is already on its way. It is not
/// disabled, so that it keeps the focus: the window would scroll to the control that gets it.
fn is_resting(state: &SettingsWindowState, id: i32) -> bool {
    id == ID_CHECK_UPDATE && state.update_status != UpdateStatus::Idle
}

/// Whether the pointer is a hand over the control `child`.
fn is_active_link(state: &SettingsWindowState, child: HWND) -> bool {
    let id = unsafe { GetDlgCtrlID(child) };
    LINK_IDS.contains(&id) && !is_resting(state, id)
}

/// The controls with text in the small type.
const SMALL_TEXT_IDS: [i32; 2] = [ID_HOTKEY_NOTE, ID_PRINT_SCREEN_NOTE];
/// The controls that show a link, over which the pointer is a hand.
const LINK_IDS: [i32; 4] = [ID_HOTKEY_RECORD, ID_BROWSE, ID_OPEN_CLOUD, ID_CHECK_UPDATE];

const ID_WINDOW_SNAP: i32 = 400;
const ID_CLOSE_AFTER_ACTION: i32 = 401;
const ID_START_WITH_WINDOWS: i32 = 402;
const ID_NOTIFY_AFTER_SAVE: i32 = 403;
const ID_CHECK_UPDATES: i32 = 404;
const ID_SAVE_COPIES: i32 = 405;
/// The settings that are on or off, drawn as switches.
const TOGGLES: std::ops::RangeInclusive<i32> = ID_WINDOW_SNAP..=ID_SAVE_COPIES;
const ID_THEME: i32 = 406;
const ID_LANGUAGE: i32 = 407;
const ID_MAGNIFIER: i32 = 501;
const ID_FORMAT: i32 = 600;
const ID_QUALITY: i32 = 610;
const COMBO_IDS: [i32; 5] = [ID_MAGNIFIER, ID_FORMAT, ID_QUALITY, ID_LANGUAGE, ID_THEME];

const ID_LABEL_FORMAT: i32 = 706;
const ID_LABEL_QUALITY: i32 = 707;
const ID_LABEL_FOLDER: i32 = 709;
const ID_LABEL_THEME: i32 = 716;
const ID_LABEL_LANGUAGE: i32 = 717;
const ID_LABEL_MAGNIFIER: i32 = 718;
const ID_LABEL_CLOUD: i32 = 719;

const ID_HEADING_CAPTURE: i32 = 720;
const ID_HEADING_SAVING: i32 = 721;
const ID_HEADING_SHARING: i32 = 722;
const ID_HEADING_APP: i32 = 723;
/// The names of the groups of rows.
const HEADING_IDS: std::ops::RangeInclusive<i32> = ID_HEADING_CAPTURE..=ID_HEADING_APP;

const ALL_CONTROLS: &[i32] = &[
    ID_BROWSE,
    ID_CHECK_UPDATE,
    ID_FOLDER_LABEL,
    ID_UPDATE_STATUS,
    ID_UPDATE_PROGRESS,
    ID_OPEN_CLOUD,
    ID_HOTKEY_RECORD,
    ID_WINDOW_SNAP,
    ID_CLOSE_AFTER_ACTION,
    ID_START_WITH_WINDOWS,
    ID_NOTIFY_AFTER_SAVE,
    ID_SAVE_COPIES,
    ID_CHECK_UPDATES,
    ID_THEME,
    ID_LANGUAGE,
    ID_MAGNIFIER,
    ID_FORMAT,
    ID_QUALITY,
    ID_LABEL_MAGNIFIER,
    ID_LABEL_FORMAT,
    ID_LABEL_QUALITY,
    ID_LABEL_FOLDER,
    ID_LABEL_THEME,
    ID_LABEL_LANGUAGE,
    ID_LABEL_CLOUD,
    ID_CLOUD_STATUS,
    ID_HOTKEY_NOTE,
    ID_PRINT_SCREEN_NOTE,
    ID_PRINT_SCREEN,
    ID_HEADING_CAPTURE,
    ID_HEADING_SAVING,
    ID_HEADING_SHARING,
    ID_HEADING_APP,
];

const QUALITIES: [u8; 3] = [80, 90, 100];

/// The design pixels that have room for `value` device pixels.
fn unscale(value: i32, dpi: u32) -> i32 {
    (value * 96 + dpi as i32 - 1) / dpi as i32
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn create_control(
    parent: HWND,
    class_name: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    id: i32,
) -> Result<HWND> {
    let text = wide_string(text);
    unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            parent,
            HMENU(id as *mut std::ffi::c_void),
            HINSTANCE::default(),
            None,
        )
    }
}

fn create_button(parent: HWND, id: i32, text: &str, style: i32) -> Result<HWND> {
    create_control(
        parent,
        w!("BUTTON"),
        text,
        WINDOW_STYLE(style as u32 | WS_TABSTOP.0),
        id,
    )
}

fn create_combo(parent: HWND, id: i32) -> Result<HWND> {
    create_control(
        parent,
        w!("COMBOBOX"),
        "",
        WINDOW_STYLE(WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32),
        id,
    )
}

/// Design pixels the text of note `id` needs when word-wrapped to `width`
/// design pixels in the note's font, 0 while it is empty.
fn measure_note(hwnd: HWND, dpi: u32, id: i32, width: i32) -> i32 {
    let Some(note) = control(hwnd, id) else {
        return 0;
    };
    let length = unsafe { GetWindowTextLengthW(note) }.max(0) as usize;
    if length == 0 {
        return 0;
    }
    let mut text = vec![0u16; length + 1];
    let copied = unsafe { GetWindowTextW(note, &mut text) }.max(0) as usize;
    text.truncate(copied);
    let font = HGDIOBJ(unsafe { SendMessageW(note, WM_GETFONT, WPARAM(0), LPARAM(0)) }.0 as *mut _);
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(width, dpi),
        bottom: 0,
    };
    unsafe {
        let dc = GetDC(hwnd);
        let previous = SelectObject(dc, font);
        DrawTextW(
            dc,
            &mut text,
            &mut rect,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, previous);
        ReleaseDC(hwnd, dc);
    }
    unscale(rect.bottom, dpi)
}

/// Device pixels between the top of the version's row of text and the text. Windows centers only a
/// text of one line in its height, like the link beside it, and this one wraps.
fn above_version(hwnd: HWND, dpi: u32) -> i32 {
    let mut metrics = TEXTMETRICW::default();
    let (size, weight) = form::LABEL;
    unsafe {
        let dc = GetDC(hwnd);
        with_font(dc, -scale(size, dpi), weight, || {
            let _ = GetTextMetricsW(dc, &mut metrics);
        });
        ReleaseDC(hwnd, dc);
    }
    (scale(LINE, dpi) - metrics.tmHeight) / 2
}

/// Design pixels that the text of the link `id` is wide.
fn link_width(hwnd: HWND, state: &SettingsWindowState, id: i32) -> i32 {
    let text: Vec<u16> = link(&state.settings, id).encode_utf16().collect();
    let width = unsafe {
        let dc = GetDC(hwnd);
        let width = text_width(dc, &text, state.dpi, form::LABEL);
        ReleaseDC(hwnd, dc);
        width
    };
    unscale(width, state.dpi)
}

fn control(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(hwnd, id) }.ok()
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    if let Some(child) = control(hwnd, id) {
        let text = wide_string(text);
        unsafe {
            let _ = SetWindowTextW(child, PCWSTR(text.as_ptr()));
        }
    }
}

/// Lays the window out where it is, after its content has changed.
fn relayout(hwnd: HWND, state: &mut SettingsWindowState) {
    lay_out(hwnd, state, state.dpi, scroll::Place::Keep);
}

/// Shows the controls that the state calls for, each at its place at the scale of the window. That
/// of the layout before was `previous`.
fn lay_out(hwnd: HWND, state: &mut SettingsWindowState, previous: u32, place: scroll::Place) {
    let dpi = state.dpi;
    let note = |id| match measure_note(hwnd, dpi, id, rows::TEXT) {
        0 => 0,
        height => height.max(layout::SMALL_LINE),
    };
    let check_link = link_width(hwnd, state, ID_CHECK_UPDATE);
    let beside_check = rows::before_link(check_link);
    let layout = layout::arrange(&layout::Measured {
        hotkey_note: note(ID_HOTKEY_NOTE),
        print_screen_note: note(ID_PRINT_SCREEN_NOTE),
        version: measure_note(hwnd, dpi, ID_UPDATE_STATUS, beside_check).max(LINE),
        folder_link: link_width(hwnd, state, ID_BROWSE),
        cloud_link: link_width(hwnd, state, ID_OPEN_CLOUD),
        check_link,
        jpeg: state.settings.save_format == SaveFormat::Jpeg,
        busy: state.update_status == UpdateStatus::Busy,
    });
    let above_version = above_version(hwnd, dpi);
    let controls: Vec<_> = ALL_CONTROLS
        .iter()
        .filter_map(|&id| {
            let bounds = layout.bounds(id).map(|bounds| {
                let drawn = layout::is_drawn(id);
                let (x, y, width, height) = rows::in_window(bounds, drawn, dpi);
                let down = if id == ID_UPDATE_STATUS {
                    above_version
                } else {
                    0
                };
                (x, y + down, width, height)
            });
            Some((control(hwnd, id)?, bounds))
        })
        .collect();
    // The new layout is painted with these lines.
    state.lines = layout.lines;
    let content = (scale(WIDTH, dpi), scale(layout.bottom, dpi));
    let view = Some(scale(rows::VIEW, dpi));
    scroll::lay_out(hwnd, &controls, content, view, (previous, dpi), place);
}

/// Paints the page and the lines between the rows.
fn paint_surface(hwnd: HWND, state: &SettingsWindowState, hdc: HDC) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
        let _ = FillRect(hdc, &client, state.page_brush);
    }
    let dpi = state.dpi;
    let color = form::palette().line;
    let (left, right) = rows::EDGES;
    let ends = (scale(left, dpi), scale(right, dpi));
    let scrolled = scroll::offset(hwnd);
    for &line in &state.lines {
        form::line(hdc, ends, scale(line, dpi) - scrolled, dpi, color);
    }
}

fn draw_button(draw: &windows::Win32::UI::Controls::NMCUSTOMDRAW, state: &SettingsWindowState) {
    let id = draw.hdr.idFrom as i32;
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(draw.hdr.hwndFrom, &mut rect);
        let _ = FillRect(draw.hdc, &rect, state.page_brush);
    }
    let palette = form::palette();
    let mut look = Look::from_custom_draw(draw);
    look.disabled |= is_resting(state, id);
    let canvas = form::Canvas {
        hdc: draw.hdc,
        rect,
        dpi: state.dpi,
        look,
        palette: &palette,
    };
    match id {
        ID_HOTKEY_RECORD if state.recording_hotkey => {
            let prompt = crate::i18n::t("Press the new shortcut");
            let texts = (crate::i18n::t("Esc cancels"), "");
            shortcut::draw(&canvas, &[prompt], texts, true);
        }
        ID_HOTKEY_RECORD => {
            let keys: Vec<&str> = state.settings.hotkey.description.split('+').collect();
            let caption = format!("{} · ", crate::i18n::t("Press to take a screenshot"));
            let texts = (caption.as_str(), crate::i18n::t("Change"));
            shortcut::draw(&canvas, &keys, texts, false);
        }
        ID_PRINT_SCREEN => canvas.button(print_screen_texts(state.print_screen).1, palette.text),
        ID_UPDATE_PROGRESS => canvas.progress(state.update_frame),
        _ if TOGGLES.contains(&id) => canvas.switch(fixed_text(id)),
        _ => canvas.link(link(&state.settings, id), palette.link),
    }
}

/// Creates the controls in the order of Tab. Each label comes right before its control, which takes
/// its accessible name from it.
fn create_settings_controls(hwnd: HWND) -> Result<()> {
    // The SS_* styles of a STATIC control.
    const CENTER: u32 = 0x0001;
    const RIGHT: u32 = 0x0002;
    const NO_PREFIX: u32 = 0x0080;
    const CENTER_VERTICALLY: u32 = 0x0200;
    const END_ELLIPSIS: u32 = 0x4000;
    let text = |id, text, style| create_control(hwnd, w!("STATIC"), text, WINDOW_STYLE(style), id);
    // Centred in its height like the text that is drawn in the control beside it.
    let label = |id| text(id, fixed_text(id), CENTER_VERTICALLY);
    let value = |id, style| text(id, "", RIGHT | CENTER_VERTICALLY | style);
    let button = |id, style| create_button(hwnd, id, fixed_text(id), style);
    let toggle = |id| button(id, BS_AUTOCHECKBOX);
    let combo = |label_id, id| {
        label(label_id)?;
        create_combo(hwnd, id)
    };

    // BS_NOTIFY reports BN_KILLFOCUS, which ends a recording in progress.
    button(ID_HOTKEY_RECORD, BS_PUSHBUTTON | BS_NOTIFY)?;
    text(ID_HOTKEY_NOTE, "", CENTER)?;
    text(ID_PRINT_SCREEN_NOTE, "", CENTER)?;
    button(ID_PRINT_SCREEN, BS_PUSHBUTTON)?;

    label(ID_HEADING_CAPTURE)?;
    toggle(ID_WINDOW_SNAP)?;
    combo(ID_LABEL_MAGNIFIER, ID_MAGNIFIER)?;

    label(ID_HEADING_SAVING)?;
    label(ID_LABEL_FOLDER)?;
    // The name of a folder can contain an "&".
    value(ID_FOLDER_LABEL, NO_PREFIX | END_ELLIPSIS)?;
    button(ID_BROWSE, BS_PUSHBUTTON)?;
    combo(ID_LABEL_FORMAT, ID_FORMAT)?;
    combo(ID_LABEL_QUALITY, ID_QUALITY)?;
    toggle(ID_SAVE_COPIES)?;
    toggle(ID_NOTIFY_AFTER_SAVE)?;
    toggle(ID_CLOSE_AFTER_ACTION)?;

    label(ID_HEADING_SHARING)?;
    label(ID_LABEL_CLOUD)?;
    value(ID_CLOUD_STATUS, 0)?;
    button(ID_OPEN_CLOUD, BS_PUSHBUTTON)?;

    label(ID_HEADING_APP)?;
    combo(ID_LABEL_LANGUAGE, ID_LANGUAGE)?;
    combo(ID_LABEL_THEME, ID_THEME)?;
    toggle(ID_START_WITH_WINDOWS)?;
    toggle(ID_CHECK_UPDATES)?;
    text(ID_UPDATE_STATUS, env!("CARGO_PKG_VERSION"), 0)?;
    button(ID_CHECK_UPDATE, BS_PUSHBUTTON)?;
    create_control(
        hwnd,
        w!("BUTTON"),
        "",
        WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_UPDATE_PROGRESS,
    )?;
    Ok(())
}

/// Draws the closed combo boxes and keeps their height for the scale `dpi`.
fn fit_combos(hwnd: HWND, dpi: u32) {
    for id in COMBO_IDS {
        if let Some(combo) = control(hwnd, id) {
            combo::attach(combo, dpi);
        }
    }
}

/// Fills a combo box with `(value, label)` items and selects the one of the stored setting.
fn fill_combo(hwnd: HWND, settings: &Settings, id: i32, items: &[(i64, String)]) {
    let Some(combo) = control(hwnd, id) else {
        return;
    };
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    for (index, (value, text)) in items.iter().enumerate() {
        let text = wide_string(text);
        unsafe {
            SendMessageW(
                combo,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(text.as_ptr() as isize),
            );
            SendMessageW(
                combo,
                CB_SETITEMDATA,
                WPARAM(index),
                LPARAM(*value as isize),
            );
        }
    }
    select_stored(hwnd, settings, id);
}

/// Selects the entry of the stored setting in the combo box `id`.
fn select_stored(hwnd: HWND, settings: &Settings, id: i32) {
    let Some(combo) = control(hwnd, id) else {
        return;
    };
    let stored = stored_choice(settings, id);
    let count = unsafe { SendMessageW(combo, CB_GETCOUNT, WPARAM(0), LPARAM(0)) }
        .0
        .max(0);
    let index = (0..count as usize).find(|&index| {
        let value = unsafe { SendMessageW(combo, CB_GETITEMDATA, WPARAM(index), LPARAM(0)) };
        value.0 as i64 == stored
    });
    unsafe {
        SendMessageW(
            combo,
            CB_SETCURSEL,
            WPARAM(index.unwrap_or(usize::MAX)),
            LPARAM(0),
        );
    }
}

fn combo_value(hwnd: HWND, id: i32) -> Option<i64> {
    let combo = control(hwnd, id)?;
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    if index < 0 {
        return None;
    }
    Some(unsafe { SendMessageW(combo, CB_GETITEMDATA, WPARAM(index as usize), LPARAM(0)).0 } as i64)
}

fn set_check(hwnd: HWND, id: i32, checked: bool) {
    if let Some(control) = control(hwnd, id) {
        unsafe {
            SendMessageW(
                control,
                BM_SETCHECK,
                WPARAM(if checked {
                    windows::Win32::UI::Controls::BST_CHECKED.0 as usize
                } else {
                    windows::Win32::UI::Controls::BST_UNCHECKED.0 as usize
                }),
                LPARAM(0),
            );
        }
    }
}

/// Names the shortcut button for a screen reader; the window draws it from the settings.
fn refresh_hotkey(hwnd: HWND, settings: &Settings) {
    let name = format!(
        "{}: {} · {}",
        settings.hotkey.description,
        crate::i18n::t("Press to take a screenshot"),
        crate::i18n::t("Change")
    );
    set_text(hwnd, ID_HOTKEY_RECORD, &name);
}

fn refresh_cloud(hwnd: HWND, settings: &Settings) {
    let (status, link) = if settings.cloud_url.is_some() {
        (
            crate::i18n::t("Connected"),
            crate::i18n::t("Manage Cloudflare sharing"),
        )
    } else {
        (
            crate::i18n::t("Not connected"),
            crate::i18n::t("Connect to Cloudflare"),
        )
    };
    set_text(hwnd, ID_CLOUD_STATUS, status);
    set_text(hwnd, ID_OPEN_CLOUD, link);
}

/// [`refresh_cloud`] in the open window, where the link takes the room that it needs.
fn show_cloud(hwnd: HWND, state: &mut SettingsWindowState) {
    refresh_cloud(hwnd, &state.settings);
    relayout(hwnd, state);
}

/// The item data of the entry that stands for the stored setting in the combo box `id`.
fn stored_choice(settings: &Settings, id: i32) -> i64 {
    match id {
        ID_MAGNIFIER => settings.magnifier_zoom.into(),
        ID_FORMAT => (settings.save_format == SaveFormat::Jpeg).into(),
        ID_QUALITY => settings.jpeg_quality.into(),
        ID_THEME => match settings.theme_preference {
            ThemePreference::System => 0,
            ThemePreference::Light => 1,
            ThemePreference::Dark => 2,
        },
        _ => language_choice(settings.language),
    }
}

/// Fills the drop-down lists in the current language, each with its setting selected. A value
/// outside the presets (hand-edited settings) is kept as an extra item.
fn fill_choice_combos(hwnd: HWND, settings: &Settings) {
    fill_combo(
        hwnd,
        settings,
        ID_MAGNIFIER,
        &[
            (0, crate::i18n::t("Off").into()),
            (4, "4×".into()),
            (8, "8×".into()),
            (12, "12×".into()),
        ],
    );
    fill_combo(
        hwnd,
        settings,
        ID_FORMAT,
        &[(0, "PNG".into()), (1, "JPEG".into())],
    );
    let mut qualities: Vec<(i64, String)> = QUALITIES
        .iter()
        .map(|value| (*value as i64, crate::i18n::tf("{}%", &[value])))
        .collect();
    if !QUALITIES.contains(&settings.jpeg_quality) {
        qualities.push((
            settings.jpeg_quality as i64,
            crate::i18n::tf("{}%", &[&settings.jpeg_quality]),
        ));
    }
    fill_combo(hwnd, settings, ID_QUALITY, &qualities);
    fill_combo(
        hwnd,
        settings,
        ID_THEME,
        &[
            (0, crate::i18n::t("System").into()),
            (1, crate::i18n::t("Light").into()),
            (2, crate::i18n::t("Dark").into()),
        ],
    );
    fill_combo(
        hwnd,
        settings,
        ID_LANGUAGE,
        &[
            (0, crate::i18n::t("Windows language").into()),
            (1, "English".into()),
            (2, "Türkçe".into()),
        ],
    );
}

/// The item data of the language drop-down entry for a preference.
fn language_choice(language: LanguagePreference) -> i64 {
    match language {
        LanguagePreference::System => 0,
        LanguagePreference::English => 1,
        LanguagePreference::Turkish => 2,
    }
}

/// The preference of a language drop-down entry; the inverse of [`language_choice`].
fn language_from_choice(value: i64) -> LanguagePreference {
    match value {
        1 => LanguagePreference::English,
        2 => LanguagePreference::Turkish,
        _ => LanguagePreference::System,
    }
}

/// Shows the stored settings in all controls. None of them reports that as a change.
fn initialize_control_values(hwnd: HWND, settings: &Settings) {
    refresh_hotkey(hwnd, settings);
    fill_choice_combos(hwnd, settings);
    set_check(hwnd, ID_WINDOW_SNAP, settings.enable_window_snap);
    set_check(hwnd, ID_CLOSE_AFTER_ACTION, settings.close_after_action);
    set_check(hwnd, ID_START_WITH_WINDOWS, settings.start_with_windows);
    set_check(hwnd, ID_NOTIFY_AFTER_SAVE, settings.notify_after_save);
    set_check(hwnd, ID_SAVE_COPIES, settings.save_copies);
    set_check(hwnd, ID_CHECK_UPDATES, settings.check_updates_automatically);
    update_folder_label(hwnd, &settings.save_directory);
    refresh_cloud(hwnd, settings);
}

/// Shows the name of the folder, or all of the path of a drive, which has none.
fn update_folder_label(hwnd: HWND, path: &Path) {
    let name = path.file_name().unwrap_or(path.as_os_str());
    set_text(hwnd, ID_FOLDER_LABEL, &name.to_string_lossy());
}

/// Shows the translated `message` after the version if `owner` is the Settings window; returns
/// whether it is.
pub(crate) fn report_update_status(
    owner: HWND,
    message: &'static str,
    status: UpdateStatus,
) -> bool {
    report_update_version(owner, message, "", status)
}

/// [`report_update_status`] with a `version` in the place of `{}` in the message.
pub(crate) fn report_update_version(
    owner: HWND,
    message: &'static str,
    version: &str,
    status: UpdateStatus,
) -> bool {
    if control(owner, ID_UPDATE_STATUS).is_none() {
        return false;
    }
    let state_ptr = unsafe { GetWindowLongPtrW(owner, GWLP_USERDATA) } as *mut SettingsWindowState;
    let Some(state) = (unsafe { state_ptr.as_mut() }) else {
        return false;
    };
    set_update_status(owner, state, (message, version), status);
    true
}

fn set_update_status(
    owner: HWND,
    state: &mut SettingsWindowState,
    (message, version): (&'static str, &str),
    status: UpdateStatus,
) {
    let was_busy = state.update_status == UpdateStatus::Busy;
    state.update_status = status;
    if status == UpdateStatus::Busy && !was_busy {
        state.update_frame = 0;
        if unsafe { SetTimer(owner, 2, 75, None) } == 0 {
            crate::diagnostics::record(
                "settings update progress",
                "Could not start progress animation.",
            );
        }
    } else if status != UpdateStatus::Busy && was_busy {
        unsafe {
            let _ = KillTimer(owner, 2);
        }
    }
    state.update_message = (crate::i18n::english_of(message), version.to_owned());
    refresh_update_message(owner, state);
    let row = control(owner, ID_UPDATE_STATUS).filter(|row| scroll::shows(owner, *row));
    // The progress bar comes and goes with the check, and the message makes room for itself.
    relayout(owner, state);
    if let Some(row) = row {
        // The last row grows down out of the window with a longer message.
        scroll::reveal(owner, row);
    }
}

/// Shows the version of isolmaSS and the update message in the current language.
fn refresh_update_message(hwnd: HWND, state: &SettingsWindowState) {
    let (message, ref version) = state.update_message;
    let mut text = env!("CARGO_PKG_VERSION").to_owned();
    if !message.is_empty() {
        text.push_str(" · ");
        text.push_str(&crate::i18n::tf(message, &[version]));
    }
    set_text(hwnd, ID_UPDATE_STATUS, &text);
}

fn apply_theme(hwnd: HWND, state: &mut SettingsWindowState) {
    crate::theme::set_preference(state.settings.theme_preference);
    form::theme_window(hwnd);
    state.refresh_brushes();
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::RedrawWindow(
            hwnd,
            None,
            None,
            windows::Win32::Graphics::Gdi::RDW_INVALIDATE
                | windows::Win32::Graphics::Gdi::RDW_ERASE
                | windows::Win32::Graphics::Gdi::RDW_FRAME
                | windows::Win32::Graphics::Gdi::RDW_ALLCHILDREN,
        );
    }
}

/// The setting that the control `id` changes, by its name in the settings file.
fn setting_of(id: i32) -> Option<&'static str> {
    Some(match id {
        ID_HOTKEY_RECORD => "hotkey",
        ID_MAGNIFIER => "magnifier_zoom",
        ID_WINDOW_SNAP => "enable_window_snap",
        ID_CLOSE_AFTER_ACTION => "close_after_action",
        ID_BROWSE => "save_directory",
        ID_FORMAT => "save_format",
        ID_QUALITY => "jpeg_quality",
        ID_SAVE_COPIES => "save_copies",
        ID_NOTIFY_AFTER_SAVE => "notify_after_save",
        ID_LANGUAGE => "language",
        ID_THEME => "theme_preference",
        ID_START_WITH_WINDOWS => "start_with_windows",
        ID_CHECK_UPDATES => "check_updates_automatically",
        _ => return None,
    })
}

/// What came of storing a change; the error is a text for the user.
type Stored<T> = std::result::Result<T, String>;

/// Changes the setting of the control `id` with `apply` and stores it; returns whether there was
/// something to store. A value that is chosen again counts only when the file holds one that this
/// version cannot read. After an error, the state and the controls have the stored values.
fn change(
    hwnd: HWND,
    state: &mut SettingsWindowState,
    id: i32,
    apply: impl FnOnce(&mut Settings),
) -> Stored<bool> {
    let mut settings = state.settings.clone();
    apply(&mut settings);
    let name = setting_of(id);
    let unread = name.is_some_and(|name| settings.unread.contains_key(name));
    if settings == state.settings && !unread {
        return Ok(false);
    }
    settings.chosen.extend(name);
    if let Err(error) = (state.save)(&mut settings) {
        initialize_control_values(hwnd, &state.settings);
        return Err(error);
    }
    // Storing takes over an address that was stored elsewhere meanwhile.
    let connection_changed = settings.cloud_url != state.settings.cloud_url;
    state.settings = settings;
    state.saved = true;
    if connection_changed {
        show_cloud(hwnd, state);
    }
    Ok(true)
}

/// Tells the user why a change was not stored.
fn report(hwnd: HWND, stored: Stored<()>) {
    if let Err(error) = stored {
        crate::ui::error(hwnd, crate::i18n::t("Could not save settings"), &error);
    }
}

/// Stores the entry that is selected in the combo box `id` and puts it into effect.
fn apply_selection(hwnd: HWND, state: &mut SettingsWindowState, id: i32) -> Stored<()> {
    let Some(value) = combo_value(hwnd, id) else {
        return Ok(());
    };
    let changed = change(hwnd, state, id, |settings| match id {
        ID_MAGNIFIER => settings.magnifier_zoom = value as u8,
        ID_FORMAT => {
            settings.save_format = if value == 1 {
                SaveFormat::Jpeg
            } else {
                SaveFormat::Png
            }
        }
        ID_QUALITY => settings.jpeg_quality = value as u8,
        ID_THEME => {
            settings.theme_preference = match value {
                1 => ThemePreference::Light,
                2 => ThemePreference::Dark,
                _ => ThemePreference::System,
            }
        }
        _ => settings.language = language_from_choice(value),
    })?;
    match id {
        ID_FORMAT if changed => {
            // JPEG has a quality, which is a row of its own.
            relayout(hwnd, state);
        }
        ID_THEME if changed => apply_theme(hwnd, state),
        ID_LANGUAGE if changed => apply_language(hwnd, state),
        _ => {}
    }
    Ok(())
}

/// Stores the switch `id`, which was just flipped.
fn apply_toggle(hwnd: HWND, state: &mut SettingsWindowState, id: i32) -> Stored<()> {
    change(hwnd, state, id, |settings| {
        let setting = match id {
            ID_WINDOW_SNAP => &mut settings.enable_window_snap,
            ID_CLOSE_AFTER_ACTION => &mut settings.close_after_action,
            ID_START_WITH_WINDOWS => &mut settings.start_with_windows,
            ID_NOTIFY_AFTER_SAVE => &mut settings.notify_after_save,
            ID_SAVE_COPIES => &mut settings.save_copies,
            _ => &mut settings.check_updates_automatically,
        };
        *setting = !*setting;
    })?;
    Ok(())
}

/// Takes over what other windows wrote straight to the settings file.
fn adopt_stored(settings: &mut Settings) {
    if let Err(error) = settings.adopt_stored_elsewhere() {
        crate::diagnostics::record("settings merge", &error.to_string());
    }
}

/// The text of a control as it is shown now.
fn control_text(hwnd: HWND, id: i32) -> String {
    let Some(child) = control(hwnd, id) else {
        return String::new();
    };
    let length = unsafe { GetWindowTextLengthW(child) }.max(0) as usize;
    let mut text = vec![0u16; length + 1];
    let copied = unsafe { GetWindowTextW(child, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..copied])
}

/// Switches the interface to the language chosen in the window: this window and,
/// through the shared language setting, the tray menu and icon tooltip.
fn apply_language(hwnd: HWND, state: &mut SettingsWindowState) {
    crate::i18n::set_preference(state.settings.language);
    retranslate(hwnd, state);
    crate::tray::apply_tooltip();
}

/// Sets every text of the window in the current language and fits the window to
/// the new text lengths. The values and the settings stay as they are.
fn retranslate(hwnd: HWND, state: &mut SettingsWindowState) {
    let title = wide_string(crate::i18n::t("isolmaSS Settings"));
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
    }
    for id in FIXED_TEXT_IDS {
        set_text(hwnd, id, fixed_text(id));
    }
    if !state.recording_hotkey {
        refresh_hotkey(hwnd, &state.settings);
    }
    // A refusal names the key the user pressed: it is not kept.
    refresh_shortcut_notes(hwnd, state, None);
    refresh_cloud(hwnd, &state.settings);
    refresh_update_message(hwnd, state);
    fill_choice_combos(hwnd, &state.settings);
    relayout(hwnd, state);
}

/// Starts listening for a new shortcut on the record button.
fn begin_recording(hwnd: HWND, state: &mut SettingsWindowState) {
    state.recording_hotkey = true;
    crate::hotkey::start_recording(hwnd);
    show_shortcut_notes(hwnd, state, None);
    let prompt = crate::i18n::t("Press the new shortcut");
    let name = format!("{prompt} · {}", crate::i18n::t("Esc cancels"));
    set_text(hwnd, ID_HOTKEY_RECORD, &name);
    if let Some(button) = control(hwnd, ID_HOTKEY_RECORD) {
        unsafe {
            let _ = SetFocus(button);
        }
    }
}

/// Stops listening and shows the shortcut again; no-op when not recording.
fn end_recording(hwnd: HWND, state: &mut SettingsWindowState) {
    if !state.recording_hotkey {
        return;
    }
    state.recording_hotkey = false;
    crate::hotkey::set_recording_window(None);
    refresh_hotkey(hwnd, &state.settings);
}

/// What Settings says about the PrintScreen option of Windows, and the button that switches it.
fn print_screen_texts(option: PrintScreenOption) -> (&'static str, &'static str) {
    match option {
        PrintScreenOption::Hidden => ("", ""),
        PrintScreenOption::TurnOff => (
            crate::i18n::t(
                "Windows opens its Snipping Tool with PrintScreen too. It can come up instead of isolmaSS, mainly over apps that run as administrator.",
            ),
            crate::i18n::t("Turn off in Windows"),
        ),
        PrintScreenOption::TurnOn => (
            crate::i18n::t(
                "The Windows option that opens the Snipping Tool with PrintScreen is off.",
            ),
            crate::i18n::t("Turn on in Windows"),
        ),
    }
}

/// Sets the notes under the shortcut: the `refusal` of a pressed shortcut, or else what the
/// user needs to know about the chosen one, and the PrintScreen option of Windows. Returns whether
/// the rows below have to move.
fn refresh_shortcut_notes(
    hwnd: HWND,
    state: &mut SettingsWindowState,
    refusal: Option<String>,
) -> bool {
    let shortcut = &state.settings.hotkey;
    let note = refusal
        .or_else(|| crate::hotkey::shortcut_note(shortcut, &state.original_hotkey))
        .unwrap_or_default();
    let print_screen = crate::hotkey::print_screen_option(shortcut);
    let (explanation, button) = print_screen_texts(print_screen);
    let changed = print_screen != state.print_screen || note != control_text(hwnd, ID_HOTKEY_NOTE);
    state.print_screen = print_screen;
    set_text(hwnd, ID_HOTKEY_NOTE, &note);
    set_text(hwnd, ID_PRINT_SCREEN_NOTE, explanation);
    set_text(hwnd, ID_PRINT_SCREEN, button);
    changed
}

/// [`refresh_shortcut_notes`] in the open window, which makes room for them.
fn show_shortcut_notes(hwnd: HWND, state: &mut SettingsWindowState, refusal: Option<String>) {
    if refresh_shortcut_notes(hwnd, state, refusal) {
        relayout(hwnd, state);
    }
}

/// Switches the PrintScreen option of Windows as the button offers.
fn switch_print_screen_option(hwnd: HWND, state: &mut SettingsWindowState) {
    let enable = state.print_screen == PrintScreenOption::TurnOn;
    if let Err(error) = crate::hotkey::set_windows_print_screen_option(enable) {
        crate::ui::error(
            hwnd,
            crate::i18n::t("Could not change the Windows setting"),
            &error.to_string(),
        );
    }
    // The key may be free for the shortcut now.
    crate::hotkey::refresh_listener();
    show_shortcut_notes(hwnd, state, None);
}

fn apply_button_action(hwnd: HWND, state: &mut SettingsWindowState, id: i32) -> Stored<()> {
    match id {
        ID_HOTKEY_RECORD => begin_recording(hwnd, state),
        ID_PRINT_SCREEN => switch_print_screen_option(hwnd, state),
        ID_BROWSE => match choose_folder(hwnd) {
            Ok(Some(path)) => {
                change(hwnd, state, id, |settings| settings.save_directory = path)?;
                update_folder_label(hwnd, &state.settings.save_directory);
            }
            Ok(None) => {}
            Err(error) => crate::ui::error(
                hwnd,
                crate::i18n::t("Could not open the folder"),
                &error.to_string(),
            ),
        },
        ID_OPEN_CLOUD => {
            if let Err(error) = crate::cloud_settings_window::show(&state.settings, hwnd) {
                crate::ui::error(
                    hwnd,
                    crate::i18n::t("Cloudflare settings"),
                    &error.to_string(),
                );
            }
            // The Cloudflare window stores its changes itself, whatever it returns.
            adopt_stored(&mut state.settings);
            show_cloud(hwnd, state);
        }
        ID_CHECK_UPDATE if !is_resting(state, id) => {
            let message = if crate::updater::run_manual_update_check() {
                crate::i18n::t("Checking for the latest signed release…")
            } else {
                crate::i18n::t("An update is already in progress…")
            };
            set_update_status(hwnd, state, (message, ""), UpdateStatus::Busy);
        }
        _ if TOGGLES.contains(&id) => apply_toggle(hwnd, state, id)?,
        _ => {}
    }
    Ok(())
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(answer) = crate::ui::dialog_message(hwnd, msg, wparam, lparam) {
        return answer;
    }
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsWindowState;
    if state_ptr.is_null() {
        if msg == WM_NCDESTROY {
            unsafe {
                let _ = KillTimer(hwnd, 1);
                let _ = KillTimer(hwnd, 2);
            }
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *state_ptr };
    match msg {
        WM_NCDESTROY => {
            crate::hotkey::finish_recording();
            unsafe {
                let _ = KillTimer(hwnd, 1);
                let _ = KillTimer(hwnd, 2);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_TIMER if wparam.0 == 1 => {
            crate::updater::poll(hwnd, false);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == 2 => {
            if state.update_status == UpdateStatus::Busy {
                state.update_frame = (state.update_frame + 1) % form::PROGRESS_STEPS;
                if let Some(progress) = control(hwnd, ID_UPDATE_PROGRESS) {
                    unsafe {
                        let _ = InvalidateRect(progress, None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_NOTIFY if lparam.0 != 0 => {
            use windows::Win32::UI::Controls::*;
            let header = unsafe { &*(lparam.0 as *const NMHDR) };
            if header.code == NM_CUSTOMDRAW {
                let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
                if draw.dwDrawStage == CDDS_PREPAINT {
                    draw_button(draw, state);
                    return LRESULT(CDRF_SKIPDEFAULT as isize);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            paint_surface(hwnd, state, hdc);
            unsafe {
                let _ = EndPaint(hwnd, &paint);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // The theme, a contrast theme with its colors, the accent color or the text size.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            crate::theme::invalidate_theme_cache();
            if msg == WM_SETTINGCHANGE && crate::theme::is_color_setting_change(lparam) {
                crate::theme::refresh_native_menus();
            }
            apply_theme(hwnd, state);
            follow_scale(hwnd, state);
            LRESULT(0)
        }
        WM_SIZE if wparam.0 == SIZE_RESTORED as usize => {
            follow_scale(hwnd, state);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut _);
            let palette = form::palette();
            unsafe {
                let _ = SetTextColor(hdc, palette.text);
                let _ = SetBkColor(hdc, palette.control);
            }
            LRESULT(state.input_brush.0 as isize)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let child = HWND(lparam.0 as *mut _);
            let id = unsafe { GetDlgCtrlID(child) };
            let hdc = HDC(wparam.0 as *mut _);
            let palette = form::palette();
            let ink = match id {
                ID_HOTKEY_NOTE => palette.critical,
                ID_PRINT_SCREEN_NOTE | ID_FOLDER_LABEL | ID_CLOUD_STATUS | ID_UPDATE_STATUS => {
                    palette.secondary
                }
                _ => palette.text,
            };
            unsafe {
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, ink);
            }
            LRESULT(state.page_brush.0 as isize)
        }
        WM_SETCURSOR
            if lparam.0 as u32 & 0xffff == HTCLIENT
                && is_active_link(state, HWND(wparam.0 as *mut _)) =>
        {
            unsafe {
                SetCursor(LoadCursorW(HINSTANCE::default(), IDC_HAND).unwrap_or_default());
            }
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            match (wparam.0 >> 16) as u32 {
                // Windows reports a choice from the open list when the list closes, and one in the
                // closed combo box with every key.
                code @ (CBN_SELENDOK | CBN_SELENDCANCEL) if COMBO_IDS.contains(&id) => unsafe {
                    let chosen = LPARAM((code == CBN_SELENDOK) as isize);
                    let _ = PostMessageW(hwnd, WM_SELECTION_ENDED, WPARAM(id as usize), chosen);
                },
                BN_KILLFOCUS if id == ID_HOTKEY_RECORD => end_recording(hwnd, state),
                BN_CLICKED => {
                    let stored = apply_button_action(hwnd, state, id);
                    report(hwnd, stored);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SELECTION_ENDED => {
            let id = wparam.0 as i32;
            if lparam.0 != 0 {
                let stored = apply_selection(hwnd, state, id);
                report(hwnd, stored);
            } else {
                // The arrow keys have moved the selection in the list, and Windows leaves it there.
                select_stored(hwnd, &state.settings, id);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let place = if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                scroll::Place::At(suggested.left, suggested.top)
            } else {
                // Still being set up: keep it centred at its new size.
                centered(state.owner)
            };
            rescale(hwnd, state, place);
            LRESULT(0)
        }
        crate::hotkey::WM_RECORD_HOTKEY => {
            if state.recording_hotkey {
                record_shortcut(hwnd, state, wparam.0 as u32, lparam.0 as u32);
            }
            LRESULT(0)
        }
        // A click on the bare dialog surface does not move the focus away
        // from the shortcut button, so it ends the recording itself.
        WM_LBUTTONDOWN => {
            end_recording(hwnd, state);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // Also what the message loop makes of Escape.
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn register_settings_class() -> Result<()> {
    static REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if REGISTERED.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(());
    }
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: HINSTANCE::default(),
        hIcon: crate::tray::app_icon(),
        hCursor: unsafe { LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default() },
        lpszClassName: SETTINGS_CLASS_NAME,
        hIconSm: crate::tray::app_icon_small(),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0
        && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
    {
        return Err(windows::core::Error::from_win32());
    }
    REGISTERED.store(true, std::sync::atomic::Ordering::Release);
    Ok(())
}

struct ModalOwner {
    hwnd: Option<HWND>,
    restore_enabled: bool,
}

impl ModalOwner {
    fn disable(hwnd: Option<HWND>) -> Self {
        let restore_enabled = hwnd.is_some_and(|owner| unsafe { IsWindowEnabled(owner).as_bool() });
        if let Some(owner) = hwnd.filter(|_| restore_enabled) {
            unsafe {
                let _ = EnableWindow(owner, false);
            }
        }
        Self {
            hwnd,
            restore_enabled,
        }
    }
}

impl Drop for ModalOwner {
    fn drop(&mut self) {
        if let Some(owner) = self
            .hwnd
            .filter(|owner| unsafe { IsWindow(*owner).as_bool() })
        {
            if self.restore_enabled {
                unsafe {
                    let _ = EnableWindow(owner, true);
                }
            }
            unsafe {
                let _ = SetActiveWindow(owner);
                let _ = SetForegroundWindow(owner);
            }
        }
    }
}

const WINDOW_STYLE_FLAGS: WINDOW_STYLE =
    WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

/// The scale for the content of the window on the screen it is on.
fn current_scale(hwnd: HWND) -> u32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    crate::ui::dialog_dpi(hwnd, dpi, WIDTH)
}

/// Draws and lays out everything at the current scale.
fn rescale(hwnd: HWND, state: &mut SettingsWindowState, place: scroll::Place) {
    let previous = std::mem::replace(&mut state.dpi, current_scale(hwnd));
    state.refresh_fonts(hwnd);
    fit_combos(hwnd, state.dpi);
    lay_out(hwnd, state, previous, place);
}

/// Follows a changed Windows text size; a minimized window does when it is restored.
fn follow_scale(hwnd: HWND, state: &mut SettingsWindowState) {
    if !unsafe { IsIconic(hwnd) }.as_bool() && current_scale(hwnd) != state.dpi {
        rescale(hwnd, state, scroll::Place::Keep);
    }
}

/// Where the dialog opens: the work area of the monitor that holds its owner
/// (or the cursor) and the rectangle it is centred on.
struct Placement {
    work: RECT,
    anchor: RECT,
}

fn dialog_placement(owner: Option<HWND>) -> Option<Placement> {
    let visible_owner = owner.filter(|candidate| unsafe { IsWindowVisible(*candidate).as_bool() });
    let monitor = match visible_owner {
        Some(owner) => unsafe { MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST) },
        None => {
            let mut cursor = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cursor);
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
            }
        }
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        return None;
    }
    let work = info.rcWork;
    let mut anchor = work;
    if let Some(owner) = visible_owner
        && unsafe { GetWindowRect(owner, &mut anchor) }.is_err()
    {
        anchor = work;
    }
    Some(Placement { work, anchor })
}

/// Centres the dialog on its owner (or on the monitor under the cursor).
fn centered(owner: Option<HWND>) -> scroll::Place {
    dialog_placement(owner).map_or(scroll::Place::Keep, |Placement { work, anchor }| {
        scroll::Place::Centered { anchor, work }
    })
}

/// Creates the window for `state`, complete but hidden. The window uses the state to its end.
fn create_window(state: &mut SettingsWindowState) -> Result<crate::ui::OwnedWindow> {
    unsafe {
        use windows::Win32::UI::Controls::*;
        let init = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&init);
    }
    register_settings_class()?;
    crate::theme::set_preference(state.settings.theme_preference);
    crate::i18n::set_preference(state.settings.language);
    state.refresh_brushes();
    let owner = state.owner;
    // The window is created hidden on the monitor it will open on, so its DPI
    // is that monitor's and the layout below is already at the right scale.
    let origin = dialog_placement(owner).map_or((CW_USEDEFAULT, CW_USEDEFAULT), |place| {
        (place.work.left, place.work.top)
    });
    let hwnd = unsafe {
        CreateWindowExW(
            // A taskbar button even when owned by the tray or the editor.
            WS_EX_APPWINDOW,
            SETTINGS_CLASS_NAME,
            &windows::core::HSTRING::from(crate::i18n::t("isolmaSS Settings")),
            WINDOW_STYLE_FLAGS,
            origin.0,
            origin.1,
            WIDTH,
            600,
            owner.unwrap_or_default(),
            None,
            HINSTANCE::default(),
            None,
        )?
    };
    let window = crate::ui::OwnedWindow(hwnd);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_mut(state) as isize);
    }
    state.dpi = current_scale(hwnd);
    create_settings_controls(hwnd)?;
    state.refresh_fonts(hwnd);
    fit_combos(hwnd, state.dpi);
    initialize_control_values(hwnd, &state.settings);
    refresh_shortcut_notes(hwnd, state, None);
    form::theme_window(hwnd);
    lay_out(hwnd, state, state.dpi, centered(owner));
    Ok(window)
}

/// Shows Settings until the user closes it. Every change is stored by then; the settings come back
/// for the caller to apply, and `None` when nothing was changed.
pub fn show_settings_dialog(current: &Settings, owner: Option<HWND>) -> Result<Option<Settings>> {
    crate::diagnostics::record("settings", "Opening settings window");
    let mut state = Box::new(SettingsWindowState::new(current, owner));
    let window = create_window(&mut state)?;
    let hwnd = window.0;
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let _modal_owner = ModalOwner::disable(owner);
    if unsafe { SetTimer(hwnd, 1, 350, None) } == 0 {
        crate::diagnostics::record(
            "settings update polling",
            "Could not start update polling timer",
        );
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    crate::ui::bring_to_front(hwnd);
    if let Some(first) = control(hwnd, ID_HOTKEY_RECORD) {
        unsafe {
            let _ = SetFocus(first);
        }
    }
    crate::diagnostics::record("settings", "Window activated");

    crate::ui::window_loop(hwnd, crate::ui::WindowKind::Settings)?;
    Ok(state.outcome())
}

fn choose_folder(owner: HWND) -> Result<Option<PathBuf>> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? };
    unsafe {
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(&windows::core::HSTRING::from(crate::i18n::t(
            "Choose the screenshots folder",
        )))?;
    }
    if let Err(error) = unsafe { dialog.Show(owner) } {
        if error.code() == windows::core::HRESULT::from_win32(1223) {
            return Ok(None);
        }
        return Err(error);
    }
    let raw = unsafe { dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)? };
    let path = unsafe { raw.to_string() };
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Ok(Some(PathBuf::from(path?)))
}

/// The `MOD_*` bits of the modifier keys held down right now.
fn pressed_modifiers() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_LWIN, VK_MENU,
        VK_RWIN, VK_SHIFT,
    };
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    let mut modifiers = 0;
    if down(VK_CONTROL.0) {
        modifiers |= MOD_CONTROL.0;
    }
    if down(VK_MENU.0) {
        modifiers |= MOD_ALT.0;
    }
    if down(VK_SHIFT.0) {
        modifiers |= MOD_SHIFT.0;
    }
    if down(VK_LWIN.0) || down(VK_RWIN.0) {
        modifiers |= MOD_WIN.0;
    }
    modifiers
}

/// Takes a pressed shortcut while recording. A refused one leaves the previous shortcut and says
/// why under the button. Pressing the shortcut that was already chosen or is running always works.
fn record_shortcut(hwnd: HWND, state: &mut SettingsWindowState, vk: u32, modifiers: u32) {
    let Some(candidate) = crate::hotkey::shortcut_description(modifiers, vk)
        .and_then(|description| HotkeyConfig::from_str(&description))
    else {
        return;
    };
    let refusal = if candidate == state.settings.hotkey || candidate == state.original_hotkey {
        None
    } else {
        crate::hotkey::refused_shortcut(&candidate).or_else(|| taken_shortcut(&candidate))
    };
    end_recording(hwnd, state);
    let stored = if refusal.is_none() {
        store_shortcut(hwnd, state, candidate)
    } else {
        Ok(())
    };
    refresh_hotkey(hwnd, &state.settings);
    show_shortcut_notes(hwnd, state, refusal);
    report(hwnd, stored);
}

/// Stores a shortcut that was accepted. One that does not start captures yet, also the stored one
/// that is taken, is registered when the caller applies the settings.
fn store_shortcut(
    hwnd: HWND,
    state: &mut SettingsWindowState,
    shortcut: HotkeyConfig,
) -> Stored<()> {
    change(hwnd, state, ID_HOTKEY_RECORD, |settings| {
        settings.hotkey = shortcut;
    })?;
    if !crate::hotkey::is_running(&state.settings.hotkey) {
        state.saved = true;
        crate::hotkey::request_registration();
    }
    Ok(())
}

/// The refusal of a shortcut that another program holds. PrintScreen is never one, because the
/// keyboard hook, not RegisterHotKey, serves it.
fn taken_shortcut(shortcut: &HotkeyConfig) -> Option<String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey, VK_SNAPSHOT,
    };
    const PROBE_ID: i32 = 0x5a51;
    if shortcut.vk == VK_SNAPSHOT.0 as u32 || crate::hotkey::is_running(shortcut) {
        return None;
    }
    let modifiers = HOT_KEY_MODIFIERS(shortcut.modifiers);
    let free = unsafe { RegisterHotKey(HWND::default(), PROBE_ID, modifiers, shortcut.vk) };
    if free.is_ok() {
        let _ = unsafe { UnregisterHotKey(HWND::default(), PROBE_ID) };
        return None;
    }
    Some(crate::i18n::tf(
        "{} is used by Windows or another app. The previous shortcut was kept; choose another key combination.",
        &[&shortcut.description],
    ))
}

/// Keeps shortcut recording to the shortcut button: only keys typed into it are
/// taken, so Tab, Enter, arrows and everything in other controls keep working.
/// Returns true when the message was consumed.
pub fn handle_key(hwnd: HWND, message: &MSG) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
    };
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsWindowState;
    if ptr.is_null() || !unsafe { (*ptr).recording_hotkey } {
        return false;
    }
    let state = unsafe { &mut *ptr };
    if control(hwnd, ID_HOTKEY_RECORD) != Some(message.hwnd) {
        return false;
    }
    let is_down = message.message == WM_KEYDOWN || message.message == WM_SYSKEYDOWN;
    let is_up = message.message == WM_KEYUP || message.message == WM_SYSKEYUP;
    if !is_down && !is_up {
        return false;
    }
    let key = message.wParam.0 as u32;
    // A modifier alone is no shortcut; consuming it also keeps Alt from
    // opening the window menu.
    if [VK_CONTROL.0, VK_SHIFT.0, VK_MENU.0, VK_LWIN.0, VK_RWIN.0].contains(&(key as u16)) {
        return true;
    }
    // PrintScreen reports only its release on some systems.
    if is_up && key != VK_SNAPSHOT.0 as u32 {
        return false;
    }
    if is_down && key == VK_ESCAPE.0 as u32 {
        end_recording(hwnd, state);
        return true;
    }
    let modifiers = pressed_modifiers();
    if crate::hotkey::shortcut_description(modifiers, key).is_none() {
        return false;
    }
    record_shortcut(hwnd, state, key, modifiers);
    true
}

/// Stores `settings` and brings the startup registration in line with them, or neither.
pub(crate) fn save_settings(settings: &mut Settings) -> std::result::Result<(), String> {
    settings.validate().map_err(|error| error.to_string())?;
    let previous = crate::startup::StartupRegistration::read()?;
    // A registration that already fits the toggle skips the registry write (and its
    // rollback) entirely; only a real change writes before JSON.
    let startup_changed = previous.needs_update(settings.start_with_windows);
    if startup_changed {
        crate::startup::set_start_with_windows(settings.start_with_windows)?;
    }
    if let Err(error) = settings.save_merged() {
        if startup_changed && let Err(rollback) = previous.restore() {
            return Err(crate::i18n::tf(
                "{} Startup restoration also failed: {}",
                &[&error, &rollback],
            ));
        }
        return Err(error.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::Sandbox;
    use crate::theme::tests::ForcedTheme;
    use crate::ui::WindowKind;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetFocus, GetKeyboardState, SetKeyboardState, VIRTUAL_KEY, VK_END, VK_HOME, VK_RETURN,
        VK_SHIFT, VK_TAB,
    };

    /// [`save_settings`] without the startup registration, which no sandbox redirects.
    fn store(settings: &mut Settings) -> Stored<()> {
        settings.save_merged().map_err(|error| error.to_string())
    }

    fn refuse(_: &mut Settings) -> Stored<()> {
        Err("no room".to_owned())
    }

    /// The window as the dialog shows it, but hidden and over a settings file of its own.
    struct Dialog {
        window: crate::ui::OwnedWindow,
        state: Box<SettingsWindowState>,
        _theme: ForcedTheme,
        sandbox: Sandbox,
    }

    impl Dialog {
        /// Opens the window over the file that `edit` makes of the default settings.
        fn open(edit: impl FnOnce(&mut serde_json::Value)) -> Self {
            let sandbox = Sandbox::new("settings_window");
            let settings = Settings {
                save_directory: sandbox.path().to_owned(),
                language: LanguagePreference::English,
                ..Settings::default()
            };
            let mut file = serde_json::to_value(settings).expect("the stored form");
            edit(&mut file);
            let path = sandbox.settings_file();
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("create the folder");
            std::fs::write(&path, file.to_string()).expect("write the settings");

            let current = Settings::load().expect("load the settings");
            let theme = ForcedTheme::new(current.theme_preference);
            let mut state = Box::new(SettingsWindowState::new(&current, None));
            state.save = store;
            let window = create_window(&mut state).expect("the window");
            Self {
                window,
                state,
                _theme: theme,
                sandbox,
            }
        }

        /// Tells the window what happened to the control `id`, as Windows does.
        fn command(&self, id: i32, code: u32) {
            let child = control(self.window.0, id).expect("the control exists");
            let command = WPARAM(id as usize | (code as usize) << 16);
            unsafe {
                SendMessageW(self.window.0, WM_COMMAND, command, LPARAM(child.0 as isize));
            }
            self.handle_posted_selections();
        }

        fn handle_posted_selections(&self) {
            let only = WM_SELECTION_ENDED;
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, self.window.0, only, only, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
        }

        /// Selects the entry of the combo box `id` that stands for the setting after `change`.
        fn select(&self, id: i32, change: impl FnOnce(&mut Settings)) {
            let mut wanted = self.state.settings.clone();
            change(&mut wanted);
            select_stored(self.window.0, &wanted, id);
        }

        /// [`Self::select`] as a choice of the user.
        fn choose(&self, id: i32, change: impl FnOnce(&mut Settings)) {
            self.select(id, change);
            self.command(id, CBN_SELENDOK);
        }

        /// Selects the entry after the present one, or the first after the last.
        fn select_next(&self, id: i32) {
            let combo = control(self.window.0, id).expect("the control exists");
            let send = |msg, wparam| unsafe { SendMessageW(combo, msg, wparam, LPARAM(0)) }.0;
            let next = (send(CB_GETCURSEL, WPARAM(0)) + 1) % send(CB_GETCOUNT, WPARAM(0));
            send(CB_SETCURSEL, WPARAM(next as usize));
        }

        /// The value of the setting `name` in the file.
        fn stored(&self, name: &str) -> serde_json::Value {
            let file = std::fs::read(self.sandbox.settings_file()).expect("read the settings");
            let file: serde_json::Value = serde_json::from_slice(&file).expect("valid settings");
            file[name].clone()
        }

        fn is_checked(&self, id: i32) -> bool {
            let toggle = control(self.window.0, id).expect("the control exists");
            unsafe { SendMessageW(toggle, BM_GETCHECK, WPARAM(0), LPARAM(0)) }.0 != 0
        }

        /// Whether the control `id` would show with the window.
        fn shows(&self, id: i32) -> bool {
            let child = control(self.window.0, id).expect("the control exists");
            style(child).contains(WS_VISIBLE)
        }

        fn children(&self) -> Vec<HWND> {
            let first = unsafe { GetWindow(self.window.0, GW_CHILD) }.ok();
            std::iter::successors(first, |child| {
                unsafe { GetWindow(*child, GW_HWNDNEXT) }.ok()
            })
            .collect()
        }

        /// The controls that Tab stops at, in its order.
        fn tab_stops(&self) -> Vec<i32> {
            self.children()
                .into_iter()
                .filter(|child| style(*child).contains(WS_VISIBLE | WS_TABSTOP))
                .map(|child| unsafe { GetDlgCtrlID(child) })
                .collect()
        }

        /// Device pixels that the content is high, also on a screen that is too low for it.
        fn content_height(&self) -> i32 {
            scroll::offset(self.window.0) + scroll::content_bottom(self.window.0)
        }

        /// Presses Tab in the control with the focus, and the message takes its way through
        /// [`crate::ui::window_loop`]. Shift is held for this thread only, not on the keyboard.
        fn press_tab(&self, shift: bool) {
            let hwnd = self.window.0;
            let message = MSG {
                hwnd: unsafe { GetFocus() },
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_TAB.0 as usize),
                ..Default::default()
            };
            let mut before = [0u8; 256];
            unsafe { GetKeyboardState(&mut before) }.expect("the key state");
            let mut held = before;
            held[usize::from(VK_SHIFT.0)] = if shift { 0x80 } else { 0 };
            unsafe { SetKeyboardState(&held) }.expect("a key state for this thread");
            let taken = crate::ui::dialog_key(hwnd, WindowKind::Settings, &message)
                .expect("the key is handled");
            let moved = unsafe { IsDialogMessageW(hwnd, &message) }.as_bool();
            unsafe { SetKeyboardState(&before) }.expect("the previous key state");
            assert!(!taken && moved, "Tab moves the focus and does nothing else");
        }

        /// Presses Enter in the control `id`; returns whether that pressed a button.
        fn press_enter(&self, id: i32, repeated: bool) -> bool {
            let message = MSG {
                hwnd: control(self.window.0, id).expect("the control exists"),
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_RETURN.0 as usize),
                lParam: LPARAM(if repeated { 1 << 30 } else { 0 }),
                ..Default::default()
            };
            crate::ui::dialog_key(self.window.0, WindowKind::Settings, &message)
                .expect("the key is handled")
        }
    }

    fn style(window: HWND) -> WINDOW_STYLE {
        WINDOW_STYLE(unsafe { GetWindowLongW(window, GWL_STYLE) } as u32)
    }

    fn place(window: HWND) -> RECT {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(window, &mut rect) }.expect("the window has a place");
        rect
    }

    #[test]
    fn every_choice_is_stored_at_once_and_comes_back_for_the_caller_to_apply() {
        let dialog = Dialog::open(|_| {});
        for id in COMBO_IDS {
            dialog.select_next(id);
            dialog.command(id, CBN_SELENDOK);
            let stored = Settings::load().expect("load the settings");
            let shown = combo_value(dialog.window.0, id).expect("a selection");
            assert_eq!(stored_choice(&stored, id), shown, "{id}");
            assert_ne!(
                shown,
                stored_choice(&Settings::default(), id),
                "{id} was not changed"
            );
        }
        for id in TOGGLES {
            let name = setting_of(id).expect("a setting");
            let before = dialog.stored(name).as_bool().expect("on or off");
            dialog.command(id, BN_CLICKED);
            assert_eq!(dialog.stored(name), !before, "{name}");
        }
        let result = dialog.state.outcome().expect("something was changed");
        assert_eq!(result, Settings::load().expect("load the settings"));
    }

    #[test]
    fn nothing_is_stored_or_returned_without_a_change() {
        let dialog = Dialog::open(|_| {});
        let file = dialog.sandbox.settings_file();
        std::fs::remove_file(&file).expect("remove the settings");

        initialize_control_values(dialog.window.0, &dialog.state.settings);
        dialog.handle_posted_selections();
        for id in COMBO_IDS {
            // Its present entry chosen again.
            dialog.command(id, CBN_SELENDOK);
        }
        assert!(!file.exists());
        assert!(dialog.state.outcome().is_none());
    }

    #[test]
    fn a_choice_that_cannot_be_stored_is_taken_back() {
        let mut dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        dialog.state.save = refuse;
        let before = dialog.state.settings.clone();
        let refused = || Err("no room".to_owned());
        for id in COMBO_IDS {
            dialog.select_next(id);
            assert_ne!(combo_value(hwnd, id), Some(stored_choice(&before, id)));
            assert_eq!(apply_selection(hwnd, &mut dialog.state, id), refused());
            assert_eq!(combo_value(hwnd, id), Some(stored_choice(&before, id)));
        }
        for id in TOGGLES {
            let on = dialog.is_checked(id);
            // Windows has flipped the switch when it reports the click.
            set_check(hwnd, id, !on);
            assert_eq!(apply_toggle(hwnd, &mut dialog.state, id), refused());
            assert_eq!(dialog.is_checked(id), on, "{id}");
        }
        let shortcut = HotkeyConfig::from_str("Ctrl+Shift+K").expect("a shortcut");
        assert_eq!(store_shortcut(hwnd, &mut dialog.state, shortcut), refused());
        assert!(control_text(hwnd, ID_HOTKEY_RECORD).contains(&before.hotkey.description));

        assert_eq!(dialog.state.settings, before);
        assert!(dialog.state.outcome().is_none());
        assert_eq!(control_text(hwnd, ID_LABEL_FOLDER), "Folder", "language");
    }

    #[test]
    fn a_cancelled_list_goes_back_to_the_stored_entry() {
        let dialog = Dialog::open(|_| {});
        dialog.select(ID_MAGNIFIER, |settings| settings.magnifier_zoom = 12);
        dialog.command(ID_MAGNIFIER, CBN_SELENDCANCEL);
        assert_eq!(combo_value(dialog.window.0, ID_MAGNIFIER), Some(8));
        assert_eq!(dialog.stored("magnifier_zoom"), 8);
        assert!(dialog.state.outcome().is_none());
    }

    #[test]
    fn a_choice_replaces_only_its_own_value_of_a_newer_version() {
        let dialog = Dialog::open(|file| file["save_format"] = "avif".into());
        dialog.choose(ID_MAGNIFIER, |settings| settings.magnifier_zoom = 4);
        assert_eq!(dialog.stored("magnifier_zoom"), 4);
        assert_eq!(dialog.stored("save_format"), "avif");
        // The combo box shows PNG for it, and the user can choose just that.
        dialog.choose(ID_FORMAT, |_| {});
        assert_eq!(dialog.stored("save_format"), "png");
    }

    #[test]
    fn an_address_that_is_stored_elsewhere_meanwhile_is_kept_and_shown() {
        const ADDRESS: &str = "https://shots.example.workers.dev";
        let dialog = Dialog::open(|_| {});
        let row = || {
            let text = |id| control_text(dialog.window.0, id);
            (text(ID_CLOUD_STATUS), text(ID_OPEN_CLOUD))
        };
        let shown = |status: &str, link: &str| (status.to_owned(), link.to_owned());
        assert_eq!(row(), shown("Not connected", "Connect to Cloudflare"));
        Settings::save_cloud_url(Some(ADDRESS.to_owned())).expect("connect");
        dialog.command(ID_SAVE_COPIES, BN_CLICKED);
        assert_eq!(dialog.stored("cloud_url"), ADDRESS);
        assert_eq!(dialog.state.settings.cloud_url.as_deref(), Some(ADDRESS));
        assert_eq!(row(), shown("Connected", "Manage Cloudflare sharing"));

        Settings::save_cloud_url(None).expect("disconnect");
        let result = dialog.state.outcome().expect("something was changed");
        assert_eq!(result.cloud_url, None);
    }

    #[test]
    fn a_recorded_shortcut_is_stored_and_tried_also_when_it_is_the_same() {
        let mut dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        crate::hotkey::take_registration_request();
        let same = dialog.state.settings.hotkey.clone();
        store_shortcut(hwnd, &mut dialog.state, same.clone()).expect("nothing to store");
        assert!(crate::hotkey::take_registration_request());
        let result = dialog.state.outcome().expect("the caller tries it again");
        assert_eq!(result.hotkey, same);

        let other = HotkeyConfig::from_str("Ctrl+Shift+K").expect("a shortcut");
        store_shortcut(hwnd, &mut dialog.state, other.clone()).expect("store it");
        assert!(crate::hotkey::take_registration_request());
        assert_eq!(Settings::load().expect("load the settings").hotkey, other);
    }

    #[test]
    fn the_settings_stand_under_their_headings_in_the_order_of_a_capture() {
        let dialog = Dialog::open(|file| file["save_format"] = "jpeg".into());
        let hwnd = dialog.window.0;
        let expected = [
            ID_HOTKEY_RECORD,
            ID_HEADING_CAPTURE,
            ID_WINDOW_SNAP,
            ID_MAGNIFIER,
            ID_HEADING_SAVING,
            ID_BROWSE,
            ID_FORMAT,
            ID_QUALITY,
            ID_SAVE_COPIES,
            ID_NOTIFY_AFTER_SAVE,
            ID_CLOSE_AFTER_ACTION,
            ID_HEADING_SHARING,
            ID_OPEN_CLOUD,
            ID_HEADING_APP,
            ID_LANGUAGE,
            ID_THEME,
            ID_START_WITH_WINDOWS,
            ID_CHECK_UPDATES,
            ID_CHECK_UPDATE,
        ];
        let mut stops = dialog.tab_stops();
        // This one depends on an option of the Windows that runs the test.
        stops.retain(|id| *id != ID_PRINT_SCREEN);
        let is_heading = |id: &i32| HEADING_IDS.contains(id);
        let settings: Vec<i32> = expected.into_iter().filter(|id| !is_heading(id)).collect();
        assert_eq!(stops, settings, "the order of Tab, without the headings");
        let top = |id: &i32| place(control(hwnd, *id).expect("the control exists")).top;
        assert!(expected.is_sorted_by(|above, below| top(above) < top(below)));

        for (id, name) in [
            (ID_HEADING_CAPTURE, "Capture"),
            (ID_HEADING_SAVING, "Copying and saving"),
            (ID_HEADING_SHARING, "Sharing"),
            (ID_HEADING_APP, "App"),
        ] {
            assert_eq!(control_text(hwnd, id), name);
        }
    }

    /// Tells the window about a message of its own scroll bar, or about the wheel over it.
    fn send(hwnd: HWND, msg: u32, wparam: usize) {
        unsafe { SendMessageW(hwnd, msg, WPARAM(wparam), LPARAM(0)) };
    }

    /// One notch of the wheel towards the user.
    const NOTCH_DOWN: usize = (-120i16 as u16 as usize) << 16;

    #[test]
    fn the_window_keeps_its_size_and_place_in_every_state() {
        const LONG: &str =
            "The update could not be downloaded. Check your connection and try again.";
        let mut dialog = Dialog::open(|_| {});
        let (hwnd, dpi) = (dialog.window.0, dialog.state.dpi);
        let opened = place(hwnd);
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) }.expect("a client area");
        // The scroll bar has room of its own.
        assert_eq!(client.right, scale(420, dpi));
        if client.bottom != scale(580, dpi) {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            assert!(unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool());
            let screen = info.rcWork.bottom - info.rcWork.top;
            assert_eq!(opened.bottom - opened.top, screen, "the screen is too low");
        }

        let mut heights = vec![dialog.content_height()];
        let mut check = |height: i32| {
            assert_eq!(place(hwnd), opened);
            heights.push(height);
        };
        dialog.choose(ID_FORMAT, |settings| {
            settings.save_format = SaveFormat::Jpeg;
        });
        check(dialog.content_height());
        let note = "Another app uses this shortcut. ".repeat(6);
        show_shortcut_notes(hwnd, &mut dialog.state, Some(note));
        check(dialog.content_height());
        report_update_status(hwnd, LONG, UpdateStatus::Busy);
        check(dialog.content_height());
        assert!(heights.is_sorted_by(|a, b| a < b), "{heights:?}");
        dialog.choose(ID_LANGUAGE, |settings| {
            settings.language = LanguagePreference::Turkish;
        });
        assert_eq!(place(hwnd), opened);
    }

    #[test]
    fn the_last_row_is_reached_with_the_scroll_bar_the_keys_and_the_wheel() {
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        let child = |id| control(hwnd, id).expect("the control exists");
        let (first, last) = (child(ID_HOTKEY_RECORD), child(ID_CHECK_UPDATE));
        let shown = || (scroll::shows(hwnd, first), scroll::shows(hwnd, last));
        let press = |key: VIRTUAL_KEY| assert!(scroll::on_key(hwnd, first, key.0.into()));
        assert_eq!(shown(), (true, false), "the window opens at the top");

        send(hwnd, WM_VSCROLL, SB_BOTTOM.0 as usize);
        assert_eq!(shown(), (false, true));
        press(VK_HOME);
        assert_eq!(shown(), (true, false));
        press(VK_END);
        assert_eq!(shown(), (false, true));
        press(VK_HOME);
        for _ in 0..50 {
            send(hwnd, WM_MOUSEWHEEL, NOTCH_DOWN);
        }
        assert_eq!(shown(), (false, true));
    }

    #[test]
    fn the_wheel_over_a_closed_combo_box_scrolls_and_changes_nothing() {
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        for id in COMBO_IDS {
            send(hwnd, WM_VSCROLL, SB_TOP.0 as usize);
            // One of the notches would change the value: there is an entry above or below.
            dialog.select_next(id);
            let before = combo_value(hwnd, id);
            let combo = control(hwnd, id).expect("the control exists");
            send(combo, WM_MOUSEWHEEL, NOTCH_DOWN);
            assert!(scroll::offset(hwnd) > 0, "{id}");
            send(combo, WM_MOUSEWHEEL, 120 << 16);
            assert_eq!(scroll::offset(hwnd), 0, "{id}");
            assert_eq!(combo_value(hwnd, id), before, "{id}");
        }
        dialog.handle_posted_selections();
        assert!(dialog.state.outcome().is_none());
    }

    #[test]
    fn tab_brings_every_control_into_view_in_both_directions() {
        let dialog = Dialog::open(|file| file["save_format"] = "jpeg".into());
        let hwnd = dialog.window.0;
        let child = |id| control(hwnd, id).expect("the control exists");
        let stops = dialog.tab_stops();
        let (first, last) = (stops[0], stops[stops.len() - 1]);
        let _ = unsafe { SetFocus(child(first)) };
        let mut focused = scroll::follow_focus(hwnd, HWND::default());
        let mut furthest = 0;
        // Down to the last control, back up to the first one, and from there around the end.
        let down = stops.iter().skip(1).map(|id| (false, *id));
        let up = stops.iter().rev().skip(1).map(|id| (true, *id));
        let around = [(true, last), (false, first)];
        for (shift, id) in down.chain(up).chain(around) {
            dialog.press_tab(shift);
            focused = scroll::follow_focus(hwnd, focused);
            assert_eq!(focused, child(id), "{id} with Shift: {shift}");
            assert!(scroll::shows(hwnd, focused), "{id} with Shift: {shift}");
            furthest = furthest.max(scroll::offset(hwnd));
        }
        assert!(furthest > 0);
        assert_eq!(scroll::offset(hwnd), 0, "back at the shortcut");
    }

    #[test]
    fn what_the_user_looks_at_stays_when_a_change_moves_the_rows() {
        let mut dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        let child = |id| control(hwnd, id).expect("the control exists");
        let top = |id| place(child(id)).top;
        let focus = |id| {
            let _ = unsafe { SetFocus(child(id)) };
        };
        focus(ID_FORMAT);
        for _ in 0..4 {
            send(hwnd, WM_VSCROLL, SB_LINEDOWN.0 as usize);
        }
        let (format, below) = (top(ID_FORMAT), top(ID_SAVE_COPIES));
        let note = "Another app uses this shortcut. ".repeat(3);
        dialog.choose(ID_FORMAT, |settings| {
            settings.save_format = SaveFormat::Jpeg;
        });
        assert_eq!(top(ID_FORMAT), format);
        assert!(top(ID_SAVE_COPIES) > below, "the quality is between them");
        let height = dialog.content_height();
        show_shortcut_notes(hwnd, &mut dialog.state, Some(note));
        assert!(dialog.content_height() > height, "the note is above them");
        assert_eq!(top(ID_FORMAT), format);

        // At the end, where the whole content can also be a rounded pixel shorter.
        focus(ID_LANGUAGE);
        send(hwnd, WM_VSCROLL, SB_BOTTOM.0 as usize);
        let language = top(ID_LANGUAGE);
        let stays = || (top(ID_LANGUAGE) - language).abs() <= 1;
        dialog.choose(ID_LANGUAGE, |settings| {
            settings.language = LanguagePreference::Turkish;
        });
        assert!(stays(), "in another language, which takes the note away");
        dialog.choose(ID_THEME, |settings| {
            settings.theme_preference = ThemePreference::Dark;
        });
        assert!(stays(), "in another theme");
    }

    #[test]
    fn a_long_update_message_shows_in_full_and_the_link_keeps_the_focus() {
        const LONG: &str = "The update could not be downloaded, because the connection to the server was lost. Check your connection, wait for a minute and then try again. The version that is installed goes on working until then.";
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        let child = |id| control(hwnd, id).expect("the control exists");
        report_update_status(hwnd, LONG, UpdateStatus::Idle);
        assert_eq!(scroll::offset(hwnd), 0, "the user is somewhere else");
        report_update_status(hwnd, "", UpdateStatus::Idle);

        send(hwnd, WM_VSCROLL, SB_BOTTOM.0 as usize);
        let link = child(ID_CHECK_UPDATE);
        let _ = unsafe { SetFocus(link) };
        for (message, status) in [("Checking", UpdateStatus::Busy), (LONG, UpdateStatus::Idle)] {
            report_update_status(hwnd, message, status);
            assert_eq!(unsafe { GetFocus() }, link);
            assert!(scroll::shows(hwnd, child(ID_UPDATE_STATUS)), "{message}");
        }
    }

    #[test]
    fn the_quality_shows_only_for_jpeg() {
        let dialog = Dialog::open(|file| file["save_format"] = "jpeg".into());
        for (format, shown) in [(SaveFormat::Png, false), (SaveFormat::Jpeg, true)] {
            assert_eq!(dialog.shows(ID_QUALITY), !shown);
            let before = dialog.content_height();
            dialog.choose(ID_FORMAT, |settings| settings.save_format = format);
            // A hidden control is no stop for Tab.
            assert_eq!(dialog.shows(ID_QUALITY), shown);
            assert_eq!(dialog.shows(ID_LABEL_QUALITY), shown);
            assert_eq!(dialog.content_height() > before, shown);
        }
    }

    #[test]
    fn the_update_status_stands_after_the_version_and_shows_in_full() {
        let dialog = Dialog::open(|_| {});
        let (hwnd, height) = (dialog.window.0, dialog.content_height());
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(control_text(hwnd, ID_UPDATE_STATUS), version);
        assert!(!dialog.shows(ID_UPDATE_PROGRESS));

        let long = "The update could not be downloaded. Check your connection and try again.";
        for (message, status) in [("Checking", UpdateStatus::Busy), (long, UpdateStatus::Idle)] {
            let busy = status == UpdateStatus::Busy;
            assert!(report_update_status(hwnd, message, status));
            let shown = format!("{version} · {message}");
            assert_eq!(control_text(hwnd, ID_UPDATE_STATUS), shown);
            assert_eq!(dialog.shows(ID_UPDATE_PROGRESS), busy);
            assert_eq!(is_resting(&dialog.state, ID_CHECK_UPDATE), busy);
            // The long message takes a second line.
            assert_eq!(dialog.content_height() > height, message == long);
        }
    }

    #[test]
    fn the_version_stands_on_the_line_of_the_link_beside_it_at_every_scale() {
        use crate::drawing::canvas::Canvas;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::Graphics::Gdi::{DT_SINGLELINE, DT_VCENTER};
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        for dpi in (96..=288).step_by(12) {
            // The first and the last row of pixels of a text that is drawn from `top`.
            let ink = |format, top| {
                let canvas = Canvas::new(300, 100, COLORREF(0x00FF_FFFF));
                let blank = canvas.pixels();
                let mut text: Vec<u16> = "0.10.0".encode_utf16().collect();
                let mut rect = RECT {
                    left: 0,
                    top,
                    right: 300,
                    bottom: top + scale(LINE, dpi),
                };
                with_font(canvas.hdc, -scale(14, dpi), 400, || unsafe {
                    DrawTextW(canvas.hdc, &mut text, &mut rect, format);
                });
                let (_, first, _, last) = canvas.changed_since(&blank).expect("a text");
                (first, last)
            };
            let version = ink(DT_WORDBREAK, above_version(hwnd, dpi));
            assert_eq!(version, ink(DT_VCENTER | DT_SINGLELINE, 0), "{dpi} DPI");
        }

        let dpi = dialog.state.dpi;
        let top = |id| place(control(hwnd, id).expect("the control exists")).top;
        let line = top(ID_CHECK_UPDATE) + scale(form::PAD, dpi);
        assert_eq!(top(ID_UPDATE_STATUS) - line, above_version(hwnd, dpi));
    }

    #[test]
    fn the_update_status_follows_the_language() {
        use crate::i18n::t;
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        let choose = |language| dialog.choose(ID_LANGUAGE, |settings| settings.language = language);
        let shown = || control_text(hwnd, ID_UPDATE_STATUS);
        let version = env!("CARGO_PKG_VERSION");
        choose(LanguagePreference::Turkish);
        assert_eq!(shown(), version, "before the first check");
        choose(LanguagePreference::English);

        report_update_status(hwnd, t("up to date"), UpdateStatus::Idle);
        choose(LanguagePreference::Turkish);
        assert_eq!(shown(), format!("{version} · güncel"));

        let found = t("Version {} is ready");
        report_update_version(hwnd, found, "1.2.3", UpdateStatus::Idle);
        assert_eq!(shown(), format!("{version} · 1.2.3 sürümü hazır"));
        choose(LanguagePreference::English);
        assert_eq!(shown(), format!("{version} · Version 1.2.3 is ready"));

        let checking = t("Checking for the latest signed release…");
        report_update_status(hwnd, checking, UpdateStatus::Busy);
        choose(LanguagePreference::Turkish);
        assert_eq!(
            shown(),
            format!("{version} · En yeni imzalı sürüm denetleniyor…")
        );
        assert!(dialog.shows(ID_UPDATE_PROGRESS), "it still runs");
    }

    #[test]
    fn enter_presses_buttons_and_switches_once_and_leaves_the_combo_boxes_alone() {
        let dialog = Dialog::open(|_| {});
        let stored = || dialog.stored("save_copies").as_bool().expect("on or off");
        let before = stored();
        assert!(dialog.press_enter(ID_SAVE_COPIES, false));
        assert_eq!(stored(), !before);
        assert_eq!(dialog.is_checked(ID_SAVE_COPIES), !before);
        assert!(dialog.press_enter(ID_SAVE_COPIES, true));
        assert_eq!(stored(), !before, "the key is held down");

        assert!(!dialog.press_enter(ID_MAGNIFIER, false));
    }

    #[test]
    fn the_folder_shows_by_its_name_and_a_drive_by_its_path() {
        let dialog = Dialog::open(|_| {});
        for (path, shown) in [(r"D:\Pictures\Q&A shots", "Q&A shots"), (r"D:\", r"D:\")] {
            update_folder_label(dialog.window.0, Path::new(path));
            assert_eq!(control_text(dialog.window.0, ID_FOLDER_LABEL), shown);
        }
    }

    #[test]
    fn no_text_of_the_rows_is_cut_off_in_any_language() {
        let dialog = Dialog::open(|file| file["save_format"] = "jpeg".into());
        let (hwnd, dpi) = (dialog.window.0, dialog.state.dpi);
        let fits = |id: i32, text: &str, style, taken: i32| {
            let place = place(control(hwnd, id).expect("the control exists"));
            let text: Vec<u16> = text.encode_utf16().collect();
            let width = unsafe {
                let dc = GetDC(hwnd);
                let width = text_width(dc, &text, dpi, style);
                ReleaseDC(hwnd, dc);
                width
            };
            let room = place.right - place.left - taken;
            assert!(width <= room, "{id}: {width} in {room}");
        };
        let ring = 2 * scale(form::PAD, dpi);
        for language in [LanguagePreference::English, LanguagePreference::Turkish] {
            dialog.choose(ID_LANGUAGE, |settings| settings.language = language);
            for address in [None, Some("https://shots.example.workers.dev".to_owned())] {
                Settings::save_cloud_url(address).expect("store the address");
                dialog.command(ID_SAVE_COPIES, BN_CLICKED);
                let text = link(&dialog.state.settings, ID_OPEN_CLOUD);
                fits(ID_OPEN_CLOUD, text, form::LABEL, ring);
                let status = control_text(hwnd, ID_CLOUD_STATUS);
                fits(ID_CLOUD_STATUS, &status, form::LABEL, 0);
            }
            for id in FIXED_TEXT_IDS {
                match id {
                    ID_BROWSE | ID_CHECK_UPDATE => {
                        let text = link(&dialog.state.settings, id);
                        fits(id, text, form::LABEL, ring);
                    }
                    _ if HEADING_IDS.contains(&id) => fits(id, fixed_text(id), form::HEADING, 0),
                    // The switch and the room before it.
                    _ if TOGGLES.contains(&id) => {
                        let switch = scale(40, dpi) + scale(12, dpi);
                        fits(id, fixed_text(id), form::LABEL, ring + switch);
                    }
                    _ => fits(id, fixed_text(id), form::LABEL, 0),
                }
            }
            for id in COMBO_IDS {
                let combo = control(hwnd, id).expect("the control exists");
                let send = |msg, index, target| unsafe {
                    SendMessageW(combo, msg, WPARAM(index), LPARAM(target)).0
                };
                for index in 0..send(CB_GETCOUNT, 0, 0) as usize {
                    let mut entry = [0u16; 64];
                    let length = send(CB_GETLBTEXT, index, entry.as_mut_ptr() as isize);
                    let entry = String::from_utf16_lossy(&entry[..length as usize]);
                    let (before, after) = combo::TEXT_INSETS;
                    let taken = scale(before, dpi) + scale(after, dpi);
                    fits(id, &entry, form::LABEL, taken);
                }
            }
        }
    }

    #[test]
    fn choosing_a_language_changes_every_text_and_no_value() {
        let dialog = Dialog::open(|_| {});
        let hwnd = dialog.window.0;
        dialog.choose(ID_LANGUAGE, |settings| {
            settings.language = LanguagePreference::Turkish;
        });
        assert_eq!(control_text(hwnd, ID_HEADING_APP), "Uygulama");
        assert_eq!(control_text(hwnd, ID_LABEL_FOLDER), "Klasör");
        assert_eq!(control_text(hwnd, ID_CLOUD_STATUS), "Bağlı değil");
        let shortcut = control_text(hwnd, ID_HOTKEY_RECORD);
        assert!(shortcut.ends_with("Ekran görüntüsü almak için basın · Değiştir"));
        let stored = Settings::load().expect("load the settings");
        assert_eq!(stored.language, LanguagePreference::Turkish);
        for id in COMBO_IDS {
            let shown = combo_value(hwnd, id);
            assert_eq!(shown, Some(stored_choice(&stored, id)), "{id}");
        }
    }

    #[test]
    fn the_closed_combo_boxes_keep_their_height_through_every_change() {
        let dialog = Dialog::open(|file| file["save_format"] = "jpeg".into());
        let assert_heights = |when: &str| {
            for id in COMBO_IDS {
                let place = place(control(dialog.window.0, id).expect("the control exists"));
                let expected = scale(32, dialog.state.dpi);
                assert_eq!(place.bottom - place.top, expected, "{id} {when}");
            }
        };
        assert_heights("in a new window");
        dialog.choose(ID_THEME, |settings| {
            settings.theme_preference = ThemePreference::Dark;
        });
        assert_heights("in another theme");
        dialog.choose(ID_LANGUAGE, |settings| {
            settings.language = LanguagePreference::Turkish;
        });
        assert_heights("in another language");
    }

    #[test]
    fn the_window_has_the_listed_controls_and_no_default_button() {
        let dialog = Dialog::open(|_| {});
        let mut ids = Vec::new();
        for child in dialog.children() {
            let id = unsafe { GetDlgCtrlID(child) };
            if crate::ui::is_class(child, "Button") {
                let kind = style(child).0 as i32 & BS_TYPEMASK;
                assert_ne!(kind, BS_DEFPUSHBUTTON, "{id} would take Enter");
            }
            ids.push(id);
        }
        let mut expected = ALL_CONTROLS.to_vec();
        ids.sort_unstable();
        expected.sort_unstable();
        assert_eq!(ids, expected);

        // What Enter and Esc come as when nothing takes them.
        for id in [IDOK.0, IDCANCEL.0] {
            let command = WPARAM(id as usize);
            unsafe { SendMessageW(dialog.window.0, WM_COMMAND, command, LPARAM(0)) };
        }
        assert!(unsafe { IsWindow(dialog.window.0) }.as_bool());
        assert!(dialog.state.outcome().is_none());
    }

    #[test]
    fn the_printscreen_row_has_texts_exactly_while_it_shows() {
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        assert_eq!(print_screen_texts(PrintScreenOption::Hidden), ("", ""));
        let off = print_screen_texts(PrintScreenOption::TurnOff);
        let on = print_screen_texts(PrintScreenOption::TurnOn);
        for text in [off.0, off.1, on.0, on.1] {
            assert!(!text.is_empty());
        }
        assert_ne!(off.1, on.1, "the button names what it does");
    }

    #[test]
    fn the_controls_change_these_settings_of_the_file() {
        let stored = serde_json::to_value(Settings::default()).expect("the stored form");
        let mut names: Vec<&str> = ALL_CONTROLS
            .iter()
            .filter_map(|&id| setting_of(id))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "check_updates_automatically",
                "close_after_action",
                "enable_window_snap",
                "hotkey",
                "jpeg_quality",
                "language",
                "magnifier_zoom",
                "notify_after_save",
                "save_copies",
                "save_directory",
                "save_format",
                "start_with_windows",
                "theme_preference",
            ]
        );
        for name in names {
            assert!(stored.get(name).is_some(), "{name} is not in the file");
        }
    }

    #[test]
    fn exactly_the_settings_that_are_on_or_off_are_drawn_as_switches() {
        let stored = serde_json::to_value(Settings::default()).expect("the stored form");
        for &id in ALL_CONTROLS {
            let on_or_off = setting_of(id).is_some_and(|name| stored[name].is_boolean());
            assert_eq!(TOGGLES.contains(&id), on_or_off, "{id}");
        }
    }

    #[test]
    fn language_entries_map_to_preferences_and_back() {
        for language in [
            LanguagePreference::System,
            LanguagePreference::English,
            LanguagePreference::Turkish,
        ] {
            assert_eq!(language_from_choice(language_choice(language)), language);
        }
        assert_eq!(language_choice(LanguagePreference::System), 0);
        assert_eq!(
            language_from_choice(99),
            LanguagePreference::System,
            "an unknown entry follows Windows"
        );
    }

    #[test]
    fn rebuilt_texts_cover_distinct_controls_and_follow_the_language() {
        use crate::i18n::set_preference;
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        let mut ids = FIXED_TEXT_IDS.to_vec();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), FIXED_TEXT_IDS.len(), "an id is listed twice");
        for id in FIXED_TEXT_IDS {
            assert!(
                ALL_CONTROLS.contains(&id),
                "control {id} has no font update"
            );
        }

        let texts = || FIXED_TEXT_IDS.map(fixed_text);
        set_preference(LanguagePreference::English);
        let english = texts();
        set_preference(LanguagePreference::Turkish);
        let turkish = texts();
        set_preference(LanguagePreference::System);

        assert!(english.iter().all(|text| !text.is_empty()));
        for (english, turkish) in english.iter().zip(&turkish) {
            assert_ne!(english, turkish, "{english:?} stays untranslated");
        }
    }
}
