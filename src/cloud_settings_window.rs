//! Cloudflare sharing dialog in the same compact Windows 11 style as Settings:
//! a guided connection page, or — once paired — tabs for the
//! connection, quotas and recent images, with status in the footer band. What it decides
//! without its controls is in [`model`].
use crate::cloudflare_oauth::{self, Account, Authorization, ExistingWorker, Installed, Paired};
use crate::cloudflare_setup::{self, AdminFailure, LimitWarning};
use crate::settings::Settings;
use crate::ui::{focus, scroll};
use model::{Image, ImageList, LIMITS, Opener, Purpose, SetupEnd, Task, limit_labels};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetMonitorInfoW, HBRUSH, HDC, HFONT, HGDIOBJ, HMONITOR,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromPoint,
    MonitorFromWindow, PAINTSTRUCT, PATCOPY, PS_SOLID, PatBlt, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_FRAME, RDW_INVALIDATE, RectVisible, RedrawWindow, ReleaseDC, SelectObject, SetBkColor,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, EM_SETMARGINS, EM_SETSEL, MEASUREITEMSTRUCT,
    NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetActiveWindow, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

mod model;
mod upload_options;

pub use upload_options::ask as ask_upload_options;

const CLASS: PCWSTR = w!("isolmaSS_CloudSettings");
const WM_CLOUD_RESULT: u32 = WM_APP + 215;
const ID_CONNECT: i32 = 1001;
const ID_ACCOUNT: i32 = 1002;
const ID_INSTALL: i32 = 1003;
const ID_FORGET: i32 = 1004;
const ID_REFRESH: i32 = 1005;
const ID_STATUS: i32 = 1006;
const ID_STATS: i32 = 1007;
const ID_LIMIT_FIRST: i32 = 1020;
const ID_MODE: i32 = 1027;
const ID_SAVE_LIMITS: i32 = 1028;
const ID_IMAGES: i32 = 1029;
const ID_DELETE: i32 = 1030;
const ID_CLOSE: i32 = 1031;
const ID_PASSWORD: i32 = 1032;
const ID_SAVE_PASSWORD: i32 = 1033;
const ID_OPEN_IMAGE: i32 = 1034;
const ID_COPY_IMAGE: i32 = 1035;
const ID_UPDATE_WORKER: i32 = 1036;
const ID_LOAD_MORE: i32 = 1037;
const ID_WORKER: i32 = 1038;
const ID_RECONNECT: i32 = 1039;
const ID_NEW_WORKER: i32 = 1040;
const ID_REPAIR: i32 = 1041;
const ID_DELETE_WORKER: i32 = 1042;
/// The choice of an expiry in the dialog of a single upload.
const ID_EXPIRY: i32 = 1043;
// Labels.
const ID_INTRO: i32 = 1101;
const ID_STEP_ACCOUNT: i32 = 1102;
const ID_PASSWORD_LABEL: i32 = 1104;
const ID_MODE_LABEL: i32 = 1106;
const ID_IMAGES_LABEL: i32 = 1107;
const ID_COST_NOTE: i32 = 1108;
const ID_IMAGES_EMPTY: i32 = 1109;
const ID_STEP_CONSENT: i32 = 1110;
const ID_CONSENT_NOTE: i32 = 1111;
const ID_ACCOUNT_GUIDE: i32 = 1112;
const ID_STEP_WORKER: i32 = 1113;
const ID_WORKER_NOTE: i32 = 1114;
const ID_LIMIT_LABEL_FIRST: i32 = 1200;
const ID_TAB_FIRST: i32 = 1300;
const TAB_COUNT: usize = 3;
const IMAGES_TAB: usize = 2;
/// Images requested at a time.
const IMAGE_PAGE: u64 = 50;

fn tab_names() -> [&'static str; TAB_COUNT] {
    [
        crate::i18n::t("Connection"),
        crate::i18n::t("Limits"),
        crate::i18n::t("Images"),
    ]
}

/// What to do on Cloudflare's consent page, shown before the browser opens: with an
/// existing Worker (`cloud_url`) the account that owns it, otherwise any one account.
fn account_guidance(cloud_url: Option<&str>) -> String {
    match cloud_url {
        Some(url) => crate::i18n::tf(
            "On the Cloudflare page, allow the account that owns {}.",
            &[&url.trim_start_matches("https://").trim_end_matches('/')],
        ),
        None => crate::i18n::t(
            "On the Cloudflare page, allow the account that should host your Worker. If you have several accounts, allow only that one.",
        )
        .to_owned(),
    }
}

// Design grid (96-DPI pixels), shared with the Settings dialog.
const WIDTH: i32 = 480;
const MARGIN: i32 = 20;
const TAB_BAR: i32 = 48;
const ROW: i32 = 30;
/// Room for a footer status of three lines.
const FOOTER: i32 = 64;
const CONTENT_TOP: i32 = TAB_BAR + 12;
/// One line of label text.
const LABEL: i32 = 20;
/// Text-box frame height, equal to a button's.
const FIELD: i32 = 32;
const LABEL_GAP: i32 = 2;
const CELL_HEIGHT: i32 = LABEL + LABEL_GAP + FIELD;
/// Limits grid: row distance and the gutter between its two columns.
const GRID_PITCH: i32 = CELL_HEIGHT + 4;
const GUTTER: i32 = 20;
const SAVE_LIMITS_WIDTH: i32 = 150;
const IMAGE_LIST_HEIGHT: i32 = 254;
/// Height of an image row, as a Windows 11 list item with two lines.
const IMAGE_ROW: i32 = 48;
/// Side room of the empty-list text inside the list.
const EMPTY_INSET: i32 = 24;
/// Footer status: left of the Close button.
const STATUS_WIDTH: i32 = WIDTH - 2 * MARGIN - 100 - 12;
/// Horizontal and vertical gap between an edit and its frame. The dialog
/// paints the frame, which a child cannot, so the edit sits inset in it.
const EDIT_PAD: (i32, i32) = (2, 6);
/// The same for the image list, whose frame hugs it.
const LIST_PAD: (i32, i32) = (1, 1);
/// Text margin inside an edit, on top of its inset.
const EDIT_MARGIN: i32 = 4;

// Static control styles (the SystemServices feature is not enabled).
const SS_CENTER: u32 = 0x1;
const SS_NOPREFIX: u32 = 0x80;
const SS_ENDELLIPSIS: u32 = 0x4000;

/// Top of the Limits grid cell `index` (row-major, two columns); `column` is
/// the cell width.
fn limit_cell(index: i32, column: i32) -> (i32, i32) {
    (
        MARGIN + index % 2 * (column + GUTTER),
        CONTENT_TOP + index / 2 * GRID_PITCH,
    )
}

/// Where the cost note and the Save button start: below the grid, whose last
/// cell holds the "At the limit" choice after the limit fields.
fn limits_note_top() -> i32 {
    let rows = (LIMITS.len() as i32 + 2) / 2;
    CONTENT_TOP + (rows - 1) * GRID_PITCH + CELL_HEIGHT + 12
}

/// Bottom of the Limits tab for a cost note `note` design pixels tall.
fn limits_bottom(note: i32) -> i32 {
    limits_note_top() + note.max(ROW + 2)
}

/// Where the buttons of the Images tab start, for a heading `heading` design pixels tall.
fn image_actions_top(heading: i32) -> i32 {
    CONTENT_TOP + heading + 6 + IMAGE_LIST_HEIGHT + 8
}

/// Design pixels for `pixels` device pixels at `dpi`, rounded up so measured
/// text always fits.
fn design(pixels: i32, dpi: u32) -> i32 {
    (pixels * 96 + dpi as i32 - 1) / dpi as i32
}

/// The button Enter presses while focus rests on control `id`: the one that
/// applies the edits of the focused section, otherwise the dialog's own.
fn default_for(id: i32) -> i32 {
    match id {
        ID_PASSWORD => ID_SAVE_PASSWORD,
        ID_MODE => ID_SAVE_LIMITS,
        ID_IMAGES => ID_OPEN_IMAGE,
        _ if is_limit_edit(id) => ID_SAVE_LIMITS,
        _ => ID_CLOSE,
    }
}

fn is_limit_edit(id: i32) -> bool {
    (ID_LIMIT_FIRST..ID_LIMIT_FIRST + LIMITS.len() as i32).contains(&id)
}

/// Controls that report focus changes and selections through WM_COMMAND.
fn is_input(id: i32) -> bool {
    matches!(id, ID_PASSWORD | ID_MODE | ID_IMAGES) || is_limit_edit(id)
}

fn frame_padding(id: i32) -> (i32, i32) {
    if id == ID_IMAGES { LIST_PAD } else { EDIT_PAD }
}

/// The fills of a Cloudflare dialog.
struct Brushes {
    /// Dialog content: the lighter layer.
    content: HBRUSH,
    /// Command band with the status and the dialog's own buttons.
    footer: HBRUSH,
    input: HBRUSH,
}
impl Brushes {
    fn new() -> Self {
        let tokens = crate::theme::tokens();
        unsafe {
            Self {
                content: CreateSolidBrush(tokens.card),
                footer: CreateSolidBrush(tokens.page),
                input: CreateSolidBrush(tokens.control_fill),
            }
        }
    }
}
impl Drop for Brushes {
    fn drop(&mut self) {
        for brush in [self.content, self.footer, self.input] {
            if !brush.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                }
            }
        }
    }
}

/// A step of the guided setup.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Consent,
    /// After consent with several accounts.
    Account,
    /// When the account already has Workers of the app.
    Worker,
}
impl Step {
    fn controls(self) -> &'static [i32] {
        match self {
            Self::Consent => &[
                ID_STEP_CONSENT,
                ID_CONSENT_NOTE,
                ID_ACCOUNT_GUIDE,
                ID_CONNECT,
            ],
            Self::Account => &[ID_STEP_ACCOUNT, ID_ACCOUNT, ID_INSTALL],
            Self::Worker => &[
                ID_STEP_WORKER,
                ID_WORKER,
                ID_WORKER_NOTE,
                ID_RECONNECT,
                ID_NEW_WORKER,
            ],
        }
    }

    /// The button Enter presses, and the control that gets the focus.
    fn entry(self) -> (i32, i32) {
        match self {
            Self::Consent => (ID_CONNECT, ID_CONNECT),
            Self::Account => (ID_INSTALL, ID_ACCOUNT),
            Self::Worker => (ID_RECONNECT, ID_WORKER),
        }
    }
}

/// The existing Workers of the chosen account, for the user to choose from.
struct WorkerChoice {
    authorization: Authorization,
    account: Account,
    workers: Vec<ExistingWorker>,
}

struct State {
    settings: Settings,
    saved: bool,
    opener: Opener,
    /// What the background thread is doing.
    task: Option<Task>,
    /// Asks the running task to stop where it can.
    cancel: Arc<AtomicBool>,
    /// The user closed the window; it goes when the running task has ended.
    closing: bool,
    /// What the running or last sign-in is for.
    purpose: Purpose,
    /// The Worker runs older code than the app bundles.
    outdated: bool,
    /// This computer has no key that the Worker takes.
    broken: bool,
    /// The Worker has a name the app gives, so the app may delete it.
    deletable: bool,
    authorization: Option<Authorization>,
    choice: Option<WorkerChoice>,
    /// The Workers of the chosen account could not be listed.
    unlisted: bool,
    loaded: bool,
    /// The settings the Worker applies now.
    limits: Value,
    /// The limits that are near.
    warning: LimitWarning,
    tab: usize,
    images: ImageList,
    response: Arc<Mutex<Option<Completion>>>,
    dpi: u32,
    owner: Option<HWND>,
    /// Push button Enter presses; it is drawn with the accent fill.
    default_id: i32,
    font: HFONT,
    heading_font: HFONT,
    brushes: Brushes,
}
impl State {
    fn guided(&self) -> bool {
        self.settings.cloud_url.is_none()
    }

    /// This computer's connection, with what is stored about it now.
    fn paired(&self) -> Option<Paired> {
        let origin = self.settings.cloud_url.as_deref()?;
        Paired::new(origin, cloudflare_setup::load_credentials(origin).ok())
    }

