//! The pin windows: creating them, painting the image, and the mouse and key handling that
//! moves, zooms, copies, saves and closes them. Window glue that only a desktop can exercise;
//! where a pin is, how it zooms, which keys it answers to, what its menu holds, how it closes and
//! where a failed save is reported is decided and tested in the parent module.
use super::{
    Closing, Custody, FailureReport, PinCommand, PinImage, PinView, command_for_id,
    command_for_key, menu_labels, next_pin, wheel_steps,
};
use crate::capture::Rect;
use crate::overlay::EditorLink;
use crate::save::{Destination, SaveJob};
use crate::settings::SaveFormat;
use crate::upload::StagedImage;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Instant;
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, COLORONCOLOR, CreateSolidBrush,
    DIB_RGB_COLORS, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HALFTONE, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    PAINTSTRUCT, RGBQUAD, SRCCOPY, SetStretchBltMode, StretchDIBits,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, IsWindowEnabled, ReleaseCapture, SetCapture, VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("isolmaSS_Pin");
/// Posted by a [`SaveJob`] when it is done.
const WM_SAVED: u32 = WM_APP + 1;
/// Posted by the pin to itself when the displays have changed, after Windows moved its windows.
const WM_CHECK_PLACE: u32 = WM_APP + 2;

/// What belongs to a pin window. Moving, showing or destroying the window calls its window
/// procedure again, so everything is shared and changes through cells.
struct State {
    /// Shared with the threads that save it.
    image: Arc<PinImage>,
    view: Cell<PinView>,
    wheel_remainder: Cell<i32>,
    /// Offset from the pointer to the image's corner while the pin is being dragged.
    grab: Cell<Option<(i32, i32)>>,
    /// The running saves of the image, in the order they end.
    saves: RefCell<VecDeque<Save>>,
    custody: Cell<Custody>,
}

impl State {
    fn closing(&self) -> Closing {
        self.custody.get().closing(!self.saves.borrow().is_empty())
    }
}

struct Save {
    job: SaveJob,
    /// Show a notification when the file is written.
    notify: bool,
    /// Keep the image on screen as a pin if the save fails after the editor closed.
    keep_on_failure: bool,
    /// The editor that asked for it; `None` when the user saved from the pin.
    editor: Option<EditorLink>,
}

thread_local! { static PINS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) }; }
// The pin that had the keyboard focus last.
thread_local! { static LAST_FOCUSED: Cell<isize> = const { Cell::new(0) }; }
// Whether a card or a pin has taken care of the images for the end of the session.
thread_local! { static SESSION_ENDED: Cell<bool> = const { Cell::new(false) }; }

/// Destroys a popup menu when dropped.
struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

/// Shows `image` as a pin over the place it was selected. The pin lives on this thread's
/// message loop until the user closes it or the app quits.
pub fn show(image: PinImage) -> Result<(), String> {
    let hwnd = create(image)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

/// Saves `image` for `editor`, which can close right away. A hidden pin carries the image until
/// the file is written; `notify` announces it then, and `keep_on_failure` decides whether a
/// failed save reveals the pin after the editor has closed.
pub fn save(
    image: PinImage,
    destination: Destination,
    format: SaveFormat,
    notify: bool,
    keep_on_failure: bool,
    editor: EditorLink,
) -> Result<(), String> {
    let hwnd = create(image)?;
    start_save(
        hwnd,
        destination,
        format,
        notify,
        keep_on_failure,
        Some(editor),
    )
    .inspect_err(|_| destroy(hwnd))
}

/// Whether a save is running.
pub fn saving() -> bool {
    PINS.with(|pins| pins.borrow().clone())
        .into_iter()
        .filter_map(|pin| state_of(HWND(pin as *mut _)))
        .any(|state| !state.saves.borrow().is_empty())
}

/// A pin whose image is lost when it goes. While the image is being saved again, [`saving`] tells.
fn unsaved() -> Option<HWND> {
    PINS.with(|pins| pins.borrow().clone())
        .into_iter()
        .map(|pin| HWND(pin as *mut _))
        .find(|pin| {
            state_of(*pin).is_some_and(|state| state.closing() == Closing::AfterConfirmation)
        })
}

/// Whether a pin holds the only copy of its image.
pub fn has_unsaved() -> bool {
    unsaved().is_some()
}

/// Gives the keyboard to a pin that holds the only copy of its image.
pub fn show_unsaved() {
    if let Some(pin) = unsaved() {
        give_keyboard(pin);
    }
}

/// Creates the hidden window of a pin.
fn create(image: PinImage) -> Result<HWND, String> {
    register().map_err(|error| error.to_string())?;
    let selection = Rect::new(
        image.origin.0,
        image.origin.1,
        image.origin.0 + image.width,
        image.origin.1 + image.height,
    );
    let middle = POINT {
        x: (selection.left + selection.right) / 2,
        y: (selection.top + selection.bottom) / 2,
    };
    let view = PinView::over(selection, dpi_at(middle));
    let frame = view.window_rect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            w!("isolmaSS pin"),
            WS_POPUP,
            frame.left,
            frame.top,
            frame.width(),
            frame.height(),
            None,
            None,
            HINSTANCE::default(),
            None,
        )
    }
    .map_err(|error| crate::i18n::tf("Could not open the pin window: {}", &[&error]))?;
    let state = Rc::new(State {
        image: Arc::new(image),
        view: Cell::new(view),
        wheel_remainder: Cell::new(0),
        grab: Cell::new(None),
        saves: RefCell::new(VecDeque::new()),
        custody: Cell::default(),
    });
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(state) as isize);
    }
    PINS.with(|pins| pins.borrow_mut().push(hwnd.0 as isize));
    Ok(hwnd)
}

