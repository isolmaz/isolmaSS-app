//! The Cloudflare window in the look of Settings: the guided setup, one step at a time, or — once
//! connected — one scrolling page with the connection, the limits and the password for new uploads,
//! and a view with the images. It has one size and shows one [`View`] at a time. What it decides
//! without its controls is in [`model`], where they go is in [`layout`], and [`controls`] has what
//! they are.
use crate::cloudflare_oauth::{self, Account, Authorization, ExistingWorker, Installed, Paired};
use crate::cloudflare_setup::{self, AdminFailure, CloudCredentials};
use crate::drawing::{Align, Look, TextStyle};
use crate::settings::Settings;
use crate::ui::form::rows::{self, LINE, Rows, VIEW, WIDTH};
use crate::ui::form::{self, Palette, combo, edit, list, scale};
use crate::ui::{focus, scroll};
use controls::*;
use model::{Head, Image, ImageList, LIMITS, Main, Opener, Purpose, SetupEnd, Status, Task};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DT_CALCRECT, DT_EDITCONTROL, DT_NOPREFIX, DT_WORDBREAK,
    DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW, HBRUSH, HDC, HFONT,
    HGDIOBJ, HMONITOR, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
    RedrawWindow, ReleaseDC, SelectObject, SetBkColor, SetTextColor,
};
use windows::Win32::UI::Accessibility::{
    IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent,
};
use windows::Win32::UI::Controls::{
    BPBF_COMPATIBLEBITMAP, BST_CHECKED, BST_UNCHECKED, BeginBufferedPaint, CDDS_PREPAINT,
    CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, EM_GETMODIFY, EM_SETMODIFY, EM_SETSEL, EndBufferedPaint,
    NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, SetActiveWindow, SetFocus, VIRTUAL_KEY,
    VK_C, VK_CONTROL, VK_DELETE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

mod controls;
mod layout;
mod model;
mod upload_options;

pub use upload_options::ask as ask_upload_options;

const CLASS: PCWSTR = w!("isolmaSS_CloudSettings");
/// The background thread has left what came of its task.
const WM_CLOUD_RESULT: u32 = WM_APP + 215;
/// Posted when the text of the field `wparam` has changed. That can happen while the window is
/// being laid out, which what follows from it would do again.
const WM_EDITED: u32 = WM_APP + 217;
/// The timer that moves the progress bar.
const PROGRESS_TIMER: usize = 1;
/// The arrow of the button that goes back, in the icon font.
const BACK_GLYPH: u16 = 0xe72b;
/// Images requested at a time.
const IMAGE_PAGE: u64 = 50;
/// The types of text in the dialogs, each with a font of its own.
const STYLES: [TextStyle; 4] = [form::TITLE, form::HEADING, form::LABEL, form::SMALL];
/// The texts that a screen reader reads when they change.
const LIVE: [i32; 5] = [
    ID_TITLE,
    ID_ALERT,
    ID_LIMITS_STATUS,
    ID_PASSWORD_NOTE,
    ID_STATUS,
];

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// What the setup does, before the sign-in.
    Consent,
    /// The accounts to choose from.
    Account,
    /// The Workers of the account to choose from.
    Worker,
    /// A sign-in or a long task that is running.
    Busy,
    /// How such a task has ended.
    Done,
    /// The connection.
    Page,
    Images,
}

/// Design pixels for `pixels` device pixels at `dpi`, rounded up so that measured text always fits.
fn design(pixels: i32, dpi: u32) -> i32 {
    (pixels * 96 + dpi as i32 - 1) / dpi as i32
}

fn control(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(hwnd, id).ok() }
}

fn current_text(child: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(child) }.max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = unsafe { GetWindowTextW(child, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..copied])
}

/// Gives a control its text and returns whether it had another one.
fn set_text(hwnd: HWND, id: i32, text: &str) -> bool {
    let Some(child) = control(hwnd, id).filter(|child| current_text(*child) != text) else {
        return false;
    };
    let _ = unsafe { SetWindowTextW(child, &HSTRING::from(text)) };
    true
}

/// The text of a field without the spaces around it.
fn get_text(hwnd: HWND, id: i32) -> std::result::Result<String, String> {
    let child = control(hwnd, id).ok_or(crate::i18n::t("Cloudflare field not found."))?;
    if unsafe { GetWindowTextLengthW(child) } > 512 {
        return Err(crate::i18n::t("Cloudflare field is too long.").into());
    }
    Ok(current_text(child).trim().to_owned())
}

/// The text that a control shows.
fn shown_text(hwnd: HWND, id: i32) -> String {
    if id == ID_SHOW_IMAGES {
        // A screen reader reads the text of the window, which says of what.
        return crate::i18n::t("Show").to_owned();
    }
    control(hwnd, id).map(current_text).unwrap_or_default()
}

/// Gives the focus to a control, or to the window itself, where Tab and Esc still work.
fn focus_on(hwnd: HWND, id: Option<i32>) {
    let target = id.and_then(|id| control(hwnd, id)).unwrap_or(hwnd);
    let _ = unsafe { SetFocus(target) };
}

/// Gives the focus to a field whose text cannot be used, ready to be typed over.
fn select_field(hwnd: HWND, id: i32) {
    focus_on(hwnd, Some(id));
    if let Some(field) = control(hwnd, id) {
        unsafe { SendMessageW(field, EM_SETSEL, WPARAM(0), LPARAM(-1)) };
    }
}

fn send(hwnd: HWND, id: i32, msg: u32, wparam: usize) -> isize {
    control(hwnd, id).map_or(0, |child| {
        unsafe { SendMessageW(child, msg, WPARAM(wparam), LPARAM(0)) }.0
    })
}

/// Adds items to a list or, with their messages, entries to a combo box.
fn add_texts(hwnd: HWND, id: i32, msg: u32, texts: impl IntoIterator<Item = String>) {
    let Some(child) = control(hwnd, id) else {
        return;
    };
    for text in texts {
        let text = HSTRING::from(text);
        let text = LPARAM(text.as_ptr() as isize);
        unsafe { SendMessageW(child, msg, WPARAM(0), text) };
    }
}

/// Replaces the items of a list and selects the first one.
fn fill_list(hwnd: HWND, id: i32, items: impl IntoIterator<Item = String>) {
    send(hwnd, id, LB_RESETCONTENT, 0);
    add_texts(hwnd, id, LB_ADDSTRING, items);
    send(hwnd, id, LB_SETCURSEL, 0);
}

/// The selected item of a list.
fn selected_item(hwnd: HWND, id: i32) -> Option<usize> {
    control(hwnd, id)?;
    usize::try_from(send(hwnd, id, LB_GETCURSEL, 0)).ok()
}

fn delete_objects<const N: usize>(objects: [*mut std::ffi::c_void; N]) {
    for object in objects.into_iter().filter(|object| !object.is_null()) {
        let _ = unsafe { DeleteObject(HGDIOBJ(object)) };
    }
}

/// The button that a `WM_NOTIFY` asks the window to draw.
fn button_to_draw<'a>(lparam: LPARAM) -> Option<&'a NMCUSTOMDRAW> {
    let header = unsafe { (lparam.0 as *const NMHDR).as_ref() }?;
    if header.code != NM_CUSTOMDRAW {
        return None;
    }
    let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
    (draw.dwDrawStage == CDDS_PREPAINT).then_some(draw)
}

/// What the Cloudflare window and the upload options have in common: their controls at the scale of
/// the screen, and all that is drawn.
struct Surface {
    /// The scale of everything: the DPI, enlarged by the Windows text size.
    dpi: u32,
    /// The controls in the order of Tab.
    ids: &'static [i32],
    /// Where they are now, and the lines between them.
    rows: Rows,
    /// The controls whose text is an error or is about a limit that is near.
    critical: Vec<i32>,
    fonts: [HFONT; STYLES.len()],
    page_brush: HBRUSH,
    input_brush: HBRUSH,
    /// What makes the controls of [`LIVE`] read out; taken away before the window goes.
    live: Vec<(HWND, IAccPropServices)>,
}

impl Surface {
    fn new(ids: &'static [i32]) -> Self {
        let mut surface = Self {
            dpi: 96,
            ids,
            rows: Rows::default(),
            critical: Vec::new(),
            fonts: [HFONT::default(); STYLES.len()],
            page_brush: HBRUSH::default(),
            input_brush: HBRUSH::default(),
            live: Vec::new(),
        };
        surface.refresh_brushes();
        surface
    }

    fn refresh_brushes(&mut self) {
        let palette = form::palette();
        delete_objects([self.page_brush.0, self.input_brush.0]);
        unsafe {
            self.page_brush = CreateSolidBrush(palette.page);
            self.input_brush = CreateSolidBrush(palette.control);
        }
    }

    /// Creates the controls, each with the text that `text` has for it, at the scale of the screen.
    fn create_controls(&mut self, hwnd: HWND, text: impl Fn(i32) -> &'static str) -> Result<()> {
        for &id in self.ids {
            let child = create(hwnd, id, text(id))?;
            if LIVE.contains(&id)
                && let Some(services) = crate::toast::live_region(child)
            {
                self.live.push((child, services));
            }
        }
        self.rescale(hwnd);
        form::theme_window(hwnd);
        Ok(())
    }

    fn font(&self, id: i32) -> HFONT {
        let mut fonts = STYLES.into_iter().zip(self.fonts);
        let found = fonts.find(|(style, _)| *style == text_style(id));
        found.map(|(_, font)| font).unwrap_or_default()
    }

    /// Whether the content of the window has another scale on the screen it is on now.
    fn is_stale(&self, hwnd: HWND) -> bool {
        // A minimized window follows when it is restored.
        !unsafe { IsIconic(hwnd) }.as_bool() && current_scale(hwnd) != self.dpi
    }

    /// Fits the controls to the scale of the screen; the layout comes after that.
    fn rescale(&mut self, hwnd: HWND) {
        self.dpi = current_scale(hwnd);
        let fonts =
            STYLES.map(|(size, weight)| crate::theme::create_ui_font(self.dpi, size, weight));
        let previous = std::mem::replace(&mut self.fonts, fonts);
        for &id in self.ids {
            let Some(child) = control(hwnd, id) else {
                continue;
            };
            let font = WPARAM(self.font(id).0 as usize);
            unsafe { SendMessageW(child, WM_SETFONT, font, LPARAM(0)) };
            match kind(id) {
                Kind::Field => edit::set_margins(child, self.dpi),
                Kind::List => list::attach(child, self.dpi),
                Kind::Combo => combo::attach(child, self.dpi),
                _ => {}
            }
        }
        delete_objects(previous.map(|font| font.0));
    }

    /// Takes over the colors of the theme.
    fn follow_theme(&mut self, hwnd: HWND) {
        crate::theme::invalidate_theme_cache();
        self.refresh_brushes();
        form::theme_window(hwnd);
        let flags = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN;
        let _ = unsafe { RedrawWindow(hwnd, None, None, flags) };
    }

