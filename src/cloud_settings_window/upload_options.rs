//! The dialog for the password and the expiry of a single upload, in the style of the
//! Cloudflare window. Which expiries it offers and which passwords it takes is decided in
//! [`crate::upload::options`]; the password goes nowhere but into the returned options.
use super::*;
use crate::upload::options::{Offer, ShareOptions, read_password};
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETPASSWORDCHAR};

const CLASS: PCWSTR = w!("isolmaSS_UploadOptions");
/// The background thread has sent which expiries the Worker takes.
const WM_OFFER: u32 = WM_APP + 216;
const ID_UPLOAD: i32 = 1044;
const ID_SHOW_PASSWORD: i32 = 1045;
const ID_PASSWORD_NOTE: i32 = 1115;
const ID_EXPIRY_LABEL: i32 = 1116;
const ID_EXPIRY_NOTE: i32 = 1117;
const BUTTON_WIDTH: i32 = 100;
/// The Worker takes at most 128 UTF-8 bytes.
const MAX_PASSWORD_UNITS: usize = 128;
const MASK: char = '●';

struct Dialog {
    offer: Offer,
    answer: Option<Receiver<Offer>>,
    /// Set when the dialog closes, so that the background thread stops asking.
    cancel: Arc<AtomicBool>,
    chosen: Option<ShareOptions>,
    revealed: bool,
    /// Push button Enter presses; it is drawn with the accent fill.
    default_id: i32,
    dpi: u32,
    font: HFONT,
    brushes: Brushes,
}

impl Dialog {
    fn refresh_font(&mut self, hwnd: HWND) {
        let previous = std::mem::replace(
            &mut self.font,
            crate::theme::create_ui_font(self.dpi, crate::theme::FONT_BODY_PX, 400),
        );
        for id in 1000..1200 {
            if let Some(child) = control(hwnd, id) {
                unsafe {
                    SendMessageW(child, WM_SETFONT, WPARAM(self.font.0 as usize), LPARAM(1));
                }
            }
        }
        fit_inputs(hwnd, self.dpi);
        delete_font(previous);
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        delete_font(self.font);
    }
}

fn delete_font(font: HFONT) {
    if !font.is_invalid() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }
}

/// Asks for the password and the expiry of one upload to the connected Worker. `None`: the user
/// cancelled.
pub fn ask(current: &Settings, owner: HWND) -> Result<Option<ShareOptions>> {
    register(CLASS, Some(wnd_proc))?;
    crate::theme::set_preference(current.theme_preference);
    crate::i18n::set_preference(current.language);
    let origin = current.cloud_url.clone().unwrap_or_default();
    let mut dialog = Box::new(Dialog {
        offer: Offer::Asking,
        answer: None,
        cancel: Arc::new(AtomicBool::new(false)),
        chosen: None,
        revealed: false,
        default_id: ID_UPLOAD,
        dpi: 96,
        font: HFONT::default(),
        brushes: Brushes::new(),
    });
    // The editor covers every monitor, so the dialog opens on the one under the pointer.
    let monitor = target_monitor(None);
    let corner = work_area(monitor).map(|work| (work.left, work.top));
    let title = wide(crate::i18n::t("Upload with password or expiry"));
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0),
            corner.map_or(CW_USEDEFAULT, |(left, _)| left),
            corner.map_or(CW_USEDEFAULT, |(_, top)| top),
            WIDTH,
            300,
            owner,
            None,
            HINSTANCE::default(),
            None,
        )
    }?;
    let _window = crate::ui::OwnedWindow(hwnd);
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    unsafe {
        let _ = EnableWindow(owner, false);
    }
    let _owner = OwnerGuard(owner);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, dialog.as_mut() as *mut Dialog as isize);
    }
    let dpi = monitor_dpi(monitor).unwrap_or_else(|| unsafe { GetDpiForWindow(hwnd) });
    dialog.dpi = crate::ui::dialog_dpi(hwnd, dpi, WIDTH);
    build_controls(hwnd, &origin)?;
    dialog.refresh_font(hwnd);
    unsafe {
        crate::theme::apply_window_theme(hwnd, crate::theme::dark_controls(), false);
    }
    show_offer(hwnd, &mut dialog, Offer::Asking);
    fit(hwnd, dialog.dpi, centered(None, monitor));
    ask_worker(hwnd, &mut dialog, origin);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    crate::ui::bring_to_front(hwnd);
    if let Some(field) = control(hwnd, ID_PASSWORD) {
        unsafe {
            let _ = SetFocus(field);
        }
    }
    let closed = crate::ui::window_loop(hwnd, crate::ui::WindowKind::CloudSettings);
    dialog.cancel.store(true, Ordering::Release);
    closed?;
    Ok(dialog.chosen.take())
}