fn destroy(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// The pins on the screen, in the order they were opened. The others only carry a save.
fn shown() -> Vec<isize> {
    let mut pins = PINS.with(|pins| pins.borrow().clone());
    pins.retain(|pin| unsafe { IsWindowVisible(HWND(*pin as *mut _)) }.as_bool());
    pins
}

pub fn shown_count() -> usize {
    shown().len()
}

/// Gives the keyboard to the pin after the one that had it last.
pub fn focus_next() {
    if let Some(pin) = next_pin(&shown(), LAST_FOCUSED.get()) {
        LAST_FOCUSED.set(pin);
        give_keyboard(HWND(pin as *mut _));
    }
}

/// Brings a pin to the front. A dialog that it has open takes the keyboard for it.
fn give_keyboard(pin: HWND) {
    crate::ui::bring_to_front(unsafe { GetLastActivePopup(pin) });
}

/// Closes the pins on the screen as Esc does.
pub fn close_shown() {
    for pin in shown() {
        // While one pin asks, the user can close others, and Windows can reuse their handles.
        if shown().contains(&pin) {
            close(HWND(pin as *mut _));
        }
    }
}

/// Closes every pin and frees their images once their saves are done; the app is quitting.
pub fn close_all() {
    let open: Vec<isize> = PINS.with(|pins| pins.borrow().clone());
    for hwnd in open {
        destroy(HWND(hwnd as *mut _));
    }
}

/// Pumps messages until every pin has closed. Used by one-shot command-line captures,
/// whose process would otherwise end and take the pins with it.
pub fn wait_until_closed() {
    let mut msg = MSG::default();
    while PINS.with(|pins| !pins.borrow().is_empty()) {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Effective DPI of the display that holds `point`.
fn dpi_at(point: POINT) -> u32 {
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let (mut x, mut y) = (96, 96);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() {
        x.max(96)
    } else {
        96
    }
}

fn cursor_position() -> (i32, i32) {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    (point.x, point.y)
}

/// The signed x and y packed into a mouse message's `lparam`.
fn point_from(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam.0 & 0xffff) as i16 as i32,
        ((lparam.0 >> 16) & 0xffff) as i16 as i32,
    )
}

/// Moves and sizes the window to the pin's view.
fn place(hwnd: HWND, view: PinView) {
    let frame = view.window_rect();
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            frame.left,
            frame.top,
            frame.width(),
            frame.height(),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The state of a pin window. It stays alive for the caller when the window is destroyed.
fn state_of(hwnd: HWND) -> Option<Rc<State>> {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the pointer comes from `Rc::into_raw` and the window owns its count until
    // `WM_NCDESTROY`, which clears it; the caller gets a count of its own.
    unsafe {
        Rc::increment_strong_count(pointer);
        Some(Rc::from_raw(pointer))
    }
}

fn paint(hwnd: HWND, state: &State) {
    let mut area = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut area) };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let image = state.view.get().image_rect();
    // The border is what is left of the window around the image: four strips.
    let amber = unsafe { CreateSolidBrush(crate::theme::BRAND_AMBER) };
    for strip in [
        RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: image.top,
        },
        RECT {
            left: 0,
            top: image.bottom,
            right: client.right,
            bottom: client.bottom,
        },
        RECT {
            left: 0,
            top: image.top,
            right: image.left,
            bottom: image.bottom,
        },
        RECT {
            left: image.right,
            top: image.top,
            right: client.right,
            bottom: image.bottom,
        },
    ] {
        unsafe {
            FillRect(hdc, &strip, amber);
        }
    }
    unsafe {
        let _ = DeleteObject(HGDIOBJ(amber.0));
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: state.image.width,
            biHeight: -state.image.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    // Shrinking blends neighbouring pixels; magnifying keeps every pixel crisp.
    let mode = if image.width() < state.image.width {
        HALFTONE
    } else {
        COLORONCOLOR
    };
    unsafe {
        SetStretchBltMode(hdc, mode);
        StretchDIBits(
            hdc,
            image.left,
            image.top,
            image.width(),
            image.height(),
            0,
            0,
            state.image.width,
            state.image.height,
            Some(state.image.pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        let _ = EndPaint(hwnd, &area);
    }
}

/// Opens the right-click menu at the screen position `at`; the command picked, if any.
fn pick_command(hwnd: HWND, at: (i32, i32)) -> Option<PinCommand> {
    let _suspend = crate::hotkey::OverlayInputSuspension::new();
    let menu = Menu(unsafe { CreatePopupMenu() }.ok()?);
    for (index, label) in menu_labels().iter().enumerate() {
        let text: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
        unsafe { AppendMenuW(menu.0, MF_STRING, index + 1, PCWSTR(text.as_ptr())) }.ok()?;
    }
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    let chosen = unsafe {
        TrackPopupMenuEx(
            menu.0,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.0,
            at.1,
            hwnd,
            None,
        )
    };
    // A popup menu needs one message afterwards to let go of the foreground.
    unsafe {
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    }
    command_for_id(chosen.0)
}

fn run(hwnd: HWND, command: PinCommand) {
    match command {
        PinCommand::Copy => copy(hwnd),
        PinCommand::SaveAs => save_as(hwnd),
        PinCommand::Close => close(hwnd),
    }
}

/// Closes the pin in the way that keeps its image as long as that is needed.
fn close(hwnd: HWND) {
    let Some(state) = state_of(hwnd) else {
        return;
    };
    match state.closing() {
        Closing::Now => destroy(hwnd),
        Closing::AfterSave => unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        },
        // A dialog over the pin disables it. That can be this question already.
        Closing::AfterConfirmation if !unsafe { IsWindowEnabled(hwnd) }.as_bool() => {
            give_keyboard(hwnd);
        }
        Closing::AfterConfirmation => {
            let discard = crate::ui::confirm_action(
                hwnd,
                crate::i18n::t("Discard this screenshot?"),
                crate::i18n::t("It could not be saved, and it is not saved anywhere else."),
                crate::i18n::t("Discard"),
                true,
            );
            if discard {
                destroy(hwnd);
            }
        }
    }
}

fn copy(hwnd: HWND) {
    let Some(state) = state_of(hwnd) else {
        return;
    };
    let image = &state.image;
    let whole = Rect::new(0, 0, image.width, image.height);
    let copied =
        crate::clipboard::copy_image(Some(hwnd), &image.pixels, image.width, image.height, &whole);
    if let Err(error) = copied {
        crate::ui::error(hwnd, crate::i18n::t("Copy failed"), &error);
    }
}

fn save_as(hwnd: HWND) {
    let Some(format) = state_of(hwnd).map(|state| state.image.format) else {
        return;
    };
    let (destination, format) = match crate::save::choose_output_path(hwnd, format) {
        Ok(Some(chosen)) => chosen,
        Ok(None) => return,
        Err(error) => {
            crate::ui::error(
                hwnd,
                crate::i18n::t("Could not open the save dialog"),
                &error.to_string(),
            );
            return;
        }
    };
    if let Err(error) = start_save(hwnd, destination, format, false, true, None) {
        crate::ui::error(hwnd, crate::i18n::t("Save failed"), &error);
    }
}

/// Starts saving the image of a pin in the background; [`finish_save`] follows.
fn start_save(
    hwnd: HWND,
    destination: Destination,
    format: SaveFormat,
    notify: bool,
    keep_on_failure: bool,
    editor: Option<EditorLink>,
) -> Result<(), String> {
    // The dialog runs a message loop; the pin may be gone by now.
    let Some(state) = state_of(hwnd) else {
        return Ok(());
    };
    let image = Arc::clone(&state.image);
    let job = SaveJob::start(hwnd, WM_SAVED, move || image.save(&destination, format))?;
    state.saves.borrow_mut().push_back(Save {
        job,
        notify,
        keep_on_failure,
        editor,
    });
    // Windows shows this when a shutdown or sign-out has to wait in `WM_ENDSESSION`. Without a
    // reason it ends an app that has no visible window after five seconds.
    unsafe {
        let _ = ShutdownBlockReasonCreate(
            hwnd,
            &HSTRING::from(crate::i18n::t("A screenshot is being saved.")),
        );
    }
    Ok(())
}

/// Reports how the oldest save ended. A hidden pin is done after its last save, unless it has
/// to show the image of one that failed.
fn finish_save(hwnd: HWND, state: &State) {
    let finished = state.saves.borrow_mut().pop_front();
    let Some(save) = finished else {
        // The end of the session took the save, and the user cancelled it.
        unsafe {
            let _ = ShutdownBlockReasonDestroy(hwnd);
        }
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return;
        }
        if state.custody.get() == Custody::OnlyCopy {
            reveal(hwnd);
        } else {
            destroy(hwnd);
        }
        return;
    };
    // The end of the session can have taken the save that this message is about.
    let Some(outcome) = save.job.finish_by(Instant::now()) else {
        state.saves.borrow_mut().push_front(save);
        return;
    };
    if state.saves.borrow().is_empty() {
        unsafe {
            let _ = ShutdownBlockReasonDestroy(hwnd);
        }
    }
    let visible = || unsafe { IsWindowVisible(hwnd) }.as_bool();
    let failure = outcome.is_err().then(|| {
        let editor = save.editor.as_ref().and_then(EditorLink::window);
        FailureReport::of(editor, visible(), save.keep_on_failure)
    });
    state.custody.set(state.custody.get().after_save(failure));
    match (outcome, failure) {
        (Err(error), Some(FailureReport::Background)) => {
            crate::diagnostics::record("Save failed", &error);
            crate::tray::show_notification(crate::i18n::t("Save failed"), &error);
        }
        (Err(error), Some(report)) => {
            let title = crate::i18n::t("Save failed");
            let message = report.message(&error);
            if let FailureReport::Editor(editor) = report {
                crate::overlay::OverlayState::show_action_error(editor, title, &message);
            } else {
                if report == FailureReport::RevealedPin {
                    reveal(hwnd);
                }
                crate::ui::error(hwnd, title, &message);
            }
        }
        (Ok(path), _) if save.notify => crate::tray::show_saved_notification(&path),
        _ => {}
    }
    if !visible() && state.saves.borrow().is_empty() {
        destroy(hwnd);
    }
}