    /// Device pixels that `text` is high in the font of the control `id`, broken to this `width`.
    fn measured(&self, hwnd: HWND, id: i32, text: &str, width: i32) -> i32 {
        let mut text: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            right: width,
            ..Default::default()
        };
        // As the controls break it: also in a word that is wider than the line.
        let format = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
        unsafe {
            let dc = GetDC(hwnd);
            let previous = SelectObject(dc, HGDIOBJ(self.font(id).0));
            DrawTextW(dc, &mut text, &mut rect, format);
            SelectObject(dc, previous);
            ReleaseDC(hwnd, dc);
        }
        rect.bottom
    }

    /// Design pixels that the control `id` needs to show `text` at this `width`, 0 for no text.
    fn text_height(&self, hwnd: HWND, id: i32, text: &str, width: i32) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let line = if text_style(id) == form::SMALL {
            layout::SMALL_LINE
        } else {
            LINE
        };
        let height = self.measured(hwnd, id, text, scale(width, self.dpi));
        design(height, self.dpi).max(line)
    }

    /// Design pixels that `text` is wide in a link, a button or a value.
    fn text_width(&self, hwnd: HWND, text: &str) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let width = unsafe {
            let dc = GetDC(hwnd);
            let width = crate::drawing::text_width(dc, &text, self.dpi, form::LABEL);
            ReleaseDC(hwnd, dc);
            width
        };
        design(width, self.dpi)
    }

    /// Shows the controls that have a place in `rows` there, and hides the others. `view` is the
    /// height of a window that has the same one with any content, and `previous` the scale of the
    /// layout before.
    fn lay_out(
        &mut self,
        hwnd: HWND,
        rows: Rows,
        view: Option<i32>,
        previous: u32,
        place: scroll::Place,
    ) {
        let dpi = self.dpi;
        let content = (scale(WIDTH, dpi), scale(rows.bottom, dpi));
        let view = view.map(|view| scale(view, dpi));
        let right = view.map_or(content.0, |view| {
            let (window, visible) = scroll::visible_size(hwnd, content.0, view, place);
            if content.1 > visible {
                content.0
            } else {
                window
            }
        });
        let place_of = |id, bounds| match kind(id) {
            Kind::Field => edit::place(bounds, dpi),
            Kind::List => {
                // Its scroll bar stands at the edge of the window or beside the one of the page,
                // whatever width Windows gives them. Its lower edge cuts no item.
                let (x, y, _, height) = rows::in_window(bounds, false, dpi);
                (x, y, right - x, height - height % list::item_height(dpi))
            }
            _ => rows::in_window(bounds, has_ring_room(id), dpi),
        };
        let controls: Vec<_> = self
            .ids
            .iter()
            .filter_map(|&id| {
                let bounds = rows.bounds(id).map(|bounds| place_of(id, bounds));
                Some((control(hwnd, id)?, bounds))
            })
            .collect();
        let lists = self.ids.iter().filter(|&&id| kind(id) == Kind::List);
        let followed: Vec<HWND> = lists
            .filter(|&&id| rows.bounds(id).is_some())
            .filter_map(|&id| control(hwnd, id))
            .filter(|&child| list::keeps_selection(child))
            .collect();
        // The new layout is painted with these.
        self.rows = rows;
        scroll::lay_out(hwnd, &controls, content, view, (previous, dpi), place);
        followed.into_iter().for_each(list::show_selection);
    }

    /// Marks the text of a control as an error, or as none, and returns whether it was not before.
    fn mark(&mut self, id: i32, critical: bool) -> bool {
        let marked = self.critical.contains(&id);
        if critical && !marked {
            self.critical.push(id);
        } else if !critical {
            self.critical.retain(|&other| other != id);
        }
        marked != critical
    }

    /// Repaints the buttons after a change of what they can do.
    fn repaint_buttons(&self, hwnd: HWND) {
        let drawn = self.ids.iter().filter(|&&id| has_ring_room(id));
        for button in drawn.filter_map(|&id| control(hwnd, id)) {
            let _ = unsafe { InvalidateRect(button, None, false) };
        }
    }

    /// Repaints the box of a field that gained or lost the focus.
    fn repaint_field(&self, hwnd: HWND, id: i32) {
        if let Some(bounds) = self.rows.bounds(id) {
            let frame = edit::frame(hwnd, bounds, self.dpi);
            let _ = unsafe { InvalidateRect(hwnd, Some(&frame), false) };
        }
    }

    fn paint(&self, hwnd: HWND) {
        let mut paint = PAINTSTRUCT::default();
        let mut buffer = HDC::default();
        unsafe {
            let hdc = BeginPaint(hwnd, &mut paint);
            let area = paint.rcPaint;
            // The boxes of the fields are drawn over the page, which would flicker.
            let buffered = BeginBufferedPaint(hdc, &area, BPBF_COMPATIBLEBITMAP, None, &mut buffer);
            self.paint_on(hwnd, if buffered == 0 { hdc } else { buffer }, &area);
            let _ = EndBufferedPaint(buffered, true);
            let _ = EndPaint(hwnd, &paint);
        }
    }

    /// Paints what is behind and between the controls: the page, the lines between the rows, the
    /// numbers of the steps and the boxes of the fields.
    fn paint_on(&self, hwnd: HWND, hdc: HDC, area: &RECT) {
        let dpi = self.dpi;
        let palette = form::palette();
        let _ = unsafe { FillRect(hdc, area, self.page_brush) };
        let scrolled = scroll::offset(hwnd);
        let (left, right) = (scale(rows::EDGES.0, dpi), scale(rows::EDGES.1, dpi));
        for &line in &self.rows.lines {
            let y = scale(line, dpi) - scrolled;
            form::line(hdc, (left, right), y, dpi, palette.line);
        }
        for (number, id) in (1..).zip(GUIDES) {
            let Some((text_left, top, ..)) = self.rows.bounds(id) else {
                continue;
            };
            let number = format!("{number}");
            let top = scale(top, dpi) - scrolled;
            // Beside the first line of the text.
            let rect = RECT {
                left,
                top,
                right: scale(text_left, dpi),
                bottom: top + self.measured(hwnd, id, &number, right),
            };
            let canvas = form::Canvas {
                hdc,
                rect,
                dpi,
                look: Look::default(),
                palette: &palette,
            };
            canvas.text(&number, rect, form::LABEL, palette.tertiary, Align::Left);
        }
        let focus = unsafe { GetFocus() };
        for &(id, bounds) in &self.rows.controls {
            if kind(id) == Kind::Field {
                let frame = edit::frame(hwnd, bounds, dpi);
                let focused = control(hwnd, id) == Some(focus);
                edit::paint(hdc, frame, focused, dpi, &palette);
            }
        }
    }

    /// Draws a button, a link, the switch or the progress at its step `frame`. One that `rests`
    /// looks disabled.
    fn draw_button(&self, hwnd: HWND, draw: &NMCUSTOMDRAW, rests: bool, frame: u8) {
        let id = draw.hdr.idFrom as i32;
        let palette = form::palette();
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(draw.hdr.hwndFrom, &mut rect);
            let _ = FillRect(draw.hdc, &rect, self.page_brush);
        }
        let mut look = Look::from_custom_draw(draw);
        look.disabled |= rests;
        let canvas = form::Canvas {
            hdc: draw.hdc,
            rect,
            dpi: self.dpi,
            look,
            palette: &palette,
        };
        let text = shown_text(hwnd, id);
        let ink = |usual| match id {
            ID_DELETE | ID_DELETE_WORKER => palette.critical,
            _ => usual,
        };
        match kind(id) {
            Kind::Main => canvas.main_button(&text),
            Kind::Link => canvas.link(&text, ink(palette.link)),
            Kind::Back => canvas.icon_button(BACK_GLYPH),
            Kind::Switch => canvas.switch(&text),
            Kind::Progress => canvas.progress(frame),
            _ => canvas.button(&text, ink(palette.text)),
        }
    }

    /// The color of a text.
    fn ink(&self, id: i32, palette: &Palette) -> COLORREF {
        match id {
            ID_ALERT => palette.critical,
            _ if self.critical.contains(&id) => palette.critical,
            ID_TEXT
            | ID_ADDRESS
            | ID_NOTE
            | ID_STORED
            | ID_MONTH
            | ID_LIMITS_STATUS
            | ID_COST_NOTE
            | ID_PASSWORD_NOTE
            | ID_IMAGES_EMPTY
            | ID_STATUS
            | ID_EXPIRY_NOTE
            | ID_USAGE_FIRST.. => palette.secondary,
            _ => palette.text,
        }
    }

    /// Answers a `WM_CTLCOLOR…` message with the colors of a native control.
    fn colors(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let hdc = HDC(wparam.0 as *mut _);
        let child = HWND(lparam.0 as *mut _);
        let id = unsafe { GetDlgCtrlID(child) };
        let palette = form::palette();
        let (ink, back, brush) = match kind(id) {
            // Windows asks for a disabled field as for a text.
            Kind::Field if !unsafe { IsWindowEnabled(child) }.as_bool() => {
                (palette.tertiary, palette.control, self.input_brush)
            }
            Kind::Field => (palette.text, palette.control, self.input_brush),
            Kind::List => (palette.text, palette.page, self.page_brush),
            // The open list of a combo box.
            _ if msg == WM_CTLCOLORLISTBOX => (palette.text, palette.control, self.input_brush),
            _ => (self.ink(id, &palette), palette.page, self.page_brush),
        };
        unsafe {
            let _ = SetTextColor(hdc, ink);
            let _ = SetBkColor(hdc, back);
        }
        LRESULT(brush.0 as isize)
    }

    /// Answers the messages that are the same in both windows, `None` for any other.
    fn answer(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                self.paint(hwnd);
                Some(LRESULT(0))
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                Some(self.colors(msg, wparam, lparam))
            }
            WM_DESTROY => {
                for (child, services) in self.live.drain(..) {
                    let property = [LiveSetting_Property_GUID];
                    let _ = unsafe {
                        services.ClearHwndProps(
                            child,
                            OBJID_CLIENT.0 as u32,
                            CHILDID_SELF,
                            &property,
                        )
                    };
                }
                None
            }
            _ => None,
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        delete_objects(self.fonts.map(|font| font.0));
        delete_objects([self.page_brush.0, self.input_brush.0]);
    }
}

/// Has a screen reader read the text of a control of [`LIVE`].
fn announce(hwnd: HWND, id: i32) {
    if let Some(child) = control(hwnd, id) {
        unsafe {
            NotifyWinEvent(
                EVENT_OBJECT_LIVEREGIONCHANGED,
                child,
                OBJID_CLIENT.0,
                CHILDID_SELF as i32,
            );
        }
    }
}

/// The scale for the content of the window on the screen it is on.
fn current_scale(hwnd: HWND) -> u32 {
    crate::ui::dialog_dpi(hwnd, unsafe { GetDpiForWindow(hwnd) }, WIDTH)
}

/// The existing Workers of the chosen account, for the user to choose from.
struct WorkerChoice {
    authorization: Authorization,
    account: Account,
    workers: Vec<ExistingWorker>,
    /// What to know before one of them is used.
    note: String,
}

/// What a view of the setup or of a task says.
struct Step {
    title: &'static str,
    text: String,
    /// What to know before the button is pressed, empty for nothing.
    note: String,
}

impl Step {
    fn consent() -> Self {
        Self {
            title: crate::i18n::t("Share with your Cloudflare account"),
            text: Purpose::Setup.text().to_owned(),
            note: String::new(),
        }
    }
}

/// Asks before something that cannot be undone or needs the browser: the title, the question, the
/// text of the button that goes on, and whether something is destroyed.
type Confirm = fn(HWND, &str, &str, &str, bool) -> bool;

struct State {
    settings: Settings,
    saved: bool,
    opener: Opener,
    view: View,
    /// What the view says, unless that is the page or the images.
    step: Step,
    /// What the background thread is doing.
    task: Option<Task>,
    /// Asks the running task to stop where it can.
    cancel: Arc<AtomicBool>,
    /// The user closed the window; it goes when the running task has ended.
    closing: bool,
    /// What the running or last sign-in is for.
    purpose: Purpose,
    /// What went wrong with the connection or the setup last, empty when nothing did.
    problem: String,
    /// This computer has no key that the Worker takes.
    broken: bool,
    /// The last try to load the statistics failed.
    unreachable: bool,
    /// The Worker runs older code than the app bundles.
    outdated: bool,
    /// The Worker has a name the app gives, so the app may delete it.
    deletable: bool,
    /// The app has deleted the Worker, but could not remove the connection to it.
    deleted: bool,
    authorization: Option<Authorization>,
    choice: Option<WorkerChoice>,
    /// The Workers of the chosen account could not be listed.
    unlisted: bool,
    /// The statistics have been loaded at least once.
    loaded: bool,
    stats: Value,
    /// The settings the Worker applies now.
    limits: Value,
    images: ImageList,
    response: Arc<Mutex<Option<Completion>>>,
    /// Asks the user; a test answers itself.
    confirm: Confirm,
    /// The step of the progress bar.
    frame: u8,
    owner: Option<HWND>,
    surface: Surface,
}

impl State {
    fn new(current: &Settings, owner: Option<HWND>, opener: Opener) -> Self {
        crate::theme::set_preference(current.theme_preference);
        crate::i18n::set_preference(current.language);
        let mut state = Self {
            settings: current.clone(),
            saved: false,
            opener,
            view: if current.cloud_url.is_some() {
                View::Page
            } else {
                View::Consent
            },
            step: Step::consent(),
            task: None,
            cancel: Arc::new(AtomicBool::new(false)),
            closing: false,
            purpose: Purpose::Setup,
            problem: String::new(),
            broken: false,
            unreachable: false,
            outdated: false,
            deletable: false,
            deleted: false,
            authorization: None,
            choice: None,
            unlisted: false,
            loaded: false,
            stats: Value::Null,
            limits: Value::Null,
            images: ImageList::default(),
            response: Arc::new(Mutex::new(None)),
            confirm: crate::ui::confirm_action,
            frame: 0,
            owner,
            surface: Surface::new(ALL_CONTROLS),
        };
        state.deletable = state.deletable_worker().is_some();
        state
    }

    /// The address of the connected Worker.
    fn origin(&self) -> Option<String> {
        self.settings.cloud_url.clone()
    }

    /// This computer's connection, with what is stored about it now.
    fn paired(&self) -> Option<Paired> {
        let origin = self.settings.cloud_url.as_deref()?;
        Paired::new(origin, cloudflare_setup::load_credentials(origin).ok())
    }

    /// The paired Worker, if it has a name the app gives. The app deletes no other.
    fn deletable_worker(&self) -> Option<Paired> {
        self.paired()
            .filter(|paired| cloudflare_setup::is_app_worker(&paired.worker))
    }

    /// What the page says before its groups.
    fn head(&self) -> Head {
        model::head(Status {
            deleted: self.deleted,
            broken: self.broken,
            unreachable: self.unreachable,
            outdated: self.outdated,
            loaded: self.loaded,
            problem: &self.problem,
            warning: model::limit_warning(&self.stats),
        })
    }

    /// Whether the sign-in still waits for the user and can be cancelled.
    fn signs_in(&self) -> bool {
        self.task == Some(Task::SignIn) && !self.closing
    }

    /// The button of the view: its main one, or the one that cancels.
    fn button(&self) -> Option<i32> {
        match self.view {
            View::Consent => Some(ID_CONNECT),
            View::Account => Some(ID_INSTALL),
            View::Worker => Some(ID_RECONNECT),
            View::Busy => self.signs_in().then_some(ID_CANCEL),
            View::Done => Some(ID_DONE),
            View::Page => self.head().main.map(|main| match main {
                Main::Repair => ID_REPAIR,
                Main::Retry => ID_RETRY,
                Main::Update => ID_UPDATE_WORKER,
            }),
            View::Images => None,
        }
    }

    /// The control that gets the focus when the view opens, and later when the one that had it is
    /// gone. While nothing can be done, that is the window itself.
    fn entry(&self) -> Option<i32> {
        match self.view {
            View::Account | View::Worker => Some(ID_CHOICE),
            View::Images if self.images.nothing_stored() => Some(ID_BACK),
            View::Images => Some(ID_IMAGES),
            View::Page => self.button().or_else(|| {
                let first = if self.head().numbers {
                    ID_SHOW_IMAGES
                } else {
                    ID_FORGET
                };
                Some(first)
            }),
            _ => self.button(),
        }
    }