fn build_controls(hwnd: HWND, origin: &str) -> Result<()> {
    single_line_label(
        hwnd,
        ID_PASSWORD_LABEL,
        crate::i18n::t("Password for this link"),
    )?;
    let field = edit(hwnd, ID_PASSWORD, ES_PASSWORD)?;
    unsafe {
        SendMessageW(
            field,
            EM_SETLIMITTEXT,
            WPARAM(MAX_PASSWORD_UNITS),
            LPARAM(0),
        );
    }
    button(hwnd, ID_SHOW_PASSWORD, crate::i18n::t("Show"))?;
    let usual = cloudflare_setup::load_credentials(origin)
        .is_ok_and(|credentials| credentials.share_password.is_some());
    label(
        hwnd,
        ID_PASSWORD_NOTE,
        if usual {
            crate::i18n::t("Leave it empty to use the password you saved for new uploads.")
        } else {
            crate::i18n::t("Leave it empty to upload without a password.")
        },
    )?;
    single_line_label(hwnd, ID_EXPIRY_LABEL, crate::i18n::t("Link expires"))?;
    create(
        hwnd,
        w!("COMBOBOX"),
        ID_EXPIRY,
        "",
        WINDOW_STYLE(WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
    )?;
    label(hwnd, ID_EXPIRY_NOTE, "")?;
    default_button(hwnd, ID_UPLOAD, crate::i18n::t("Upload"))?;
    button(hwnd, ID_CLOSE, crate::i18n::t("Cancel"))?;
    Ok(())
}

/// Asks the Worker for its version and retention on a background thread.
fn ask_worker(hwnd: HWND, dialog: &mut Dialog, origin: String) {
    let (sender, answer) = channel();
    let cancel = dialog.cancel.clone();
    let window = hwnd.0 as usize;
    let started = std::thread::Builder::new()
        .name("isolmass-upload-options".into())
        .spawn(move || {
            let stats = load_stats(&origin, &cancel);
            if cancel.load(Ordering::Acquire) {
                return;
            }
            if let Err(failure) = &stats {
                crate::diagnostics::record("upload options", &failure.message);
            }
            // Both fail only once the dialog is gone.
            let _ = sender.send(Offer::read(stats.ok().as_ref()));
            unsafe {
                let _ = PostMessageW(HWND(window as *mut _), WM_OFFER, WPARAM(0), LPARAM(0));
            }
        });
    match started {
        Ok(_) => dialog.answer = Some(answer),
        Err(error) => {
            crate::diagnostics::record("upload options", &error.to_string());
            show_offer(hwnd, dialog, Offer::Unanswered);
        }
    }
}

/// Fills the choice of the expiry and says what is behind it.
fn show_offer(hwnd: HWND, dialog: &mut Dialog, offer: Offer) {
    dialog.offer = offer;
    let choices = offer.choices();
    if let Some(combo) = control(hwnd, ID_EXPIRY) {
        focus::set_enabled(hwnd, combo, choices.len() > 1);
    }
    fill_combo(hwnd, ID_EXPIRY, choices.into_iter().map(|(label, _)| label));
    set_text(hwnd, ID_EXPIRY_NOTE, offer.note());
    fit(hwnd, dialog.dpi, scroll::Place::Keep);
}

/// Lays the dialog out and gives it the size its content needs.
fn fit(hwnd: HWND, dpi: u32, place: scroll::Place) {
    let height = layout(hwnd, dpi);
    scroll::resize(hwnd, (scale(WIDTH, dpi), scale(height, dpi)), place);
}

/// Positions every control; returns the client height in design pixels.
fn layout(hwnd: HWND, dpi: u32) -> i32 {
    let right = WIDTH - MARGIN;
    let full = WIDTH - 2 * MARGIN;
    let note = |id: i32, top: i32| {
        let height = measure_current(hwnd, dpi, id, full);
        place(hwnd, id, (MARGIN, top, full, height), dpi);
        top + height
    };
    let label_top = 18;
    place(
        hwnd,
        ID_PASSWORD_LABEL,
        (MARGIN, label_top, full, LABEL),
        dpi,
    );
    let field = label_top + LABEL + LABEL_GAP;
    place_framed(
        hwnd,
        ID_PASSWORD,
        (MARGIN, field, full - BUTTON_WIDTH - 8, FIELD),
        dpi,
    );
    place(
        hwnd,
        ID_SHOW_PASSWORD,
        (right - BUTTON_WIDTH, field, BUTTON_WIDTH, ROW + 2),
        dpi,
    );
    let expiry_label = note(ID_PASSWORD_NOTE, field + FIELD + 4) + 14;
    place(
        hwnd,
        ID_EXPIRY_LABEL,
        (MARGIN, expiry_label, full, LABEL),
        dpi,
    );
    let combo = expiry_label + LABEL + LABEL_GAP;
    place(hwnd, ID_EXPIRY, (MARGIN, combo, full, 200), dpi);
    let footer = note(ID_EXPIRY_NOTE, combo + FIELD + 4) + 14;
    let button_top = footer + (FOOTER - ROW - 2) / 2;
    for (id, left) in [
        (ID_UPLOAD, right - 2 * BUTTON_WIDTH - 8),
        (ID_CLOSE, right - BUTTON_WIDTH),
    ] {
        place(hwnd, id, (left, button_top, BUTTON_WIDTH, ROW + 2), dpi);
    }
    unsafe {
        let _ = InvalidateRect(hwnd, None, true);
    }
    footer + FOOTER
}

/// Shows or hides the characters of the password.
fn toggle_password(hwnd: HWND, dialog: &mut Dialog) {
    dialog.revealed = !dialog.revealed;
    let (mask, text) = if dialog.revealed {
        (0, crate::i18n::t("Hide"))
    } else {
        (MASK as usize, crate::i18n::t("Show"))
    };
    if let Some(field) = control(hwnd, ID_PASSWORD) {
        unsafe {
            SendMessageW(field, EM_SETPASSWORDCHAR, WPARAM(mask), LPARAM(0));
            let _ = InvalidateRect(field, None, true);
        }
    }
    set_text(hwnd, ID_SHOW_PASSWORD, text);
}

/// Takes the choices over and closes the dialog, unless the Worker would refuse the password.
fn submit(hwnd: HWND, dialog: &mut Dialog) {
    let field = control(hwnd, ID_PASSWORD);
    // Not trimmed: viewers have to type exactly this.
    let password = match read_password(field.map(current_text).unwrap_or_default()) {
        Ok(password) => password,
        Err(message) => {
            crate::ui::error(hwnd, crate::i18n::t("Image password"), message);
            if let Some(field) = field {
                unsafe {
                    let _ = SetFocus(field);
                    SendMessageW(field, EM_SETSEL, WPARAM(0), LPARAM(-1));
                }
            }
            return;
        }
    };
    let expires_in = combo_choice(hwnd, ID_EXPIRY).and_then(|index| {
        dialog
            .offer
            .choices()
            .get(index)
            .and_then(|choice| choice.1)
    });
    dialog.chosen = Some(ShareOptions {
        password,
        expires_in,
    });
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn command(hwnd: HWND, dialog: &mut Dialog, id: i32, code: u32) {
    match id {
        ID_PASSWORD if code == EN_SETFOCUS || code == EN_KILLFOCUS => {
            invalidate_input_frame(hwnd, dialog.dpi, id);
        }
        _ if code != 0 => {}
        ID_UPLOAD => submit(hwnd, dialog),
        ID_SHOW_PASSWORD => toggle_password(hwnd, dialog),
        ID_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

fn follow_scale(hwnd: HWND, dialog: &mut Dialog, place: scroll::Place) {
    let scale = current_scale(hwnd);
    if scale != dialog.dpi {
        dialog.dpi = scale;
        dialog.refresh_font(hwnd);
        fit(hwnd, scale, place);
    }
}

fn paint(hwnd: HWND, dialog: &Dialog) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    paint_bands(hwnd, dialog.dpi, &dialog.brushes, hdc);
    paint_input_frames(hwnd, dialog.dpi, std::iter::once(ID_PASSWORD), hdc);
    unsafe {
        let _ = EndPaint(hwnd, &paint);
    }
}

/// Draws the push button that `lparam` of a `WM_NOTIFY` is about; `None` for another
/// notification.
fn draw_notified(dialog: &Dialog, lparam: LPARAM) -> Option<LRESULT> {
    let header = unsafe { (lparam.0 as *const NMHDR).as_ref() }?;
    if header.code != NM_CUSTOMDRAW {
        return None;
    }
    let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
    if draw.dwDrawStage != CDDS_PREPAINT {
        return None;
    }
    let id = draw.hdr.idFrom as i32;
    let background = if matches!(id, ID_UPLOAD | ID_CLOSE) {
        dialog.brushes.footer
    } else {
        dialog.brushes.content
    };
    draw_button(draw, dialog.dpi, id == dialog.default_id, background);
    Some(LRESULT(CDRF_SKIPDEFAULT as isize))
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
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Dialog;
    let Some(dialog) = (unsafe { pointer.as_mut() }) else {
        return default();
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd, dialog);
            LRESULT(0)
        }
        WM_NOTIFY => draw_notified(dialog, lparam).unwrap_or(LRESULT(0)),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let tokens = crate::theme::tokens();
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                let _ = SetTextColor(hdc, tokens.text);
                let _ = SetBkColor(hdc, tokens.control_fill);
            }
            LRESULT(dialog.brushes.input.0 as isize)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let child = HWND(lparam.0 as *mut _);
            let hdc = HDC(wparam.0 as *mut _);
            let tokens = crate::theme::tokens();
            unsafe {
                let color = if !IsWindowEnabled(child).as_bool() {
                    tokens.text_disabled
                } else if matches!(GetDlgCtrlID(child), ID_PASSWORD_NOTE | ID_EXPIRY_NOTE) {
                    tokens.text_secondary
                } else {
                    tokens.text
                };
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, color);
            }
            LRESULT(dialog.brushes.content.0 as isize)
        }
        // The theme, a contrast theme with its colors, or the text size.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            crate::theme::invalidate_theme_cache();
            dialog.brushes = Brushes::new();
            unsafe {
                crate::theme::apply_window_theme(hwnd, crate::theme::dark_controls(), false);
                let _ = RedrawWindow(
                    hwnd,
                    None,
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
                );
            }
            follow_scale(hwnd, dialog, scroll::Place::Keep);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            let place = scroll::Place::At(suggested.left, suggested.top);
            follow_scale(hwnd, dialog, place);
            LRESULT(0)
        }
        DM_GETDEFID => LRESULT(((DC_HASDEFID << 16) | dialog.default_id as u32) as isize),
        DM_SETDEFID => {
            move_default(hwnd, &mut dialog.default_id, wparam.0 as i32);
            LRESULT(1)
        }
        WM_OFFER => {
            let offer = dialog.answer.as_ref().and_then(|slot| slot.try_recv().ok());
            if let Some(offer) = offer {
                show_offer(hwnd, dialog, offer);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            command(hwnd, dialog, id, (wparam.0 >> 16) as u32);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            default()
        }
        _ => default(),
    }
}