/// Who has an image that is saved at the end of the session.
enum Owner {
    Card(HWND),
    Pin(Rc<State>),
}

type Rescue = Box<dyn FnOnce() -> Result<PathBuf, String> + Send>;

/// Saves images in the screenshots folder until `deadline`. That folder can be on a network drive
/// that does not answer, so a thread does it, which ends with the process.
fn rescue_by(deadline: Instant, images: Vec<(Owner, Rescue)>) {
    if images.is_empty() {
        return;
    }
    let (owners, rescues): (Vec<_>, Vec<_>) = images.into_iter().unzip();
    let (sender, results) = channel();
    let thread = std::thread::Builder::new().spawn(move || {
        for (index, rescue) in rescues.into_iter().enumerate() {
            let _ = sender.send((index, rescue()));
        }
    });
    if let Err(error) = thread {
        crate::diagnostics::record("session end", &error.to_string());
        return;
    }
    let left = || deadline.saturating_duration_since(Instant::now());
    while let Ok((index, saved)) = results.recv_timeout(left()) {
        match (saved, &owners[index]) {
            (Ok(_), Owner::Card(card)) => crate::toast::card_rescued(*card),
            (Ok(_), Owner::Pin(state)) => state.custody.set(Custody::Saved),
            (Err(error), _) => crate::diagnostics::record("session end", &error),
        }
    }
}