    /// The button that Enter presses while `focused`, which is no button itself, has the focus.
    fn default_for(&self, focused: i32) -> Option<i32> {
        match focused {
            ID_PASSWORD => Some(ID_SAVE_PASSWORD),
            ID_IMAGES => Some(ID_OPEN_IMAGE),
            _ if is_limit(focused) => Some(ID_SAVE_LIMITS),
            _ => self.button(),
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
    /// The limits that the Worker applies from now on.
    Limits(std::result::Result<Map<String, Value>, AdminFailure>),
    /// What the Worker does near a limit from now on.
    LimitAction(std::result::Result<&'static str, AdminFailure>),
    /// The deleted image, and the statistics after that if they could be read.
    Delete(std::result::Result<(String, Option<Value>), AdminFailure>),
    /// `None`: cancelled before the Worker was changed.
    WorkerUpdate(std::result::Result<Option<CloudCredentials>, String>),
}

/// Shows what the state calls for: the texts of the view and its controls, each at its place. The
/// scale of the layout before was `previous`.
fn lay_out(hwnd: HWND, state: &mut State, previous: u32, place: scroll::Place) {
    let head = state.head();
    let step = &state.step;
    let (title, alert, note) = match state.view {
        View::Page => (head.title, head.alert.as_str(), head.note),
        View::Consent => (step.title, state.problem.as_str(), ""),
        _ => (step.title, "", step.note.as_str()),
    };
    set_text(hwnd, ID_TITLE, title);
    set_text(hwnd, ID_TEXT, &step.text);
    set_text(hwnd, ID_NOTE, note);
    let alarmed = set_text(hwnd, ID_ALERT, alert) && !alert.is_empty();

    let surface = &state.surface;
    let (width, view) = (scale(WIDTH, surface.dpi), scale(VIEW, surface.dpi));
    let shown = scroll::visible_size(hwnd, width, view, place).1;
    let rows = layout::arrange(&layout::Measured {
        view: state.view,
        // Rounding must not take a pixel from the usual height.
        visible: if shown == view {
            VIEW
        } else {
            shown * 96 / surface.dpi as i32
        },
        button: state.button(),
        guide: state.view == View::Consent || (state.signs_in() && state.purpose == Purpose::Setup),
        numbers: head.numbers,
        password: head.password,
        deletable: state.deletable,
        empty: state.images.nothing_stored(),
        text_height: &|id, width| surface.text_height(hwnd, id, &shown_text(hwnd, id), width),
        text_width: &|id| surface.text_width(hwnd, &shown_text(hwnd, id)),
    });
    let entry = state.entry().and_then(|id| control(hwnd, id));
    focus::set_home(hwnd, entry);
    let surface = &mut state.surface;
    surface.lay_out(hwnd, rows, Some(VIEW), previous, place);
    if alarmed {
        announce(hwnd, ID_ALERT);
    }
}

/// Lays the window out where it is, after its content has changed.
fn relayout(hwnd: HWND, state: &mut State) {
    let dpi = state.surface.dpi;
    lay_out(hwnd, state, dpi, scroll::Place::Keep);
}

/// Draws and lays out everything at the scale of the screen.
fn rescale(hwnd: HWND, state: &mut State, place: scroll::Place) {
    let previous = state.surface.dpi;
    state.surface.rescale(hwnd);
    lay_out(hwnd, state, previous, place);
}

/// Goes to the top of `view`. One that did not show before gets the focus.
fn show_view(hwnd: HWND, state: &mut State, view: View) {
    let is_new = std::mem::replace(&mut state.view, view) != view;
    scroll::to_top(hwnd);
    relayout(hwnd, state);
    unsafe {
        if view == View::Busy {
            SetTimer(hwnd, PROGRESS_TIMER, 75, None);
        } else {
            let _ = KillTimer(hwnd, PROGRESS_TIMER);
        }
    }
    if is_new {
        focus_on(hwnd, state.entry());
    }
    // The images are read out as the list that gets the focus.
    if view != View::Images {
        announce(hwnd, ID_TITLE);
    }
}

/// Goes to where everything starts: the page, or the consent while there is no connection.
fn show_home(hwnd: HWND, state: &mut State) {
    // An authorization that is not used any more is revoked with this.
    state.authorization = None;
    state.choice = None;
    if state.settings.cloud_url.is_some() {
        show_view(hwnd, state, View::Page);
    } else {
        state.step = Step::consent();
        show_view(hwnd, state, View::Consent);
    }
}

/// Shows how a long task has ended, until the user has read it: also in a window that was closed
/// meanwhile, which goes after that.
fn show_done(hwnd: HWND, state: &mut State, title: &'static str, text: String) {
    state.step = Step {
        title,
        text,
        note: String::new(),
    };
    show_view(hwnd, state, View::Done);
}

/// Gives one of the small texts another text or color. What is around it moves only for a text of
/// another height.
fn set_note(hwnd: HWND, state: &mut State, id: i32, text: &str, critical: bool) {
    let recolored = state.surface.mark(id, critical);
    if !set_text(hwnd, id, text) && !recolored {
        return;
    }
    let bounds = state.surface.rows.bounds(id);
    let (width, height) = bounds.map_or((rows::TEXT, 0), |(_, _, width, height)| (width, height));
    if state.surface.text_height(hwnd, id, text, width) != height {
        relayout(hwnd, state);
    } else if let Some(child) = control(hwnd, id) {
        let _ = unsafe { InvalidateRect(child, None, true) };
    }
}

/// Shows `text` in one of the small texts, as an error if it is `critical`.
fn say(hwnd: HWND, state: &mut State, id: i32, text: &str, critical: bool) {
    set_note(hwnd, state, id, text, critical);
    if text.is_empty() {
        return;
    }
    announce(hwnd, id);
    if critical && let Some(child) = control(hwnd, id) {
        scroll::reveal(hwnd, child);
    }
}

/// Shows an error beside what it is about: for [`ID_ALERT`] at the top of the page or of the
/// setup, or else in the text `place` of its view. A window that was closed meanwhile stays open.
fn show_error(hwnd: HWND, state: &mut State, place: i32, message: &str) {
    state.closing = false;
    if place == ID_ALERT {
        state.problem = message.to_owned();
        show_home(hwnd, state);
        return;
    }
    let view = if place == ID_STATUS {
        View::Images
    } else {
        View::Page
    };
    if state.view != view {
        show_view(hwnd, state, view);
    }
    say(hwnd, state, place, message, true);
}

/// Records an error and shows it as [`show_error`] does.
fn fail(hwnd: HWND, state: &mut State, place: i32, title: &str, message: &str) {
    crate::diagnostics::record(title, message);
    show_error(hwnd, state, place, message);
}

/// [`fail`] at the top for a message that can name the user's Cloudflare accounts: only the title
/// is logged.
fn fail_private(hwnd: HWND, state: &mut State, title: &str, message: &str) {
    crate::diagnostics::record(title, "The message names accounts and is not logged.");
    show_error(hwnd, state, ID_ALERT, message);
}

/// Shows why the Worker gave no result. Without a valid key there is only the repair.
fn admin_failed(hwnd: HWND, state: &mut State, place: i32, failure: &AdminFailure) {
    if !failure.unpaired {
        fail(hwnd, state, place, "Cloudflare", &failure.message);
        return;
    }
    crate::diagnostics::record("Cloudflare", &failure.message);
    state.broken = true;
    // The limits come back after the repair, and nothing is being saved then.
    set_note(hwnd, state, ID_LIMITS_STATUS, "", false);
    // A key that the Worker refuses is what the page says anyway.
    let origin = state.origin().unwrap_or_default();
    let unreadable = cloudflare_setup::load_credentials(&origin).err();
    show_error(hwnd, state, ID_ALERT, &unreadable.unwrap_or_default());
}

/// Takes back what the page says about a Worker that did not answer: it just has.
fn answered(hwnd: HWND, state: &mut State) {
    if state.unreachable || !state.problem.is_empty() {
        state.unreachable = false;
        state.problem.clear();
        relayout(hwnd, state);
    }
}

/// Runs `work` on a background thread and returns whether that has started; if not, `place` says
/// why, as in [`show_error`]. `work` gets the flag that is set when the user cancels or closes the
/// window meanwhile.
fn start(
    hwnd: HWND,
    state: &mut State,
    task: Task,
    place: i32,
    work: impl FnOnce(&AtomicBool) -> Completion + Send + 'static,
) -> bool {
    if state.task.is_some() {
        return false;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    state.cancel = cancel.clone();
    let output = state.response.clone();
    let window = hwnd.0 as usize;
    let started = std::thread::Builder::new()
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
        });
    if let Err(error) = started {
        let message = crate::i18n::tf("Could not start the Cloudflare request: {}", &[&error]);
        fail(hwnd, state, place, "Cloudflare", &message);
        return false;
    }
    state.task = Some(task);
    state.surface.repaint_buttons(hwnd);
    true
}

/// Runs a long task, with `text` in a view of its own meanwhile.
fn begin(
    hwnd: HWND,
    state: &mut State,
    task: Task,
    text: String,
    work: impl FnOnce(&AtomicBool) -> Completion + Send + 'static,
) {
    if !start(hwnd, state, task, ID_ALERT, work) {
        return;
    }
    let title = if task == Task::SignIn {
        crate::i18n::t("Continue in the browser")
    } else {
        crate::i18n::t("One moment")
    };
    state.step = Step {
        title,
        text,
        note: String::new(),
    };
    show_view(hwnd, state, View::Busy);
}

fn sign_in(hwnd: HWND, state: &mut State, purpose: Purpose) {
    state.purpose = purpose;
    state.unlisted = false;
    state.problem.clear();
    let text = purpose.text().to_owned();
    begin(hwnd, state, Task::SignIn, text, |cancel| {
        Completion::Authorization(cloudflare_oauth::authorize(cancel))
    });
}

/// Calls off the sign-in. The view before comes back as soon as the thread has let go of it.
fn cancel_sign_in(hwnd: HWND, state: &mut State) {
    state.cancel.store(true, Ordering::Release);
    if let Some(status) = Task::SignIn.closing_status() {
        state.step.text = status.to_owned();
    }
    relayout(hwnd, state);
}

/// Goes on with the guided setup after the consent: in the only authorized account, or in the
/// one the user picks.
fn choose_account(hwnd: HWND, state: &mut State, auth: Authorization) {
    if let [account] = auth.accounts.as_slice() {
        let account = account.clone();
        look_for_workers(hwnd, state, auth, account);
        return;
    }
    let accounts = auth.accounts.iter().map(model::account_label);
    fill_list(hwnd, ID_CHOICE, accounts);
    state.authorization = Some(auth);
    state.step = Step {
        title: crate::i18n::t("Choose the account"),
        text: crate::i18n::t("A new Worker is created only in the account you choose.").to_owned(),
        note: String::new(),
    };
    show_view(hwnd, state, View::Account);
}

fn use_chosen_account(hwnd: HWND, state: &mut State) {
    let chosen = selected_item(hwnd, ID_CHOICE)
        .and_then(|index| state.authorization.as_ref()?.accounts.get(index).cloned());
    if let Some(account) = chosen
        && let Some(auth) = state.authorization.take()
    {
        look_for_workers(hwnd, state, auth, account);
    }
}

/// Looks whether `account` already has Workers of the app.
fn look_for_workers(hwnd: HWND, state: &mut State, auth: Authorization, account: Account) {
    let text = crate::i18n::tf("Looking for existing Workers in {}…", &[&account.name]);
    begin(hwnd, state, Task::Load, text, move |cancel| {
        let found =
            cloudflare_oauth::existing_workers(auth.access_token.as_str(), &account, cancel);
        Completion::Workers(auth, account, found)
    });
}

/// Lets the user choose between the existing Workers of the account and a new one.
fn choose_worker(hwnd: HWND, state: &mut State, choice: WorkerChoice) {
    let workers = choice.workers.iter().map(model::worker_label);
    fill_list(hwnd, ID_CHOICE, workers.chain([model::new_worker_label()]));
    state.step = Step {
        title: crate::i18n::t("Choose the Worker"),
        text: crate::i18n::tf(
            "{} already has a Worker of isolmaSS. Reconnect to it to manage its images, or create a new one.",
            &[&choice.account.name],
        ),
        note: String::new(),
    };
    state.choice = Some(choice);
    follow_choice(hwnd, state);
    show_view(hwnd, state, View::Worker);
}

/// Fits the button and the note to the selected Worker; the last item is a new one.
fn follow_choice(hwnd: HWND, state: &mut State) {
    let Some(choice) = &state.choice else {
        return;
    };
    let selected = selected_item(hwnd, ID_CHOICE);
    let (button, note) = if selected.is_some_and(|index| index < choice.workers.len()) {
        let button = crate::i18n::t("Reconnect to this Worker");
        (button, choice.note.clone())
    } else {
        (crate::i18n::t("Create a new Worker"), String::new())
    };
    set_text(hwnd, ID_RECONNECT, button);
    state.step.note = note;
}

/// Whether the bundled version may replace the code of `worker`. Cancel is the default.
fn may_replace(hwnd: HWND, state: &State, worker: &ExistingWorker) -> bool {
    model::replace_question(worker).is_none_or(|question| {
        (state.confirm)(
            hwnd,
            crate::i18n::t("Replace the Worker's code?"),
            &question,
            crate::i18n::t("Replace"),
            true,
        )
    })
}

fn use_chosen_worker(hwnd: HWND, state: &mut State) {
    let (Some(index), Some(choice)) = (selected_item(hwnd, ID_CHOICE), &state.choice) else {
        return;
    };
    let worker = choice.workers.get(index).cloned();
    if worker
        .as_ref()
        .is_some_and(|worker| !may_replace(hwnd, state, worker))
    {
        return;
    }
    let Some(choice) = state.choice.take() else {
        return;
    };
    let (auth, account) = (choice.authorization, choice.account);
    match worker {
        Some(worker) => begin_reconnect(hwnd, state, auth, account, worker.name, None),
        None => begin_install(hwnd, state, auth, account),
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
    let text = crate::i18n::tf("Reconnecting to {}; keep this window open…", &[&worker]);
    begin(hwnd, state, Task::Change, text, move |cancel| {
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
    let text = if state.unlisted {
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
    begin(hwnd, state, Task::Change, text, move |cancel| {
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

/// Loads the numbers, the limits and the first images.
fn refresh(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.origin() else {
        return;
    };
    let started = start(hwnd, state, Task::Load, ID_ALERT, move |cancel| {
        Completion::Refresh(
            load_stats(&origin, cancel)
                .and_then(|stats| load_images(&origin, 0, cancel).map(|images| (stats, images))),
        )
    });
    if started {
        state.unreachable = false;
        state.problem.clear();
        show_numbers(hwnd, state);
        set_text(hwnd, ID_MONTH, crate::i18n::t("Loading…"));
        relayout(hwnd, state);
    }
}

/// Shows the numbers of the Worker, those of the limits beside their fields.
fn show_numbers(hwnd: HWND, state: &mut State) {
    if !state.loaded {
        for id in [ID_STORED, ID_MONTH] {
            set_text(hwnd, id, crate::i18n::t("Loading…"));
        }
        return;
    }
    set_text(hwnd, ID_STORED, &model::stored_text(&state.stats));
    set_text(hwnd, ID_MONTH, &model::month_text(&state.stats));
    let near = model::near(model::limit_warning(&state.stats));
    let usage = model::usage(&state.stats);
    for (id, (text, near)) in (ID_USAGE_FIRST..).zip(usage.iter().zip(near)) {
        set_text(hwnd, id, text);
        state.surface.mark(id, near);
    }
}

/// Shows everything a refresh brings.
fn show_loaded(hwnd: HWND, state: &mut State, stats: Value, images: &Value) {
    // Workers installed before versioning report nothing: treat them as 1.
    state.outdated =
        stats["worker_version"].as_u64().unwrap_or(1) < cloudflare_oauth::WORKER_VERSION;
    state.broken = false;
    show_limits(hwnd, state, stats["settings"].clone());
    state.loaded = true;
    state.images = ImageList::new(model::count(&stats["images"], "active"));
    state.stats = stats;
    show_numbers(hwnd, state);
    send(hwnd, ID_IMAGES, LB_RESETCONTENT, 0);
    add_images(hwnd, state, images);
    send(hwnd, ID_IMAGES, LB_SETCURSEL, 0);
    relayout(hwnd, state);
}

/// The IDs of the fields of the limits, in the order of [`LIMITS`].
fn limit_fields() -> std::ops::Range<i32> {
    ID_LIMIT_FIRST..ID_LIMIT_FIRST + LIMITS.len() as i32
}

fn limit_texts(hwnd: HWND) -> [String; LIMITS.len()] {
    std::array::from_fn(|index| get_text(hwnd, ID_LIMIT_FIRST + index as i32).unwrap_or_default())
}

/// Whether there are limits to save.
fn limits_edited(hwnd: HWND, state: &State) -> bool {
    state.loaded && model::limits_changed(&limit_texts(hwnd), &state.limits)
}

/// Shows the `settings` that the Worker applies now. A field that the user has changed and not
/// saved yet keeps what is in it.
fn show_limits(hwnd: HWND, state: &mut State, settings: Value) {
    for ((id, limit), text) in limit_fields().zip(&LIMITS).zip(limit_texts(hwnd)) {
        if !state.loaded || limit.shows(&state.limits, &text) {
            set_text(hwnd, id, &limit.text(&settings));
            send(hwnd, id, EM_SETMODIFY, 0);
        }
        if let Some(field) = control(hwnd, id) {
            focus::set_enabled(hwnd, field, true);
        }
    }
    state.limits = settings;
    show_limit_action(hwnd, state);
}

/// Whether the switch says that uploads stop near a limit.
fn is_checked(hwnd: HWND) -> bool {
    send(hwnd, ID_STOP_AT_LIMIT, BM_GETCHECK, 0) == BST_CHECKED.0 as isize
}

fn set_checked(hwnd: HWND, checked: bool) {
    let check = if checked { BST_CHECKED } else { BST_UNCHECKED };
    send(hwnd, ID_STOP_AT_LIMIT, BM_SETCHECK, check.0 as usize);
}

/// Sets the switch to what the Worker does near a limit.
fn show_limit_action(hwnd: HWND, state: &State) {
    let stops = matches!(
        state.limits["limit_action"].as_str(),
        Some("block_upload" | "block_all")
    );
    set_checked(hwnd, stops);
}

fn save_limits(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.origin() else {
        return;
    };
    let values = match model::read_limits(&limit_texts(hwnd), &state.limits) {
        Ok(values) => values,
        Err((index, message)) => {
            let title = crate::i18n::t("Invalid limit");
            fail(hwnd, state, ID_LIMITS_STATUS, title, &message);
            select_field(hwnd, ID_LIMIT_FIRST + index as i32);
            return;
        }
    };
    let retention_days = model::count(&state.limits, "retention_days");
    // Cancel is the default here, so a second Enter does not confirm the first one.
    if let Some(warning) = state
        .images
        .deletion_warning(&values, retention_days, unix_time())
        && !(state.confirm)(
            hwnd,
            crate::i18n::t("Delete older images?"),
            &warning,
            crate::i18n::t("Save and delete"),
            true,
        )
    {
        return;
    }
    let started = start(hwnd, state, Task::Change, ID_LIMITS_STATUS, move |cancel| {
        let settings = Value::Object(values.clone());
        Completion::Limits(
            cloudflare_setup::admin_json(&origin, "/api/settings", "PUT", Some(&settings), cancel)
                .map(|_| values),
        )
    });
    if started {
        let status = crate::i18n::t("Saving limits…");
        say(hwnd, state, ID_LIMITS_STATUS, status, false);
    }
}

/// Goes on after the Worker has taken the limits `values`.
fn limits_saved(hwnd: HWND, state: &mut State, values: Map<String, Value>) {
    for (field, value) in values {
        state.limits[field] = value;
    }
    let saved = crate::i18n::t("Saved.");
    say(hwnd, state, ID_LIMITS_STATUS, saved, false);
    refresh(hwnd, state);
}

/// Has the Worker do near a limit what the switch says. Nothing else is saved with it.
fn save_limit_action(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.origin() else {
        return;
    };
    let action = if is_checked(hwnd) {
        "block_upload"
    } else {
        "warn"
    };
    let started = start(hwnd, state, Task::Change, ID_LIMITS_STATUS, move |cancel| {
        let settings = json!({"limit_action": action});
        Completion::LimitAction(
            cloudflare_setup::admin_json(&origin, "/api/settings", "PUT", Some(&settings), cancel)
                .map(|_| action),
        )
    });
    if started {
        say(hwnd, state, ID_LIMITS_STATUS, "", false);
    } else {
        show_limit_action(hwnd, state);
    }
}

fn unix_time() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// Whether the user has changed the text of a field since the window set or stored it.
fn is_edited(hwnd: HWND, id: i32) -> bool {
    send(hwnd, id, EM_GETMODIFY, 0) != 0
}

fn save_password(hwnd: HWND, state: &mut State) {
    let Some(origin) = state.origin() else {
        return;
    };
    let title = crate::i18n::t("Image password");
    let password = get_text(hwnd, ID_PASSWORD).and_then(|password| {
        if password.is_empty() || cloudflare_setup::valid_image_password(&password) {
            Ok(password)
        } else {
            Err(crate::i18n::t(
                "The password needs at least 12 characters and at most 128 UTF-8 bytes; leave it empty for none.",
            )
            .to_owned())
        }
    });
    let password = match password {
        Ok(password) => Some(password).filter(|password| !password.is_empty()),
        Err(error) => {
            fail(hwnd, state, ID_PASSWORD_NOTE, title, &error);
            select_field(hwnd, ID_PASSWORD);
            return;
        }
    };
    let saved = if password.is_some() {
        crate::i18n::t("The password for new uploads is stored protected on this computer.")
    } else {
        crate::i18n::t("New uploads have no password now.")
    };
    let stored = cloudflare_setup::load_credentials(&origin).and_then(|mut credentials| {
        credentials.share_password = password;
        cloudflare_setup::save_credentials(&credentials)
    });
    match stored {
        Ok(()) => {
            send(hwnd, ID_PASSWORD, EM_SETMODIFY, 0);
            state.surface.repaint_buttons(hwnd);
            say(hwnd, state, ID_PASSWORD_NOTE, saved, false);
        }
        Err(error) => fail(hwnd, state, ID_PASSWORD_NOTE, title, &error),
    }
}

/// Follows a change of the text in the field `id`: its Save button may work now, and what was said
/// about the text before is over.
fn edited(hwnd: HWND, state: &mut State, id: i32) {
    state.surface.repaint_buttons(hwnd);
    let (note, over) = if id == ID_PASSWORD {
        (ID_PASSWORD_NOTE, true)
    } else {
        // While the limits are being saved, the line says that.
        (ID_LIMITS_STATUS, state.task != Some(Task::Change))
    };
    if over && is_edited(hwnd, id) {
        set_note(hwnd, state, note, fixed_text(note), false);
    }
}

/// Goes to the images, with the newest one selected.
fn show_images(hwnd: HWND, state: &mut State) {
    send(hwnd, ID_IMAGES, LB_SETCURSEL, 0);
    show_view(hwnd, state, View::Images);
    if state.task == Some(Task::LoadMore) {
        // Started before the user went back to the page.
        set_note(hwnd, state, ID_STATUS, crate::i18n::t("Loading…"), false);
    } else {
        show_image_count(hwnd, state);
        load_more(hwnd, state);
    }
}

/// Goes back from the images to where the user came from.
fn leave_images(hwnd: HWND, state: &mut State) {
    show_view(hwnd, state, View::Page);
    focus_on(hwnd, Some(ID_SHOW_IMAGES));
}

/// Shows how many images there are in the line under the list.
fn show_image_count(hwnd: HWND, state: &mut State) {
    let status = state.images.status();
    set_note(hwnd, state, ID_STATUS, &status, false);
}

/// Adds a page of images to the end of the list and returns whether that has new ones.
fn add_images(hwnd: HWND, state: &mut State, page: &Value) -> bool {
    let origin = state.settings.cloud_url.as_deref().unwrap_or_default();
    let added = state.images.append(page, origin);
    let has_new = !added.is_empty();
    let labels = added.into_iter().map(model::image_label);
    add_texts(hwnd, ID_IMAGES, LB_ADDSTRING, labels);
    has_new
}

/// Loads the next images when the end of the list is near, one page at a time.
fn load_more(hwnd: HWND, state: &mut State) {
    let is_near = control(hwnd, ID_IMAGES).is_some_and(list::nears_end);
    if state.view != View::Images || state.task.is_some() || !is_near {
        return;
    }
    let (Some(origin), Some(offset)) = (state.origin(), state.images.more()) else {
        return;
    };
    let started = start(hwnd, state, Task::LoadMore, ID_STATUS, move |cancel| {
        Completion::Page(load_images(&origin, offset, cancel))
    });
    if started {
        let status = crate::i18n::t("Loading…");
        say(hwnd, state, ID_STATUS, status, false);
    }
}

/// Adds the images that [`load_more`] brought. The list keeps its place and its selection.
fn more_loaded(hwnd: HWND, state: &mut State, page: &Value) {
    let has_new = add_images(hwnd, state, page);
    answered(hwnd, state);
    if state.view != View::Images {
        // The user has gone back to the page.
        return;
    }
    if selected_item(hwnd, ID_IMAGES).is_none() {
        send(hwnd, ID_IMAGES, LB_SETCURSEL, 0);
    }
    end_loading(hwnd, state);
    if has_new {
        load_more(hwnd, state);
    }
}

/// Shows the number of images where "Loading…" stands. What came of a copy or a deletion
/// meanwhile stays.
fn end_loading(hwnd: HWND, state: &mut State) {
    if shown_text(hwnd, ID_STATUS) == crate::i18n::t("Loading…") {
        let status = state.images.status();
        say(hwnd, state, ID_STATUS, &status, false);
    }
}

/// Says under the list why [`load_more`] brought nothing. The next scroll tries it again, unless
/// the user is far from the end by now: then the next try comes there.
fn more_failed(hwnd: HWND, state: &mut State, failure: &AdminFailure) {
    if failure.unpaired {
        admin_failed(hwnd, state, ID_STATUS, failure);
        return;
    }
    crate::diagnostics::record("Cloudflare", &failure.message);
    if state.view != View::Images {
        return;
    }
    if control(hwnd, ID_IMAGES).is_some_and(list::nears_end) {
        let hint = crate::i18n::t("Scroll the list to try again.");
        let message = format!("{}\n{hint}", failure.message);
        say(hwnd, state, ID_STATUS, &message, true);
    } else {
        end_loading(hwnd, state);
    }
}

fn selected_image(hwnd: HWND, state: &State) -> Option<&Image> {
    state.images.get(selected_item(hwnd, ID_IMAGES)?)
}

fn open_image(hwnd: HWND, state: &mut State) {
    let Some(image) = selected_image(hwnd, state) else {
        return;
    };
    if let Err(error) = crate::upload::open_link(&image.url) {
        let title = crate::i18n::t("Open image");
        fail(hwnd, state, ID_STATUS, title, &error);
    }
}

fn copy_image(hwnd: HWND, state: &mut State) {
    let Some(image) = selected_image(hwnd, state) else {
        return;
    };
    match crate::clipboard::copy_text_to_clipboard(Some(hwnd), &image.url) {
        Ok(()) => {
            let status = crate::i18n::t("Link copied to the clipboard.");
            say(hwnd, state, ID_STATUS, status, false);
        }
        Err(error) => {
            let title = crate::i18n::t("Copy link");
            fail(hwnd, state, ID_STATUS, title, &error.to_string());
        }
    }
}

fn delete_image(hwnd: HWND, state: &mut State) {
    let (Some(origin), Some(image)) = (state.origin(), selected_image(hwnd, state)) else {
        return;
    };
    let id = image.id.clone();
    if let Some(child) = control(hwnd, ID_IMAGES) {
        // The user can have scrolled away from the image that the question is about.
        list::show_selection(child);
    }
    if !(state.confirm)(
        hwnd,
        crate::i18n::t("Delete image"),
        crate::i18n::t("The link will stop working permanently. Continue?"),
        crate::i18n::t("Delete"),
        true,
    ) {
        return;
    }
    let started = start(hwnd, state, Task::Change, ID_STATUS, move |cancel| {
        let path = format!("/api/images/{id}");
        Completion::Delete(
            cloudflare_setup::admin_json(&origin, &path, "DELETE", None, cancel)
                .map(|_| (id, load_stats(&origin, cancel).ok())),
        )
    });
    if started {
        let status = crate::i18n::t("Deleting image…");
        say(hwnd, state, ID_STATUS, status, false);
    }
}

/// Takes a deleted image out of the list and selects its neighbour, unless the user has selected
/// another one meanwhile. The fields of the limits stay as they are: they may hold edits.
fn remove_image(hwnd: HWND, state: &mut State, id: &str, stats: Option<Value>) {
    if let Some(index) = state.images.remove(id) {
        let was_selected = selected_item(hwnd, ID_IMAGES) == Some(index);
        send(hwnd, ID_IMAGES, LB_DELETESTRING, index);
        if was_selected {
            let next = index.min(state.images.len().saturating_sub(1));
            send(hwnd, ID_IMAGES, LB_SETCURSEL, next);
        }
    }
    if let Some(stats) = stats {
        let total = model::count(&stats["images"], "active");
        state.images.set_total(total);
        state.stats = stats;
        show_numbers(hwnd, state);
    }
    // The list may be empty now.
    relayout(hwnd, state);
    load_more(hwnd, state);
    let status = crate::i18n::t("Image deleted.");
    say(hwnd, state, ID_STATUS, status, false);
}

fn disconnect(hwnd: HWND, state: &mut State) {
    if state.deleted {
        // The user has agreed to this with the deletion of the Worker.
        finish_deletion(hwnd, state);
        return;
    }
    let Some(origin) = state.origin() else {
        return;
    };
    let has_password = matches!(cloudflare_setup::stored_password(), Ok(Some(_)));
    let title = crate::i18n::t("Disconnect");
    if !(state.confirm)(
        hwnd,
        title,
        &model::disconnect_question(&origin, has_password),
        title,
        true,
    ) {
        return;
    }
    match forget_connection(state) {
        Ok(()) => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        Err(error) => fail(hwnd, state, ID_ALERT, title, &error),
    }
}

/// Removes the connection of this computer.
fn forget_connection(state: &mut State) -> std::result::Result<(), String> {
    let told = |what: &str, error: &dyn std::fmt::Display| format!("{what}: {error}");
    // Only the address is persisted: the settings held here may carry edits
    // the owner has not saved yet.
    Settings::save_cloud_url(None)
        .map_err(|error| told(crate::i18n::t("Could not save settings"), &error))?;
    cloudflare_setup::forget_credentials()
        .map_err(|error| told(crate::i18n::t("Could not delete the credentials"), &error))?;
    state.settings.cloud_url = None;
    state.saved = true;
    Ok(())
}

fn repair_connection(hwnd: HWND, state: &mut State) {
    let title = crate::i18n::t("Repair connection");
    let Some(paired) = state.paired() else {
        let error = crate::i18n::t("Could not determine this connection's Worker name.");
        fail(hwnd, state, ID_ALERT, title, error);
        return;
    };
    let password_known = cloudflare_setup::stored_password().is_ok();
    let question = model::repair_question(&paired.worker, password_known);
    if (state.confirm)(hwnd, title, &question, title, false) {
        sign_in(hwnd, state, Purpose::Repair);
    }
}

fn delete_worker(hwnd: HWND, state: &mut State) {
    let Some(paired) = state.deletable_worker() else {
        return;
    };
    let images = state.loaded.then(|| state.images.total());
    if (state.confirm)(
        hwnd,
        crate::i18n::t("Delete Worker"),
        &model::delete_question(&paired.worker, images),
        crate::i18n::t("Delete permanently"),
        true,
    ) {
        sign_in(hwnd, state, Purpose::DeleteWorker);
    }
}

/// Goes on with the repair after the consent: looks for the paired Worker and the version of
/// its code.
fn find_worker(hwnd: HWND, state: &mut State, auth: Authorization) {
    let Some(paired) = state.paired() else {
        return;
    };
    let text = crate::i18n::t("Looking for the Worker of this computer…").to_owned();
    begin(hwnd, state, Task::Load, text, move |cancel| {
        let found = cloudflare_oauth::find_paired(
            auth.access_token.as_str(),
            &auth.accounts,
            &paired,
            cancel,
        );
        Completion::Found(auth, paired, found)
    });
}

/// Stores the new keys of the paired Worker, which it takes from now on.
fn finish_repair(hwnd: HWND, state: &mut State, installed: Installed) {
    let password_known = match cloudflare_setup::save_pairing(&installed.credentials) {
        Ok(password_known) => password_known,
        Err(error) => {
            let title = crate::i18n::t("Repair connection");
            fail_private(hwnd, state, title, &error);
            return;
        }
    };
    state.broken = false;
    state.outdated = false;
    state.unreachable = !installed.ready;
    if state.unreachable {
        state.problem = crate::i18n::t(
            "The connection is repaired, but the Worker does not answer yet. Try again in a few minutes.",
        )
        .to_owned();
    }
    if !password_known {
        // Also in a window that was closed meanwhile.
        let title = crate::i18n::t("Connection repaired");
        let text = model::password_reminder().to_owned();
        show_done(hwnd, state, title, text);
    } else if !state.closing {
        show_repaired(hwnd, state);
    }
}

fn show_repaired(hwnd: HWND, state: &mut State) {
    show_home(hwnd, state);
    if !state.unreachable {
        refresh(hwnd, state);
    }
}

/// Goes on with the deletion of the paired Worker after the consent.
fn begin_deletion(hwnd: HWND, state: &mut State, auth: Authorization) {
    let Some(paired) = state.deletable_worker() else {
        return;
    };
    let text = crate::i18n::t("Deleting the Worker; keep this window open…").to_owned();
    begin(hwnd, state, Task::Change, text, move |cancel| {
        Completion::WorkerDeleted(cloudflare_oauth::delete_worker(
            auth.access_token.as_str(),
            &auth.accounts,
            &paired,
            cancel,
        ))
    });
}

/// Removes the connection to the deleted Worker and says so.
fn finish_deletion(hwnd: HWND, state: &mut State) {
    if let Some(origin) = state.settings.cloud_url.as_deref() {
        crate::upload::forget_links_of(origin);
    }
    if let Err(error) = forget_connection(state) {
        let title = crate::i18n::t("Delete Worker");
        let problem = crate::i18n::t(
            "The Worker is deleted, but the connection of this computer is not removed yet. Press Disconnect.",
        );
        state.deleted = true;
        state.deletable = false;
        let message = format!("{problem}\n{error}");
        fail(hwnd, state, ID_ALERT, title, &message);
        return;
    }
    let text = crate::i18n::t(
        "The Worker and all its images are deleted, and this computer is disconnected.",
    );
    let title = crate::i18n::t("Worker deleted");
    show_done(hwnd, state, title, text.to_owned());
}

/// Goes on with the update of the existing Worker after the consent.
fn begin_update(hwnd: HWND, state: &mut State, auth: Authorization) {
    let origin = state.settings.cloud_url.as_deref();
    let credentials = origin
        .ok_or_else(|| crate::i18n::t("No connection found.").to_owned())
        .and_then(cloudflare_setup::load_credentials);
    let credentials = match credentials {
        Ok(credentials) => credentials,
        Err(error) => {
            let title = crate::i18n::t("Worker update");
            fail(hwnd, state, ID_ALERT, title, &error);
            return;
        }
    };
    let text = crate::i18n::t("Updating the Worker; keep this window open…").to_owned();
    begin(hwnd, state, Task::Change, text, move |cancel| {
        Completion::WorkerUpdate(cloudflare_oauth::update_worker(
            auth.access_token.as_str(),
            &auth.accounts,
            &credentials,
            cancel,
        ))
    });
}

/// Stores the connection to the Worker, whose only keys are on this computer, and says how to go
/// on.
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
            let title = crate::i18n::t("Could not save the setup");
            let problem = crate::i18n::t(
                "The Worker was installed but the local connection could not be saved.",
            );
            let message = format!("{problem}\n{error}");
            fail(hwnd, state, ID_ALERT, title, &message);
            return;
        }
    };
    // The editor goes on with the upload as soon as it gets the settings.
    state.saved = state.opener.goes_on(state.closing);
    let uploads = state.saved && state.opener == Opener::Upload;
    state.settings.cloud_url = Some(credentials.origin);
    let message = model::ready_message(SetupEnd {
        ready: installed.ready,
        uploads,
        created: installed.created,
        unlisted: state.unlisted,
        password_known,
    });
    let title = crate::i18n::t("Cloudflare is ready");
    show_done(hwnd, state, title, message);
}

/// Takes over the result of the background task. When the window is closing, results are kept
/// and failed changes are shown, but nothing new starts. A task that was cancelled before it
/// changed anything leaves nothing to do.
fn complete(hwnd: HWND, state: &mut State, completion: Completion) {
    match completion {
        // Whatever came of it; dropping an authorization revokes it.
        Completion::Authorization(_) if state.cancel.load(Ordering::Acquire) => {}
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
                Err(error) => fail(hwnd, state, ID_ALERT, "Cloudflare", &error),
            }
        }
        Completion::Workers(authorization, account, Ok(workers)) if !workers.is_empty() => {
            let password_known = cloudflare_setup::stored_password().is_ok();
            let choice = WorkerChoice {
                authorization,
                account,
                workers,
                note: model::reconnect_note(password_known),
            };
            choose_worker(hwnd, state, choice);
        }
        Completion::Workers(auth, account, found) => {
            state.unlisted = found.is_err();
            if let Err(error) = found {
                crate::diagnostics::record("cloudflare worker list", &error);
            }
            begin_install(hwnd, state, auth, account);
        }
        Completion::Install(Ok(Some(installed))) => finish_install(hwnd, state, installed),
        Completion::Install(Err(error)) => fail(hwnd, state, ID_ALERT, "Cloudflare", &error),
        Completion::Found(auth, paired, Ok(Some((account, worker)))) => {
            if may_replace(hwnd, state, &worker) {
                begin_reconnect(hwnd, state, auth, account, worker.name, Some(paired));
            }
        }
        Completion::Found(_, _, Err(error)) | Completion::Repair(Err(error)) => {
            fail_private(hwnd, state, crate::i18n::t("Repair connection"), &error);
        }
        Completion::Repair(Ok(Some(installed))) => finish_repair(hwnd, state, installed),
        Completion::WorkerDeleted(Ok(true)) => finish_deletion(hwnd, state),
        Completion::WorkerDeleted(Err(error)) => {
            fail_private(hwnd, state, crate::i18n::t("Delete Worker"), &error);
        }
        Completion::Install(Ok(None))
        | Completion::Found(_, _, Ok(None))
        | Completion::Repair(Ok(None))
        | Completion::WorkerDeleted(Ok(false)) => {}
        Completion::WorkerUpdate(result) => {
            let stored = result.and_then(|updated| match updated {
                Some(credentials) => cloudflare_setup::save_credentials(&credentials),
                None => Ok(()),
            });
            match stored {
                Ok(()) if state.closing => {}
                Ok(()) => {
                    state.outdated = false;
                    show_home(hwnd, state);
                    refresh(hwnd, state);
                }
                Err(error) => {
                    fail_private(hwnd, state, crate::i18n::t("Worker update"), &error);
                }
            }
        }
        Completion::Refresh(Ok((stats, images))) => show_loaded(hwnd, state, stats, &images),
        Completion::Refresh(Err(failure)) => {
            state.unreachable = true;
            show_numbers(hwnd, state);
            admin_failed(hwnd, state, ID_ALERT, &failure);
        }
        Completion::Page(Ok(page)) => more_loaded(hwnd, state, &page),
        Completion::Page(Err(failure)) => more_failed(hwnd, state, &failure),
        Completion::Delete(Ok((id, stats))) => {
            answered(hwnd, state);
            remove_image(hwnd, state, &id, stats);
        }
        Completion::Delete(Err(failure)) => admin_failed(hwnd, state, ID_STATUS, &failure),
        Completion::Limits(Ok(_)) if state.closing => {}
        Completion::Limits(Ok(values)) => limits_saved(hwnd, state, values),
        Completion::Limits(Err(failure)) => {
            admin_failed(hwnd, state, ID_LIMITS_STATUS, &failure);
        }
        Completion::LimitAction(Ok(action)) => {
            state.limits["limit_action"] = json!(action);
            show_limit_action(hwnd, state);
            answered(hwnd, state);
        }
        Completion::LimitAction(Err(failure)) => {
            show_limit_action(hwnd, state);
            admin_failed(hwnd, state, ID_LIMITS_STATUS, &failure);
        }
    }
}

/// Takes over what the background thread has left.
fn on_result(hwnd: HWND, state: &mut State) {
    state.task = None;
    state.surface.repaint_buttons(hwnd);
    let response = state.response.lock().ok().and_then(|mut slot| slot.take());
    match response {
        Some(completion) => complete(hwnd, state, completion),
        None => {
            crate::diagnostics::record("cloud settings", "Completion message without response.");
        }
    }
    if state.closing && state.view != View::Done {
        let _ = unsafe { DestroyWindow(hwnd) };
    } else if state.view == View::Busy && state.task.is_none() {
        // Cancelled, or the user said no to what comes next.
        show_home(hwnd, state);
    }
}

/// Whether a button does nothing for now. It is not disabled, so that it keeps the focus: the
/// window would scroll to the control that gets it.
fn is_resting(hwnd: HWND, state: &State, id: i32) -> bool {
    match id {
        ID_CANCEL => state.cancel.load(Ordering::Acquire),
        ID_BACK | ID_DONE => false,
        // More images can be loading while the user goes through the list or comes back to it.
        ID_COPY_IMAGE | ID_OPEN_IMAGE => state.task == Some(Task::Change),
        ID_SHOW_IMAGES if state.task == Some(Task::LoadMore) => false,
        _ if state.task.is_some() => true,
        ID_SHOW_IMAGES | ID_STOP_AT_LIMIT => !state.loaded,
        ID_SAVE_LIMITS => !limits_edited(hwnd, state),
        ID_SAVE_PASSWORD => !is_edited(hwnd, ID_PASSWORD),
        _ => false,
    }
}

/// Does what the button `id` is there for.
fn command(hwnd: HWND, state: &mut State, id: i32) {
    if is_resting(hwnd, state, id) {
        if id == ID_STOP_AT_LIMIT {
            // Windows has already flipped it.
            set_checked(hwnd, !is_checked(hwnd));
        }
        return;
    }
    match id {
        ID_CONNECT => sign_in(hwnd, state, Purpose::Setup),
        ID_INSTALL => use_chosen_account(hwnd, state),
        ID_RECONNECT => use_chosen_worker(hwnd, state),
        ID_CANCEL => cancel_sign_in(hwnd, state),
        ID_DONE if state.purpose == Purpose::Repair && !state.closing => {
            show_repaired(hwnd, state);
        }
        ID_DONE => close(hwnd, state),
        ID_UPDATE_WORKER => sign_in(hwnd, state, Purpose::Update),
        ID_REPAIR => repair_connection(hwnd, state),
        ID_RETRY | ID_REFRESH => refresh(hwnd, state),
        ID_SHOW_IMAGES => show_images(hwnd, state),
        ID_BACK => leave_images(hwnd, state),
        ID_COPY_IMAGE => copy_image(hwnd, state),
        ID_OPEN_IMAGE => open_image(hwnd, state),
        ID_DELETE => delete_image(hwnd, state),
        ID_SAVE_LIMITS => save_limits(hwnd, state),
        ID_STOP_AT_LIMIT => save_limit_action(hwnd, state),
        ID_SAVE_PASSWORD => save_password(hwnd, state),
        ID_FORGET => disconnect(hwnd, state),
        ID_DELETE_WORKER => delete_worker(hwnd, state),
        _ => {}
    }
}

/// What Esc does: back from the images, no sign-in, or else no window.
fn escape(hwnd: HWND, state: &mut State) {
    match state.view {
        View::Images => leave_images(hwnd, state),
        View::Busy if state.signs_in() => cancel_sign_in(hwnd, state),
        _ => close(hwnd, state),
    }
}

/// Closes the window, once a running task that must not be left alone has ended.
fn close(hwnd: HWND, state: &mut State) {
    state.cancel.store(true, Ordering::Release);
    let Some(status) = state.task.and_then(Task::closing_status) else {
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };
    state.closing = true;
    state.step = Step {
        title: crate::i18n::t("One moment"),
        text: status.to_owned(),
        note: String::new(),
    };
    show_view(hwnd, state, View::Busy);
}

/// Follows what a field or a list reports about itself.
fn input_event(hwnd: HWND, state: &mut State, id: i32, code: u32) {
    match (id, code) {
        (ID_CHOICE, LBN_SELCHANGE) if state.view == View::Worker => {
            follow_choice(hwnd, state);
            relayout(hwnd, state);
        }
        (ID_IMAGES, LBN_SELCHANGE | list::SCROLLED) => {
            if code == LBN_SELCHANGE && state.task.is_none() {
                // What the line says is about the image that was selected before.
                show_image_count(hwnd, state);
            }
            load_more(hwnd, state);
        }
        (ID_IMAGES, LBN_DBLCLK) => command(hwnd, state, ID_OPEN_IMAGE),
        (ID_CHOICE | ID_IMAGES, _) => {}
        (_, EN_CHANGE) => {
            let _ = unsafe { PostMessageW(hwnd, WM_EDITED, WPARAM(id as usize), LPARAM(0)) };
        }
        (_, EN_SETFOCUS | EN_KILLFOCUS) => state.surface.repaint_field(hwnd, id),
        _ => {}
    }
}

/// The button that a key in the list of images presses: Ctrl+C copies the link, Delete deletes.
fn image_key(key: VIRTUAL_KEY) -> Option<i32> {
    let control_is_down = unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0;
    match key {
        VK_C if control_is_down => Some(ID_COPY_IMAGE),
        VK_DELETE => Some(ID_DELETE),
        _ => None,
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
    let default = || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    let Some(state) = (unsafe { pointer.as_mut() }) else {
        return default();
    };
    if let Some(answer) = state.surface.answer(hwnd, msg, wparam, lparam) {
        return answer;
    }
    match msg {
        WM_NOTIFY => {
            let Some(draw) = button_to_draw(lparam) else {
                return LRESULT(0);
            };
            let rests = is_resting(hwnd, state, draw.hdr.idFrom as i32);
            state.surface.draw_button(hwnd, draw, rests, state.frame);
            LRESULT(CDRF_SKIPDEFAULT as isize)
        }
        WM_DRAWITEM => {
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            list::draw(item, state.surface.dpi, item.CtlID == ID_CHOICE as u32);
            LRESULT(1)
        }
        WM_VKEYTOITEM => {
            let Some(id) = image_key(VIRTUAL_KEY((wparam.0 & 0xffff) as u16)) else {
                // The list does what it does with the key.
                return LRESULT(-1);
            };
            // Its question must not open while the list still handles the key.
            let _ = unsafe { PostMessageW(hwnd, WM_COMMAND, WPARAM(id as usize), LPARAM(0)) };
            LRESULT(-2)
        }
        WM_SETCURSOR
            if lparam.0 as u32 & 0xffff == HTCLIENT
                && is_active_link(hwnd, state, HWND(wparam.0 as *mut _)) =>
        {
            show_hand();
            LRESULT(1)
        }
        WM_TIMER if wparam.0 == PROGRESS_TIMER => {
            state.frame = (state.frame + 1) % form::PROGRESS_STEPS;
            if let Some(progress) = control(hwnd, ID_PROGRESS) {
                let _ = unsafe { InvalidateRect(progress, None, false) };
            }
            LRESULT(0)
        }
        // The theme, a contrast theme with its colors, the accent color or the text size.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            state.surface.follow_theme(hwnd);
            if state.surface.is_stale(hwnd) {
                rescale(hwnd, state, scroll::Place::Keep);
            }
            LRESULT(0)
        }
        WM_SIZE if wparam.0 == SIZE_RESTORED as usize => {
            if state.surface.is_stale(hwnd) {
                rescale(hwnd, state, scroll::Place::Keep);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let place = if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                scroll::Place::At(suggested.left, suggested.top)
            } else {
                // Still being set up: centre at the new size on the target monitor.
                centered(state.owner, target_monitor(state.owner))
            };
            rescale(hwnd, state, place);
            LRESULT(0)
        }
        DM_GETDEFID => {
            let focused = unsafe { GetDlgCtrlID(GetFocus()) };
            let id = state.default_for(focused).unwrap_or_default();
            LRESULT(((DC_HASDEFID << 16) | id as u32) as isize)
        }
        WM_EDITED => {
            edited(hwnd, state, wparam.0 as i32);
            LRESULT(0)
        }
        WM_CLOUD_RESULT => {
            on_result(hwnd, state);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            let code = (wparam.0 >> 16) as u32;
            if matches!(kind(id), Kind::Field | Kind::List) {
                input_event(hwnd, state, id, code);
            } else if id == IDCANCEL.0 {
                escape(hwnd, state);
            } else if code == BN_CLICKED {
                command(hwnd, state, id);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            close(hwnd, state);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            default()
        }
        _ => default(),
    }
}

/// Shows the pointer that a link has.
fn show_hand() {
    unsafe { SetCursor(LoadCursorW(HINSTANCE::default(), IDC_HAND).unwrap_or_default()) };
}

/// Whether the pointer is a hand over the control `child`.
fn is_active_link(hwnd: HWND, state: &State, child: HWND) -> bool {
    let id = unsafe { GetDlgCtrlID(child) };
    kind(id) == Kind::Link && !is_resting(hwnd, state, id)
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

struct OwnerGuard(HWND);
impl OwnerGuard {
    /// Disables the owner until the dialog is gone.
    fn new(owner: HWND) -> Self {
        let _ = unsafe { EnableWindow(owner, false) };
        Self(owner)
    }
}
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

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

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

/// Creates a hidden window of this class for its `state`, which it uses to its end. It opens on
/// `monitor`, so it starts with the scale of that and is laid out once.
fn create_hidden<T>(
    class: PCWSTR,
    title: &str,
    style: WINDOW_EX_STYLE,
    owner: Option<HWND>,
    monitor: HMONITOR,
    state: &mut T,
) -> Result<crate::ui::OwnedWindow> {
    let corner = work_area(monitor).map(|work| (work.left, work.top));
    let (left, top) = corner.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
    let hwnd = unsafe {
        CreateWindowExW(
            style,
            class,
            &HSTRING::from(title),
            STYLE,
            left,
            top,
            WIDTH,
            400,
            owner.unwrap_or_default(),
            None,
            HINSTANCE::default(),
            None,
        )
    }?;
    let window = crate::ui::OwnedWindow(hwnd);
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_mut(state) as isize) };
    Ok(window)
}

/// Creates the window for `state`, complete but hidden.
fn create_window(state: &mut State) -> Result<crate::ui::OwnedWindow> {
    register(CLASS, Some(wnd_proc))?;
    let owner = state.owner;
    let monitor = target_monitor(owner);
    // A taskbar button even when owned by the Settings window.
    let style = WS_EX_APPWINDOW;
    let window = create_hidden(CLASS, "isolmaSS Cloudflare", style, owner, monitor, state)?;
    let hwnd = window.0;
    state.surface.create_controls(hwnd, fixed_text)?;
    let address = state.settings.cloud_url.as_deref().unwrap_or_default();
    set_text(hwnd, ID_ADDRESS, address.trim_start_matches("https://"));
    if let Ok(Some(password)) = cloudflare_setup::stored_password() {
        set_text(hwnd, ID_PASSWORD, &password);
    }
    send(hwnd, ID_PASSWORD, EM_SETMODIFY, 0);
    for field in limit_fields().filter_map(|id| control(hwnd, id)) {
        // Until there is something to change.
        let _ = unsafe { EnableWindow(field, false) };
    }
    show_numbers(hwnd, state);
    let dpi = state.surface.dpi;
    lay_out(hwnd, state, dpi, centered(owner, monitor));
    Ok(window)
}

fn show_impl(current: &Settings, owner: Option<HWND>, opener: Opener) -> Result<Option<Settings>> {
    let mut state = Box::new(State::new(current, owner, opener));
    let window = create_window(&mut state)?;
    let hwnd = window.0;
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let _owner = owner.map(OwnerGuard::new);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    crate::ui::bring_to_front(hwnd);
    focus_on(hwnd, state.entry());
    // Load current statistics, limits and images right away.
    refresh(hwnd, &mut state);
    crate::ui::window_loop(hwnd, crate::ui::WindowKind::CloudSettings)?;
    Ok(state.saved.then(|| state.settings.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::LanguagePreference;
    use crate::settings::test_env::{Sandbox, lock};
    use crate::theme::tests::ForcedTheme;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_END, VK_ESCAPE, VK_NEXT, VK_RETURN,
    };

    const ORIGIN: &str = "https://isolmass-share-abc.example.workers.dev";
    const PASSWORD: &str = "correct horse battery";

    thread_local! {
        /// The titles of the questions that were asked.
        static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn say_no(_: HWND, title: &str, _: &str, _: &str, _: bool) -> bool {
        ASKED.with_borrow_mut(|asked| asked.push(title.to_owned()));
        false
    }

    fn say_yes(hwnd: HWND, title: &str, text: &str, button: &str, destroys: bool) -> bool {
        !say_no(hwnd, title, text, button, destroys)
    }

    /// The window as the user sees it, but hidden and over files of its own. No test may press what
    /// signs in or goes on after that: only without keys does a request end before the network.
    struct Open {
        window: crate::ui::OwnedWindow,
        state: Box<State>,
        _theme: ForcedTheme,
        sandbox: Sandbox,
    }

    impl Open {
        fn new(origin: Option<&str>, language: LanguagePreference) -> Self {
            Self::over(origin, language, || {})
        }

        /// Opens the window over the files that `prepare` writes.
        fn over(
            origin: Option<&str>,
            language: LanguagePreference,
            prepare: impl FnOnce(),
        ) -> Self {
            let sandbox = Sandbox::new("cloud_window");
            prepare();
            let settings = Settings {
                cloud_url: origin.map(str::to_owned),
                language,
                ..Settings::default()
            };
            let theme = ForcedTheme::new(settings.theme_preference);
            let mut state = Box::new(State::new(&settings, None, Opener::Settings));
            state.confirm = say_no;
            ASKED.take();
            let window = create_window(&mut state).expect("the window");
            focus_on(window.0, state.entry());
            Self {
                window,
                state,
                _theme: theme,
                sandbox,
            }
        }

        /// The page once it has loaded the numbers and this many images.
        fn loaded(images: usize) -> Self {
            let mut open = Self::new(Some(ORIGIN), LanguagePreference::English);
            open.finish(refreshed(stats(images), images));
            open
        }

        fn has_thread(&self) -> bool {
            Arc::strong_count(&self.state.response) > 1
        }

        /// Hands the window this result in place of that of its task.
        fn finish(&mut self, completion: Completion) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while self.has_thread() {
                assert!(Instant::now() < deadline, "the task does not end");
                std::thread::sleep(Duration::from_millis(1));
            }
            *self.state.response.lock().expect("a free lock") = Some(completion);
            self.send(WM_CLOUD_RESULT, 0);
        }

        fn send(&self, msg: u32, wparam: usize) -> isize {
            unsafe { SendMessageW(self.window.0, msg, WPARAM(wparam), LPARAM(0)) }.0
        }

        fn press(&self, id: i32) {
            self.send(WM_COMMAND, id as usize);
        }

        /// Types `text` into a field in place of what is there.
        fn type_text(&self, id: i32, text: &str) {
            const BACKSPACE: u16 = 8;
            select_field(self.window.0, id);
            let keys: Vec<u16> = if text.is_empty() {
                vec![BACKSPACE]
            } else {
                text.encode_utf16().collect()
            };
            for key in keys {
                send(self.window.0, id, WM_CHAR, key.into());
            }
            self.handle_edits();
        }

        fn handle_edits(&self) {
            self.handle_posted(WM_EDITED);
        }

        /// Hands the window the messages of this kind that were posted to it.
        fn handle_posted(&self, kind: u32) {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, self.window.0, kind, kind, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
        }

        fn select(&self, list: i32, item: usize) {
            send(self.window.0, list, LB_SETCURSEL, item);
            let event = list as usize | (LBN_SELCHANGE as usize) << 16;
            self.send(WM_COMMAND, event);
        }

        fn text(&self, id: i32) -> String {
            control(self.window.0, id)
                .map(current_text)
                .expect("the control exists")
        }

        fn shows(&self, id: i32) -> bool {
            let child = control(self.window.0, id).expect("the control exists");
            let style = unsafe { GetWindowLongW(child, GWL_STYLE) } as u32;
            style & WS_VISIBLE.0 != 0
        }

        fn shown(&self) -> Vec<i32> {
            let ids = ALL_CONTROLS.iter().copied();
            ids.filter(|&id| self.shows(id)).collect()
        }

        fn rests(&self, id: i32) -> bool {
            is_resting(self.window.0, &self.state, id)
        }

        fn assert_nothing_is_cut(&self) {
            assert_nothing_is_cut(self.window.0, &self.state.surface);
        }

        fn is_error(&self, id: i32) -> bool {
            self.state.surface.critical.contains(&id)
        }

        fn place(&self) -> RECT {
            let mut place = RECT::default();
            unsafe { GetWindowRect(self.window.0, &mut place) }.expect("the window has a place");
            place
        }

        fn is_open(&self) -> bool {
            unsafe { IsWindow(self.window.0) }.as_bool()
        }

        fn wait_in_the_browser(&mut self, purpose: Purpose) {
            self.state.purpose = purpose;
            let text = purpose.text().to_owned();
            let state = &mut self.state;
            begin(self.window.0, state, Task::SignIn, text, |cancel| {
                while !cancel.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Completion::Authorization(Err("The sign-in was cancelled.".to_owned()))
            });
        }

        fn choose_worker(&mut self, version: u64) {
            let choice = WorkerChoice {
                authorization: authorization(1),
                account: account(1),
                workers: vec![ExistingWorker {
                    name: "isolmass-share-abc".to_owned(),
                    changed: "2026-11-05T10:00:00Z".to_owned(),
                    version: Some(version),
                }],
                note: model::reconnect_note(false),
            };
            choose_worker(self.window.0, &mut self.state, choice);
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // The thread must not outlive the files of the test.
            self.state.cancel.store(true, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(10);
            while self.has_thread() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    fn focused() -> i32 {
        unsafe { GetDlgCtrlID(GetFocus()) }
    }

    fn account(number: usize) -> Account {
        Account {
            id: format!("{number:032}"),
            name: format!("Account {number}"),
        }
    }

    fn authorization(accounts: usize) -> Authorization {
        Authorization {
            access_token: cloudflare_oauth::AccessToken::invalid(),
            accounts: (1..=accounts).map(account).collect(),
        }
    }

    fn stats(images: usize) -> Value {
        json!({
            "worker_version": cloudflare_oauth::WORKER_VERSION,
            "daily": {"uploads": 2, "views": 14},
            "monthly": {"uploads": 9, "views": 48},
            "images": {"active": images, "stored_bytes": 2_460_000},
            "settings": {
                "max_active": 50, "retention_days": 30, "daily_upload_limit": 20,
                "daily_view_limit": 1000, "max_storage_bytes": 524_288_000,
                "max_image_bytes": 10_485_760, "warning_percent": 90, "limit_action": "warn",
            },
        })
    }

    fn image_id(number: usize) -> String {
        format!("{number:032}")
    }

    /// The page of the list with these images.
    fn page(numbers: std::ops::Range<usize>) -> Value {
        let record = |number| {
            json!({
                "id": image_id(number), "url": format!("{ORIGIN}/i/{}", image_id(number)),
                "created_at": 1_800_000_000, "size_bytes": 219_136, "views": 3,
                "password_protected": 1, "expires_at": 1_802_592_000,
            })
        };
        let next = numbers.end;
        let records: Vec<Value> = numbers.map(record).collect();
        json!({"images": records, "next_offset": next})
    }

    /// What a refresh brings: the `stats` and the first `listed` images.
    fn refreshed(stats: Value, listed: usize) -> Completion {
        Completion::Refresh(Ok((stats, page(0..listed))))
    }

    fn failure(unpaired: bool) -> AdminFailure {
        AdminFailure {
            message: "The Worker did not answer.".to_owned(),
            unpaired,
        }
    }

    fn credentials() -> CloudCredentials {
        CloudCredentials {
            origin: ORIGIN.to_owned(),
            upload_token: "u".repeat(43),
            admin_token: "a".repeat(43),
            share_password: Some(PASSWORD.to_owned()),
            account_id: None,
            worker_name: None,
        }
    }

    #[test]
    fn the_window_has_the_listed_controls_in_their_order() {
        let open = Open::loaded(0);
        let first = unsafe { GetWindow(open.window.0, GW_CHILD) }.ok();
        let children = std::iter::successors(first, |child| {
            unsafe { GetWindow(*child, GW_HWNDNEXT) }.ok()
        });
        let ids: Vec<i32> = children
            .map(|child| unsafe { GetDlgCtrlID(child) })
            .collect();
        assert_eq!(ids, ALL_CONTROLS);
    }

    #[test]
    fn every_step_of_the_setup_has_its_own_view_in_a_window_of_one_size() {
        let mut open = Open::new(None, LanguagePreference::English);
        let hwnd = open.window.0;
        let place = open.place();
        let consent = [&[ID_TITLE, ID_TEXT][..], &GUIDES, &[ID_CONNECT]].concat();
        assert_eq!(open.shown(), consent);
        assert_eq!(focused(), ID_CONNECT);

        open.wait_in_the_browser(Purpose::Setup);
        let busy = [&[ID_TITLE, ID_TEXT][..], &GUIDES, &[ID_PROGRESS, ID_CANCEL]].concat();
        assert_eq!(open.shown(), busy);
        assert_eq!(focused(), ID_CANCEL);
        assert_eq!(open.place(), place);

        open.press(ID_CANCEL);
        assert!(open.rests(ID_CANCEL), "it was pressed");
        open.finish(Completion::Authorization(Ok(authorization(2))));
        assert_eq!(open.shown(), consent, "whatever came of it");
        assert_eq!(focused(), ID_CONNECT);

        let message = "Nothing works. ".repeat(12);
        fail(hwnd, &mut open.state, ID_ALERT, "Cloudflare", &message);
        assert!(open.shows(ID_ALERT) && open.shows(ID_CONNECT));
        assert_eq!(open.place(), place);

        choose_account(hwnd, &mut open.state, authorization(2));
        let expected = [ID_TITLE, ID_TEXT, ID_CHOICE, ID_INSTALL];
        assert_eq!(open.shown(), expected);
        assert_eq!(focused(), ID_CHOICE);
        assert_eq!(open.place(), place);

        open.choose_worker(cloudflare_oauth::WORKER_VERSION);
        let expected = [ID_TITLE, ID_TEXT, ID_CHOICE, ID_NOTE, ID_RECONNECT];
        assert_eq!(open.shown(), expected);
        assert_eq!(open.place(), place);

        let state = &mut open.state;
        let text = "Installing…".to_owned();
        begin(hwnd, state, Task::Change, text, |_| {
            Completion::Install(Ok(None))
        });
        assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_PROGRESS]);
        assert_eq!(open.place(), place);
        open.finish(Completion::Install(Err("It did not work.".to_owned())));
        assert_eq!(open.text(ID_ALERT), "It did not work.");

        show_done(hwnd, &mut open.state, "Ready", "Done.".to_owned());
        assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_DONE]);
        assert_eq!(focused(), ID_DONE);
        assert_eq!(open.place(), place);
        open.press(ID_DONE);
        assert!(!open.is_open());
    }

    #[test]
    fn the_last_item_of_the_workers_is_a_new_one() {
        let mut open = Open::new(None, LanguagePreference::English);
        open.choose_worker(cloudflare_oauth::WORKER_VERSION);
        for _ in 0..2 {
            assert_eq!(open.text(ID_RECONNECT), "Reconnect to this Worker");
            assert!(open.shows(ID_NOTE), "what a reconnection means");
            open.select(ID_CHOICE, 1);
            assert_eq!(open.text(ID_RECONNECT), "Create a new Worker");
            assert!(!open.shows(ID_NOTE));
            open.select(ID_CHOICE, 0);
        }
    }

    #[test]
    fn a_newer_worker_is_replaced_only_after_a_yes() {
        let mut open = Open::new(None, LanguagePreference::English);
        open.choose_worker(cloudflare_oauth::WORKER_VERSION + 1);
        open.press(ID_RECONNECT);
        assert_eq!(ASKED.take(), ["Replace the Worker's code?"]);
        assert!(open.state.task.is_none());
        assert!(open.shows(ID_CHOICE), "the choice stays");
        assert!(open.state.choice.is_some());
    }

    #[test]
    fn the_page_shows_what_the_state_of_the_connection_calls_for() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        let place = open.place();
        let groups = [ID_HEAD_LIMITS, ID_PASSWORD, ID_FORGET, ID_DELETE_WORKER];
        let shown = |open: &Open| groups.map(|id| open.shows(id));
        assert_eq!(shown(&open), [true; 4]);
        assert_eq!(open.text(ID_STORED), "Loading…");
        assert_eq!(open.text(ID_ADDRESS), ORIGIN.trim_start_matches("https://"));
        assert_eq!(focused(), ID_SHOW_IMAGES);
        let height = scroll::content_bottom(open.window.0);

        open.finish(refreshed(stats(6), 6));
        assert_eq!(open.text(ID_STORED), "6 images · 2.5 MB");
        assert_eq!(open.text(ID_LIMIT_FIRST + 4), "524.3");
        assert_eq!(open.state.button(), None);
        assert_eq!(focused(), ID_SHOW_IMAGES);
        let after = scroll::content_bottom(open.window.0);
        assert_eq!(after, height, "nothing moves when the numbers arrive");

        let mut near = stats(6);
        near["worker_version"] = json!(1);
        near["warning"] = json!({"uploads": true});
        open.finish(refreshed(near, 6));
        assert!(open.shows(ID_ALERT) && open.shows(ID_NOTE) && open.shows(ID_UPDATE_WORKER));
        assert_eq!(open.text(ID_TITLE), "Connected");
        assert!(open.is_error(ID_USAGE_FIRST + 2), "the uploads of today");
        assert!(!open.is_error(ID_USAGE_FIRST + 3));
        assert_eq!(focused(), ID_SHOW_IMAGES, "it is not taken from the user");
        assert_eq!(open.place(), place);

        open.finish(Completion::Refresh(Err(failure(false))));
        assert_eq!(open.text(ID_ALERT), "The Worker did not answer.");
        assert!(open.shows(ID_RETRY) && !open.shows(ID_UPDATE_WORKER));
        assert_eq!(shown(&open), [true; 4], "the numbers from before stay");

        open.finish(Completion::Refresh(Err(failure(true))));
        assert!(open.shows(ID_REPAIR) && !open.shows(ID_RETRY));
        assert_eq!(shown(&open), [false, false, true, true]);
        assert_eq!(focused(), ID_REPAIR);
        assert_eq!(open.place(), place);
    }

    #[test]
    fn the_focus_goes_on_when_its_button_is_gone() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(Completion::Refresh(Err(failure(false))));
        assert!(!open.shows(ID_HEAD_LIMITS), "there are no numbers yet");
        assert_eq!(focused(), ID_RETRY);
        open.press(ID_RETRY);
        assert!(!open.shows(ID_RETRY));
        assert_eq!(focused(), ID_SHOW_IMAGES);
        open.finish(refreshed(stats(1), 1));
        assert_eq!(open.text(ID_MONTH), "9 uploads · 48 views");
        assert_eq!(focused(), ID_SHOW_IMAGES);
    }

    #[test]
    fn cancelling_goes_back_to_the_page_and_reports_nothing() {
        let mut open = Open::loaded(1);
        open.wait_in_the_browser(Purpose::Update);
        assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_PROGRESS, ID_CANCEL]);
        // What Esc comes as.
        open.press(IDCANCEL.0);
        assert!(open.is_open());
        open.finish(Completion::Authorization(Err("Cancelled.".to_owned())));
        assert_eq!(open.state.view, View::Page);
        assert!(!open.shows(ID_ALERT));
    }

