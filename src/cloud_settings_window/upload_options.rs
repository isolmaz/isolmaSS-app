//! The dialog for the password and the expiry of a single upload, in the style of the
//! Cloudflare window. Which expiries it offers and which passwords it takes is decided in
//! [`crate::upload::options`]; the password goes nowhere but into the returned options.
use super::*;
use crate::upload::options::{Offer, ShareOptions, password_refusal, read_password};
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETPASSWORDCHAR};

const CLASS: PCWSTR = w!("isolmaSS_UploadOptions");
/// The background thread has sent which expiries the Worker takes.
const WM_OFFER: u32 = WM_APP + 216;
/// The Worker takes at most 128 UTF-8 bytes.
const MAX_PASSWORD_UNITS: usize = 128;
const MASK: char = '●';
/// What Esc comes as.
const ESCAPE: i32 = IDCANCEL.0;
/// The controls in the order of Tab, each label right before what it names.
const CONTROLS: &[i32] = &[
    ID_PASSWORD_LABEL,
    ID_PASSWORD,
    ID_SHOW_PASSWORD,
    ID_PASSWORD_NOTE,
    ID_EXPIRY_LABEL,
    ID_EXPIRY,
    ID_EXPIRY_NOTE,
    ID_UPLOAD,
    ID_CANCEL,
];

struct Dialog {
    /// What an empty password means for the connected Worker.
    usual: &'static str,
    offer: Offer,
    answer: Option<Receiver<Offer>>,
    /// Set when the dialog closes, so that the background thread stops asking.
    cancel: Arc<AtomicBool>,
    chosen: Option<ShareOptions>,
    revealed: bool,
    surface: Surface,
}

impl Dialog {
    /// The dialog for an upload to the Worker at `origin`.
    fn new(origin: &str) -> Self {
        let has_password = cloudflare_setup::load_credentials(origin)
            .is_ok_and(|credentials| credentials.share_password.is_some());
        Self {
            usual: if has_password {
                crate::i18n::t("Leave it empty to use the password you saved for new uploads.")
            } else {
                crate::i18n::t("Leave it empty to upload without a password.")
            },
            offer: Offer::Asking,
            answer: None,
            cancel: Arc::new(AtomicBool::new(false)),
            chosen: None,
            revealed: false,
            surface: Surface::new(CONTROLS),
        }
    }
}

/// The text that a control of the dialog opens with.
fn first_text(id: i32) -> &'static str {
    match id {
        ID_PASSWORD_LABEL => crate::i18n::t("Password for this link"),
        ID_SHOW_PASSWORD => crate::i18n::t("Show"),
        ID_EXPIRY_LABEL => crate::i18n::t("Link expires"),
        ID_UPLOAD => crate::i18n::t("Upload"),
        ID_CANCEL => crate::i18n::t("Cancel"),
        _ => "",
    }
}

/// Asks for the password and the expiry of one upload to the connected Worker. `None`: the user
/// cancelled.
pub fn ask(current: &Settings, owner: HWND) -> Result<Option<ShareOptions>> {
    crate::theme::set_preference(current.theme_preference);
    crate::i18n::set_preference(current.language);
    let origin = current.cloud_url.clone().unwrap_or_default();
    let mut dialog = Box::new(Dialog::new(&origin));
    let window = create_window(&mut dialog, owner)?;
    let hwnd = window.0;
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let _owner = OwnerGuard::new(owner);
    ask_worker(hwnd, &mut dialog, origin);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    crate::ui::bring_to_front(hwnd);
    focus_on(hwnd, Some(ID_PASSWORD));
    let closed = crate::ui::window_loop(hwnd, crate::ui::WindowKind::CloudSettings);
    dialog.cancel.store(true, Ordering::Release);
    closed?;
    Ok(dialog.chosen.take())
}

/// Creates the window for `dialog`, complete but hidden.
fn create_window(dialog: &mut Dialog, owner: HWND) -> Result<crate::ui::OwnedWindow> {
    register(CLASS, Some(wnd_proc))?;
    // The editor covers every monitor, so the dialog opens on the one under the pointer.
    let monitor = target_monitor(None);
    let title = crate::i18n::t("Upload with password or expiry");
    let style = WINDOW_EX_STYLE::default();
    let window = create_hidden(CLASS, title, style, Some(owner), monitor, dialog)?;
    let hwnd = window.0;
    dialog.surface.create_controls(hwnd, first_text)?;
    if let Some(field) = control(hwnd, ID_PASSWORD) {
        let limit = WPARAM(MAX_PASSWORD_UNITS);
        unsafe { SendMessageW(field, EM_SETLIMITTEXT, limit, LPARAM(0)) };
    }
    set_text(hwnd, ID_PASSWORD_NOTE, dialog.usual);
    show_offer(hwnd, dialog, Offer::Asking);
    let dpi = dialog.surface.dpi;
    lay_out(hwnd, dialog, dpi, centered(None, monitor));
    Ok(window)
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
    send(hwnd, ID_EXPIRY, CB_RESETCONTENT, 0);
    let labels = choices.into_iter().map(|(label, _)| label);
    add_texts(hwnd, ID_EXPIRY, CB_ADDSTRING, labels);
    send(hwnd, ID_EXPIRY, CB_SETCURSEL, 0);
    set_text(hwnd, ID_EXPIRY_NOTE, offer.note());
}