/// A pin at the end of the session.
struct Leaving {
    state: Rc<State>,
    /// Whether only the pin has the image, and no running save has finished.
    at_risk: bool,
    staged: Option<StagedImage>,
}

impl Leaving {
    /// Writes an image at risk to the staging folder, which is on this computer.
    fn stage(state: Rc<State>, staging: &Path) -> Self {
        let at_risk = match state.custody.get() {
            Custody::OnlyCopy => true,
            Custody::Glance => state.saves.borrow().iter().any(|save| save.keep_on_failure),
            Custody::Saved => false,
        };
        let staged = at_risk
            .then(|| StagedImage::new(staging, &state.image))
            .and_then(|staged| {
                staged
                    .inspect_err(|error| crate::diagnostics::record("session end", error))
                    .ok()
            });
        Self {
            state,
            at_risk,
            staged,
        }
    }

    /// The rescue of an image that no running save may still store, or that is not staged.
    fn rescue_now(&mut self) -> Option<(Owner, Rescue)> {
        let waits = self.staged.is_some() && !self.state.saves.borrow().is_empty();
        (self.at_risk && !waits).then(|| {
            self.at_risk = false;
            self.rescue()
        })
    }

    fn rescue(&mut self) -> (Owner, Rescue) {
        let rescue: Rescue = match self.staged.take() {
            Some(staged) => Box::new(move || staged.save()),
            None => {
                let image = Arc::clone(&self.state.image);
                Box::new(move || {
                    let destination = Destination::screenshot(&image.save_directory, image.format);
                    image.save(&destination, image.format)
                })
            }
        };
        (Owner::Pin(Rc::clone(&self.state)), rescue)
    }