    #[test]
    fn the_save_buttons_rest_until_there_is_something_to_save() {
        let prepare = || cloudflare_setup::save_credentials(&credentials()).expect("the keys");
        let mut open = Open::over(Some(ORIGIN), LanguagePreference::English, prepare);
        open.finish(refreshed(stats(6), 6));
        open.handle_edits();
        assert!(open.rests(ID_SAVE_LIMITS) && open.rests(ID_SAVE_PASSWORD));
        assert_eq!(open.text(ID_PASSWORD), PASSWORD);

        open.type_text(ID_LIMIT_FIRST, "5");
        assert!(!open.rests(ID_SAVE_LIMITS));
        open.type_text(ID_LIMIT_FIRST, "50");
        assert!(open.rests(ID_SAVE_LIMITS), "it is as before");

        let usual = open.text(ID_PASSWORD_NOTE);
        open.type_text(ID_PASSWORD, "short");
        assert!(!open.rests(ID_SAVE_PASSWORD));
        open.press(ID_SAVE_PASSWORD);
        assert!(open.is_error(ID_PASSWORD_NOTE));
        assert!(open.text(ID_PASSWORD_NOTE).contains("at least 12"));
        assert_eq!(focused(), ID_PASSWORD);
        let stored = || cloudflare_setup::stored_password().expect("the key file");
        assert_eq!(stored().as_deref(), Some(PASSWORD));

        open.type_text(ID_PASSWORD, "");
        assert_eq!(open.text(ID_PASSWORD_NOTE), usual);
        assert!(!open.is_error(ID_PASSWORD_NOTE));
        open.press(ID_SAVE_PASSWORD);
        assert_eq!(stored(), None);
        let note = open.text(ID_PASSWORD_NOTE);
        assert_eq!(note, "New uploads have no password now.");
        assert!(open.rests(ID_SAVE_PASSWORD));

        open.type_text(ID_PASSWORD, PASSWORD);
        open.press(ID_SAVE_PASSWORD);
        assert_eq!(stored().as_deref(), Some(PASSWORD));
        assert!(open.text(ID_PASSWORD_NOTE).contains("stored protected"));
    }