    fn refresh_fonts(&mut self, hwnd: HWND) {
        let previous = [self.font, self.heading_font];
        self.font = crate::theme::create_ui_font(self.dpi, crate::theme::FONT_BODY_PX, 400);
        self.heading_font = crate::theme::create_ui_font(
            self.dpi,
            crate::theme::FONT_BODY_PX,
            crate::theme::FONT_WEIGHT_SECTION,
        );
        for id in 1000..=1310 {
            if let Some(child) = control(hwnd, id) {
                let font = if matches!(id, ID_STEP_CONSENT | ID_STEP_ACCOUNT | ID_STEP_WORKER) {
                    self.heading_font
                } else {
                    self.font
                };
                unsafe {
                    SendMessageW(child, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                }
            }
        }
        fit_inputs(hwnd, self.dpi);
        for font in previous {
            if !font.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
            }
        }
    }
}
impl Drop for State {
    fn drop(&mut self) {
        for font in [self.font, self.heading_font] {
            if !font.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
            }
        }
    }
}
enum Completion {
    Authorization(std::result::Result<Authorization, String>),
    /// The Workers of the app that the chosen account already has.
    Workers(
        Authorization,
        Account,
        std::result::Result<Vec<ExistingWorker>, String>,
    ),
    /// A new or an existing Worker at the end of the guided setup. `None`: cancelled before
    /// anything was changed.
    Install(std::result::Result<Option<Installed>, String>),
    /// The paired Worker as it is in the account that holds it. `None`: cancelled.
    Found(
        Authorization,
        Paired,
        std::result::Result<Option<(Account, ExistingWorker)>, String>,
    ),
    /// New keys for the paired Worker. `None`: cancelled before the Worker was changed.
    Repair(std::result::Result<Option<Installed>, String>),
    /// False: cancelled before the Worker was deleted.
    WorkerDeleted(std::result::Result<bool, String>),
    /// The statistics and the first page of images.
    Refresh(std::result::Result<(Value, Value), AdminFailure>),
    /// The next page of images.
    Page(std::result::Result<Value, AdminFailure>),
    Limits(std::result::Result<(), AdminFailure>),
    /// The deleted image, and the statistics after that if they could be read.
    Delete(std::result::Result<(String, Option<Value>), AdminFailure>),
    /// `None`: cancelled before the Worker was changed.
    WorkerUpdate(std::result::Result<Option<cloudflare_setup::CloudCredentials>, String>),
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn control(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(hwnd, id).ok() }
}
fn set_text(hwnd: HWND, id: i32, text: &str) {
    if let Some(child) = control(hwnd, id) {
        let value = wide(text);
        unsafe {
            let _ = SetWindowTextW(child, PCWSTR(value.as_ptr()));
        }
    }
}
fn get_text(hwnd: HWND, id: i32) -> std::result::Result<String, String> {
    let child = control(hwnd, id).ok_or(crate::i18n::t("Cloudflare field not found."))?;
    let size = unsafe { GetWindowTextLengthW(child) };
    if !(0..=512).contains(&size) {
        return Err(crate::i18n::t("Cloudflare field is too long.").into());
    }
    let mut buffer = vec![0u16; size as usize + 1];
    let count = unsafe { GetWindowTextW(child, &mut buffer) };
    Ok(String::from_utf16_lossy(&buffer[..count.max(0) as usize])
        .trim()
        .to_string())
}
/// Replaces the entries of a combo box or list and selects the first one.
fn fill_combo(hwnd: HWND, id: i32, entries: impl IntoIterator<Item = String>) {
    let Some(combo) = control(hwnd, id) else {
        return;
    };
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for entry in entries {
            let text = wide(&entry);
            SendMessageW(
                combo,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(text.as_ptr() as isize),
            );
        }
        SendMessageW(combo, CB_SETCURSEL, WPARAM(0), LPARAM(0));
    }
}
/// The selected entry of a combo box.
fn combo_choice(hwnd: HWND, id: i32) -> Option<usize> {
    let combo = control(hwnd, id)?;
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)) }.0;
    usize::try_from(index).ok()
}
fn create(hwnd: HWND, class: PCWSTR, id: i32, text: &str, style: WINDOW_STYLE) -> Result<HWND> {
    let text = wide(text);
    unsafe {
        CreateWindowExW(
            Default::default(),
            class,
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            hwnd,
            HMENU(id as *mut _),
            HINSTANCE::default(),
            None,
        )
    }
}
fn button(hwnd: HWND, id: i32, text: &str) -> Result<HWND> {
    push_button(hwnd, id, text, BS_PUSHBUTTON)
}
/// The button Enter presses when the dialog opens.
fn default_button(hwnd: HWND, id: i32, text: &str) -> Result<HWND> {
    push_button(hwnd, id, text, BS_DEFPUSHBUTTON)
}
fn push_button(hwnd: HWND, id: i32, text: &str, style: i32) -> Result<HWND> {
    create(
        hwnd,
        w!("BUTTON"),
        id,
        text,
        WINDOW_STYLE(WS_TABSTOP.0 | style as u32),
    )
}
/// Wrapping text; its row is sized with [`measure_text`].
fn label(hwnd: HWND, id: i32, text: &str) -> Result<HWND> {
    create(hwnd, w!("STATIC"), id, text, WINDOW_STYLE(SS_NOPREFIX))
}
/// One line that ends in an ellipsis when it is too long for its row.
/// SS_ENDELLIPSIS forces single-line rendering, so wrapping text must use
/// [`label`].
fn single_line_label(hwnd: HWND, id: i32, text: &str) -> Result<HWND> {
    create(
        hwnd,
        w!("STATIC"),
        id,
        text,
        WINDOW_STYLE(SS_NOPREFIX | SS_ENDELLIPSIS),
    )
}
/// A single-line text box; `kind` is `ES_PASSWORD` or `ES_NUMBER`.
fn edit(hwnd: HWND, id: i32, kind: i32) -> Result<HWND> {
    create(
        hwnd,
        w!("EDIT"),
        id,
        "",
        WINDOW_STYLE(WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | kind as u32),
    )
}
fn scale(value: i32, dpi: u32) -> i32 {
    value * dpi as i32 / 96
}
fn place(hwnd: HWND, id: i32, (x, y, width, height): (i32, i32, i32, i32), dpi: u32) {
    if let Some(child) = control(hwnd, id) {
        unsafe {
            let _ = MoveWindow(
                child,
                scale(x, dpi),
                scale(y, dpi) - scroll::offset(hwnd),
                scale(width, dpi),
                scale(height, dpi),
                false,
            );
        }
    }
}
/// Places an input inside the frame the dialog paints around it.
fn place_framed(hwnd: HWND, id: i32, (x, y, width, height): (i32, i32, i32, i32), dpi: u32) {
    let (pad_x, pad_y) = frame_padding(id);
    place(
        hwnd,
        id,
        (x + pad_x, y + pad_y, width - 2 * pad_x, height - 2 * pad_y),
        dpi,
    );
}

/// Text margins inside the framed edits, the selection height of the combo
/// boxes and the row height of the image list, in device pixels. Re-applied
/// whenever the fonts are, as all depend on the DPI.
fn fit_inputs(hwnd: HWND, dpi: u32) {
    let margin = scale(EDIT_MARGIN, dpi) as isize;
    for id in
        std::iter::once(ID_PASSWORD).chain(ID_LIMIT_FIRST..ID_LIMIT_FIRST + LIMITS.len() as i32)
    {
        if let Some(edit) = control(hwnd, id) {
            unsafe {
                SendMessageW(
                    edit,
                    EM_SETMARGINS,
                    WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize),
                    LPARAM(margin | margin << 16),
                );
            }
        }
    }
    if let Some(list) = control(hwnd, ID_IMAGES) {
        unsafe {
            SendMessageW(
                list,
                LB_SETITEMHEIGHT,
                WPARAM(0),
                LPARAM(scale(IMAGE_ROW, dpi) as isize),
            );
        }
    }
    for id in [ID_MODE, ID_ACCOUNT, ID_WORKER, ID_EXPIRY] {
        if let Some(combo) = control(hwnd, id) {
            unsafe {
                // wParam -1 addresses the selection field.
                SendMessageW(
                    combo,
                    CB_SETITEMHEIGHT,
                    WPARAM(usize::MAX),
                    LPARAM(scale(FIELD - 4, dpi) as isize),
                );
            }
        }
    }
}

fn current_text(child: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(child) }.max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = unsafe { GetWindowTextW(child, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..copied])
}

/// Design pixels `text` needs when word-wrapped to `width` design pixels in
/// the font of control `id`, at least one line.
fn measure_text(hwnd: HWND, dpi: u32, id: i32, text: &str, width: i32) -> i32 {
    let Some(child) = control(hwnd, id) else {
        return LABEL;
    };
    let mut text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() {
        return LABEL;
    }
    let font =
        HGDIOBJ(unsafe { SendMessageW(child, WM_GETFONT, WPARAM(0), LPARAM(0)) }.0 as *mut _);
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
    design(rect.bottom, dpi).max(LABEL)
}

/// [`measure_text`] for the text the control shows now.
fn measure_current(hwnd: HWND, dpi: u32, id: i32, width: i32) -> i32 {
    match control(hwnd, id) {
        Some(child) => measure_text(hwnd, dpi, id, &current_text(child), width),
        None => LABEL,
    }
}

/// Statistics summary of the Connection tab: uploads and views today and this
/// month, then the active images and their size in MB.
fn stats_text(values: [&dyn std::fmt::Display; 6]) -> String {
    crate::i18n::tf(
        "Today: uploads {} · views {}\r\nThis month: uploads {} · views {}\r\nActive images: {} · {} MB\r\nWatch your Cloudflare account's overall usage in its dashboard.",
        &values,
    )
}

/// Footer status: centred in the band at `band_top` (device pixels), up to
/// the three lines the band holds.
fn fit_status(hwnd: HWND, dpi: u32, band_top: i32) {
    let Some(child) = control(hwnd, ID_STATUS) else {
        return;
    };
    let height = measure_current(hwnd, dpi, ID_STATUS, STATUS_WIDTH).min(FOOTER - 4);
    unsafe {
        let _ = MoveWindow(
            child,
            scale(MARGIN, dpi),
            band_top + scale(FOOTER - height, dpi) / 2,
            scale(STATUS_WIDTH, dpi),
            scale(height, dpi),
            true,
        );
    }
}

/// Which tab of the paired dialog a control belongs to (`None`: always shown).
fn tab_of(id: i32) -> Option<usize> {
    match id {
        ID_INTRO | ID_STATS | ID_PASSWORD_LABEL | ID_PASSWORD | ID_SAVE_PASSWORD | ID_REFRESH
        | ID_UPDATE_WORKER | ID_REPAIR | ID_ACCOUNT_GUIDE | ID_FORGET | ID_DELETE_WORKER => Some(0),
        ID_MODE_LABEL | ID_MODE | ID_SAVE_LIMITS | ID_COST_NOTE => Some(1),
        _ if is_limit_edit(id)
            || (ID_LIMIT_LABEL_FIRST..ID_LIMIT_LABEL_FIRST + LIMITS.len() as i32).contains(&id) =>
        {
            Some(1)
        }
        ID_IMAGES_LABEL | ID_IMAGES | ID_IMAGES_EMPTY | ID_DELETE | ID_OPEN_IMAGE
        | ID_COPY_IMAGE | ID_LOAD_MORE => Some(IMAGES_TAB),
        _ => None,
    }
}

fn show_tab(hwnd: HWND, state: &State) {
    if state.guided() {
        return;
    }
    for id in 1000..1300 {
        if let (Some(tab), Some(child)) = (tab_of(id), control(hwnd, id)) {
            let visible = tab == state.tab
                && match id {
                    ID_UPDATE_WORKER => state.outdated && !state.broken,
                    ID_REPAIR => state.broken,
                    ID_ACCOUNT_GUIDE => state.outdated || state.broken,
                    ID_DELETE_WORKER => state.deletable,
                    // Only once the list has loaded and turned out empty.
                    ID_IMAGES_EMPTY => state.loaded && state.images.nothing_stored(),
                    ID_LOAD_MORE => state.images.more().is_some(),
                    _ => true,
                };
            unsafe {
                let _ = ShowWindow(child, if visible { SW_SHOW } else { SW_HIDE });
            }
        }
    }
    for index in 0..TAB_COUNT as i32 {
        if let Some(tab) = control(hwnd, ID_TAB_FIRST + index) {
            unsafe {
                SendMessageW(
                    tab,
                    BM_SETCHECK,
                    WPARAM(usize::from(index as usize == state.tab)),
                    LPARAM(0),
                );
            }
        }
    }
    unsafe {
        let _ = InvalidateRect(hwnd, None, true);
    }
}