    /// Gives the running saves until `deadline`, and returns the rescue of an image that they
    /// failed to store. A staged image stays where it is when the time is up.
    fn wait(mut self, deadline: Instant) -> Option<(Owner, Rescue)> {
        loop {
            let next = self.state.saves.borrow_mut().pop_front();
            let Some(save) = next else {
                break;
            };
            match save.job.finish_by(deadline) {
                Some(Ok(_)) => {
                    self.at_risk = false;
                    self.state.custody.set(Custody::Saved);
                    if let Some(staged) = self.staged.take() {
                        staged.discard();
                    }
                }
                Some(Err(error)) => {
                    crate::diagnostics::record("Save failed", &error);
                    let failure = Some(if save.keep_on_failure {
                        FailureReport::RevealedPin
                    } else {
                        FailureReport::Background
                    });
                    let custody = self.state.custody.get().after_save(failure);
                    self.state.custody.set(custody);
                }
                None => {
                    self.state.saves.borrow_mut().push_front(save);
                    return None;
                }
            }
        }
        self.at_risk.then(|| self.rescue())
    }
}

/// Windows asks every window before it ends the session. The user can have cancelled an earlier
/// attempt while the app waited, so this one starts afresh.
pub fn session_may_end() {
    SESSION_ENDED.set(false);
    crate::toast::forget_session_deadline();
}

/// The session ends, and the process with it. Windows tells every window, and the first one that
/// hears of it takes care of the images of all cards and pins. Windows can end the process at
/// any time, so they are first made safe in a folder on this computer. Then they are saved in the
/// screenshots folder, and running saves get their time, all until `deadline`.
pub fn end_session(deadline: Instant) {
    end_session_within(&crate::upload::staging_directory(), deadline);
}

/// [`end_session`] with `staging` as the staging folder.
fn end_session_within(staging: &Path, deadline: Instant) {
    if SESSION_ENDED.replace(true) {
        return;
    }
    let cards = crate::toast::cards_at_risk();
    let mut pins: Vec<Leaving> = PINS
        .with(|pins| pins.borrow().clone())
        .into_iter()
        .filter_map(|pin| state_of(HWND(pin as *mut _)))
        .map(|state| Leaving::stage(state, staging))
        .collect();
    let mut images: Vec<(Owner, Rescue)> = cards
        .into_iter()
        .map(|(card, image)| -> (Owner, Rescue) {
            (Owner::Card(card), Box::new(move || image.rescue()))
        })
        .collect();
    images.extend(pins.iter_mut().filter_map(Leaving::rescue_now));
    rescue_by(deadline, images);
    for pin in pins {
        rescue_by(deadline, pin.wait(deadline).into_iter().collect());
    }
}

/// Shows a hidden pin above everything else, also an editor opened meanwhile.
fn reveal(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
    }
    crate::ui::bring_to_front(hwnd);
}