    #[test]
    fn a_refresh_keeps_a_number_that_is_not_saved_yet() {
        let mut open = Open::loaded(6);
        open.type_text(ID_LIMIT_FIRST, "5");
        let mut changed = stats(6);
        changed["settings"]["max_active"] = json!(70);
        changed["settings"]["daily_upload_limit"] = json!(25);
        open.finish(refreshed(changed, 6));
        assert_eq!(open.text(ID_LIMIT_FIRST), "5");
        assert_eq!(open.text(ID_LIMIT_FIRST + 2), "25");
        assert!(!open.rests(ID_SAVE_LIMITS));
    }

    #[test]
    fn a_limit_out_of_range_is_named_beside_the_button_and_selected() {
        let open = Open::loaded(6);
        open.type_text(ID_LIMIT_FIRST + 1, "0");
        open.press(ID_SAVE_LIMITS);
        assert!(open.is_error(ID_LIMITS_STATUS));
        assert!(open.text(ID_LIMITS_STATUS).contains("Retention (days)"));
        assert_eq!(focused(), ID_LIMIT_FIRST + 1);
        assert!(open.state.task.is_none(), "nothing is sent");
        // The stored value as well as any other one.
        for text in ["30", "7"] {
            open.type_text(ID_LIMIT_FIRST + 1, text);
            assert_eq!(open.text(ID_LIMITS_STATUS), "", "it is not wrong any more");
            assert!(!open.is_error(ID_LIMITS_STATUS));
            open.type_text(ID_LIMIT_FIRST + 1, "0");
            open.press(ID_SAVE_LIMITS);
            assert!(open.is_error(ID_LIMITS_STATUS));
        }
    }