/// Lays the dialog out with room for the longest text of every control whose text changes, so that
/// it keeps its size when the Worker answers. The scale of the layout before was `previous`.
fn lay_out(hwnd: HWND, dialog: &mut Dialog, previous: u32, place: scroll::Place) {
    let surface = &dialog.surface;
    let highest = |id, texts: &[&str]| {
        let heights = texts
            .iter()
            .map(|text| surface.text_height(hwnd, id, text, rows::TEXT));
        heights.max().unwrap_or_default()
    };
    let password = highest(ID_PASSWORD_NOTE, &[dialog.usual, password_refusal()]);
    let offers = [
        Offer::Asking,
        Offer::Within(1),
        Offer::WorkerTooOld,
        Offer::Unanswered,
    ];
    let expiry = highest(ID_EXPIRY_NOTE, &offers.map(Offer::note));
    let link = [crate::i18n::t("Show"), crate::i18n::t("Hide")];
    let [show, hide] = link.map(|text| surface.text_width(hwnd, text));
    let rows = layout::upload_options([password, expiry], show.max(hide));
    dialog.surface.lay_out(hwnd, rows, None, previous, place);
}

/// Draws and lays out everything at the scale of the screen.
fn rescale(hwnd: HWND, dialog: &mut Dialog, place: scroll::Place) {
    let previous = dialog.surface.dpi;
    dialog.surface.rescale(hwnd);
    lay_out(hwnd, dialog, previous, place);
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

/// Says under the password what is wrong with it, or without a `refusal` what an empty one means.
fn show_password_note(hwnd: HWND, dialog: &mut Dialog, refusal: Option<&str>) {
    dialog.surface.mark(ID_PASSWORD_NOTE, refusal.is_some());
    set_text(hwnd, ID_PASSWORD_NOTE, refusal.unwrap_or(dialog.usual));
}

/// Takes the choices over and closes the dialog, unless the Worker would refuse the password.
fn submit(hwnd: HWND, dialog: &mut Dialog) {
    let field = control(hwnd, ID_PASSWORD);
    // Not trimmed: viewers have to type exactly this.
    let password = match read_password(field.map(current_text).unwrap_or_default()) {
        Ok(password) => password,
        Err(refusal) => {
            show_password_note(hwnd, dialog, Some(refusal));
            announce(hwnd, ID_PASSWORD_NOTE);
            select_field(hwnd, ID_PASSWORD);
            return;
        }
    };
    let selected = usize::try_from(send(hwnd, ID_EXPIRY, CB_GETCURSEL, 0)).ok();
    let expires_in = selected.and_then(|index| dialog.offer.choices().get(index)?.1);
    dialog.chosen = Some(ShareOptions {
        password,
        expires_in,
    });
    let _ = unsafe { DestroyWindow(hwnd) };
}

fn command(hwnd: HWND, dialog: &mut Dialog, id: i32, code: u32) {
    match (id, code) {
        (ID_PASSWORD, EN_CHANGE) => show_password_note(hwnd, dialog, None),
        (ID_PASSWORD, EN_SETFOCUS | EN_KILLFOCUS) => dialog.surface.repaint_field(hwnd, id),
        (ID_UPLOAD, BN_CLICKED) => submit(hwnd, dialog),
        (ID_SHOW_PASSWORD, BN_CLICKED) => toggle_password(hwnd, dialog),
        (ID_CANCEL, BN_CLICKED) | (ESCAPE, _) => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        _ => {}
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
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Dialog;
    let Some(dialog) = (unsafe { pointer.as_mut() }) else {
        return default();
    };
    if let Some(answer) = dialog.surface.answer(hwnd, msg, wparam, lparam) {
        return answer;
    }
    match msg {
        WM_NOTIFY => {
            let Some(draw) = button_to_draw(lparam) else {
                return LRESULT(0);
            };
            dialog.surface.draw_button(hwnd, draw, false, 0);
            LRESULT(CDRF_SKIPDEFAULT as isize)
        }
        WM_SETCURSOR
            if lparam.0 as u32 & 0xffff == HTCLIENT
                && unsafe { GetDlgCtrlID(HWND(wparam.0 as *mut _)) } == ID_SHOW_PASSWORD =>
        {
            show_hand();
            LRESULT(1)
        }
        // The theme, a contrast theme with its colors, the accent color or the text size.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            dialog.surface.follow_theme(hwnd);
            if dialog.surface.is_stale(hwnd) {
                rescale(hwnd, dialog, scroll::Place::Keep);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let suggested = unsafe { &*(lparam.0 as *const RECT) };
            let place = scroll::Place::At(suggested.left, suggested.top);
            rescale(hwnd, dialog, place);
            LRESULT(0)
        }
        DM_GETDEFID => LRESULT(((DC_HASDEFID << 16) | ID_UPLOAD as u32) as isize),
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
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            default()
        }
        _ => default(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::assert_nothing_is_cut;
    use super::*;
    use crate::i18n::LanguagePreference;
    use crate::settings::test_env::Sandbox;
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;

    /// The dialog as the user sees it, but hidden and without a Worker that answers.
    struct Open {
        window: crate::ui::OwnedWindow,
        dialog: Box<Dialog>,
        _theme: ForcedTheme,
        _sandbox: Sandbox,
    }

    impl Open {
        fn new(language: LanguagePreference) -> Self {
            let sandbox = Sandbox::new("upload_options");
            crate::i18n::set_preference(language);
            let theme = ForcedTheme::new(ThemePreference::System);
            let mut dialog = Box::new(Dialog::new("https://worker.example.workers.dev"));
            let window = create_window(&mut dialog, HWND::default()).expect("the dialog");
            Self {
                window,
                dialog,
                _theme: theme,
                _sandbox: sandbox,
            }
        }

        fn press(&self, id: i32) {
            let command = WPARAM(id as usize);
            unsafe { SendMessageW(self.window.0, WM_COMMAND, command, LPARAM(0)) };
        }

        fn is_open(&self) -> bool {
            unsafe { IsWindow(self.window.0) }.as_bool()
        }
    }

    #[test]
    fn the_dialog_has_room_for_every_text_and_keeps_its_size() {
        for language in [LanguagePreference::English, LanguagePreference::Turkish] {
            let mut open = Open::new(language);
            let hwnd = open.window.0;
            let place = || {
                let mut place = RECT::default();
                unsafe { GetWindowRect(hwnd, &mut place) }.expect("it has a place");
                place
            };
            let opened = place();
            for offer in [
                Offer::Asking,
                Offer::Within(30),
                Offer::WorkerTooOld,
                Offer::Unanswered,
            ] {
                show_offer(hwnd, &mut open.dialog, offer);
                for refusal in [None, Some(password_refusal())] {
                    show_password_note(hwnd, &mut open.dialog, refusal);
                    // The link says the one and the other thing.
                    open.press(ID_SHOW_PASSWORD);
                    assert_nothing_is_cut(hwnd, &open.dialog.surface);
                }
            }
            assert_eq!(place(), opened);
        }
    }

    #[test]
    fn a_password_that_cannot_be_used_is_refused_in_the_dialog() {
        let open = Open::new(LanguagePreference::English);
        let hwnd = open.window.0;
        let usual = shown_text(hwnd, ID_PASSWORD_NOTE);
        set_text(hwnd, ID_PASSWORD, "short");
        open.press(ID_UPLOAD);
        assert!(open.is_open());
        assert!(open.dialog.chosen.is_none());
        assert_eq!(shown_text(hwnd, ID_PASSWORD_NOTE), password_refusal());
        assert!(open.dialog.surface.critical.contains(&ID_PASSWORD_NOTE));
        assert_eq!(unsafe { GetDlgCtrlID(GetFocus()) }, ID_PASSWORD);

        set_text(hwnd, ID_PASSWORD, " correct horse battery ");
        assert_eq!(shown_text(hwnd, ID_PASSWORD_NOTE), usual);
        assert!(open.dialog.surface.critical.is_empty());
        open.press(ID_UPLOAD);
        assert!(!open.is_open());
        let chosen = open.dialog.chosen.as_ref().expect("the choices");
        // With the spaces: viewers have to type exactly this.
        assert_eq!(chosen.password.as_deref(), Some(" correct horse battery "));
        assert_eq!(chosen.expires_in, None);
    }

    #[test]
    fn the_chosen_expiry_is_returned_and_esc_returns_nothing() {
        let mut open = Open::new(LanguagePreference::English);
        let hwnd = open.window.0;
        let offer = Offer::Within(30);
        show_offer(hwnd, &mut open.dialog, offer);
        send(hwnd, ID_EXPIRY, CB_SETCURSEL, 1);
        open.press(ID_UPLOAD);
        let chosen = open.dialog.chosen.as_ref().expect("the choices");
        assert_eq!(chosen.expires_in, offer.choices()[1].1);
        assert!(chosen.expires_in.is_some());
        drop(open);

        let open = Open::new(LanguagePreference::English);
        open.press(ESCAPE);
        assert!(!open.is_open());
        assert!(open.dialog.chosen.is_none());
    }
}