/// Positions every control; returns the client height in design pixels.
/// Text rows take the height their text needs in the current font and DPI.
fn layout(hwnd: HWND, state: &State) -> i32 {
    let dpi = state.dpi;
    let right = WIDTH - MARGIN;
    let full = WIDTH - 2 * MARGIN;
    let measure = |id: i32, width: i32| measure_current(hwnd, dpi, id, width);
    let bottom = if state.guided() {
        let intro = measure(ID_INTRO, full);
        place(hwnd, ID_INTRO, (MARGIN, 18, full, intro), dpi);
        let step = 18 + intro + 16;
        place(hwnd, ID_STEP_CONSENT, (MARGIN, step, full, LABEL), dpi);
        place(hwnd, ID_STEP_ACCOUNT, (MARGIN, step, full, LABEL), dpi);
        place(hwnd, ID_STEP_WORKER, (MARGIN, step, full, LABEL), dpi);
        let note_top = step + LABEL + 4;
        let note = measure(ID_CONSENT_NOTE, full);
        place(hwnd, ID_CONSENT_NOTE, (MARGIN, note_top, full, note), dpi);
        let guide_top = note_top + note + 8;
        let guide = measure(ID_ACCOUNT_GUIDE, full);
        place(
            hwnd,
            ID_ACCOUNT_GUIDE,
            (MARGIN, guide_top, full, guide),
            dpi,
        );
        let combo_top = step + LABEL + 8;
        place(hwnd, ID_ACCOUNT, (MARGIN, combo_top, full, 220), dpi);
        place(hwnd, ID_WORKER, (MARGIN, combo_top, full, 220), dpi);
        let worker_note_top = combo_top + FIELD + 8;
        let worker_note = measure(ID_WORKER_NOTE, full);
        place(
            hwnd,
            ID_WORKER_NOTE,
            (MARGIN, worker_note_top, full, worker_note),
            dpi,
        );
        // All steps put their buttons on the same row.
        let action = (guide_top + guide + 10).max(worker_note_top + worker_note + 10);
        place(hwnd, ID_CONNECT, (MARGIN, action, 230, ROW + 2), dpi);
        place(hwnd, ID_INSTALL, (MARGIN, action, 230, ROW + 2), dpi);
        place(hwnd, ID_RECONNECT, (MARGIN, action, 230, ROW + 2), dpi);
        place(
            hwnd,
            ID_NEW_WORKER,
            (right - 200, action, 200, ROW + 2),
            dpi,
        );
        let status = action + ROW + 2 + 14;
        place(hwnd, ID_STATUS, (MARGIN, status, full, 3 * LABEL), dpi);
        status + 3 * LABEL
    } else {
        let mut x = MARGIN - 10;
        for (index, name) in tab_names().iter().enumerate() {
            let width = crate::drawing::measure_ui_text(name).0 + 2 * crate::drawing::TAB_PADDING;
            place(hwnd, ID_TAB_FIRST + index as i32, (x, 6, width, 40), dpi);
            x += width;
        }
        let top = CONTENT_TOP;
        // Connection
        place(hwnd, ID_INTRO, (MARGIN, top, full, LABEL), dpi);
        let stats_top = top + LABEL + 8;
        // Until the numbers arrive, reserve the height of a loaded summary so
        // the dialog does not jump; afterwards the real text decides.
        let mut stats = measure(ID_STATS, full);
        if !state.loaded {
            let digits: &dyn std::fmt::Display = &"88888";
            let megabytes: &dyn std::fmt::Display = &"8888.8";
            let loaded = stats_text([digits, digits, digits, digits, digits, megabytes]);
            stats = stats.max(measure_text(hwnd, dpi, ID_STATS, &loaded, full));
        }
        place(hwnd, ID_STATS, (MARGIN, stats_top, full, stats), dpi);
        let password_label = stats_top + stats + 14;
        let password_label_height = measure(ID_PASSWORD_LABEL, full);
        place(
            hwnd,
            ID_PASSWORD_LABEL,
            (MARGIN, password_label, full, password_label_height),
            dpi,
        );
        let password_top = password_label + password_label_height + 4;
        place_framed(
            hwnd,
            ID_PASSWORD,
            (MARGIN, password_top, full - 162, FIELD),
            dpi,
        );
        place(
            hwnd,
            ID_SAVE_PASSWORD,
            (right - 150, password_top, 150, ROW + 2),
            dpi,
        );
        let actions = password_top + FIELD + 16;
        place(hwnd, ID_REFRESH, (MARGIN, actions, 100, ROW + 2), dpi);
        // Never shown together: without a valid key the version of the Worker is unknown.
        for id in [ID_UPDATE_WORKER, ID_REPAIR] {
            place(hwnd, id, (MARGIN + 108, actions, 150, ROW + 2), dpi);
        }
        place(hwnd, ID_FORGET, (right - 170, actions, 170, ROW + 2), dpi);
        let delete_top = actions + ROW + 2 + 8;
        place(
            hwnd,
            ID_DELETE_WORKER,
            (right - 170, delete_top, 170, ROW + 2),
            dpi,
        );
        let last_row = if state.deletable { delete_top } else { actions };
        let buttons = last_row + ROW + 2;
        // Takes room only while Update Worker or Repair connection shows.
        let guide = measure(ID_ACCOUNT_GUIDE, full);
        let guide_top = buttons + 10;
        place(
            hwnd,
            ID_ACCOUNT_GUIDE,
            (MARGIN, guide_top, full, guide),
            dpi,
        );
        let connection = if state.outdated || state.broken {
            guide_top + guide
        } else {
            buttons
        };
        // Limits: two columns, each label above its field; the choice of what
        // happens at the limit takes the cell after the last field.
        let column = (full - GUTTER) / 2;
        for index in 0..LIMITS.len() as i32 {
            let (x, y) = limit_cell(index, column);
            place(
                hwnd,
                ID_LIMIT_LABEL_FIRST + index,
                (x, y, column, LABEL),
                dpi,
            );
            place_framed(
                hwnd,
                ID_LIMIT_FIRST + index,
                (x, y + LABEL + LABEL_GAP, column, FIELD),
                dpi,
            );
        }
        let (x, y) = limit_cell(LIMITS.len() as i32, column);
        place(hwnd, ID_MODE_LABEL, (x, y, column, LABEL), dpi);
        place(hwnd, ID_MODE, (x, y + LABEL + LABEL_GAP, column, 200), dpi);
        let note_width = full - SAVE_LIMITS_WIDTH - 16;
        let note = measure(ID_COST_NOTE, note_width);
        place(
            hwnd,
            ID_COST_NOTE,
            (MARGIN, limits_note_top(), note_width, note),
            dpi,
        );
        place(
            hwnd,
            ID_SAVE_LIMITS,
            (
                right - SAVE_LIMITS_WIDTH,
                limits_note_top(),
                SAVE_LIMITS_WIDTH,
                ROW + 2,
            ),
            dpi,
        );
        let limits = limits_bottom(note);
        // Images
        let header = measure(ID_IMAGES_LABEL, full);
        place(hwnd, ID_IMAGES_LABEL, (MARGIN, top, full, header), dpi);
        let list_top = top + header + 6;
        place_framed(
            hwnd,
            ID_IMAGES,
            (MARGIN, list_top, full, IMAGE_LIST_HEIGHT),
            dpi,
        );
        // The empty-state text sits in the middle of the list.
        let empty_width = full - 2 * EMPTY_INSET;
        let empty = measure(ID_IMAGES_EMPTY, empty_width);
        place(
            hwnd,
            ID_IMAGES_EMPTY,
            (
                MARGIN + EMPTY_INSET,
                list_top + (IMAGE_LIST_HEIGHT - empty) / 2,
                empty_width,
                empty,
            ),
            dpi,
        );
        let image_actions = image_actions_top(header);
        place(
            hwnd,
            ID_OPEN_IMAGE,
            (MARGIN, image_actions, 80, ROW + 2),
            dpi,
        );
        place(
            hwnd,
            ID_COPY_IMAGE,
            (MARGIN + 88, image_actions, 150, ROW + 2),
            dpi,
        );
        place(
            hwnd,
            ID_LOAD_MORE,
            (MARGIN + 246, image_actions, 96, ROW + 2),
            dpi,
        );
        place(
            hwnd,
            ID_DELETE,
            (right - 90, image_actions, 90, ROW + 2),
            dpi,
        );
        let images = image_actions + ROW + 2;
        connection.max(limits).max(images)
    };
    let footer = bottom + 8;
    let button_y = footer + (FOOTER - ROW - 2) / 2;
    if !state.guided() {
        fit_status(hwnd, dpi, scale(footer, dpi) - scroll::offset(hwnd));
    }
    place(hwnd, ID_CLOSE, (right - 100, button_y, 100, ROW + 2), dpi);
    unsafe {
        let _ = InvalidateRect(hwnd, None, true);
    }
    footer + FOOTER
}

/// Measures the text rows again and resizes the dialog to the new content
/// height; for text that changed after the first layout.
fn relayout(hwnd: HWND, state: &State) {
    fit_window(hwnd, state, scroll::Place::Keep);
}

/// Lays the dialog out and gives it the size its content needs.
fn fit_window(hwnd: HWND, state: &State, place: scroll::Place) {
    let height = layout(hwnd, state);
    let content = (scale(WIDTH, state.dpi), scale(height, state.dpi));
    scroll::resize(hwnd, content, place);
}

/// The scale for the content of the dialog on the screen it is on: the DPI, enlarged by the
/// Windows text size.
fn current_scale(hwnd: HWND) -> u32 {
    crate::ui::dialog_dpi(hwnd, unsafe { GetDpiForWindow(hwnd) }, WIDTH)
}

/// Follows a changed Windows text size; a minimized dialog does when it is restored.
fn follow_scale(hwnd: HWND, state: &mut State) {
    let scale = current_scale(hwnd);
    if !unsafe { IsIconic(hwnd) }.as_bool() && scale != state.dpi {
        state.dpi = scale;
        state.refresh_fonts(hwnd);
        relayout(hwnd, state);
    }
}