    #[test]
    fn a_number_that_the_window_writes_itself_ends_no_message() {
        let mut open = Open::loaded(6);
        open.type_text(ID_LIMIT_FIRST, "070");
        open.press(ID_SAVE_LIMITS);
        let sent = model::read_limits(&limit_texts(open.window.0), &open.state.limits);
        open.finish(Completion::Limits(Ok(sent.expect("valid limits"))));
        let mut saved = stats(6);
        saved["settings"]["max_active"] = json!(70);
        open.finish(refreshed(saved, 6));
        open.handle_edits();
        assert_eq!(open.text(ID_LIMIT_FIRST), "70");
        assert_eq!(open.text(ID_LIMITS_STATUS), "Saved.");
    }

    #[test]
    fn limits_that_delete_images_are_saved_only_after_a_yes() {
        let mut open = Open::loaded(6);
        open.type_text(ID_LIMIT_FIRST, "5");
        open.press(ID_SAVE_LIMITS);
        assert_eq!(ASKED.take(), ["Delete older images?"]);
        assert!(open.state.task.is_none());

        open.state.confirm = say_yes;
        open.press(ID_SAVE_LIMITS);
        assert_eq!(open.text(ID_LIMITS_STATUS), "Saving limits…");
        assert!(open.rests(ID_SAVE_LIMITS));
        let sent = model::read_limits(&limit_texts(open.window.0), &open.state.limits);
        open.finish(Completion::Limits(Ok(sent.expect("valid limits"))));
        assert_eq!(open.text(ID_LIMITS_STATUS), "Saved.");
        assert_eq!(open.state.limits["max_active"], 5);
        assert_eq!(open.state.limits["limit_action"], "warn", "nothing else");
        assert_eq!(open.text(ID_MONTH), "Loading…", "the numbers after that");
    }

