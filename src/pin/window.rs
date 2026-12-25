//! The pin windows: creating them, painting the image, and the mouse and key handling that
//! moves, zooms, copies, saves and closes them. Window glue that only a desktop can exercise;
//! where a pin is, how it zooms, which keys it answers to, what its menu holds and where a
//! failed save is reported is decided and tested in the parent module.
use super::{
    FailureReport, PinCommand, PinImage, PinView, command_for_id, command_for_key, menu_labels,
    next_pin, wheel_steps,
};
use crate::capture::Rect;
use crate::save::{Destination, SaveJob};
use crate::settings::SaveFormat;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, COLORONCOLOR, CreateSolidBrush,
    DIB_RGB_COLORS, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HALFTONE, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    PAINTSTRUCT, RGBQUAD, SRCCOPY, SetStretchBltMode, StretchDIBits,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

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
}

struct Save {
    job: SaveJob,
    /// Show a notification when the file is written.
    notify: bool,
    /// The editor that asked for it; null when the user saved from the pin.
    editor: HWND,
}

thread_local! { static PINS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) }; }
// The pin that had the keyboard focus last.
thread_local! { static LAST_FOCUSED: Cell<isize> = const { Cell::new(0) }; }
static SAVE_FAILED: AtomicBool = AtomicBool::new(false);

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

/// Saves `image` for the window `editor`, which can close right away. A hidden pin carries the
/// image until the file is written; `notify` announces it then.
pub fn save(
    image: PinImage,
    destination: Destination,
    format: SaveFormat,
    notify: bool,
    editor: HWND,
) -> Result<(), String> {
    let hwnd = create(image)?;
    start_save(hwnd, destination, format, notify, editor).inspect_err(|_| destroy(hwnd))
}

/// Whether a save is running.
pub fn saving() -> bool {
    PINS.with(|pins| pins.borrow().clone())
        .into_iter()
        .filter_map(|pin| state_of(HWND(pin as *mut _)))
        .any(|state| !state.saves.borrow().is_empty())
}

/// Takes the note that a save failed and left the only copy of its image in a pin.
pub fn take_failed_save() -> bool {
    SAVE_FAILED.swap(false, Ordering::AcqRel)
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
        // A dialog that a pin has open takes the keyboard for it.
        crate::ui::bring_to_front(unsafe { GetLastActivePopup(HWND(pin as *mut _)) });
    }
}

/// Closes the pins on the screen as Esc does. An image that is still being saved is kept until
/// that is done.
pub fn close_shown() {
    for pin in shown() {
        close(HWND(pin as *mut _));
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

/// Closes the pin, or only hides it while the image is being saved: if that fails, it is needed
/// again.
fn close(hwnd: HWND) {
    if state_of(hwnd).is_some_and(|state| !state.saves.borrow().is_empty()) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    } else {
        destroy(hwnd);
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
    if let Err(error) = start_save(hwnd, destination, format, false, HWND::default()) {
        crate::ui::error(hwnd, crate::i18n::t("Save failed"), &error);
    }
}

/// Starts saving the image of a pin in the background; [`finish_save`] follows.
fn start_save(
    hwnd: HWND,
    destination: Destination,
    format: SaveFormat,
    notify: bool,
    editor: HWND,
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
        editor,
    });
    Ok(())
}

/// Reports how the oldest save ended. A hidden pin is done after its last save, unless it has
/// to show the image of one that failed.
fn finish_save(hwnd: HWND, state: &State) {
    let finished = state.saves.borrow_mut().pop_front();
    let Some(save) = finished else {
        return;
    };
    let visible = || unsafe { IsWindowVisible(hwnd) }.as_bool();
    match save.job.finish() {
        Ok(path) if save.notify => crate::tray::show_saved_notification(&path),
        Ok(_) => {}
        Err(error) => {
            let title = crate::i18n::t("Save failed");
            let report = FailureReport::of(unsafe { IsWindow(save.editor) }.as_bool(), visible());
            let message = report.message(&error);
            if report == FailureReport::Editor {
                crate::overlay::OverlayState::show_action_error(save.editor, title, &message);
            } else {
                if report == FailureReport::RevealedPin {
                    SAVE_FAILED.store(true, Ordering::Release);
                    reveal(hwnd);
                }
                crate::ui::error(hwnd, title, &message);
            }
        }
    }
    if !visible() && state.saves.borrow().is_empty() {
        destroy(hwnd);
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
        WM_LBUTTONDBLCLK => {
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
        // The session ends and the process with it: let the files be written first.
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                let saves = std::mem::take(&mut *state.saves.borrow_mut());
                drop(saves);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            match command_for_key(wparam.0 as u32, ctrl) {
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