/// Shows the controls of one step of the guided setup and hides those of the others.
fn step_controls(hwnd: HWND, shown: Step) {
    for step in [Step::Consent, Step::Account, Step::Worker] {
        let show = if step == shown { SW_SHOW } else { SW_HIDE };
        for &id in step.controls() {
            if let Some(child) = control(hwnd, id) {
                unsafe {
                    let _ = ShowWindow(child, show);
                }
            }
        }
    }
}
/// Moves the guided page to `step`, with the step's main button as default and its first
/// control focused.
fn show_step(hwnd: HWND, state: &mut State, step: Step) {
    step_controls(hwnd, step);
    let (button, first) = step.entry();
    set_default(hwnd, state, button);
    if let Some(child) = control(hwnd, first) {
        unsafe {
            let _ = SetFocus(child);
        }
    }
}
fn set_status(hwnd: HWND, text: &str) {
    set_text(hwnd, ID_STATUS, text);
    // The footer status sits centred in its band; the guided page keeps a
    // fixed three-line area.
    if control(hwnd, ID_TAB_FIRST).is_some() {
        let dpi = current_scale(hwnd);
        fit_status(hwnd, dpi, footer_top(hwnd, dpi));
    }
}
fn set_task(hwnd: HWND, state: &mut State, task: Option<Task>) {
    state.task = task;
    sync_actions(hwnd, state);
}
/// The buttons wait for the running task; Open, Copy link and Delete also need a selected
/// image.
fn sync_actions(hwnd: HWND, state: &State) {
    let idle = state.task.is_none();
    let selected = idle && selected_image(hwnd, state).is_some();
    for (id, enabled) in [
        (ID_CONNECT, idle),
        (ID_INSTALL, idle),
        (ID_REFRESH, idle),
        (ID_SAVE_LIMITS, idle),
        (ID_SAVE_PASSWORD, idle),
        (ID_FORGET, idle),
        (ID_UPDATE_WORKER, idle),
        (ID_RECONNECT, idle),
        (ID_NEW_WORKER, idle),
        (ID_REPAIR, idle),
        (ID_DELETE_WORKER, idle),
        (ID_LOAD_MORE, idle),
        (ID_OPEN_IMAGE, selected),
        (ID_COPY_IMAGE, selected),
        (ID_DELETE, selected),
    ] {
        if let Some(button) = control(hwnd, id) {
            focus::set_enabled(hwnd, button, enabled);
        }
    }
}
/// Makes `id` the push button Enter presses: its style and accent fill
/// follow, as with `DM_SETDEFID` in a standard dialog.
fn set_default(hwnd: HWND, state: &mut State, id: i32) {
    move_default(hwnd, &mut state.default_id, id);
}
fn move_default(hwnd: HWND, current: &mut i32, id: i32) {
    if *current == id {
        return;
    }
    let previous = std::mem::replace(current, id);
    for (button, style) in [(previous, BS_PUSHBUTTON), (id, BS_DEFPUSHBUTTON)] {
        if let Some(child) = control(hwnd, button) {
            unsafe {
                SendMessageW(child, BM_SETSTYLE, WPARAM(style as usize), LPARAM(1));
            }
        }
    }
}
/// Runs `work` on a background thread. It gets the flag that is set when the window is closed
/// meanwhile.
fn start(
    hwnd: HWND,
    state: &mut State,
    task: Task,
    work: impl FnOnce(&AtomicBool) -> Completion + Send + 'static,
) {
    if state.task.is_some() {
        return;
    }
    set_task(hwnd, state, Some(task));
    let cancel = Arc::new(AtomicBool::new(false));
    state.cancel = cancel.clone();
    let output = state.response.clone();
    let window = hwnd.0 as usize;
    if let Err(error) = std::thread::Builder::new()
        .name("isolmass-cloud-settings".into())
        .spawn(move || {
            let completion = work(&cancel);
            if task.closing_status().is_none() && cancel.load(Ordering::Acquire) {
                // The window did not wait for this.
                return;
            }
            match output.lock() {
                Ok(mut slot) => *slot = Some(completion),
                Err(_) => {
                    crate::diagnostics::record("cloud settings", "Cloud response lock failed.");
                    return;
                }
            }
            if let Err(error) = unsafe {
                PostMessageW(
                    HWND(window as *mut _),
                    WM_CLOUD_RESULT,
                    WPARAM(0),
                    LPARAM(0),
                )
            } {
                crate::diagnostics::record(
                    "cloud settings",
                    &format!("Cloud response notification failed: {error}"),
                );
            }
        })
    {
        set_task(hwnd, state, None);
        set_status(
            hwnd,
            &crate::i18n::tf("Could not start the Cloudflare request: {}", &[&error]),
        );
    }
}
fn begin_authorization(hwnd: HWND, state: &mut State, purpose: Purpose) {
    state.purpose = purpose;
    state.unlisted = false;
    set_status(hwnd, purpose.status());
    start(hwnd, state, Task::SignIn, |cancel| {
        Completion::Authorization(cloudflare_oauth::authorize(cancel))
    });
}
/// Looks whether `account` already has Workers of the app.
fn look_for_workers(hwnd: HWND, state: &mut State, auth: Authorization, account: Account) {
    set_status(
        hwnd,
        &crate::i18n::tf("Looking for existing Workers in {}…", &[&account.name]),
    );
    start(hwnd, state, Task::Load, move |cancel| {
        let found =
            cloudflare_oauth::existing_workers(auth.access_token.as_str(), &account, cancel);
        Completion::Workers(auth, account, found)
    });
}
/// Lets the user choose between the existing Workers of the account and a new one.
fn choose_worker(hwnd: HWND, state: &mut State, choice: WorkerChoice) {
    let step = if choice.authorization.accounts.len() > 1 {
        3
    } else {
        2
    };
    set_text(
        hwnd,
        ID_STEP_WORKER,
        &crate::i18n::tf("{} · Choose the Worker", &[&step]),
    );
    fill_combo(
        hwnd,
        ID_WORKER,
        choice.workers.iter().map(model::worker_label),
    );
    let note = model::reconnect_note(cloudflare_setup::stored_password().is_ok());
    set_text(hwnd, ID_WORKER_NOTE, &note);
    relayout(hwnd, state);
    let status = crate::i18n::tf(
        "{} already has a Worker of isolmaSS. Reconnect to it to manage its images, or create a new one.",
        &[&choice.account.name],
    );
    state.choice = Some(choice);
    show_step(hwnd, state, Step::Worker);
    set_status(hwnd, &status);
}
/// Whether the bundled version may replace the code of `worker`. Cancel is the default.
fn may_replace(hwnd: HWND, worker: &ExistingWorker) -> bool {
    model::replace_question(worker).is_none_or(|question| {
        crate::ui::confirm_action(
            hwnd,
            crate::i18n::t("Replace the Worker's code?"),
            &question,
            crate::i18n::t("Replace"),
            true,
        )
    })
}
fn reconnect_to_choice(hwnd: HWND, state: &mut State) {
    let chosen = combo_choice(hwnd, ID_WORKER)
        .and_then(|index| state.choice.as_ref()?.workers.get(index).cloned());
    let Some(worker) = chosen.filter(|worker| may_replace(hwnd, worker)) else {
        return;
    };
    if let Some(choice) = state.choice.take() {
        begin_reconnect(
            hwnd,
            state,
            choice.authorization,
            choice.account,
            worker.name,
            None,
        );
    }
}
/// Gives an existing Worker the bundled code and new keys. `paired` is the connection that
/// this computer already has to it: then it is a repair, otherwise the end of the setup.
fn begin_reconnect(
    hwnd: HWND,
    state: &mut State,
    auth: Authorization,
    account: Account,
    worker: String,
    paired: Option<Paired>,
) {
    set_status(
        hwnd,
        &crate::i18n::tf("Reconnecting to {}; keep this window open…", &[&worker]),
    );
    start(hwnd, state, Task::Change, move |cancel| {
        let outcome = cloudflare_oauth::reconnect(
            auth.access_token.as_str(),
            &account,
            &worker,
            paired.as_ref(),
            cancel,
        );
        if paired.is_some() {
            Completion::Repair(outcome)
        } else {
            Completion::Install(outcome)
        }
    });
}
fn begin_install(hwnd: HWND, state: &mut State, auth: Authorization, account: Account) {
    let status = if state.unlisted {
        crate::i18n::tf(
            "The Workers in {} could not be listed, so a new one is created; keep this window open…",
            &[&account.name],
        )
    } else {
        crate::i18n::tf(
            "Installing a new Worker in {}; keep this window open…",
            &[&account.name],
        )
    };
    set_status(hwnd, &status);
    start(hwnd, state, Task::Change, move |cancel| {
        Completion::Install(cloudflare_oauth::install(
            auth.access_token.as_str(),
            &account,
            cancel,
        ))
    });
}
fn load_stats(origin: &str, cancel: &AtomicBool) -> std::result::Result<Value, AdminFailure> {
    cloudflare_setup::admin_json(origin, "/api/stats", "GET", None, cancel)
}
fn load_images(
    origin: &str,
    offset: u64,
    cancel: &AtomicBool,
) -> std::result::Result<Value, AdminFailure> {
    let path = format!("/api/images?limit={IMAGE_PAGE}&offset={offset}");
    cloudflare_setup::admin_json(origin, &path, "GET", None, cancel)
}
fn refresh(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.settings.cloud_url.clone() else {
        return;
    };
    set_status(hwnd, crate::i18n::t("Loading statistics and images…"));
    start(hwnd, state, Task::Load, move |cancel| {
        Completion::Refresh(
            load_stats(&origin, cancel)
                .and_then(|stats| load_images(&origin, 0, cancel).map(|images| (stats, images))),
        )
    });
}
fn load_more(hwnd: HWND, state: &mut State) {
    let (Some(origin), Some(offset)) = (state.settings.cloud_url.clone(), state.images.more())
    else {
        return;
    };
    set_status(hwnd, crate::i18n::t("Loading more images…"));
    start(hwnd, state, Task::Load, move |cancel| {
        Completion::Page(load_images(&origin, offset, cancel))
    });
}
fn save_limits(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.settings.cloud_url.clone() else {
        return;
    };
    if !state.loaded {
        crate::ui::error(
            hwnd,
            "Cloudflare",
            crate::i18n::t("Load the current limits with Refresh first."),
        );
        return;
    }
    let texts = std::array::from_fn(|index| {
        get_text(hwnd, ID_LIMIT_FIRST + index as i32).unwrap_or_default()
    });
    let mut values = match model::read_limits(&texts, &state.limits) {
        Ok(values) => values,
        Err((index, message)) => {
            crate::ui::error(hwnd, crate::i18n::t("Invalid limit"), &message);
            if let Some(field) = control(hwnd, ID_LIMIT_FIRST + index as i32) {
                unsafe {
                    let _ = SetFocus(field);
                    SendMessageW(field, EM_SETSEL, WPARAM(0), LPARAM(-1));
                }
            }
            return;
        }
    };
    let action = match combo_choice(hwnd, ID_MODE) {
        Some(0) => "warn",
        Some(1) => "block_upload",
        _ => {
            crate::ui::error(
                hwnd,
                "Cloudflare",
                crate::i18n::t("Choose what happens at the limit."),
            );
            return;
        }
    };
    values.insert("limit_action".into(), json!(action));
    let retention_days = count(&state.limits, "retention_days");
    // Cancel is the default here, so a second Enter does not confirm the first one.
    if let Some(warning) = state
        .images
        .deletion_warning(&values, retention_days, unix_time())
        && !crate::ui::confirm_action(
            hwnd,
            crate::i18n::t("Delete older images?"),
            &warning,
            crate::i18n::t("Save and delete"),
            true,
        )
    {
        return;
    }
    set_status(hwnd, crate::i18n::t("Saving limits…"));
    start(hwnd, state, Task::Change, move |cancel| {
        let settings = Value::Object(values);
        Completion::Limits(
            cloudflare_setup::admin_json(&origin, "/api/settings", "PUT", Some(&settings), cancel)
                .map(|_| ()),
        )
    });
}
fn unix_time() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}
fn count(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}
/// The numbers of the Connection tab, and the limits they are near.
fn show_numbers(hwnd: HWND, state: &mut State, stats: &Value) {
    let daily = &stats["daily"];
    let monthly = &stats["monthly"];
    let stored = &stats["images"];
    let megabytes = count(stored, "stored_bytes") as f64 / 1_000_000.0;
    set_text(
        hwnd,
        ID_STATS,
        &stats_text([
            &count(daily, "uploads"),
            &count(daily, "views"),
            &count(monthly, "uploads"),
            &count(monthly, "views"),
            &count(stored, "active"),
            &format!("{megabytes:.1}"),
        ]),
    );
    state.warning = model::limit_warning(stats);
}
/// The stored limits in the fields of the Limits tab.
fn show_limits(hwnd: HWND, state: &mut State, settings: &Value) {
    for (index, limit) in LIMITS.iter().enumerate() {
        if let Some(number) = settings[limit.field].as_u64() {
            set_text(hwnd, ID_LIMIT_FIRST + index as i32, &limit.shown(number));
        }
    }
    let mode = match settings["limit_action"].as_str() {
        Some("warn") => 0,
        Some("block_upload") => 1,
        Some("block_all") => 1,
        _ => -1,
    };
    if let Some(combo) = control(hwnd, ID_MODE) {
        unsafe {
            SendMessageW(combo, CB_SETCURSEL, WPARAM(mode as usize), LPARAM(0));
        }
    }
    state.limits = settings.clone();
}
/// Shows everything a refresh brings.
fn show_loaded(hwnd: HWND, state: &mut State, stats: &Value, images: &Value) {
    // Workers installed before versioning report nothing: treat them as 1.
    state.outdated =
        stats["worker_version"].as_u64().unwrap_or(1) < cloudflare_oauth::WORKER_VERSION;
    state.broken = false;
    state.loaded = true;
    show_numbers(hwnd, state, stats);
    show_limits(hwnd, state, &stats["settings"]);
    state.images = ImageList::new(count(&stats["images"], "active"));
    if let Some(list) = control(hwnd, ID_IMAGES) {
        unsafe {
            SendMessageW(list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        }
    }
    add_images(hwnd, state, images);
    if let Some(list) = control(hwnd, ID_IMAGES) {
        unsafe {
            SendMessageW(list, LB_SETCURSEL, WPARAM(0), LPARAM(0));
        }
    }
    show_images_changed(hwnd, state);
    // The summary may wrap differently once the numbers are known.
    relayout(hwnd, state);
    show_loaded_status(hwnd, state);
}
/// Adds a page of images to the end of the list.
fn add_images(hwnd: HWND, state: &mut State, page: &Value) {
    let origin = state.settings.cloud_url.as_deref().unwrap_or_default();
    let added = state.images.append(page, origin);
    let Some(list) = control(hwnd, ID_IMAGES) else {
        return;
    };
    for record in added {
        let label = wide(&model::image_label(record));
        unsafe {
            SendMessageW(
                list,
                LB_ADDSTRING,
                WPARAM(0),
                LPARAM(label.as_ptr() as isize),
            );
        }
    }
}
/// Updates what depends on the loaded images: the heading of the list, the empty-list text
/// and the buttons.
fn show_images_changed(hwnd: HWND, state: &State) {
    let heading = if state.images.more().is_some() {
        crate::i18n::tf(
            "{} of {} images · Double-click to open",
            &[&state.images.len(), &state.images.total()],
        )
    } else {
        crate::i18n::t("Recent images · Double-click to open").to_owned()
    };
    set_text(hwnd, ID_IMAGES_LABEL, &heading);
    show_tab(hwnd, state);
    sync_actions(hwnd, state);
}
fn show_loaded_status(hwnd: HWND, state: &State) {
    let nothing_stored = state.images.nothing_stored();
    let status = model::loaded_status(state.outdated, nothing_stored, state.warning);
    set_status(hwnd, &status);
}
/// Takes a deleted image out of the list and selects its neighbour. The fields of the Limits
/// tab stay as they are: they may hold edits.
fn remove_image(hwnd: HWND, state: &mut State, id: &str, stats: Option<&Value>) {
    if let (Some(index), Some(list)) = (state.images.remove(id), control(hwnd, ID_IMAGES)) {
        let next = index.min(state.images.len().saturating_sub(1));
        unsafe {
            SendMessageW(list, LB_DELETESTRING, WPARAM(index), LPARAM(0));
            SendMessageW(list, LB_SETCURSEL, WPARAM(next), LPARAM(0));
        }
    }
    if let Some(stats) = stats {
        show_numbers(hwnd, state, stats);
        state.images.set_total(count(&stats["images"], "active"));
    }
    show_images_changed(hwnd, state);
    set_status(hwnd, crate::i18n::t("Image deleted."));
}

fn selected_image(hwnd: HWND, state: &State) -> Option<&Image> {
    let list = control(hwnd, ID_IMAGES)?;
    let index = unsafe { SendMessageW(list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    usize::try_from(index)
        .ok()
        .and_then(|index| state.images.get(index))
}

fn open_image(hwnd: HWND, state: &State) {
    match selected_image(hwnd, state) {
        Some(image) => {
            if let Err(error) = crate::upload::open_link(&image.url) {
                crate::ui::error(hwnd, crate::i18n::t("Open image"), &error);
            }
        }
        None => crate::ui::error(
            hwnd,
            crate::i18n::t("Open image"),
            crate::i18n::t("Select an image in the list first."),
        ),
    }
}

fn copy_image(hwnd: HWND, state: &State) {
    match selected_image(hwnd, state) {
        Some(image) => match crate::clipboard::copy_text_to_clipboard(Some(hwnd), &image.url) {
            Ok(()) => set_status(hwnd, crate::i18n::t("Link copied to the clipboard.")),
            Err(error) => crate::ui::error(hwnd, crate::i18n::t("Copy link"), &error.to_string()),
        },
        None => crate::ui::error(
            hwnd,
            crate::i18n::t("Copy link"),
            crate::i18n::t("Select an image in the list first."),
        ),
    }
}
fn delete_image(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.settings.cloud_url.clone() else {
        return;
    };
    let Some(id) = selected_image(hwnd, state).map(|image| image.id.clone()) else {
        crate::ui::error(
            hwnd,
            crate::i18n::t("Delete image"),
            crate::i18n::t("Select an image in the list first."),
        );
        return;
    };
    if !crate::ui::confirm_action(
        hwnd,
        crate::i18n::t("Delete image"),
        crate::i18n::t("The link will stop working permanently. Continue?"),
        crate::i18n::t("Delete"),
        true,
    ) {
        return;
    }
    set_status(hwnd, crate::i18n::t("Deleting image…"));
    start(hwnd, state, Task::Change, move |cancel| {
        let path = format!("/api/images/{id}");
        Completion::Delete(
            cloudflare_setup::admin_json(&origin, &path, "DELETE", None, cancel)
                .map(|_| (id, load_stats(&origin, cancel).ok())),
        )
    });
}
fn save_password(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.settings.cloud_url.as_deref() else {
        return;
    };
    let password = match get_text(hwnd, ID_PASSWORD) {
        Ok(value) if value.is_empty() => None,
        Ok(value) if cloudflare_setup::valid_image_password(&value) => Some(value),
        Ok(_) => {
            crate::ui::error(
                hwnd,
                crate::i18n::t("Image password"),
                crate::i18n::t(
                    "The password needs at least 12 characters and at most 128 UTF-8 bytes; leave it empty for none.",
                ),
            );
            return;
        }
        Err(error) => {
            crate::ui::error(hwnd, crate::i18n::t("Image password"), &error);
            return;
        }
    };
    match cloudflare_setup::load_credentials(origin).and_then(|mut credentials| {
        credentials.share_password = password;
        cloudflare_setup::save_credentials(&credentials)
    }) {
        Ok(()) => set_status(
            hwnd,
            crate::i18n::t("The password for new uploads is stored protected on this computer."),
        ),
        Err(error) => crate::ui::error(hwnd, crate::i18n::t("Image password"), &error),
    }
}
fn disconnect(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.settings.cloud_url.as_deref() else {
        return;
    };
    if crate::ui::confirm_action(
        hwnd,
        crate::i18n::t("Disconnect"),
        &model::disconnect_question(
            origin,
            matches!(cloudflare_setup::stored_password(), Ok(Some(_))),
        ),
        crate::i18n::t("Disconnect"),
        true,
    ) && forget_connection(hwnd, state)
    {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
/// Removes the connection of this computer, and tells why when that fails.
fn forget_connection(hwnd: HWND, state: &mut State) -> bool {
    // Only the address is persisted: the settings held here may carry edits
    // the owner has not saved yet.
    if let Err(error) = Settings::save_cloud_url(None) {
        crate::ui::error(
            hwnd,
            crate::i18n::t("Could not save settings"),
            &error.to_string(),
        );
        return false;
    }
    if let Err(error) = cloudflare_setup::forget_credentials() {
        crate::ui::error(
            hwnd,
            crate::i18n::t("Could not delete the credentials"),
            &error,
        );
        return false;
    }
    state.settings.cloud_url = None;
    state.saved = true;
    true
}
fn repair_connection(hwnd: HWND, state: &mut State) {
    let Some(paired) = state.paired() else {
        crate::ui::error(
            hwnd,
            crate::i18n::t("Repair connection"),
            crate::i18n::t("Could not determine this connection's Worker name."),
        );
        return;
    };
    if crate::ui::confirm_action(
        hwnd,
        crate::i18n::t("Repair connection"),
        &model::repair_question(&paired.worker, cloudflare_setup::stored_password().is_ok()),
        crate::i18n::t("Repair connection"),
        false,
    ) {
        begin_authorization(hwnd, state, Purpose::Repair);
    }
}
/// The paired Worker, if it has a name the app gives. The app deletes no other.
fn deletable_worker(state: &State) -> Option<Paired> {
    state
        .paired()
        .filter(|paired| cloudflare_setup::is_app_worker(&paired.worker))
}
fn delete_worker(hwnd: HWND, state: &mut State) {
    let Some(paired) = deletable_worker(state) else {
        return;
    };
    let images = state.loaded.then(|| state.images.total());
    if crate::ui::confirm_action(
        hwnd,
        crate::i18n::t("Delete Worker"),
        &model::delete_question(&paired.worker, images),
        crate::i18n::t("Delete permanently"),
        true,
    ) {
        begin_authorization(hwnd, state, Purpose::DeleteWorker);
    }
}
fn command(hwnd: HWND, state: &mut State, id: i32) {
    if state.task.is_some() && id != ID_CLOSE {
        return;
    }
    match id {
        ID_CONNECT => begin_authorization(hwnd, state, Purpose::Setup),
        ID_INSTALL => {
            let selected = combo_choice(hwnd, ID_ACCOUNT)
                .and_then(|i| state.authorization.as_ref()?.accounts.get(i).cloned());
            if let Some(account) = selected
                && let Some(auth) = state.authorization.take()
            {
                look_for_workers(hwnd, state, auth, account);
            } else {
                crate::ui::error(hwnd, "Cloudflare", crate::i18n::t("Choose an account."));
            }
        }
        ID_RECONNECT => reconnect_to_choice(hwnd, state),
        ID_NEW_WORKER => {
            if let Some(choice) = state.choice.take() {
                begin_install(hwnd, state, choice.authorization, choice.account);
            }
        }
        ID_REFRESH => refresh(hwnd, state),
        ID_LOAD_MORE => load_more(hwnd, state),
        ID_SAVE_LIMITS => save_limits(hwnd, state),
        ID_SAVE_PASSWORD => save_password(hwnd, state),
        ID_DELETE => delete_image(hwnd, state),
        ID_OPEN_IMAGE => open_image(hwnd, state),
        ID_COPY_IMAGE => copy_image(hwnd, state),
        ID_UPDATE_WORKER => begin_authorization(hwnd, state, Purpose::Update),
        ID_REPAIR => repair_connection(hwnd, state),
        ID_FORGET => disconnect(hwnd, state),
        ID_DELETE_WORKER => delete_worker(hwnd, state),
        ID_CLOSE => close(hwnd, state),
        _ => {}
    }
}
/// Closes the window, once a running task that must not be left alone has ended.
fn close(hwnd: HWND, state: &mut State) {
    state.cancel.store(true, Ordering::Release);
    if let Some(status) = state.task.and_then(Task::closing_status) {
        state.closing = true;
        set_status(hwnd, status);
        return;
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn show_failure(hwnd: HWND, status: &str, title: &str, error: &str) {
    set_status(hwnd, status);
    crate::ui::error(hwnd, title, error);
}

/// Takes over the result of the background task. When the window is closing, results are kept
/// and failed changes are reported, but nothing new starts.
fn complete(hwnd: HWND, state: &mut State, completion: Completion) {
    let failed = crate::i18n::t("The Cloudflare operation failed; see the message for details.");
    match completion {
        // Whatever came of a cancelled sign-in; dropping an authorization revokes it.
        Completion::Authorization(_) if state.closing => {}
        Completion::Authorization(result) => {
            // The browser holds the foreground after the consent page.
            crate::ui::bring_to_front(hwnd);
            match result {
                Ok(auth) => match state.purpose {
                    Purpose::Setup => choose_account(hwnd, state, auth),
                    Purpose::Update => begin_update(hwnd, state, auth),
                    Purpose::Repair => find_worker(hwnd, state, auth),
                    Purpose::DeleteWorker => begin_deletion(hwnd, state, auth),
                },
                Err(error) => show_failure(hwnd, failed, "Cloudflare", &error),
            }
        }
        Completion::Workers(authorization, account, Ok(workers)) if !workers.is_empty() => {
            choose_worker(
                hwnd,
                state,
                WorkerChoice {
                    authorization,
                    account,
                    workers,
                },
            );
        }
        Completion::Workers(auth, account, found) => {
            state.unlisted = found.is_err();
            if let Err(error) = found {
                crate::diagnostics::record("cloudflare worker list", &error);
            }
            begin_install(hwnd, state, auth, account);
        }
        Completion::Install(Ok(Some(installed))) => finish_install(hwnd, state, installed),
        Completion::Install(Ok(None)) => {}
        Completion::Install(Err(error)) => {
            show_step(hwnd, state, Step::Consent);
            show_failure(
                hwnd,
                crate::i18n::t("Setup did not finish. Choose Continue with Cloudflare again."),
                "Cloudflare",
                &error,
            );
        }
        Completion::Found(auth, paired, Ok(Some((account, worker)))) => {
            if may_replace(hwnd, &worker) {
                begin_reconnect(hwnd, state, auth, account, worker.name, Some(paired));
            } else {
                set_status(hwnd, no_key_status());
            }
        }
        Completion::Found(_, _, Ok(None)) | Completion::Repair(Ok(None)) => {}
        Completion::Found(_, _, Err(error)) | Completion::Repair(Err(error)) => {
            repair_failed(hwnd, &error);
        }
        Completion::Repair(Ok(Some(installed))) => finish_repair(hwnd, state, installed),
        Completion::WorkerDeleted(Ok(true)) => finish_deletion(hwnd, state),
        Completion::WorkerDeleted(Ok(false)) => {}
        Completion::WorkerDeleted(Err(error)) => {
            set_status(
                hwnd,
                crate::i18n::t("The connection stays; see the message for details."),
            );
            // It can name the user's Cloudflare accounts.
            crate::ui::private_error(hwnd, crate::i18n::t("Delete Worker"), &error);
        }
        Completion::WorkerUpdate(result) => {
            let stored = result.and_then(|updated| match updated {
                Some(credentials) => cloudflare_setup::save_credentials(&credentials),
                None => Ok(()),
            });
            match stored {
                Ok(()) if state.closing => {}
                Ok(()) => {
                    state.outdated = false;
                    relayout(hwnd, state);
                    show_tab(hwnd, state);
                    refresh(hwnd, state);
                }
                Err(error) => {
                    set_status(
                        hwnd,
                        crate::i18n::t("Could not update the Worker; see the message for details."),
                    );
                    // It can name the user's Cloudflare accounts.
                    crate::ui::private_error(hwnd, crate::i18n::t("Worker update"), &error);
                }
            }
        }
        Completion::Refresh(Ok((stats, images))) => show_loaded(hwnd, state, &stats, &images),
        Completion::Page(Ok(page)) => {
            add_images(hwnd, state, &page);
            show_images_changed(hwnd, state);
            show_loaded_status(hwnd, state);
        }
        Completion::Limits(Ok(())) if state.closing => {}
        Completion::Limits(Ok(())) => refresh(hwnd, state),
        Completion::Delete(Ok((id, stats))) => remove_image(hwnd, state, &id, stats.as_ref()),
        Completion::Refresh(Err(failure))
        | Completion::Page(Err(failure))
        | Completion::Limits(Err(failure))
        | Completion::Delete(Err(failure)) => {
            let status = if failure.unpaired {
                offer_repair(hwnd, state);
                no_key_status()
            } else {
                failed
            };
            show_failure(hwnd, status, "Cloudflare", &failure.message);
        }
    }
}

fn no_key_status() -> &'static str {
    crate::i18n::t("This computer has no valid key for your Worker. Press Repair connection.")
}

/// Shows the Connection tab with the button that pairs this computer again.
fn offer_repair(hwnd: HWND, state: &mut State) {
    state.broken = true;
    state.tab = 0;
    relayout(hwnd, state);
    show_tab(hwnd, state);
    set_default(hwnd, state, ID_REPAIR);
}

/// Goes on with the repair after the consent: looks for the paired Worker and the version of
/// its code.
fn find_worker(hwnd: HWND, state: &mut State, auth: Authorization) {
    let Some(paired) = state.paired() else {
        return;
    };
    set_status(
        hwnd,
        crate::i18n::t("Looking for the Worker of this computer…"),
    );
    start(hwnd, state, Task::Load, move |cancel| {
        let found = cloudflare_oauth::find_paired(
            auth.access_token.as_str(),
            &auth.accounts,
            &paired,
            cancel,
        );
        Completion::Found(auth, paired, found)
    });
}

fn repair_failed(hwnd: HWND, error: &str) {
    set_status(
        hwnd,
        crate::i18n::t("The connection is not repaired; see the message for details."),
    );
    // It can name the user's Cloudflare accounts.
    crate::ui::private_error(hwnd, crate::i18n::t("Repair connection"), error);
}

/// Stores the new keys of the paired Worker, which it takes from now on.
fn finish_repair(hwnd: HWND, state: &mut State, installed: Installed) {
    match cloudflare_setup::save_pairing(&installed.credentials) {
        Ok(true) => {}
        Ok(false) => crate::ui::info(
            hwnd,
            crate::i18n::t("Repair connection"),
            &model::repaired_without_password(),
        ),
        Err(error) => {
            repair_failed(hwnd, &error);
            return;
        }
    }
    if state.closing {
        return;
    }
    state.broken = false;
    state.outdated = false;
    set_default(hwnd, state, ID_CLOSE);
    relayout(hwnd, state);
    show_tab(hwnd, state);
    if installed.ready {
        refresh(hwnd, state);
    } else {
        set_status(
            hwnd,
            crate::i18n::t(
                "The connection is repaired, but the Worker does not answer yet. Press Refresh in a few minutes.",
            ),
        );
    }
}

/// Goes on with the deletion of the paired Worker after the consent.
fn begin_deletion(hwnd: HWND, state: &mut State, auth: Authorization) {
    let Some(paired) = deletable_worker(state) else {
        return;
    };
    set_status(
        hwnd,
        crate::i18n::t("Deleting the Worker; keep this window open…"),
    );
    start(hwnd, state, Task::Change, move |cancel| {
        Completion::WorkerDeleted(cloudflare_oauth::delete_worker(
            auth.access_token.as_str(),
            &auth.accounts,
            &paired,
            cancel,
        ))
    });
}

/// Removes the connection to the deleted Worker and lets the window close.
fn finish_deletion(hwnd: HWND, state: &mut State) {
    if let Some(origin) = state.settings.cloud_url.as_deref() {
        crate::upload::forget_links_of(origin);
    }
    if !forget_connection(hwnd, state) {
        set_status(
            hwnd,
            crate::i18n::t(
                "The Worker is deleted, but the connection of this computer is not removed yet. Press Disconnect.",
            ),
        );
        return;
    }
    state.closing = true;
    crate::ui::info(
        hwnd,
        crate::i18n::t("Worker deleted"),
        crate::i18n::t(
            "The Worker and all its images are deleted, and this computer is disconnected.",
        ),
    );
}

/// Goes on with the update of the existing Worker after the consent.
fn begin_update(hwnd: HWND, state: &mut State, auth: Authorization) {
    let credentials = state
        .settings
        .cloud_url
        .as_deref()
        .ok_or_else(|| crate::i18n::t("No connection found.").to_string())
        .and_then(cloudflare_setup::load_credentials);
    let credentials = match credentials {
        Ok(credentials) => credentials,
        Err(error) => {
            show_failure(
                hwnd,
                crate::i18n::t("Could not update the Worker; see the message for details."),
                crate::i18n::t("Worker update"),
                &error,
            );
            return;
        }
    };
    set_status(
        hwnd,
        crate::i18n::t("Updating the Worker; keep this window open…"),
    );
    start(hwnd, state, Task::Change, move |cancel| {
        Completion::WorkerUpdate(cloudflare_oauth::update_worker(
            auth.access_token.as_str(),
            &auth.accounts,
            &credentials,
            cancel,
        ))
    });
}

/// Goes on with the guided setup after the consent: in the only authorized account, or in the
/// one the user picks.
fn choose_account(hwnd: HWND, state: &mut State, auth: Authorization) {
    let only = match auth.accounts.as_slice() {
        [account] => Some(account.clone()),
        _ => None,
    };
    if let Some(account) = only {
        look_for_workers(hwnd, state, auth, account);
    } else {
        fill_combo(
            hwnd,
            ID_ACCOUNT,
            auth.accounts
                .iter()
                .map(|account| format!("{} · {}", account.name, &account.id[24..])),
        );
        state.authorization = Some(auth);
        show_step(hwnd, state, Step::Account);
        set_status(
            hwnd,
            crate::i18n::t(
                "Choose an account; a new Worker is created only in the account you choose.",
            ),
        );
    }
}

/// Stores the connection to the Worker, whose only keys are on this computer, and lets the
/// window close.
fn finish_install(hwnd: HWND, state: &mut State, installed: Installed) {
    let credentials = installed.credentials;
    // Only the address is persisted: the settings held here may carry edits the owner has not
    // saved yet.
    let stored = cloudflare_setup::save_pairing(&credentials).and_then(|password_known| {
        Settings::save_cloud_url(Some(credentials.origin.clone()))
            .map(|()| password_known)
            .map_err(|error| error.to_string())
    });
    let password_known = match stored {
        Ok(password_known) => password_known,
        Err(error) => {
            show_failure(
                hwnd,
                crate::i18n::t(
                    "The Worker was installed but the local connection could not be saved.",
                ),
                crate::i18n::t("Could not save the setup"),
                &error,
            );
            return;
        }
    };
    // The editor goes on with the upload as soon as it gets the settings.
    state.saved = state.opener.goes_on(state.closing);
    let uploads = state.saved && state.opener == Opener::Upload;
    state.settings.cloud_url = Some(credentials.origin);
    state.closing = true;
    let message = model::ready_message(SetupEnd {
        ready: installed.ready,
        uploads,
        created: installed.created,
        unlisted: state.unlisted,
        password_known,
    });
    crate::ui::info(hwnd, crate::i18n::t("Cloudflare is ready"), &message);
}

fn footer_top(hwnd: HWND, dpi: u32) -> i32 {
    scroll::content_bottom(hwnd) - scale(FOOTER, dpi)
}

fn in_footer(id: i32, state: &State) -> bool {
    id == ID_CLOSE || (id == ID_STATUS && !state.guided())
}

/// The text-box frame around a visible input, in client coordinates. The
/// input sits inset in it (see [`place_framed`]), so the frame is its window
/// rectangle grown by the padding.
fn input_frame(hwnd: HWND, dpi: u32, id: i32) -> Option<RECT> {
    let child = control(hwnd, id)?;
    if !unsafe { IsWindowVisible(child) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    unsafe { GetWindowRect(child, &mut rect) }.ok()?;
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    // A null source window maps from screen coordinates.
    unsafe { MapWindowPoints(HWND::default(), hwnd, &mut corners) };
    let (pad_x, pad_y) = frame_padding(id);
    Some(RECT {
        left: corners[0].x - scale(pad_x, dpi),
        top: corners[0].y - scale(pad_y, dpi),
        right: corners[1].x + scale(pad_x, dpi),
        bottom: corners[1].y + scale(pad_y, dpi),
    })
}

fn framed_ids() -> impl Iterator<Item = i32> {
    [ID_PASSWORD, ID_IMAGES]
        .into_iter()
        .chain(ID_LIMIT_FIRST..ID_LIMIT_FIRST + LIMITS.len() as i32)
}

/// Windows 11 text boxes: a rounded `stroke` frame on the input fill, and
/// while an edit has the focus a 2 px accent line along its bottom edge.
fn paint_input_frames(hwnd: HWND, dpi: u32, ids: impl Iterator<Item = i32>, hdc: HDC) {
    let tokens = crate::theme::tokens();
    let focus = unsafe { GetFocus() };
    let diameter = crate::drawing::corner_diameter(crate::theme::RADIUS_CONTROL, dpi);
    for id in ids {
        let Some(frame) = input_frame(hwnd, dpi, id) else {
            continue;
        };
        // A partial repaint (one focus change) redraws only the frames it touches.
        if !unsafe { RectVisible(hdc, &frame) }.as_bool() {
            continue;
        }
        crate::drawing::rounded(
            hdc,
            crate::capture::Rect::new(frame.left, frame.top, frame.right, frame.bottom),
            diameter,
            tokens.control_fill,
            tokens.stroke,
        );
        if id != ID_IMAGES && control(hwnd, id) == Some(focus) {
            // Between the corner arcs, over the bottom stroke.
            let line = RECT {
                left: frame.left + diameter / 2,
                top: frame.bottom - scale(2, dpi).max(1),
                right: frame.right - diameter / 2,
                bottom: frame.bottom,
            };
            // The shared brush cache keeps this paint free of GDI allocations.
            crate::drawing::with_brush(hdc, tokens.accent_ink, || unsafe {
                let _ = PatBlt(
                    hdc,
                    line.left,
                    line.top,
                    line.right - line.left,
                    line.bottom - line.top,
                    PATCOPY,
                );
            });
        }
    }
}

/// Repaints the frame of input `id` after it gained or lost the focus.
fn invalidate_input_frame(hwnd: HWND, dpi: u32, id: i32) {
    if let Some(frame) = input_frame(hwnd, dpi, id) {
        unsafe {
            let _ = InvalidateRect(hwnd, Some(&frame), false);
        }
    }
}

fn paint_surface(hwnd: HWND, state: &State, hdc: HDC) {
    paint_bands(hwnd, state.dpi, &state.brushes, hdc);
    if !state.guided() {
        let bar = scale(TAB_BAR, state.dpi) - scroll::offset(hwnd);
        paint_separator(hwnd, hdc, bar);
    }
    paint_input_frames(hwnd, state.dpi, framed_ids(), hdc);
}

/// The content of a Cloudflare dialog and the command band below it.
fn paint_bands(hwnd: HWND, dpi: u32, brushes: &Brushes, hdc: HDC) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
        let _ = FillRect(hdc, &client, brushes.content);
    }
    let top = footer_top(hwnd, dpi).min(client.bottom);
    unsafe {
        let footer = RECT { top, ..client };
        let _ = FillRect(hdc, &footer, brushes.footer);
    }
    paint_separator(hwnd, hdc, top);
}

fn paint_separator(hwnd: HWND, hdc: HDC, y: i32) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    crate::drawing::with_pen(hdc, PS_SOLID, 1, crate::theme::tokens().stroke, || unsafe {
        let _ = windows::Win32::Graphics::Gdi::Polyline(
            hdc,
            &[POINT { x: 0, y }, POINT { x: client.right, y }],
        );
    });
}

/// Parts of an image row, in device pixels, for the row rectangle `row`:
/// the selection background, the accent pill at its left edge and the text
/// area.
struct RowParts {
    background: RECT,
    pill: RECT,
    text: RECT,
}

fn image_row_parts(row: RECT, dpi: u32) -> RowParts {
    // The vertical inset leaves room for the focus ring around the background.
    let background = RECT {
        left: row.left + scale(4, dpi),
        top: row.top + scale(3, dpi),
        right: row.right - scale(4, dpi),
        bottom: row.bottom - scale(3, dpi),
    };
    let pill_height = scale(16, dpi);
    let pill_top = (background.top + background.bottom - pill_height) / 2;
    RowParts {
        background,
        pill: RECT {
            left: background.left,
            top: pill_top,
            right: background.left + scale(3, dpi),
            bottom: pill_top + pill_height,
        },
        text: RECT {
            left: row.left + scale(16, dpi),
            top: row.top,
            right: row.right - scale(12, dpi),
            bottom: row.bottom,
        },
    }
}

/// The areas of the two lines of text in the text area `area` of an image row.
fn image_row_lines(area: RECT, dpi: u32) -> [RECT; 2] {
    let middle = (area.top + area.bottom) / 2;
    let inset = scale(4, dpi);
    [
        RECT {
            top: area.top + inset,
            bottom: middle,
            ..area
        },
        RECT {
            top: middle,
            bottom: area.bottom - inset,
            ..area
        },
    ]
}

/// Windows 11 list item for `WM_DRAWITEM` of the image list: text on the
/// list's fill, a selected row on a rounded `selection` background with
/// an accent pill, and the focus visual only while the list has the keyboard
/// focus.
fn draw_image_row(draw: &DRAWITEMSTRUCT, state: &State) {
    let tokens = crate::theme::tokens();
    let dpi = state.dpi;
    let hdc = draw.hDC;
    unsafe {
        let _ = FillRect(hdc, &draw.rcItem, state.brushes.input);
    }
    // An empty list asks for its focus rectangle with no item.
    if draw.itemID == u32::MAX {
        return;
    }
    let parts = image_row_parts(draw.rcItem, dpi);
    let selected = draw.itemState.0 & ODS_SELECTED.0 != 0;
    if selected {
        crate::drawing::rounded(
            hdc,
            crate::capture::Rect::new(
                parts.background.left,
                parts.background.top,
                parts.background.right,
                parts.background.bottom,
            ),
            crate::drawing::corner_diameter(crate::theme::RADIUS_CONTROL, dpi),
            tokens.selection,
            tokens.selection,
        );
        crate::drawing::rounded(
            hdc,
            crate::capture::Rect::new(
                parts.pill.left,
                parts.pill.top,
                parts.pill.right,
                parts.pill.bottom,
            ),
            scale(3, dpi),
            tokens.accent_ink,
            tokens.accent_ink,
        );
    }
    let item = WPARAM(draw.itemID as usize);
    let length = unsafe { SendMessageW(draw.hwndItem, LB_GETTEXTLEN, item, LPARAM(0)) }.0;
    if let Ok(length) = usize::try_from(length) {
        let mut text = vec![0u16; length + 1];
        let copied = unsafe {
            SendMessageW(
                draw.hwndItem,
                LB_GETTEXT,
                item,
                LPARAM(text.as_mut_ptr() as isize),
            )
        }
        .0;
        text.truncate(usize::try_from(copied).unwrap_or(0));
        let break_at = text.iter().position(|&unit| unit == u16::from(b'\n'));
        let line = |text: &mut [u16], mut area: RECT, color| {
            let color = if selected {
                tokens.selection_text
            } else {
                color
            };
            let left = crate::drawing::Align::Left;
            crate::drawing::ui_text(hdc, text, &mut area, dpi, color, left);
        };
        match break_at {
            Some(at) => {
                let (first, rest) = text.split_at_mut(at);
                let [upper, lower] = image_row_lines(parts.text, dpi);
                line(first, upper, tokens.text);
                line(&mut rest[1..], lower, tokens.text_secondary);
            }
            None => line(&mut text, parts.text, tokens.text),
        }
    }
    let cues = draw.itemState.0 & ODS_FOCUS.0 != 0 && draw.itemState.0 & ODS_NOFOCUSRECT.0 == 0;
    if cues && unsafe { GetFocus() } == draw.hwndItem {
        crate::drawing::focus_ring(
            hdc,
            parts.background,
            scale(crate::theme::RADIUS_CONTROL, dpi),
            dpi,
        );
    }
}

fn draw_cloud_button(draw: &NMCUSTOMDRAW, state: &State) {
    let id = draw.hdr.idFrom as i32;
    let background = if in_footer(id, state) {
        state.brushes.footer
    } else {
        state.brushes.content
    };
    draw_button(draw, state.dpi, id == state.default_id, background);
}

/// Draws a push button or a tab of a Cloudflare dialog. `primary`: Enter presses it.
fn draw_button(draw: &NMCUSTOMDRAW, dpi: u32, primary: bool, background: HBRUSH) {
    use crate::drawing::{Look, fluent_button, fluent_tab};
    let id = draw.hdr.idFrom as i32;
    let look = Look {
        primary,
        ..Look::from_custom_draw(draw)
    };
    let mut rect = RECT::default();
    let mut label = [0u16; 128];
    let length = unsafe {
        let _ = GetClientRect(draw.hdr.hwndFrom, &mut rect);
        GetWindowTextW(draw.hdr.hwndFrom, &mut label)
    }
    .max(0) as usize;
    if (ID_TAB_FIRST..ID_TAB_FIRST + TAB_COUNT as i32).contains(&id) {
        fluent_tab(draw.hdc, rect, &mut label[..length], dpi, look, background);
    } else {
        fluent_button(draw.hdc, rect, &mut label[..length], dpi, look, background);
    }
}

/// Focus changes and selections of the inputs. Enter presses the button of
/// the section that has the focus; leaving the section restores Close.
fn input_event(hwnd: HWND, state: &mut State, id: i32, code: u32) {
    let (gained, lost) = match id {
        ID_MODE => (CBN_SETFOCUS, CBN_KILLFOCUS),
        ID_IMAGES => (LBN_SETFOCUS, LBN_KILLFOCUS),
        _ => (EN_SETFOCUS, EN_KILLFOCUS),
    };
    if code == gained || code == lost {
        let target = if code == gained {
            default_for(id)
        } else {
            ID_CLOSE
        };
        set_default(hwnd, state, target);
        if id != ID_MODE {
            invalidate_input_frame(hwnd, state.dpi, id);
        }
    } else if id == ID_IMAGES && code == LBN_SELCHANGE {
        sync_actions(hwnd, state);
    } else if id == ID_IMAGES && code == LBN_DBLCLK {
        open_image(hwnd, state);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(answer) = crate::ui::dialog_message(hwnd, msg, wparam, lparam) {
        return answer;
    }
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    match msg {
        WM_ERASEBKGND if !pointer.is_null() => LRESULT(1),
        WM_PAINT if !pointer.is_null() => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            paint_surface(hwnd, unsafe { &*pointer }, hdc);
            unsafe {
                let _ = EndPaint(hwnd, &paint);
            }
            LRESULT(0)
        }
        WM_NOTIFY if !pointer.is_null() && lparam.0 != 0 => {
            let header = unsafe { &*(lparam.0 as *const NMHDR) };
            if header.code == NM_CUSTOMDRAW {
                let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
                if draw.dwDrawStage == CDDS_PREPAINT {
                    draw_cloud_button(draw, unsafe { &*pointer });
                    return LRESULT(CDRF_SKIPDEFAULT as isize);
                }
            }
            LRESULT(0)
        }
        WM_MEASUREITEM if !pointer.is_null() && wparam.0 as i32 == ID_IMAGES => {
            let state = unsafe { &*pointer };
            let item = unsafe { &mut *(lparam.0 as *mut MEASUREITEMSTRUCT) };
            item.itemHeight = scale(IMAGE_ROW, state.dpi) as u32;
            LRESULT(1)
        }
        WM_DRAWITEM if !pointer.is_null() && wparam.0 as i32 == ID_IMAGES => {
            let draw = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            draw_image_row(draw, unsafe { &*pointer });
            LRESULT(1)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if !pointer.is_null() => {
            let state = unsafe { &*pointer };
            let tokens = crate::theme::tokens();
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                let _ = SetTextColor(hdc, tokens.text);
                let _ = SetBkColor(hdc, tokens.control_fill);
            }
            LRESULT(state.brushes.input.0 as isize)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN if !pointer.is_null() => {
            let state = unsafe { &*pointer };
            let child = HWND(lparam.0 as *mut _);
            let id = unsafe { GetDlgCtrlID(child) };
            let hdc = HDC(wparam.0 as *mut _);
            let tokens = crate::theme::tokens();
            let secondary = matches!(
                id,
                ID_CONSENT_NOTE | ID_WORKER_NOTE | ID_COST_NOTE | ID_STATUS | ID_IMAGES_EMPTY
            ) || (id == ID_INTRO && !state.guided());
            unsafe {
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(
                    hdc,
                    if !IsWindowEnabled(child).as_bool() {
                        tokens.text_disabled
                    } else if secondary {
                        tokens.text_secondary
                    } else {
                        tokens.text
                    },
                );
            }
            LRESULT(if id == ID_IMAGES_EMPTY {
                // Lies on the list, so it takes the list's fill.
                state.brushes.input.0 as isize
            } else if in_footer(id, state) {
                state.brushes.footer.0 as isize
            } else {
                state.brushes.content.0 as isize
            })
        }
        // The theme, a contrast theme with its colors, or the text size.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE if !pointer.is_null() => {
            crate::theme::invalidate_theme_cache();
            let state = unsafe { &mut *pointer };
            state.brushes = Brushes::new();
            unsafe {
                crate::theme::apply_window_theme(hwnd, crate::theme::dark_controls(), false);
                let _ = RedrawWindow(
                    hwnd,
                    None,
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
                );
            }
            follow_scale(hwnd, state);
            LRESULT(0)
        }
        WM_SIZE if !pointer.is_null() && wparam.0 == SIZE_RESTORED as usize => {
            follow_scale(hwnd, unsafe { &mut *pointer });
            LRESULT(0)
        }
        WM_DPICHANGED if !pointer.is_null() => {
            let state = unsafe { &mut *pointer };
            state.dpi = current_scale(hwnd);
            state.refresh_fonts(hwnd);
            let place = if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                scroll::Place::At(suggested.left, suggested.top)
            } else {
                // Still being set up: centre at the new size on the target monitor.
                centered(state.owner, target_monitor(state.owner))
            };
            fit_window(hwnd, state, place);
            LRESULT(0)
        }
        crate::ui::WM_SWITCH_TAB if !pointer.is_null() => {
            let state = unsafe { &mut *pointer };
            if !state.guided() {
                state.tab = crate::ui::next_tab(state.tab, TAB_COUNT, wparam);
                show_tab(hwnd, state);
                if let Some(tab) = control(hwnd, ID_TAB_FIRST + state.tab as i32) {
                    unsafe {
                        let _ = SetFocus(tab);
                    }
                }
            }
            LRESULT(0)
        }
        DM_GETDEFID if !pointer.is_null() => {
            let state = unsafe { &*pointer };
            LRESULT(((DC_HASDEFID << 16) | state.default_id as u32) as isize)
        }
        DM_SETDEFID if !pointer.is_null() => {
            set_default(hwnd, unsafe { &mut *pointer }, wparam.0 as i32);
            LRESULT(1)
        }
        WM_CLOUD_RESULT if !pointer.is_null() => {
            let state = unsafe { &mut *pointer };
            set_task(hwnd, state, None);
            let response = state.response.lock().ok().and_then(|mut slot| slot.take());
            match response {
                Some(completion) => complete(hwnd, state, completion),
                None => crate::diagnostics::record(
                    "cloud settings",
                    "Completion message without response.",
                ),
            }
            if state.closing {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND if !pointer.is_null() && is_input((wparam.0 & 0xffff) as i32) => {
            input_event(
                hwnd,
                unsafe { &mut *pointer },
                (wparam.0 & 0xffff) as i32,
                (wparam.0 >> 16) as u32,
            );
            LRESULT(0)
        }
        WM_COMMAND if !pointer.is_null() && wparam.0 >> 16 == 0 => {
            let state = unsafe { &mut *pointer };
            let id = (wparam.0 & 0xffff) as i32;
            if (ID_TAB_FIRST..ID_TAB_FIRST + TAB_COUNT as i32).contains(&id) {
                state.tab = (id - ID_TAB_FIRST) as usize;
                show_tab(hwnd, state);
            } else {
                command(hwnd, state, id);
            }
            LRESULT(0)
        }
        WM_CLOSE if !pointer.is_null() => {
            close(hwnd, unsafe { &mut *pointer });
            LRESULT(0)
        }
        WM_NCDESTROY => unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
fn register(name: PCWSTR, procedure: WNDPROC) -> Result<()> {
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: procedure,
        hInstance: HINSTANCE::default(),
        hIcon: crate::tray::app_icon(),
        hIconSm: crate::tray::app_icon_small(),
        hCursor: unsafe { LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default() },
        hbrBackground: HBRUSH::default(),
        lpszClassName: name,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0
        && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
    {
        return Err(windows::core::Error::from_win32());
    }
    Ok(())
}
fn build_controls(hwnd: HWND, state: &State) -> Result<()> {
    if state.guided() {
        label(
            hwnd,
            ID_INTRO,
            crate::i18n::t(
                "Your screenshots are uploaded only to the Worker in your own Cloudflare account. Nothing is sent until you connect.",
            ),
        )?;
        label(
            hwnd,
            ID_STEP_CONSENT,
            crate::i18n::t("1 · Grant permission in Cloudflare"),
        )?;
        label(
            hwnd,
            ID_CONSENT_NOTE,
            crate::i18n::t(
                "The consent page opens in the browser. After granting permission, come back to this window; setup finishes here.",
            ),
        )?;
        label(
            hwnd,
            ID_ACCOUNT_GUIDE,
            &account_guidance(state.settings.cloud_url.as_deref()),
        )?;
        default_button(hwnd, ID_CONNECT, crate::i18n::t("Continue with Cloudflare"))?;
        label(
            hwnd,
            ID_STEP_ACCOUNT,
            crate::i18n::t("2 · Choose the account"),
        )?;
        create(
            hwnd,
            w!("COMBOBOX"),
            ID_ACCOUNT,
            "",
            WINDOW_STYLE(WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
        )?;
        button(
            hwnd,
            ID_INSTALL,
            crate::i18n::t("Continue with this account"),
        )?;
        label(hwnd, ID_STEP_WORKER, "")?;
        create(
            hwnd,
            w!("COMBOBOX"),
            ID_WORKER,
            "",
            WINDOW_STYLE(WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
        )?;
        // `choose_worker` sets its text.
        label(hwnd, ID_WORKER_NOTE, "")?;
        button(
            hwnd,
            ID_RECONNECT,
            crate::i18n::t("Reconnect to this Worker"),
        )?;
        button(hwnd, ID_NEW_WORKER, crate::i18n::t("Create a new Worker"))?;
        label(
            hwnd,
            ID_STATUS,
            crate::i18n::t("Not connected · The screenshot stays on this computer."),
        )?;
        button(hwnd, ID_CLOSE, crate::i18n::t("Cancel"))?;
        step_controls(hwnd, Step::Consent);
        return Ok(());
    }
    for (index, name) in tab_names().iter().enumerate() {
        create(
            hwnd,
            w!("BUTTON"),
            ID_TAB_FIRST + index as i32,
            name,
            WINDOW_STYLE(
                WS_TABSTOP.0
                    | BS_AUTORADIOBUTTON as u32
                    | BS_PUSHLIKE as u32
                    | if index == 0 { WS_GROUP.0 } else { 0 },
            ),
        )?;
    }
    single_line_label(
        hwnd,
        ID_INTRO,
        state
            .settings
            .cloud_url
            .as_deref()
            .unwrap_or("")
            .trim_start_matches("https://"),
    )?;
    label(hwnd, ID_STATS, crate::i18n::t("Loading statistics…"))?;
    label(
        hwnd,
        ID_PASSWORD_LABEL,
        crate::i18n::t("Image password for new uploads (empty: none)"),
    )?;
    edit(hwnd, ID_PASSWORD, ES_PASSWORD)?;
    button(hwnd, ID_SAVE_PASSWORD, crate::i18n::t("Save password"))?;
    button(hwnd, ID_REFRESH, crate::i18n::t("Refresh"))?;
    button(hwnd, ID_UPDATE_WORKER, crate::i18n::t("Update Worker"))?;
    button(hwnd, ID_REPAIR, crate::i18n::t("Repair connection"))?;
    label(
        hwnd,
        ID_ACCOUNT_GUIDE,
        &account_guidance(state.settings.cloud_url.as_deref()),
    )?;
    button(hwnd, ID_FORGET, crate::i18n::t("Disconnect"))?;
    button(hwnd, ID_DELETE_WORKER, crate::i18n::t("Delete Worker"))?;
    for (index, name) in limit_labels().iter().enumerate() {
        single_line_label(hwnd, ID_LIMIT_LABEL_FIRST + index as i32, name)?;
        edit(hwnd, ID_LIMIT_FIRST + index as i32, ES_NUMBER)?;
    }
    single_line_label(hwnd, ID_MODE_LABEL, crate::i18n::t("At the limit"))?;
    let combo = create(
        hwnd,
        w!("COMBOBOX"),
        ID_MODE,
        "",
        WINDOW_STYLE(WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
    )?;
    for text in [
        crate::i18n::t("Warn only"),
        crate::i18n::t("Stop new uploads"),
    ] {
        let value = wide(text);
        unsafe {
            SendMessageW(
                combo,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(value.as_ptr() as isize),
            );
        }
    }
    label(
        hwnd,
        ID_COST_NOTE,
        crate::i18n::t(
            "Viewing is never blocked; limits count this Worker only and do not guarantee the bill.",
        ),
    )?;
    button(hwnd, ID_SAVE_LIMITS, crate::i18n::t("Save limits"))?;
    label(
        hwnd,
        ID_IMAGES_LABEL,
        crate::i18n::t("Recent images · Double-click to open"),
    )?;
    create(
        hwnd,
        w!("LISTBOX"),
        ID_IMAGES,
        "",
        WINDOW_STYLE(
            WS_TABSTOP.0
                | WS_VSCROLL.0
                | LBS_NOTIFY as u32
                | LBS_OWNERDRAWFIXED as u32
                | LBS_HASSTRINGS as u32,
        ),
    )?;
    // Created after the list so it lies on top of it.
    create(
        hwnd,
        w!("STATIC"),
        ID_IMAGES_EMPTY,
        crate::i18n::t("No uploads yet. Use Upload in the editor to share a screenshot."),
        WINDOW_STYLE(SS_CENTER | SS_NOPREFIX),
    )?;
    button(hwnd, ID_OPEN_IMAGE, crate::i18n::t("Open"))?;
    button(hwnd, ID_COPY_IMAGE, crate::i18n::t("Copy link"))?;
    button(hwnd, ID_LOAD_MORE, crate::i18n::t("Load more"))?;
    button(hwnd, ID_DELETE, crate::i18n::t("Delete"))?;
    label(hwnd, ID_STATUS, crate::i18n::t("Connected"))?;
    default_button(hwnd, ID_CLOSE, crate::i18n::t("Close"))?;
    if let Ok(Some(password)) = cloudflare_setup::stored_password() {
        set_text(hwnd, ID_PASSWORD, &password);
    }
    Ok(())
}
struct OwnerGuard(HWND);
impl Drop for OwnerGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = EnableWindow(self.0, true);
            let _ = SetActiveWindow(self.0);
        }
    }
}
pub fn show(current: &Settings, owner: HWND) -> Result<Option<Settings>> {
    show_impl(current, Some(owner), Opener::Settings)
}
/// Opened from the capture editor, which hides itself meanwhile: the dialog is
/// a normal top-level window with its own taskbar button so the user can move
/// between it and the browser that shows the Cloudflare consent page.
pub fn show_for_upload(current: &Settings) -> Result<Option<Settings>> {
    show_impl(current, None, Opener::Upload)
}
/// As [`show_for_upload`], for an upload that asks for its password and expiry next: nothing is
/// uploaded when the setup ends.
pub fn show_before_options(current: &Settings) -> Result<Option<Settings>> {
    show_impl(current, None, Opener::UploadOptions)
}

const STYLE: WINDOW_STYLE =
    WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);

/// The monitor the dialog opens on: the owner's, or the one under the cursor.
fn target_monitor(owner: Option<HWND>) -> HMONITOR {
    match owner {
        Some(owner) => unsafe { MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST) },
        None => {
            let mut cursor = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cursor);
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
            }
        }
    }
}

fn monitor_dpi(monitor: HMONITOR) -> Option<u32> {
    let (mut x, mut y) = (0, 0);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }
        .ok()
        .map(|()| x)
}

fn work_area(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)
}

/// Centres the dialog on its owner, or on the monitor under the cursor.
fn centered(owner: Option<HWND>, monitor: HMONITOR) -> scroll::Place {
    let Some(work) = work_area(monitor) else {
        crate::diagnostics::record("cloudflare view", "Could not measure the work area.");
        return scroll::Place::Keep;
    };
    let mut anchor = work;
    if let Some(owner) = owner
        && unsafe { GetWindowRect(owner, &mut anchor) }.is_err()
    {
        anchor = work;
    }
    scroll::Place::Centered { anchor, work }
}

fn show_impl(current: &Settings, owner: Option<HWND>, opener: Opener) -> Result<Option<Settings>> {
    register(CLASS, Some(wnd_proc))?;
    crate::theme::set_preference(current.theme_preference);
    crate::i18n::set_preference(current.language);
    let mut state = Box::new(State {
        settings: current.clone(),
        saved: false,
        opener,
        task: None,
        cancel: Arc::new(AtomicBool::new(false)),
        closing: false,
        purpose: Purpose::Setup,
        outdated: false,
        broken: false,
        deletable: false,
        authorization: None,
        choice: None,
        unlisted: false,
        loaded: false,
        limits: Value::Null,
        warning: LimitWarning::default(),
        tab: 0,
        images: ImageList::default(),
        response: Arc::new(Mutex::new(None)),
        dpi: 96,
        owner,
        default_id: if current.cloud_url.is_none() {
            ID_CONNECT
        } else {
            ID_CLOSE
        },
        font: HFONT::default(),
        heading_font: HFONT::default(),
        brushes: Brushes::new(),
    });
    state.deletable = deletable_worker(&state).is_some();
    // Created on the monitor it will be shown on, so the window starts with
    // that monitor's DPI and is laid out once at the right scale.
    let monitor = target_monitor(owner);
    let origin = work_area(monitor).map(|work| (work.left, work.top));
    let hwnd = unsafe {
        CreateWindowExW(
            // A taskbar button even when owned by the Settings window.
            WS_EX_APPWINDOW,
            CLASS,
            w!("isolmaSS Cloudflare"),
            STYLE,
            origin.map_or(CW_USEDEFAULT, |(left, _)| left),
            origin.map_or(CW_USEDEFAULT, |(_, top)| top),
            WIDTH,
            400,
            owner.unwrap_or_default(),
            None,
            HINSTANCE::default(),
            None,
        )
    }?;
    let _window = crate::ui::OwnedWindow(hwnd);
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let _owner = owner.map(|owner| {
        unsafe {
            let _ = EnableWindow(owner, false);
        }
        OwnerGuard(owner)
    });
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state.as_mut() as *mut State as isize);
    }
    let dpi = monitor_dpi(monitor).unwrap_or_else(|| unsafe { GetDpiForWindow(hwnd) });
    state.dpi = crate::ui::dialog_dpi(hwnd, dpi, WIDTH);
    build_controls(hwnd, &state)?;
    state.refresh_fonts(hwnd);
    unsafe {
        crate::theme::apply_window_theme(hwnd, crate::theme::dark_controls(), false);
    }
    show_tab(hwnd, &state);
    sync_actions(hwnd, &state);
    fit_window(hwnd, &state, centered(owner, monitor));
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    crate::ui::bring_to_front(hwnd);
    // The consent button of the guided page, or the selected tab.
    let first = if state.guided() {
        ID_CONNECT
    } else {
        ID_TAB_FIRST + state.tab as i32
    };
    if let Some(child) = control(hwnd, first) {
        unsafe {
            let _ = SetFocus(child);
        }
    }
    if !state.guided() {
        // Load current statistics, limits and images right away.
        refresh(hwnd, &mut state);
    }
    crate::ui::window_loop(hwnd, crate::ui::WindowKind::CloudSettings)?;
    if state.saved {
        Ok(Some(state.settings.clone()))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1920×1080 display at 200 %: 984 px of work area (96 px taskbar)
    /// minus about 74 px of window frame, in design pixels.
    const CLIENT_BUDGET: i32 = (984 - 74) / 2;

    #[test]
    fn consent_guidance_names_the_worker_only_when_there_is_one() {
        use crate::i18n::{LanguagePreference, set_preference};
        let _lock = crate::settings::test_env::lock(&crate::i18n::TEST_LANGUAGE_LOCK);
        let worker = Some("https://isolmass-ab12.demo.workers.dev/");

        set_preference(LanguagePreference::English);
        assert_eq!(
            account_guidance(None),
            "On the Cloudflare page, allow the account that should host your Worker. \
             If you have several accounts, allow only that one."
        );
        assert_eq!(
            account_guidance(worker),
            "On the Cloudflare page, allow the account that owns isolmass-ab12.demo.workers.dev."
        );

        set_preference(LanguagePreference::Turkish);
        assert_eq!(
            account_guidance(None),
            "Cloudflare sayfasında, Worker'ınızı barındıracak hesaba izin verin. \
             Birden fazla hesabınız varsa yalnızca o hesaba izin verin."
        );
        assert_eq!(
            account_guidance(worker),
            "Cloudflare sayfasında, isolmass-ab12.demo.workers.dev adresine sahip olan hesaba izin verin."
        );
        set_preference(LanguagePreference::System);
    }

    #[test]
    fn the_guidance_belongs_to_the_connection_tab() {
        assert_eq!(tab_of(ID_ACCOUNT_GUIDE), tab_of(ID_UPDATE_WORKER));
        assert_eq!(tab_of(ID_ACCOUNT_GUIDE), Some(0));
    }

    #[test]
    fn limits_tab_fits_a_1080p_work_area_at_200_percent() {
        // The cost note wraps fully; a translation may need a fourth line.
        for note in [LABEL, 2 * LABEL, 3 * LABEL, 4 * LABEL] {
            let client = limits_bottom(note) + 8 + FOOTER;
            assert!(client <= CLIENT_BUDGET, "{client} > {CLIENT_BUDGET}");
        }
    }

    #[test]
    fn images_tab_fits_a_1080p_work_area_at_200_percent() {
        let client = image_actions_top(LABEL) + ROW + 2 + 8 + FOOTER;
        assert!(client <= CLIENT_BUDGET, "{client} > {CLIENT_BUDGET}");
    }

    #[test]
    fn the_buttons_that_need_the_worker_belong_to_the_connection_tab() {
        for id in [ID_UPDATE_WORKER, ID_REPAIR, ID_FORGET, ID_DELETE_WORKER] {
            assert_eq!(tab_of(id), Some(0), "{id}");
        }
    }

    #[test]
    fn every_step_of_the_setup_shows_its_own_controls() {
        let steps = [Step::Consent, Step::Account, Step::Worker];
        for (index, step) in steps.iter().enumerate() {
            let (default, first) = step.entry();
            assert!(step.controls().contains(&default));
            assert!(step.controls().contains(&first));
            for other in &steps[index + 1..] {
                assert!(
                    step.controls()
                        .iter()
                        .all(|id| !other.controls().contains(id))
                );
            }
        }
    }

    #[test]
    fn the_two_lines_of_an_image_row_have_room_and_do_not_overlap() {
        for dpi in [96, 144, 192] {
            let row = RECT {
                left: 0,
                top: 100,
                right: 400,
                bottom: 100 + scale(IMAGE_ROW, dpi),
            };
            let parts = image_row_parts(row, dpi);
            let [upper, lower] = image_row_lines(parts.text, dpi);
            assert!(upper.top >= parts.background.top);
            assert!(upper.bottom <= lower.top);
            assert!(lower.bottom <= parts.background.bottom);
            for line in [upper, lower] {
                // The 14 px body font needs about 19 px of height at 96 DPI.
                assert!(line.bottom - line.top >= scale(19, dpi));
            }
        }
    }

    #[test]
    fn image_row_has_an_inset_background_and_a_left_edge_pill() {
        for dpi in [96, 192] {
            let row = RECT {
                left: 0,
                top: 100,
                right: 400,
                bottom: 100 + scale(IMAGE_ROW, dpi),
            };
            let parts = image_row_parts(row, dpi);
            assert_eq!(parts.background.left, scale(4, dpi));
            assert_eq!(row.right - parts.background.right, scale(4, dpi));
            assert_eq!(parts.pill.left, parts.background.left);
            assert_eq!(parts.pill.right - parts.pill.left, scale(3, dpi));
            assert_eq!(parts.pill.bottom - parts.pill.top, scale(16, dpi));
            // Centred in the background, which leaves room for the focus ring.
            assert_eq!(
                parts.pill.top - parts.background.top,
                parts.background.bottom - parts.pill.bottom
            );
            assert!(parts.background.top >= row.top + scale(3, dpi));
            assert!(parts.background.bottom <= row.bottom - scale(3, dpi));
            assert!(parts.text.left > parts.pill.right);
        }
    }

    #[test]
    fn limit_cells_form_two_columns_that_neither_overlap_nor_leave_the_dialog() {
        let column = (WIDTH - 2 * MARGIN - GUTTER) / 2;
        let cells: Vec<(i32, i32)> = (0..=LIMITS.len() as i32)
            .map(|index| limit_cell(index, column))
            .collect();
        let mut columns: Vec<i32> = cells.iter().map(|cell| cell.0).collect();
        columns.sort_unstable();
        columns.dedup();
        assert_eq!(columns.len(), 2);
        assert!(columns[0] + column + GUTTER <= columns[1]);
        assert!(columns[1] + column <= WIDTH - MARGIN);
        for (index, (x, y)) in cells.iter().enumerate() {
            for (other_x, other_y) in &cells[index + 1..] {
                assert!(
                    x != other_x || other_y >= &(y + CELL_HEIGHT),
                    "cells in one column overlap"
                );
            }
            assert!(y + CELL_HEIGHT <= limits_note_top());
        }
    }

    #[test]
    fn framed_edit_keeps_room_for_a_line_of_text() {
        // The 14 px body font needs about 19 px of height at 96 DPI.
        assert!(FIELD - 2 * EDIT_PAD.1 >= 19);
        assert!(EDIT_PAD.0 + EDIT_MARGIN > 2);
    }

    #[test]
    fn measured_heights_round_up_to_design_pixels() {
        assert_eq!(design(19, 96), 19);
        // 18.5 design pixels at 200 %.
        assert_eq!(design(37, 192), 19);
        assert_eq!(design(39, 192), 20);
        assert_eq!(design(24, 120), 20);
        assert_eq!(design(25, 120), 20);
    }

    #[test]
    fn enter_applies_the_section_that_has_the_focus() {
        assert_eq!(default_for(ID_PASSWORD), ID_SAVE_PASSWORD);
        assert_eq!(default_for(ID_LIMIT_FIRST), ID_SAVE_LIMITS);
        assert_eq!(
            default_for(ID_LIMIT_FIRST + LIMITS.len() as i32 - 1),
            ID_SAVE_LIMITS
        );
        assert_eq!(default_for(ID_MODE), ID_SAVE_LIMITS);
        assert_eq!(default_for(ID_IMAGES), ID_OPEN_IMAGE);
        assert_eq!(default_for(ID_REFRESH), ID_CLOSE);
        assert_eq!(default_for(ID_TAB_FIRST), ID_CLOSE);
    }

    #[test]
    fn every_input_reports_through_wm_command_and_lives_on_a_tab() {
        for id in framed_ids().chain([ID_MODE]) {
            assert!(is_input(id), "{id}");
            assert!(tab_of(id).is_some(), "{id}");
        }
        assert_eq!(tab_of(ID_IMAGES_EMPTY), tab_of(ID_IMAGES));
        assert!(!is_input(ID_SAVE_LIMITS));
    }
}