    #[test]
    fn a_lost_key_ends_what_was_said_about_saving() {
        let mut open = Open::loaded(6);
        open.type_text(ID_LIMIT_FIRST, "70");
        open.press(ID_SAVE_LIMITS);
        assert_eq!(open.text(ID_LIMITS_STATUS), "Saving limits…");
        open.finish(Completion::Limits(Err(failure(true))));
        assert!(open.shows(ID_REPAIR));
        assert_eq!(open.text(ID_LIMITS_STATUS), "");
    }

    #[test]
    fn the_switch_follows_the_worker() {
        let mut open = Open::loaded(6);
        let is_on = |open: &Open| is_checked(open.window.0);
        // Windows flips the switch before it reports the click.
        let click = |open: &Open| {
            set_checked(open.window.0, !is_on(open));
            open.press(ID_STOP_AT_LIMIT);
        };
        open.type_text(ID_LIMIT_FIRST, "5");
        click(&open);
        assert!(is_on(&open));
        click(&open);
        assert!(is_on(&open), "it rests while the Worker has not answered");
        open.finish(Completion::LimitAction(Err(failure(false))));
        assert!(!is_on(&open), "it goes back");
        assert!(open.is_error(ID_LIMITS_STATUS));
        assert_eq!(open.text(ID_LIMIT_FIRST), "5");

        click(&open);
        assert_eq!(open.text(ID_LIMITS_STATUS), "", "the error is over");
        open.finish(Completion::LimitAction(Ok("block_upload")));
        assert!(is_on(&open));
        assert_eq!(open.text(ID_LIMIT_FIRST), "5");
        assert!(open.state.task.is_none(), "there is nothing to load");

        // A request that cannot start changes nothing.
        open.state.task = Some(Task::Load);
        set_checked(open.window.0, false);
        save_limit_action(open.window.0, &mut open.state);
        assert!(is_on(&open));
    }

    #[test]
    fn nothing_is_deleted_or_disconnected_without_a_yes() {
        let mut open = Open::loaded(2);
        for (id, title) in [
            (ID_DELETE, "Delete image"),
            (ID_FORGET, "Disconnect"),
            (ID_DELETE_WORKER, "Delete Worker"),
            (ID_REPAIR, "Repair connection"),
        ] {
            open.press(id);
            assert_eq!(ASKED.take(), [title]);
            assert!(open.state.task.is_none(), "{title}");
            assert!(open.is_open(), "{title}");
        }
        assert_eq!(open.state.settings.cloud_url.as_deref(), Some(ORIGIN));

        open.state.confirm = say_yes;
        open.press(ID_DELETE);
        assert_eq!(ASKED.take(), ["Delete image"]);
        assert!(open.state.task.is_some());
        open.press(ID_DELETE);
        assert!(ASKED.take().is_empty(), "one after the other");
    }

    #[test]
    fn the_image_that_a_deletion_is_about_shows_beside_the_question() {
        fn say_what_shows(hwnd: HWND, _: &str, _: &str, _: &str, _: bool) -> bool {
            let shows = control(hwnd, ID_IMAGES).is_some_and(list::keeps_selection);
            ASKED.with_borrow_mut(|asked| asked.push(format!("in sight: {shows}")));
            false
        }
        let mut open = Open::loaded(60);
        open.state.confirm = say_what_shows;
        open.press(ID_SHOW_IMAGES);
        let hwnd = open.window.0;
        send(hwnd, ID_IMAGES, WM_VSCROLL, SB_BOTTOM.0 as usize);
        assert!(!control(hwnd, ID_IMAGES).is_some_and(list::keeps_selection));
        open.press(ID_DELETE);
        assert_eq!(ASKED.take(), ["in sight: true"]);
        assert_eq!(selected_item(hwnd, ID_IMAGES), Some(0));
    }

    #[test]
    fn an_image_selected_during_a_deletion_stays_selected() {
        for (deleted, selected) in [(0, 2), (2, 0)] {
            let mut open = Open::loaded(3);
            open.state.confirm = say_yes;
            open.press(ID_SHOW_IMAGES);
            open.select(ID_IMAGES, deleted);
            open.press(ID_DELETE);
            open.select(ID_IMAGES, selected);
            let answer = Ok((image_id(deleted), Some(stats(2))));
            open.finish(Completion::Delete(answer));
            let image = selected_image(open.window.0, &open.state).expect("a selected image");
            assert_eq!(image.id, image_id(selected));
        }
    }

    #[test]
    fn a_deleted_image_leaves_its_neighbour_selected_and_an_empty_list_says_so() {
        let mut open = Open::loaded(2);
        open.press(ID_SHOW_IMAGES);
        assert_eq!(focused(), ID_IMAGES);
        assert_eq!(open.text(ID_STATUS), "2 images");
        open.select(ID_IMAGES, 1);
        let deleted = |number, left| Completion::Delete(Ok((image_id(number), Some(stats(left)))));
        open.finish(deleted(1, 1));
        assert_eq!(open.text(ID_STATUS), "Image deleted.");
        assert_eq!(selected_item(open.window.0, ID_IMAGES), Some(0));
        open.finish(Completion::Delete(Err(failure(false))));
        assert!(open.is_error(ID_STATUS));

        open.finish(deleted(0, 0));
        assert!(!open.is_error(ID_STATUS));
        let expected = [ID_IMAGES_LABEL, ID_IMAGES_EMPTY, ID_STATUS, ID_BACK];
        assert_eq!(open.shown(), expected);
        assert_eq!(focused(), ID_BACK);
        open.press(ID_BACK);
        assert_eq!(open.text(ID_STORED), "No images yet");
    }

    #[test]
    fn esc_goes_back_from_the_images_and_closes_the_page() {
        let open = Open::loaded(2);
        open.press(ID_SHOW_IMAGES);
        open.press(IDCANCEL.0);
        assert_eq!(open.state.view, View::Page);
        assert_eq!(focused(), ID_SHOW_IMAGES);
        open.press(IDCANCEL.0);
        assert!(!open.is_open());
    }

    #[test]
    fn enter_and_esc_act_once_while_they_are_held_down() {
        let open = Open::loaded(2);
        let hwnd = open.window.0;
        // Returns whether the key gets no further than the message loop.
        let press = |key: VIRTUAL_KEY, held: bool| {
            let message = MSG {
                hwnd: unsafe { GetFocus() },
                message: WM_KEYDOWN,
                wParam: WPARAM(key.0.into()),
                lParam: LPARAM(if held { 1 << 30 } else { 0 }),
                ..Default::default()
            };
            crate::ui::dialog_key(hwnd, crate::ui::WindowKind::CloudSettings, &message)
                .expect("the key is handled")
        };
        focus_on(hwnd, Some(ID_SHOW_IMAGES));
        assert!(press(VK_RETURN, false));
        assert_eq!(focused(), ID_IMAGES);
        assert!(press(VK_RETURN, true), "it opened the list, not an image");
        assert!(!press(VK_RETURN, false), "a new press opens the image");
        assert!(!press(VK_DOWN, true), "other keys repeat");

        for held in [false, true, true] {
            assert!(press(VK_ESCAPE, held));
            open.handle_posted(WM_COMMAND);
        }
        assert!(open.is_open());
        assert_eq!(open.state.view, View::Page);
    }

    #[test]
    fn enter_presses_the_button_of_what_has_the_focus() {
        let mut open = Open::loaded(2);
        let button = |open: &Open| open.send(DM_GETDEFID, 0) & 0xffff;
        for (id, expected) in [
            (ID_LIMIT_FIRST + 3, ID_SAVE_LIMITS),
            (ID_PASSWORD, ID_SAVE_PASSWORD),
        ] {
            focus_on(open.window.0, Some(id));
            assert_eq!(button(&open), expected as isize);
        }
        open.press(ID_SHOW_IMAGES);
        assert_eq!(button(&open), ID_OPEN_IMAGE as isize);
        open.choose_worker(1);
        assert_eq!(button(&open), ID_RECONNECT as isize);
    }