/// The work area of the display nearest to the window.
fn work_area(hwnd: HWND) -> Option<Rect> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
        .then(|| {
            let work = info.rcWork;
            Rect::new(work.left, work.top, work.right, work.bottom)
        })
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(state) = state_of(hwnd) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd, &state);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let view = state.view.get();
            state.grab.set(Some(view.grab_offset(cursor_position())));
            unsafe {
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(offset) = state.grab.get() {
                let mut view = state.view.get();
                view.move_with(cursor_position(), offset);
                state.view.set(view);
                place(hwnd, view);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.grab.set(None);
            LRESULT(0)
        }
        // `WM_CLOSE` is Alt+F4.
        WM_LBUTTONDBLCLK | WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = (wparam.0 >> 16) as i16 as i32;
            let mut remainder = state.wheel_remainder.get();
            let steps = wheel_steps(&mut remainder, delta);
            state.wheel_remainder.set(remainder);
            let mut view = state.view.get();
            if steps != 0 && view.zoom_by(steps, point_from(lparam)) {
                state.view.set(view);
                place(hwnd, view);
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let focused = msg == WM_SETFOCUS;
            if focused {
                LAST_FOCUSED.set(hwnd.0 as isize);
            }
            let mut view = state.view.get();
            view.set_focused(focused);
            state.view.set(view);
            place(hwnd, view);
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        // Windows moves windows by itself too, for example when a display is unplugged.
        WM_WINDOWPOSCHANGED => {
            let mut frame = RECT::default();
            if !unsafe { IsIconic(hwnd) }.as_bool()
                && unsafe { GetWindowRect(hwnd, &mut frame) }.is_ok()
            {
                let mut view = state.view.get();
                view.moved_to((frame.left, frame.top));
                state.view.set(view);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let mut view = state.view.get();
            view.set_dpi((wparam.0 & 0xffff) as u32);
            // While the pin is dragged the pointer says where it is.
            let suggested = unsafe { (lparam.0 as *const RECT).as_ref() };
            if let (Some(frame), None) = (suggested, state.grab.get()) {
                view.moved_to((frame.left, frame.top));
            }
            state.view.set(view);
            place(hwnd, view);
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            unsafe {
                let _ = PostMessageW(hwnd, WM_CHECK_PLACE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_CHECK_PLACE => {
            let mut view = state.view.get();
            if work_area(hwnd).is_some_and(|work| view.bring_into(work)) {
                state.view.set(view);
                place(hwnd, view);
            }
            LRESULT(0)
        }
        WM_SAVED => {
            finish_save(hwnd, &state);
            LRESULT(0)
        }
        // Windows tells one window after the other and may stop waiting at any time, so the first
        // card or pin saves the images of all of them.
        WM_QUERYENDSESSION => {
            session_may_end();
            LRESULT(1)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                end_session(crate::toast::session_deadline());
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let repeated = crate::hotkey::is_auto_repeat(lparam.0);
            match command_for_key(wparam.0 as u32, ctrl, repeated) {
                Some(command) => {
                    run(hwnd, command);
                    LRESULT(0)
                }
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CONTEXTMENU => {
            // A key press (Menu key, Shift+F10) reports no position; use the corner.
            let at = match point_from(lparam) {
                (-1, -1) => {
                    let frame = state.view.get().window_rect();
                    (frame.left, frame.top)
                }
                point => point,
            };
            if let Some(command) = pick_command(hwnd, at) {
                run(hwnd, command);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            PINS.with(|pins| pins.borrow_mut().retain(|open| *open != hwnd.0 as isize));
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                // The window's own count: the image goes with the last one.
                Rc::decrement_strong_count(Rc::as_ptr(&state));
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn register() -> windows::core::Result<()> {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    if REGISTERED.load(Ordering::Acquire) {
        return Ok(());
    }
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS | CS_DROPSHADOW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: HINSTANCE::default(),
        hCursor: unsafe { LoadCursorW(HINSTANCE::default(), IDC_SIZEALL).unwrap_or_default() },
        lpszClassName: CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0
        && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
    {
        return Err(windows::core::Error::from_win32());
    }
    REGISTERED.store(true, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::{Sandbox, TempDir};
    use crate::toast::tests::TestCard;
    use crate::upload::tests::prepared;
    use std::time::Duration;
    use windows::Win32::System::Shutdown::ShutdownBlockReasonQuery;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows::core::PWSTR;

    /// A pin that stays hidden, taken while `folder` was the screenshots folder.
    fn hidden_pin(folder: &Path) -> HWND {
        let image = PinImage {
            pixels: vec![200; 2 * 2 * 4],
            width: 2,
            height: 2,
            origin: (0, 0),
            format: SaveFormat::Png,
            jpeg_quality: 90,
            save_directory: folder.to_owned(),
        };
        create(image).expect("a pin window")
    }

    fn custody_of(pin: HWND) -> Custody {
        state_of(pin).expect("the state of the pin").custody.get()
    }

    /// How many finished screenshots `folder` has.
    fn screenshots(folder: &Path) -> usize {
        let is_image = |file: &std::fs::DirEntry| {
            let path = file.path();
            path.extension().is_some_and(|extension| extension == "png")
        };
        std::fs::read_dir(folder).map_or(0, |files| files.flatten().filter(is_image).count())
    }

    fn is_open(pin: HWND) -> bool {
        unsafe { IsWindow(pin) }.as_bool()
    }

    fn send(pin: HWND, message: u32, wparam: usize, lparam: isize) {
        unsafe {
            SendMessageW(pin, message, WPARAM(wparam), LPARAM(lparam));
        }
    }

    /// Whether Windows knows a reason to wait for the pin at sign-out.
    fn holds_back_sign_out(pin: HWND) -> bool {
        let mut reason = [0u16; 256];
        let mut length = reason.len() as u32;
        unsafe { ShutdownBlockReasonQuery(pin, PWSTR(reason.as_mut_ptr()), &mut length) }.is_ok()
    }

    #[test]
    fn a_pin_with_the_only_copy_holds_back_the_quit_until_it_is_gone() {
        let sandbox = Sandbox::new("pin_unsaved");
        let pin = hidden_pin(sandbox.path());
        let state = state_of(pin).expect("the state of the pin");
        assert!(!has_unsaved());
        state.custody.set(Custody::OnlyCopy);
        assert!(has_unsaved());
        assert!(!saving());
        destroy(pin);
        assert!(!has_unsaved());
    }

    #[test]
    fn a_running_save_keeps_a_closed_pin_open_and_windows_waiting() {
        let sandbox = Sandbox::new("pin_closed_while_saving");
        let pin = hidden_pin(sandbox.path());
        let state = state_of(pin).expect("the state of the pin");
        state.custody.set(Custody::OnlyCopy);
        assert!(!holds_back_sign_out(pin));
        let file = sandbox.path().join("shot.png");
        let destination = Destination::Chosen(file.clone());
        start_save(pin, destination, SaveFormat::Png, false, true, None).expect("a save thread");
        assert!(holds_back_sign_out(pin));
        assert!(!has_unsaved(), "the save may still keep the image");

        // Alt+F4.
        send(pin, WM_CLOSE, 0, 0);
        assert!(is_open(pin));
        let mut msg = MSG::default();
        while saving() {
            unsafe {
                assert!(GetMessageW(&mut msg, None, 0, 0).0 > 0, "the save reports");
                DispatchMessageW(&msg);
            }
        }
        assert!(file.exists());
        assert_eq!(state.custody.get(), Custody::Saved);
        assert!(!is_open(pin), "a hidden pin goes with its last save");
    }

    #[test]
    fn the_end_of_the_session_saves_every_only_copy_before_it_waits_for_a_save() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end");
        // Where the card saves too.
        let folder = dir.path().join("shots");
        let _card = TestCard::open(prepared(&dir, SaveFormat::Png, None, b"an image"));
        let unsaved = hidden_pin(&folder);
        let state = state_of(unsaved).expect("the state of the pin");
        state.custody.set(Custody::OnlyCopy);
        let saving = hidden_pin(&folder);
        // Stands for a save to a drive that is gone. It fails once the images of the card and the
        // other pin are safe, and gives up on that after a while.
        let watched = folder.clone();
        let in_time = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&in_time);
        let job = SaveJob::start(saving, WM_SAVED, move || {
            let end = Instant::now() + Duration::from_secs(5);
            while screenshots(&watched) < 2 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            seen.store(screenshots(&watched) == 2, Ordering::Release);
            Err("the drive is gone".to_string())
        });
        let state = state_of(saving).expect("the state of the pin");
        state.saves.borrow_mut().push_back(Save {
            job: job.expect("a save thread"),
            notify: false,
            keep_on_failure: true,
            editor: None,
        });

        send(saving, WM_ENDSESSION, 1, 0);
        assert!(in_time.load(Ordering::Acquire));
        assert_eq!(screenshots(&folder), 3, "the image of the failed save too");
        for pin in [saving, unsaved] {
            assert_eq!(custody_of(pin), Custody::Saved);
            send(pin, WM_ENDSESSION, 1, 0);
        }
        assert_eq!(screenshots(&folder), 3, "each image once");
        destroy(unsaved);
        destroy(saving);
    }

    #[test]
    fn a_save_that_does_not_end_holds_up_the_session_only_until_the_deadline() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_stuck");
        let (folder, staging) = (dir.path().join("shots"), dir.path().join("staging"));
        let pin = hidden_pin(&folder);
        let release = add_stuck_save(pin);
        end_session_within(&staging, Instant::now() + Duration::from_millis(20));
        assert_eq!(screenshots(&staging), 1, "the image is safe");
        let state = state_of(pin).expect("the state of the pin");
        assert_eq!(state.saves.borrow().len(), 1, "the save still runs");
        // The message of an earlier save does not wait for this one.
        finish_save(pin, &state);
        assert_eq!(state.saves.borrow().len(), 1);
        drop(release);
        destroy(pin);
    }

    /// Gives a pin a save that ends, without success, when the returned sender is dropped, or
    /// after a while.
    fn add_stuck_save(pin: HWND) -> std::sync::mpsc::Sender<()> {
        let (release, stuck) = channel();
        let job = SaveJob::start(pin, WM_SAVED, move || {
            let _ = stuck.recv_timeout(Duration::from_secs(5));
            Err("the drive is gone".to_string())
        });
        let state = state_of(pin).expect("the state of the pin");
        state.saves.borrow_mut().push_back(Save {
            job: job.expect("a save thread"),
            notify: false,
            keep_on_failure: true,
            editor: None,
        });
        release
    }

    #[test]
    fn a_folder_that_does_not_answer_holds_up_the_session_only_until_the_deadline() {
        let dir = TempDir::new("pin_session_end_folder");
        let pin = hidden_pin(dir.path());
        let state = state_of(pin).expect("the state of the pin");
        let (release, stuck) = channel::<()>();
        let rescue = move || {
            let _ = stuck.recv_timeout(Duration::from_secs(5));
            Ok(PathBuf::new())
        };
        rescue_by(
            Instant::now() + Duration::from_millis(20),
            vec![(Owner::Pin(state), Box::new(rescue))],
        );
        assert_eq!(custody_of(pin), Custody::Glance, "not saved in time");
        assert!(release.send(()).is_ok(), "nobody waited for the folder");
        destroy(pin);
    }

    #[test]
    fn an_image_that_is_only_staged_is_still_the_only_copy() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_only_staged");
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"x").expect("a file in the way");
        let staging = dir.path().join("staging");
        let (unsaved, saving) = (hidden_pin(&blocked), hidden_pin(&blocked));
        let state = state_of(unsaved).expect("the state of the pin");
        state.custody.set(Custody::OnlyCopy);
        drop(add_stuck_save(saving));
        end_session_within(&staging, Instant::now() + Duration::from_secs(5));
        assert_eq!(screenshots(&staging), 2);
        for pin in [unsaved, saving] {
            assert_eq!(custody_of(pin), Custody::OnlyCopy);
            destroy(pin);
        }
    }

    #[test]
    fn a_session_that_ends_after_a_cancelled_attempt_saves_new_images_too() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_twice");
        let (folder, staging) = (dir.path().join("shots"), dir.path().join("staging"));
        let pins = [hidden_pin(&folder), hidden_pin(&folder)];
        let mut earlier = None;
        for (done, pin) in pins.into_iter().enumerate() {
            let state = state_of(pin).expect("the state of the pin");
            state.custody.set(Custody::OnlyCopy);
            let asked = unsafe { SendMessageW(pin, WM_QUERYENDSESSION, WPARAM(0), LPARAM(0)) };
            assert_eq!(asked.0, 1, "the session may end");
            let deadline = crate::toast::session_deadline();
            assert!(Some(deadline) > earlier, "a deadline of its own");
            earlier = Some(deadline);
            end_session_within(&staging, deadline);
            assert_eq!(screenshots(&folder), done + 1);
            std::thread::sleep(Duration::from_millis(20));
        }
        for pin in pins {
            destroy(pin);
        }
    }

    #[test]
    fn a_saved_pin_leaves_no_second_copy_at_the_end_of_the_session() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_saved");
        let (folder, staging) = (dir.path().join("shots"), dir.path().join("staging"));
        let pin = hidden_pin(&folder);
        // An earlier save failed, and this is the next attempt.
        let state = state_of(pin).expect("the state of the pin");
        state.custody.set(Custody::OnlyCopy);
        let destination = Destination::Chosen(dir.path().join("chosen.png"));
        start_save(pin, destination, SaveFormat::Png, false, true, None).expect("a running save");
        end_session_within(&staging, Instant::now() + Duration::from_secs(5));
        assert_eq!(custody_of(pin), Custody::Saved);
        assert!(dir.path().join("chosen.png").exists());
        assert_eq!((screenshots(&folder), screenshots(&staging)), (0, 0));
        // The user cancels the end of the session, and the message of the save arrives.
        send(pin, WM_SAVED, 0, 0);
        assert!(!is_open(pin), "nothing is left to do for a hidden pin");
    }

    #[test]
    fn without_a_staging_folder_a_pin_goes_straight_to_the_screenshots() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_unstaged");
        let folder = dir.path().join("shots");
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"x").expect("a file in the way");
        let (saved, lost) = (hidden_pin(&folder), hidden_pin(&blocked));
        for pin in [saved, lost] {
            let state = state_of(pin).expect("the state of the pin");
            state.custody.set(Custody::OnlyCopy);
        }
        let saving = hidden_pin(&folder);
        let release = add_stuck_save(saving);
        end_session_within(&blocked, Instant::now() + Duration::from_secs(1));
        assert_eq!(
            screenshots(&folder),
            2,
            "also that of a save without an end"
        );
        for pin in [saved, saving] {
            assert_eq!(custody_of(pin), Custody::Saved);
        }
        assert_eq!(custody_of(lost), Custody::OnlyCopy, "no folder took it");
        drop(release);
        for pin in [saved, lost, saving] {
            destroy(pin);
        }
    }

    #[test]
    fn a_card_that_hears_first_of_the_end_of_the_session_saves_the_pins_too() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_session_end_card");
        let folder = dir.path().join("shots");
        let card = TestCard::open(prepared(&dir, SaveFormat::Png, None, b"an image"));
        let (unsaved, glance) = (hidden_pin(&folder), hidden_pin(&folder));
        let state = state_of(unsaved).expect("the state of the pin");
        state.custody.set(Custody::OnlyCopy);
        card.end_session();
        assert_eq!(custody_of(unsaved), Custody::Saved);
        assert_eq!(custody_of(glance), Custody::Glance);
        assert_eq!(
            screenshots(&folder),
            2,
            "nobody asked for a file of the other"
        );
        destroy(unsaved);
        destroy(glance);
    }

    #[test]
    fn only_a_new_press_of_escape_closes_a_pin() {
        let sandbox = Sandbox::new("pin_escape");
        let pin = hidden_pin(sandbox.path());
        let escape = usize::from(VK_ESCAPE.0);
        send(pin, WM_KEYDOWN, escape, 1 << 30);
        assert!(
            is_open(pin),
            "the key was down before the pin had the keyboard"
        );
        send(pin, WM_KEYDOWN, escape, 0);
        assert!(!is_open(pin));
    }
}