    #[test]
    fn a_window_that_is_closed_waits_for_a_change_and_stays_when_that_fails() {
        for fails in [true, false] {
            let mut open = Open::loaded(2);
            let hwnd = open.window.0;
            start(hwnd, &mut open.state, Task::Change, ID_ALERT, |_| {
                Completion::Limits(Ok(Map::new()))
            });
            open.send(WM_CLOSE, 0);
            assert!(open.is_open());
            assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_PROGRESS]);
            open.finish(Completion::Limits(if fails {
                Err(failure(false))
            } else {
                Ok(Map::new())
            }));
            assert_eq!(open.is_open(), fails);
            if fails {
                assert_eq!(open.state.view, View::Page);
                assert!(open.is_error(ID_LIMITS_STATUS));
                assert!(open.text(ID_LIMITS_STATUS).contains("did not answer"));
            }
        }
    }

    #[test]
    fn a_window_closed_during_a_repair_goes_after_its_reminder() {
        for closes in [true, false] {
            // Without a key file, nobody knows whether there was a password.
            let mut open = Open::loaded(2);
            let hwnd = open.window.0;
            let state = &mut open.state;
            state.purpose = Purpose::Repair;
            let text = "Reconnecting…".to_owned();
            begin(hwnd, state, Task::Change, text, |_| {
                Completion::Repair(Ok(None))
            });
            if closes {
                open.send(WM_CLOSE, 0);
            }
            // One that does not answer yet is asked nothing over the network.
            let installed = Installed {
                credentials: credentials(),
                ready: false,
                created: false,
            };
            open.finish(Completion::Repair(Ok(Some(installed))));
            assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_DONE]);
            assert!(open.text(ID_TEXT).contains("have no password"));
            open.press(ID_DONE);
            assert_eq!(open.is_open(), !closes);
            if !closes {
                assert!(open.shows(ID_RETRY), "the page follows");
            }
        }
    }

    #[test]
    fn an_answer_ends_what_was_said_about_a_worker_that_gave_none() {
        let mut open = Open::loaded(2);
        for answer in [
            Completion::LimitAction(Ok("warn")),
            Completion::Page(Ok(page(2..2))),
            Completion::Delete(Ok((image_id(0), None))),
        ] {
            open.finish(Completion::Refresh(Err(failure(false))));
            assert_eq!(open.text(ID_TITLE), "Could not reach the Worker");
            open.finish(answer);
            assert_eq!(open.text(ID_TITLE), "Connected");
            assert!(!open.shows(ID_ALERT) && !open.shows(ID_RETRY));
        }
    }

    #[test]
    fn a_deleted_worker_leaves_only_its_connection_to_remove() {
        // The deletion takes back the last link, which other tests set.
        let _last_link = lock(&crate::upload::tests::LAST_LINK_LOCK);
        let mut open = Open::loaded(2);
        let blocked = open.sandbox.settings_file();
        std::fs::create_dir_all(&blocked).expect("a folder in the place of the settings");
        open.state.purpose = Purpose::DeleteWorker;
        open.finish(Completion::WorkerDeleted(Ok(true)));
        let left = [
            ID_TITLE,
            ID_ADDRESS,
            ID_ALERT,
            ID_HEAD_CONNECTION,
            ID_LABEL_FORGET,
            ID_FORGET,
        ];
        for _ in 0..2 {
            assert_eq!(open.shown(), left);
            assert_eq!(open.text(ID_TITLE), "Worker deleted");
            assert!(open.text(ID_ALERT).contains("Press Disconnect"));
            assert_eq!(focused(), ID_FORGET);
            open.press(ID_FORGET);
            assert!(ASKED.take().is_empty(), "the user has said yes already");
        }

        std::fs::remove_dir(&blocked).expect("the settings can be written again");
        open.press(ID_FORGET);
        assert_eq!(open.shown(), [ID_TITLE, ID_TEXT, ID_DONE]);
        assert_eq!(open.state.settings.cloud_url, None);
        open.press(ID_DONE);
        assert!(!open.is_open());
    }

    #[test]
    fn going_back_to_the_first_control_shows_the_title_again() {
        let open = Open::loaded(6);
        let hwnd = open.window.0;
        focus_on(hwnd, Some(ID_PASSWORD));
        let password = scroll::follow_focus(hwnd, HWND::default());
        assert!(scroll::offset(hwnd) > 0);
        focus_on(hwnd, Some(ID_SHOW_IMAGES));
        scroll::follow_focus(hwnd, password);
        assert_eq!(scroll::offset(hwnd), 0);
    }

    #[test]
    fn a_list_opens_at_its_first_item_and_ends_with_a_whole_one() {
        let mut open = Open::loaded(60);
        open.press(ID_SHOW_IMAGES);
        let check = |open: &Open, id: i32| {
            let hwnd = open.window.0;
            assert_eq!(selected_item(hwnd, id), Some(0));
            assert_eq!(send(hwnd, id, LB_GETTOPINDEX, 0), 0);
            let mut room = RECT::default();
            let list = control(hwnd, id).expect("the list exists");
            unsafe { GetClientRect(list, &mut room) }.expect("it has a place");
            let item = send(hwnd, id, LB_GETITEMHEIGHT, 0) as i32;
            assert!(room.bottom >= 2 * item, "{} pixels", room.bottom);
            assert_eq!(room.bottom % item, 0);
        };
        check(&open, ID_IMAGES);
        choose_account(open.window.0, &mut open.state, authorization(20));
        check(&open, ID_CHOICE);
    }

    #[test]
    fn a_list_ends_at_the_scroll_bar_of_the_page_or_at_the_edge_of_the_window() {
        let mut open = Open::loaded(60);
        open.press(ID_SHOW_IMAGES);
        let hwnd = open.window.0;
        let dpi = open.state.surface.dpi;
        let right = || {
            let mut place = RECT::default();
            let list = control(hwnd, ID_IMAGES).expect("the list exists");
            unsafe { GetWindowRect(list, &mut place) }.expect("it has a place");
            scale(list::LEFT, dpi) + place.right - place.left
        };
        let client = || {
            let mut client = RECT::default();
            unsafe { GetClientRect(hwnd, &mut client) }.expect("the window has a place");
            client
        };
        assert_eq!(right(), client().right);

        // Two items and what stands around them are 264 high; this work area has room for 200.
        let mut work = open.place();
        let frame = work.bottom - work.top - client().bottom;
        work.bottom = work.top + frame + scale(200, dpi);
        let place = scroll::Place::Centered { anchor: work, work };
        lay_out(hwnd, &mut open.state, dpi, place);
        assert!(scroll::content_bottom(hwnd) > client().bottom);
        assert_eq!(client().right, scale(WIDTH, dpi), "the bar takes its room");
        assert_eq!(right(), client().right);
    }

    #[test]
    fn the_next_images_come_when_the_list_nears_its_end() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(refreshed(stats(120), 50));
        open.press(ID_SHOW_IMAGES);
        assert_eq!(open.text(ID_STATUS), "50 of 120 images");
        open.select(ID_IMAGES, 2);
        assert!(open.state.task.is_none(), "the end is far");

        let hwnd = open.window.0;
        let scroll_to_end = || send(hwnd, ID_IMAGES, WM_VSCROLL, SB_BOTTOM.0 as usize);
        let place = || {
            let top = send(hwnd, ID_IMAGES, LB_GETTOPINDEX, 0);
            (top, selected_item(hwnd, ID_IMAGES))
        };
        scroll_to_end();
        assert_eq!(open.state.task, Some(Task::LoadMore));
        assert_eq!(open.text(ID_STATUS), "Loading…");
        assert!(!open.rests(ID_OPEN_IMAGE) && !open.rests(ID_COPY_IMAGE));
        assert!(open.rests(ID_DELETE));
        let before = place();
        open.finish(Completion::Page(Ok(page(50..100))));
        assert_eq!(open.text(ID_STATUS), "100 of 120 images");
        assert_eq!(send(hwnd, ID_IMAGES, LB_GETCOUNT, 0), 100);
        assert_eq!(place(), before, "nothing jumps");
        assert!(open.state.task.is_none(), "the end is far again");

        scroll_to_end();
        open.finish(Completion::Page(Err(failure(false))));
        let expected = "The Worker did not answer.\nScroll the list to try again.";
        assert_eq!(open.text(ID_STATUS), expected);
        assert!(open.is_error(ID_STATUS));
        assert!(open.state.task.is_none(), "it waits for the user");
        scroll_to_end();
        assert_eq!(open.text(ID_STATUS), "Loading…");
        assert!(!open.is_error(ID_STATUS));

        // On the page, nothing tells of it.
        open.press(ID_BACK);
        open.finish(Completion::Page(Err(failure(false))));
        assert_eq!(open.state.view, View::Page);
        assert!(!open.shows(ID_ALERT));

        open.press(ID_SHOW_IMAGES);
        assert_eq!(open.text(ID_STATUS), "100 of 120 images");
        scroll_to_end();
        open.finish(Completion::Page(Ok(page(100..120))));
        assert_eq!(open.text(ID_STATUS), "120 images");
        scroll_to_end();
        assert!(open.state.task.is_none(), "that was all");
    }

    #[test]
    fn the_keys_ask_again_for_the_next_images_at_the_last_one() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(refreshed(stats(120), 50));
        open.press(ID_SHOW_IMAGES);
        open.select(ID_IMAGES, 49);
        let hwnd = open.window.0;
        let press = |key: VIRTUAL_KEY| send(hwnd, ID_IMAGES, WM_KEYDOWN, key.0.into());
        for key in [VK_DOWN, VK_END, VK_NEXT] {
            open.finish(Completion::Page(Err(failure(false))));
            press(VK_DELETE);
            assert!(open.state.task.is_none(), "the deletion must not wait");
            press(key);
            assert_eq!(open.state.task, Some(Task::LoadMore), "{key:?}");
            assert_eq!(selected_item(hwnd, ID_IMAGES), Some(49));
        }
    }

    #[test]
    fn the_images_open_again_while_the_next_ones_load() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(refreshed(stats(120), 50));
        let hwnd = open.window.0;
        let leave_while_loading = |open: &Open| {
            open.press(ID_SHOW_IMAGES);
            send(hwnd, ID_IMAGES, WM_VSCROLL, SB_BOTTOM.0 as usize);
            open.press(ID_BACK);
            assert_eq!(open.state.task, Some(Task::LoadMore));
        };
        leave_while_loading(&open);
        assert!(open.rests(ID_REFRESH));
        open.press(ID_REFRESH);
        assert_eq!(open.state.task, Some(Task::LoadMore), "one at a time");
        assert_eq!(open.text(ID_MONTH), "9 uploads · 48 views");

        assert!(!open.rests(ID_SHOW_IMAGES));
        open.press(ID_SHOW_IMAGES);
        assert_eq!(open.state.view, View::Images);
        assert_eq!(open.text(ID_STATUS), "Loading…");
        assert_eq!(send(hwnd, ID_IMAGES, LB_GETCOUNT, 0), 50);
        open.finish(Completion::Page(Ok(page(50..100))));
        assert_eq!(open.text(ID_STATUS), "100 of 120 images");
        assert_eq!(send(hwnd, ID_IMAGES, LB_GETCOUNT, 0), 100);
        assert_eq!(send(hwnd, ID_IMAGES, LB_GETTOPINDEX, 0), 0);
        assert_eq!(selected_item(hwnd, ID_IMAGES), Some(0));
        assert!(open.state.task.is_none());

        // At the top, where the list opens, no scroll would try it again.
        leave_while_loading(&open);
        open.press(ID_SHOW_IMAGES);
        open.finish(Completion::Page(Err(failure(false))));
        assert_eq!(open.state.view, View::Images);
        assert_eq!(open.text(ID_STATUS), "100 of 120 images");
        assert!(!open.is_error(ID_STATUS));
        // At the end it is tried again, and there the error shows with the way to retry.
        for _ in 0..2 {
            send(hwnd, ID_IMAGES, WM_VSCROLL, SB_BOTTOM.0 as usize);
            assert_eq!(open.state.task, Some(Task::LoadMore));
            open.finish(Completion::Page(Err(failure(false))));
            assert!(open.is_error(ID_STATUS));
            assert!(open.text(ID_STATUS).contains("Scroll the list"));
        }

        // A refresh replaces the list, so nobody should be in it.
        open.press(ID_BACK);
        open.press(ID_REFRESH);
        assert_eq!(open.state.task, Some(Task::Load));
        assert!(open.rests(ID_SHOW_IMAGES));
    }

    #[test]
    fn a_page_without_new_images_is_not_asked_for_again_and_again() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(refreshed(stats(5), 1));
        open.press(ID_SHOW_IMAGES);
        let task = open.state.task;
        assert_eq!(task, Some(Task::LoadMore), "the list ends in sight");
        let mut same = page(0..1);
        same["next_offset"] = json!(2);
        open.finish(Completion::Page(Ok(same)));
        assert!(open.state.task.is_none());
        assert_eq!(open.text(ID_STATUS), "1 of 5 images");
    }

    #[test]
    fn a_deletion_brings_the_next_images_without_a_word_about_it() {
        let mut open = Open::new(Some(ORIGIN), LanguagePreference::English);
        open.finish(refreshed(stats(3), 1));
        open.press(ID_SHOW_IMAGES);
        open.finish(Completion::Page(Err(failure(false))));
        let deleted = Completion::Delete(Ok((image_id(0), Some(stats(2)))));
        open.finish(deleted);
        assert_eq!(open.text(ID_STATUS), "Image deleted.");
        assert_eq!(open.state.task, Some(Task::LoadMore));
        open.finish(Completion::Page(Ok(page(1..3))));
        assert_eq!(open.text(ID_STATUS), "Image deleted.");
        assert_eq!(selected_item(open.window.0, ID_IMAGES), Some(0));
        assert_eq!(open.state.images.len(), 2);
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

    /// Checks that all that shows in the window has the room for its text, between the margins and
    /// beside the other controls.
    pub(super) fn assert_nothing_is_cut(hwnd: HWND, surface: &Surface) {
        let dpi = surface.dpi;
        let shown = &surface.rows.controls;
        for (index, &(id, bounds)) in shown.iter().enumerate() {
            let text = shown_text(hwnd, id);
            let (x, y, across, down) = bounds;
            // A list has room at its edges, and an arrow around it.
            if !matches!(kind(id), Kind::List | Kind::Back) {
                let inside = x >= rows::EDGES.0 && x + across <= rows::EDGES.1;
                assert!(inside, "{id} “{text}” from {x}, {across} wide");
            }
            for &(other, (left, top, width, height)) in &shown[index + 1..] {
                let beside = x + across <= left || left + width <= x;
                let apart = beside || y + down <= top || top + height <= y;
                assert!(apart, "{id} “{text}” and {other}");
            }

            let mut room = RECT::default();
            let child = control(hwnd, id).expect("the control exists");
            unsafe { GetClientRect(child, &mut room) }.expect("the control has a place");
            let width = scale(surface.text_width(hwnd, &text), dpi);
            let ring = 2 * scale(form::PAD, dpi);
            let (needed, room) = match kind(id) {
                Kind::Text => (surface.measured(hwnd, id, &text, room.right), room.bottom),
                Kind::Main | Kind::Button => (width + 2 * scale(8, dpi), room.right - ring),
                Kind::Link => (width, room.right - ring),
                // The switch and the room before it.
                Kind::Switch => (width + scale(40 + 12, dpi), room.right - ring),
                _ => continue,
            };
            assert!(needed <= room, "{id} “{text}”: {needed} in {room}");
        }
    }

    #[test]
    fn no_text_is_cut_off_in_any_language() {
        for language in [LanguagePreference::English, LanguagePreference::Turkish] {
            let mut open = Open::new(None, language);
            let hwnd = open.window.0;
            open.assert_nothing_is_cut();
            open.wait_in_the_browser(Purpose::Setup);
            open.assert_nothing_is_cut();
            open.press(ID_CANCEL);
            open.finish(Completion::Authorization(Ok(authorization(1))));
            choose_account(hwnd, &mut open.state, authorization(2));
            open.assert_nothing_is_cut();
            open.choose_worker(1);
            open.assert_nothing_is_cut();
            open.select(ID_CHOICE, 1);
            open.assert_nothing_is_cut();
            let message = model::ready_message(SetupEnd {
                ready: false,
                uploads: true,
                created: true,
                unlisted: true,
                password_known: false,
            });
            show_done(hwnd, &mut open.state, "Ready", message);
            open.assert_nothing_is_cut();
            drop(open);

            let mut open = Open::new(Some(ORIGIN), language);
            open.assert_nothing_is_cut();
            let mut full = stats(5000);
            full["worker_version"] = json!(1);
            full["warning"] = json!({"uploads": true, "views": true, "storage": true});
            full["daily"] = json!({"uploads": 1000, "views": 20_000});
            full["monthly"] = json!({"uploads": 9999, "views": 99_999});
            full["images"]["stored_bytes"] = json!(800_000_000);
            open.finish(refreshed(full, 1));
            open.assert_nothing_is_cut();
            open.type_text(ID_LIMIT_FIRST, "0");
            open.press(ID_SAVE_LIMITS);
            open.type_text(ID_PASSWORD, "short");
            open.press(ID_SAVE_PASSWORD);
            assert!(open.is_error(ID_LIMITS_STATUS) && open.is_error(ID_PASSWORD_NOTE));
            open.assert_nothing_is_cut();
            open.press(ID_SHOW_IMAGES);
            open.finish(Completion::Page(Err(failure(false))));
            assert!(open.is_error(ID_STATUS));
            open.assert_nothing_is_cut();
            open.press(ID_BACK);
            open.finish(Completion::Refresh(Err(failure(true))));
            open.assert_nothing_is_cut();
            open.wait_in_the_browser(Purpose::Repair);
            open.assert_nothing_is_cut();
        }
    }
}
