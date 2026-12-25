//! Upload toasts: small Windows 11 cards in the bottom-right corner that show
//! progress, then the share link with **Copy** / **Open** / **Delete** (the link is
//! also copied automatically), or the error with **Try again** / **Save**. Every upload
//! has its own card, stacked above the earlier ones. A card never takes focus and lives
//! on the UI thread after the editor has closed. What it shows and when it may go is
//! decided in [`crate::upload::card`]; this is its window.
use crate::upload::card::{self, Action, Card, Closing, Detail, Next, Slot};
use crate::upload::{Prepared, SendFailure, Uploaded, WM_UPLOAD_DONE, WM_UPLOAD_PROGRESS};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush,
    DRAW_TEXT_FORMAT, DeleteDC, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HDC, HGDIOBJ,
    HMONITOR, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, PAINTSTRUCT, SRCCOPY, SelectObject,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::UI::Accessibility::IAccPropServices;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("isolmaSS_UploadToast");
const WIDTH: i32 = 380;
const HEIGHT: i32 = 112;
/// Height of the failed card with a two-line detail, before it grows further.
const HEIGHT_FAILED: i32 = 132;
/// What each note under the detail adds to the height.
const HEIGHT_NOTE: i32 = 20;
/// Distance from the edges of the work area.
const MARGIN: i32 = 12;
/// Distance between two cards.
const GAP: i32 = 8;
const TIMER_ANIMATE: usize = 1;
const TIMER_CLOSE: usize = 2;
const TIMER_COPIED: usize = 3;
/// How long the Copy button reads "Copied".
const COPIED_MS: u32 = 1500;
const FADE_IN_MS: u32 = 150;
const FADE_OUT_MS: u32 = 100;
/// The toast rises this far (96-DPI pixels) while it fades in.
const SLIDE_PX: i32 = 8;
/// `WM_MOUSELEAVE`, delivered after `TrackMouseEvent(TME_LEAVE)`.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// How long a shutdown or sign-out waits for all running saves and uploads together.
const SESSION_END_WAIT: Duration = Duration::from_secs(20);

thread_local! {
    /// The cards whose windows exist, oldest first.
    static CARDS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
    /// When the cards stop waiting for their uploads because the session ends.
    static SESSION_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Requests of all cards that are still running or whose result no card has handled yet.
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// True while an upload is on the wire or a cancelled one is being withdrawn; quitting or
/// installing an update then would cut it off.
pub fn upload_in_flight() -> bool {
    IN_FLIGHT.load(Ordering::Acquire) > 0
}

/// Counts one running request until dropped, then wakes the main loop
/// so that a quit deferred for the upload can finish.
struct InFlight;

impl InFlight {
    fn begin() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        crate::tray::notify_tray_wakeup();
    }
}

enum JobResult {
    Sent(Result<Uploaded, SendFailure>),
    /// The link whose image was to be deleted, and how that went.
    Deleted(String, Result<(), String>),
}

/// The request a card waits for. It counts as in flight until the card has handled the
/// result, so quitting never overtakes a link, a failure or a withdrawal.
struct Job {
    results: Receiver<JobResult>,
    /// Stops an upload whose image is still being sent.
    cancel: Arc<AtomicBool>,
    _in_flight: InFlight,
}

/// A fade (and, when entering, a slide) in progress.
#[derive(Clone, Copy)]
struct Motion {
    started: Instant,
    leaving: bool,
    /// Opacity the fade-out starts from.
    from: u8,
}

impl Motion {
    fn elapsed_ms(&self) -> u32 {
        u32::try_from(self.started.elapsed().as_millis()).unwrap_or(u32::MAX)
    }
}

struct State {
    prepared: Prepared,
    card: Card,
    job: Option<Job>,
    frame: u32,
    dpi: u32,
    hot: Option<Action>,
    pressed: Option<Action>,
    hovering: bool,
    /// Created layered, so it fades and slides; false when the user turned
    /// client-area animation off.
    animated: bool,
    motion: Option<Motion>,
    /// The Copy button reads "Copied" until `TIMER_COPIED` fires.
    copied_flash: bool,
    /// Where a press on the card body started, in client pixels, until it ends or turns
    /// into a drag.
    drag_press: Option<POINT>,
    /// The copy of the uploaded image that drops receive, made by the card's first drag.
    staged: Option<PathBuf>,
    /// A drop target has accepted that copy.
    dropped: bool,
    /// A drag or a question about the card runs its own message loop; the card stays until
    /// it ends.
    held: bool,
    /// Holds the annotation that makes the window a live region for screen readers.
    live_region: Option<IAccPropServices>,
}

impl State {
    /// A fade-out is running; the card no longer reacts to the pointer.
    fn closing(&self) -> bool {
        self.motion.is_some_and(|motion| motion.leaving)
    }

    /// The progress bar is the moving segment. Only then do frames need repaints.
    fn indeterminate(&self) -> bool {
        self.card.bar() == Some(None)
    }
}

/// The state behind a card's window, `None` once the window is gone. Nothing may hold on to
/// it across a call that pumps messages or can destroy the window.
fn state_of<'a>(hwnd: HWND) -> Option<&'a mut State> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State).as_mut() }
}

/// The windows of all cards, oldest first, including closed ones that wait for a request.
fn open_cards() -> Vec<HWND> {
    CARDS.with_borrow(|cards| {
        cards
            .iter()
            .map(|slot| HWND(slot.window as *mut _))
            .collect()
    })
}

fn scale(value: i32, dpi: u32) -> i32 {
    value * dpi as i32 / 96
}

/// Ease-out cubic: share of an animation done `elapsed_ms` into `duration_ms`.
fn eased(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let progress = (elapsed_ms as f32 / duration_ms as f32).clamp(0.0, 1.0);
    1.0 - (1.0 - progress).powi(3)
}

/// Opacity, 0..=255, of a fade-in `elapsed_ms` after it started.
fn fade_in_alpha(elapsed_ms: u32) -> u8 {
    (255.0 * eased(elapsed_ms, FADE_IN_MS)).round() as u8
}

/// Opacity, 0..=255, of a fade-out that started at `from`.
fn fade_out_alpha(from: u8, elapsed_ms: u32) -> u8 {
    let remaining = 1.0 - (elapsed_ms as f32 / FADE_OUT_MS as f32).clamp(0.0, 1.0);
    (from as f32 * remaining).round() as u8
}

/// Pixels a fade-in still has to rise `elapsed_ms` after it started.
fn slide_offset(elapsed_ms: u32, distance: i32) -> i32 {
    (distance as f32 * (1.0 - eased(elapsed_ms, FADE_IN_MS))).round() as i32
}

/// Per-mille of `total` that `sent` covers; an empty body counts as done.
fn permille(sent: u64, total: u64) -> u16 {
    if total == 0 {
        return 1000;
    }
    (sent.min(total) * 1000 / total) as u16
}

/// Whether the user allows animation inside windows (Settings > Accessibility).
fn animations_enabled() -> bool {
    use windows::Win32::Foundation::BOOL;
    let mut enabled = BOOL(1);
    let queried = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    queried.is_err() || enabled.as_bool()
}

/// Starts uploading `prepared` and shows its card near `anchor` (screen coordinates, used
/// to pick the monitor), above the cards that are already open. After an error nothing was
/// started, and the caller still has the capture.
pub fn show_upload(prepared: Prepared, anchor: POINT) -> Result<(), String> {
    create(prepared, anchor)
        .map_err(|error| crate::i18n::tf("Could not start the upload: {}", &[&error]))
}

/// Destroys the open cards at once, without their fade-out; the app is quitting. A
/// screenshot that exists nowhere else is saved first.
pub fn close_now() {
    for hwnd in open_cards() {
        if let Some(state) = state_of(hwnd) {
            rescue(state);
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Pumps messages until every card is gone. Used by one-shot
/// command-line captures, whose process would otherwise end mid-upload.
pub fn wait_until_closed() {
    let mut msg = MSG::default();
    while CARDS.with_borrow(|cards| !cards.is_empty()) {
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if status <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Copies the link of the last upload again, for the tray menu.
pub fn copy_last_link(owner: HWND) {
    let Some(link) = crate::upload::last_link() else {
        return;
    };
    match crate::clipboard::copy_text_to_clipboard(Some(owner), &link) {
        Ok(()) => crate::tray::show_notification(crate::i18n::t("Link copied"), &link),
        Err(error) => {
            crate::tray::show_notification(crate::i18n::t("Copy failed"), &error.to_string());
        }
    }
}

/// Whether the tray menu can offer to try a failed upload again.
pub fn has_failed_upload() -> bool {
    newest_failed().is_some()
}

/// Tries the most recent failed upload again, for the tray menu.
pub fn retry_failed_upload() {
    if let Some(hwnd) = newest_failed()
        && let Some(state) = state_of(hwnd)
    {
        retry_upload(hwnd, state);
    }
}

fn newest_failed() -> Option<HWND> {
    open_cards().into_iter().rev().find(|&hwnd| {
        state_of(hwnd).is_some_and(|state| state.card.retryable() && !state.closing())
    })
}

fn create(prepared: Prepared, anchor: POINT) -> windows::core::Result<()> {
    register()?;
    let animated = animations_enabled();
    let (work, dpi) =
        monitor_metrics(unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) });
    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    if animated {
        ex_style |= WS_EX_LAYERED;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS,
            &HSTRING::from(crate::i18n::t("isolmaSS upload")),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            HINSTANCE::default(),
            None,
        )
    }?;
    let state = Box::into_raw(Box::new(State {
        card: prepared.card(),
        prepared,
        job: None,
        frame: 0,
        dpi,
        hot: None,
        pressed: None,
        hovering: false,
        animated,
        motion: animated.then(|| Motion {
            started: Instant::now(),
            leaving: false,
            from: 0,
        }),
        copied_flash: false,
        drag_press: None,
        staged: None,
        dropped: false,
        held: false,
        live_region: live_region(hwnd),
    }));
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
    }
    CARDS.with_borrow_mut(|cards| cards.push(slot_on(hwnd, work, dpi)));
    add_drag_tip(hwnd);
    apply_frame_theme(hwnd);
    unsafe {
        // Rounded corners need Windows 11; Windows 10 rejects the attribute
        // and keeps its square frame.
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&DWMWCP_ROUND).cast(),
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        // A card can stay for a while and must not end up in the next capture.
        if card::excludable_from_capture(crate::theme::read_build_number()) {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
    }
    if animated {
        set_alpha(hwnd, 0);
    }
    if let Some(state) = state_of(hwnd) {
        start_upload(hwnd, state);
    }
    Ok(())
}

/// The work area and the DPI of a monitor.
fn monitor_metrics(monitor: HMONITOR) -> (RECT, u32) {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }
    };
    let (mut dpi, mut dpi_y) = (96, 96);
    let measured = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) };
    (work, if measured.is_ok() { dpi.max(96) } else { 96 })
}

/// The place of a card of still unknown height in the bottom-right corner of `work`.
fn slot_on(hwnd: HWND, work: RECT, dpi: u32) -> Slot {
    let margin = scale(MARGIN, dpi);
    Slot {
        window: hwnd.0 as isize,
        left: work.right - margin - scale(WIDTH, dpi),
        work,
        margin,
        gap: scale(GAP, dpi),
        height: 0,
        shown: true,
        bottom: i32::MIN,
    }
}

fn slot_of(hwnd: HWND) -> Option<Slot> {
    CARDS.with_borrow(|cards| {
        cards
            .iter()
            .find(|slot| slot.window == hwnd.0 as isize)
            .copied()
    })
}

/// Changes the place of one card and moves every card that makes or takes room for it.
fn update_slot(hwnd: HWND, change: impl FnOnce(&mut Slot)) {
    let moved = CARDS.with_borrow_mut(|cards| {
        if let Some(slot) = cards.iter_mut().find(|slot| slot.window == hwnd.0 as isize) {
            change(slot);
        }
        card::restack(cards)
    });
    move_cards(&moved);
}

fn move_cards(moved: &[Slot]) {
    for slot in moved {
        unsafe {
            let _ = SetWindowPos(
                HWND(slot.window as *mut _),
                HWND::default(),
                slot.left,
                slot.bottom - slot.height,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Follows a change of the monitors, their work areas or their scaling.
fn relocate(hwnd: HWND, state: &mut State) {
    let (work, dpi) = monitor_metrics(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) });
    state.dpi = dpi;
    update_slot(hwnd, |slot| {
        *slot = Slot {
            height: slot.height,
            shown: slot.shown,
            ..slot_on(hwnd, work, dpi)
        };
    });
    if !state.closing() && slot_of(hwnd).is_some_and(|slot| slot.shown) {
        refresh(hwnd, state);
    }
}

fn set_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Moves and sizes the toast to its resting place, raised by whatever is left
/// of the entrance slide.
fn place(hwnd: HWND, state: &State, flags: SET_WINDOW_POS_FLAGS) {
    let Some(slot) = slot_of(hwnd) else {
        return;
    };
    let lift = state
        .motion
        .filter(|motion| !motion.leaving)
        .map_or(0, |motion| {
            slide_offset(motion.elapsed_ms(), scale(SLIDE_PX, state.dpi))
        });
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            slot.left,
            slot.bottom - slot.height + lift,
            scale(WIDTH, state.dpi),
            slot.height,
            SWP_NOACTIVATE | flags,
        );
    }
}

/// Brings the window in line with its card: size, place, timers and pixels.
fn refresh(hwnd: HWND, state: &State) {
    let content = state.card.content();
    let height = match &content.detail {
        Detail::Problem(reason) => failed_height(hwnd, state.dpi, reason),
        _ => scale(HEIGHT + HEIGHT_NOTE * content.notes.len() as i32, state.dpi),
    };
    update_slot(hwnd, |slot| slot.height = height);
    run_animation(hwnd, state);
    arm_close(hwnd, state);
    // Another topmost window may have been activated meanwhile; the card
    // must be visible without taking focus.
    place(hwnd, state, SWP_SHOWWINDOW);
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// Runs the frame timer only while something moves.
fn run_animation(hwnd: HWND, state: &State) {
    unsafe {
        if state.motion.is_some() || state.indeterminate() {
            SetTimer(hwnd, TIMER_ANIMATE, 30, None);
        } else {
            let _ = KillTimer(hwnd, TIMER_ANIMATE);
        }
    }
}

/// Matches the DWM frame (border and shadow tint) to the current app theme.
fn apply_frame_theme(hwnd: HWND) {
    let dark = (crate::theme::theme() == crate::theme::Theme::Dark) as u32;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Makes the window a live region, whose text screen readers read when it changes.
pub(crate) fn live_region(hwnd: HWND) -> Option<IAccPropServices> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{
        Assertive, CAccPropServices, LiveSetting_Property_GUID,
    };
    use windows::core::VARIANT;
    let services: IAccPropServices =
        unsafe { CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER) }.ok()?;
    unsafe {
        services.SetHwndProp(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            LiveSetting_Property_GUID,
            &VARIANT::from(Assertive.0),
        )
    }
    .ok()?;
    Some(services)
}

/// Tells screen readers about the card's new content. The card never has the focus, so
/// nothing else would make them read it.
fn announce(hwnd: HWND, state: &State) {
    use windows::Win32::UI::Accessibility::NotifyWinEvent;
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(state.card.announcement()));
        NotifyWinEvent(
            EVENT_OBJECT_LIVEREGIONCHANGED,
            hwnd,
            OBJID_CLIENT.0,
            CHILDID_SELF as i32,
        );
    }
}

/// Runs `work` on a background thread and has the card wait for its result. `work` gets the
/// flag that is set when the user cancels.
fn start_job(
    hwnd: HWND,
    state: &mut State,
    work: impl FnOnce(&AtomicBool) -> JobResult + Send + 'static,
) -> std::io::Result<()> {
    let (sender, results) = std::sync::mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let window = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("isolmass-upload".into())
        .spawn(move || {
            // `work` has dropped its share of the image file when the result goes out, so
            // the file is deleted as soon as the card is done with it.
            let result = work(&flag);
            let _ = sender.send(result);
            unsafe {
                let _ = PostMessageW(HWND(window as *mut _), WM_UPLOAD_DONE, WPARAM(0), LPARAM(0));
            }
        })?;
    state.job = Some(Job {
        results,
        cancel,
        _in_flight: InFlight::begin(),
    });
    // Windows shows this when a shutdown or sign-out has to wait in `end_session`. Without a
    // reason it ends an app that shows no window after five seconds.
    unsafe {
        let _ = ShutdownBlockReasonCreate(
            hwnd,
            &HSTRING::from(crate::i18n::t("A screenshot upload is in progress.")),
        );
    }
    Ok(())
}

fn retry_upload(hwnd: HWND, state: &mut State) {
    state.prepared.renew_keys();
    start_upload(hwnd, state);
}

fn start_upload(hwnd: HWND, state: &mut State) {
    state.card.restart();
    state.frame = 0;
    refresh(hwnd, state);
    let prepared = state.prepared.clone();
    let window = hwnd.0 as usize;
    let started = start_job(hwnd, state, move |cancel| {
        let report = |sent: u64, total: u64| unsafe {
            let _ = PostMessageW(
                HWND(window as *mut _),
                WM_UPLOAD_PROGRESS,
                WPARAM(permille(sent, total) as usize),
                LPARAM(0),
            );
        };
        JobResult::Sent(crate::upload::send(&prepared, Some(&report), cancel))
    });
    if let Err(error) = started {
        let failure = SendFailure {
            reason: crate::i18n::tf("Could not start the upload: {}", &[&error]),
            maybe_stored: false,
        };
        settle(hwnd, state, JobResult::Sent(Err(failure)));
    }
}

/// Deletes the image behind `url`, for the Delete button or to withdraw a cancelled upload.
fn start_delete(hwnd: HWND, state: &mut State, url: String) {
    let prepared = state.prepared.clone();
    let target = url.clone();
    let started = start_job(hwnd, state, move |_| {
        let outcome = crate::upload::delete(&prepared, &target);
        JobResult::Deleted(target, outcome)
    });
    if let Err(error) = started {
        settle(hwnd, state, JobResult::Deleted(url, Err(error.to_string())));
    }
}

/// Hands the result of the finished request to the card and does what follows from it. May
/// destroy the window, so the caller must not touch `state` afterwards.
fn settle(hwnd: HWND, state: &mut State, result: JobResult) {
    state.job = None;
    unsafe {
        let _ = ShutdownBlockReasonDestroy(hwnd);
    }
    let next = match result {
        JobResult::Sent(outcome) => {
            if let Err(failure) = &outcome {
                crate::diagnostics::record("upload", &failure.reason);
            }
            let next = state.card.sent(outcome);
            if let Some(url) = state.card.link().map(str::to_owned) {
                crate::upload::remember_link(&url);
                let copied = crate::clipboard::copy_text_to_clipboard(Some(hwnd), &url).is_ok();
                state.card.set_copied(copied);
            }
            next
        }
        JobResult::Deleted(url, outcome) => {
            match &outcome {
                Ok(()) => crate::upload::forget_link(&url),
                Err(error) => crate::diagnostics::record("upload deletion", error),
            }
            state.card.deleted(url, outcome)
        }
    };
    match next {
        Next::Show => {
            // A closed card comes back, wherever its fade-out was.
            if state.closing() {
                state.motion = None;
            }
            if state.animated && state.motion.is_none() {
                set_alpha(hwnd, 255);
            }
            update_slot(hwnd, |slot| slot.shown = true);
            refresh(hwnd, state);
            announce(hwnd, state);
        }
        Next::Delete(url) => start_delete(hwnd, state, url),
        // A fade-out that is still running destroys the window at its end.
        Next::Close if state.closing() => {}
        Next::Close => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
}

/// Saves the screenshot of a card that goes away because the app ends.
fn rescue(state: &mut State) {
    if !state.card.holds_only_copy() {
        return;
    }
    match state.prepared.rescue() {
        Ok(_) => state.card.rescued(),
        Err(error) => crate::diagnostics::record("upload rescue", &error),
    }
}

/// The cards whose screenshots exist nowhere else, for the end of the session. Their encoded
/// files stay for a day from now, also if the process ends before they are saved.
pub fn cards_at_risk() -> Vec<(HWND, Prepared)> {
    open_cards()
        .into_iter()
        .filter_map(|card| {
            let state = state_of(card).filter(|state| state.card.holds_only_copy())?;
            state.prepared.keep_for_the_sweep();
            Some((card, state.prepared.clone()))
        })
        .collect()
}

/// The screenshot of a card from [`cards_at_risk`] is saved.
pub fn card_rescued(card: HWND) {
    if let Some(state) = state_of(card) {
        state.card.rescued();
    }
}

/// When the end of the session stops waiting for saves and uploads. It is set by the first card
/// or pin that asks.
pub fn session_deadline() -> Instant {
    SESSION_DEADLINE.get().unwrap_or_else(|| {
        let deadline = Instant::now() + SESSION_END_WAIT;
        SESSION_DEADLINE.set(Some(deadline));
        deadline
    })
}

/// Gives the next end of the session a deadline of its own.
pub fn forget_session_deadline() {
    SESSION_DEADLINE.set(None);
}

/// Windows is shutting down or the user is signing out, and the process ends when this
/// returns. Windows tells one window after the other and may stop waiting at any time, so the
/// first card or pin makes the screenshots of all of them safe; then a running upload, or the
/// withdrawal of a cancelled one, gets a limited time.
fn end_session(hwnd: HWND) {
    let deadline = session_deadline();
    crate::pin::end_session(deadline);
    while let Some(state) = state_of(hwnd) {
        let left = deadline.saturating_duration_since(Instant::now());
        let Some(Ok(result)) = state.job.as_ref().map(|job| job.results.recv_timeout(left)) else {
            break;
        };
        settle(hwnd, state, result);
    }
}

/// Height of the failed card. The detail gets the lines its message needs,
/// two to six, and the card grows by the lines beyond two.
fn failed_height(hwnd: HWND, dpi: u32, detail: &str) -> i32 {
    use windows::Win32::Graphics::Gdi::{
        DT_CALCRECT, DT_EDITCONTROL, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DrawTextW, GetDC,
        ReleaseDC,
    };
    let base = scale(HEIGHT_FAILED, dpi);
    let hdc = unsafe { GetDC(hwnd) };
    if hdc.is_invalid() {
        return base;
    }
    let width = scale(WIDTH, dpi) - scale(48, dpi) - scale(16, dpi);
    let measure = |text: &str, format: DRAW_TEXT_FORMAT| {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        unsafe {
            DrawTextW(
                hdc,
                &mut wide,
                &mut rect,
                format | DT_CALCRECT | DT_NOPREFIX,
            );
        }
        rect.bottom
    };
    let (line, wrapped) =
        crate::drawing::with_font(hdc, -scale(crate::theme::FONT_BODY_PX, dpi), 400, || {
            (
                measure("Ag", DT_SINGLELINE),
                measure(detail, DT_WORDBREAK | DT_EDITCONTROL),
            )
        });
    unsafe {
        ReleaseDC(hwnd, hdc);
    }
    if line <= 0 {
        return base;
    }
    let lines = ((wrapped + line / 2) / line).clamp(2, 6);
    base + (lines - 2) * line
}

/// Does what the close button stands for in the card's phase.
fn request_close(hwnd: HWND) {
    let Some(state) = state_of(hwnd).filter(|state| !state.held) else {
        return;
    };
    match state.card.closing() {
        Closing::Now => close(hwnd, state),
        Closing::AfterRequest => {
            if let Some(job) = &state.job {
                job.cancel.store(true, Ordering::Release);
            }
            state.card.dismiss();
            update_slot(hwnd, |slot| slot.shown = false);
            close(hwnd, state);
        }
        Closing::AfterConfirmation => {
            let question = state.card.discard_question();
            let discard = hold(hwnd, || {
                crate::ui::confirm_action(
                    hwnd,
                    crate::i18n::t("Discard this screenshot?"),
                    question,
                    crate::i18n::t("Discard"),
                    true,
                )
            });
            // The tray menu may have started another attempt in the meantime.
            if discard
                && let Some(state) = state_of(hwnd)
                && state.card.closing() == Closing::AfterConfirmation
            {
                close(hwnd, state);
            }
        }
    }
}

/// Runs `modal`, which pumps messages, while the card stays open.
fn hold<T>(hwnd: HWND, modal: impl FnOnce() -> T) -> T {
    if let Some(state) = state_of(hwnd) {
        state.held = true;
        arm_close(hwnd, state);
    }
    let result = modal();
    if let Some(state) = state_of(hwnd) {
        state.held = false;
        state.hovering = false;
        state.hot = None;
        state.pressed = None;
        arm_close(hwnd, state);
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
    result
}

/// Takes the card off the screen, fading when it is animated. Callers must not touch
/// `state` afterwards.
fn close(hwnd: HWND, state: &mut State) {
    if state.held || state.closing() {
        return;
    }
    if !state.animated {
        vanish(hwnd, state);
        return;
    }
    let from = match state.motion {
        Some(motion) => fade_in_alpha(motion.elapsed_ms()),
        None => 255,
    };
    state.motion = Some(Motion {
        started: Instant::now(),
        leaving: true,
        from,
    });
    unsafe {
        let _ = KillTimer(hwnd, TIMER_CLOSE);
    }
    run_animation(hwnd, state);
    place(hwnd, state, SET_WINDOW_POS_FLAGS(0));
}

/// The card is off the screen: its window goes, or stays hidden while a request is still
/// running, because the result may bring it back. Callers must not touch `state` afterwards.
fn vanish(hwnd: HWND, state: &mut State) {
    unsafe {
        if state.job.is_none() {
            let _ = DestroyWindow(hwnd);
            return;
        }
        state.motion = None;
        run_animation(hwnd, state);
        let _ = KillTimer(hwnd, TIMER_CLOSE);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Steps the fade and slide. Can destroy the window when a fade-out is over, so
/// the caller must not touch `state` afterwards.
fn advance_motion(hwnd: HWND, state: &mut State) {
    let Some(motion) = state.motion else {
        return;
    };
    let elapsed = motion.elapsed_ms();
    if motion.leaving {
        if elapsed >= FADE_OUT_MS {
            vanish(hwnd, state);
        } else {
            set_alpha(hwnd, fade_out_alpha(motion.from, elapsed));
        }
        return;
    }
    if elapsed >= FADE_IN_MS {
        state.motion = None;
        set_alpha(hwnd, 255);
        run_animation(hwnd, state);
    } else {
        set_alpha(hwnd, fade_in_alpha(elapsed));
    }
    place(hwnd, state, SET_WINDOW_POS_FLAGS(0));
}

fn arm_close(hwnd: HWND, state: &State) {
    unsafe {
        match state.card.auto_close_ms() {
            Some(delay) if !state.hovering && !state.held => {
                SetTimer(hwnd, TIMER_CLOSE, delay, None);
            }
            _ => {
                let _ = KillTimer(hwnd, TIMER_CLOSE);
            }
        }
    }
}

/// The buttons of the current phase with their labels and places, right to left.
fn buttons(state: &State, client: RECT) -> Vec<(Action, &'static str, RECT)> {
    let dpi = state.dpi;
    let mut right = client.right - scale(16, dpi);
    state
        .card
        .buttons()
        .iter()
        .map(|&action| {
            let (label, width) = match action {
                Action::Close => {
                    let corner = RECT {
                        left: client.right - scale(40, dpi),
                        top: scale(8, dpi),
                        right: client.right - scale(8, dpi),
                        bottom: scale(40, dpi),
                    };
                    return (action, "", corner);
                }
                Action::Open => (crate::i18n::t("Open"), 72),
                Action::Copy if state.copied_flash => (crate::i18n::t("Copied"), 96),
                Action::Copy => (crate::i18n::t("Copy"), 96),
                Action::Delete => (crate::i18n::t("Delete"), 80),
                Action::Retry => (crate::i18n::t("Try again"), 112),
                Action::Save => (crate::i18n::t("Save"), 88),
            };
            let rect = RECT {
                left: right - scale(width, dpi),
                top: client.bottom - scale(44, dpi),
                right,
                bottom: client.bottom - scale(12, dpi),
            };
            right = rect.left - scale(8, dpi);
            (action, label, rect)
        })
        .collect()
}

fn hit(state: &State, hwnd: HWND, point: POINT) -> Option<Action> {
    if state.closing() {
        return None;
    }
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    buttons(state, client)
        .into_iter()
        .find(|(_, _, rect)| {
            point.x >= rect.left
                && point.x < rect.right
                && point.y >= rect.top
                && point.y < rect.bottom
        })
        .map(|(action, _, _)| action)
}

fn run(hwnd: HWND, action: Action) {
    let Some(state) = state_of(hwnd) else {
        return;
    };
    match action {
        Action::Close => request_close(hwnd),
        Action::Copy => {
            if let Some(url) = state.card.link().map(str::to_owned) {
                let copied = crate::clipboard::copy_text_to_clipboard(Some(hwnd), &url).is_ok();
                state.card.set_copied(copied);
                state.copied_flash = copied;
            }
            if state.copied_flash {
                unsafe {
                    SetTimer(hwnd, TIMER_COPIED, COPIED_MS, None);
                }
            }
            arm_close(hwnd, state);
        }
        Action::Open => {
            if let Some(url) = state.card.link() {
                if let Err(error) = crate::upload::open_link(url) {
                    crate::tray::show_notification(
                        crate::i18n::t("Could not open the link"),
                        &error,
                    );
                }
                close(hwnd, state);
            }
        }
        Action::Delete => {
            let confirmed = hold(hwnd, || {
                crate::ui::confirm_action(
                    hwnd,
                    crate::i18n::t("Delete image"),
                    crate::i18n::t(
                        "The link stops working at once, and the image is not kept on this computer unless you saved it. Continue?",
                    ),
                    crate::i18n::t("Delete"),
                    true,
                )
            });
            if confirmed
                && let Some(state) = state_of(hwnd)
                && let Some(url) = state.card.delete()
            {
                refresh(hwnd, state);
                start_delete(hwnd, state, url);
            }
        }
        Action::Retry => retry_upload(hwnd, state),
        Action::Save => {
            let saved = state.prepared.save();
            if let Err(error) = &saved {
                crate::diagnostics::record("upload save", error);
            }
            state.card.saved(saved);
            refresh(hwnd, state);
            announce(hwnd, state);
        }
    }
}

fn paint(hwnd: HWND, state: &State, hdc: HDC) {
    use crate::drawing::{Look, corner_diameter, fluent_button, icon, rounded, with_font};
    use windows::Win32::Graphics::Gdi::{
        DT_EDITCONTROL, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
        DrawTextW, SetBkMode, SetTextColor, TRANSPARENT,
    };
    let tokens = crate::theme::tokens();
    let dpi = state.dpi;
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let background = unsafe { CreateSolidBrush(tokens.card) };
    unsafe {
        let _ = FillRect(hdc, &client, background);
    }
    let content = state.card.content();
    let failed = matches!(content.detail, Detail::Problem(_));
    icon(
        hdc,
        crate::capture::Rect::new(
            scale(16, dpi),
            scale(14, dpi),
            scale(40, dpi),
            scale(38, dpi),
        ),
        content.glyph,
        scale(18, dpi),
        if failed {
            tokens.critical
        } else {
            tokens.accent_ink
        },
        true,
    );
    let one_line = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
    let draw = |text: &mut [u16], color: COLORREF, mut rect: RECT, format: DRAW_TEXT_FORMAT| {
        if text.is_empty() {
            return;
        }
        unsafe {
            let _ = SetBkMode(hdc, TRANSPARENT);
            let _ = SetTextColor(hdc, color);
            let _ = DrawTextW(hdc, text, &mut rect, format);
        }
    };
    with_font(hdc, -scale(crate::theme::FONT_BODY_PX, dpi), 600, || {
        let mut title: Vec<u16> = content.title.encode_utf16().collect();
        let rect = RECT {
            left: scale(48, dpi),
            top: scale(12, dpi),
            right: client.right - scale(48, dpi),
            bottom: scale(36, dpi),
        };
        draw(&mut title, tokens.text, rect, one_line);
    });
    with_font(hdc, -scale(crate::theme::FONT_BODY_PX, dpi), 400, || {
        let mut rect = RECT {
            left: scale(48, dpi),
            top: scale(36, dpi),
            right: client.right - scale(16, dpi),
            bottom: scale(58, dpi),
        };
        let mut format = one_line;
        let mut detail: Vec<u16> = match &content.detail {
            Detail::Line(text) => text.encode_utf16().collect(),
            // A link keeps its distinctive end visible ("isolmass-share-…/i/<id>").
            Detail::Link(text) => middle_ellipsis(hdc, text, rect.right - rect.left),
            // A failure's message wraps over the lines the taller card makes room for.
            Detail::Problem(text) => {
                rect.bottom = client.bottom - scale(56, dpi);
                format = DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS | DT_NOPREFIX;
                text.encode_utf16().collect()
            }
        };
        draw(&mut detail, tokens.text_secondary, rect, format);
        for note in &content.notes {
            rect.top = rect.bottom;
            rect.bottom += scale(HEIGHT_NOTE, dpi);
            let mut note: Vec<u16> = note.encode_utf16().collect();
            draw(&mut note, tokens.text_secondary, rect, one_line);
        }
    });
    if let Some(share) = state.card.bar() {
        let left = scale(48, dpi);
        let right = client.right - scale(16, dpi);
        let top = client.bottom - scale(30, dpi);
        let bottom = top + scale(3, dpi).max(2);
        let corner = corner_diameter(crate::theme::RADIUS_CONTROL, dpi);
        rounded(
            hdc,
            crate::capture::Rect::new(left, top, right, bottom),
            corner,
            tokens.stroke,
            tokens.stroke,
        );
        let span = right - left;
        let (start, end) = match share {
            // Determinate while the file is written.
            Some(sent) => (left, left + span * i32::from(sent) / 1000),
            // Indeterminate, as in Windows 11 transfer dialogs, until the
            // first chunk is out and while a response is awaited.
            None => {
                let segment = (span / 3).max(1);
                let position = (state.frame as i32 * span / 60) % (span + segment) - segment;
                (
                    (left + position).max(left),
                    (left + position + segment).min(right),
                )
            }
        };
        if end > start {
            rounded(
                hdc,
                crate::capture::Rect::new(start, top, end, bottom),
                corner,
                tokens.accent_ink,
                tokens.accent_ink,
            );
        }
    }
    for (action, label, rect) in buttons(state, client) {
        let look = Look {
            primary: matches!(action, Action::Copy | Action::Retry),
            hot: state.hot == Some(action),
            pressed: state.pressed == Some(action),
            ..Look::default()
        };
        if action == Action::Close {
            if look.hot {
                let fill = if look.pressed {
                    tokens.subtle_pressed
                } else {
                    tokens.subtle_hover
                };
                rounded(
                    hdc,
                    crate::capture::Rect::new(rect.left, rect.top, rect.right, rect.bottom),
                    corner_diameter(crate::theme::RADIUS_CONTROL, dpi),
                    fill,
                    fill,
                );
            }
            icon(
                hdc,
                crate::capture::Rect::new(rect.left, rect.top, rect.right, rect.bottom),
                0xe711,
                scale(12, dpi),
                tokens.text_secondary,
                true,
            );
            continue;
        }
        let mut text: Vec<u16> = label.encode_utf16().collect();
        fluent_button(hdc, rect, &mut text, dpi, look, background);
    }
    unsafe {
        let _ = DeleteObject(HGDIOBJ(background.0));
    }
}

/// Shortens `text` to `width` pixels in the selected font, keeping everything
/// from the last "/i/" on and trimming the host in the middle.
fn middle_ellipsis(hdc: HDC, text: &str, width: i32) -> Vec<u16> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::GetTextExtentPoint32W;
    let measure = |candidate: &[u16]| {
        let mut size = SIZE::default();
        unsafe {
            let _ = GetTextExtentPoint32W(hdc, candidate, &mut size);
        }
        size.cx
    };
    let full: Vec<u16> = text.encode_utf16().collect();
    if measure(&full) <= width {
        return full;
    }
    let split = text.rfind("/i/").unwrap_or(text.len());
    let head: Vec<char> = text[..split].chars().collect();
    let tail = &text[split..];
    for keep in (1..head.len()).rev() {
        let candidate: String = head[..keep].iter().collect::<String>() + "…" + tail;
        let wide: Vec<u16> = candidate.encode_utf16().collect();
        if measure(&wide) <= width {
            return wide;
        }
    }
    full
}

/// Whether a press at `point` can start a drag of the uploaded image: the body of a card
/// with a link, anywhere but on its buttons, until it starts to fade out.
fn draggable(state: &State, hwnd: HWND, point: POINT) -> bool {
    state.card.link().is_some() && !state.closing() && hit(state, hwnd, point).is_none()
}

/// Adds the tooltip that names the drag. It asks for its text (`TTN_GETDISPINFOW`) each
/// time it is about to show, so it stays silent over the buttons and on unfinished cards.
fn add_drag_tip(hwnd: HWND) {
    use windows::Win32::UI::Controls::{
        ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TOOLTIPS_CLASSW,
        TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
    };
    use windows::core::PWSTR;
    let init = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES,
    };
    let tip = unsafe {
        let _ = InitCommonControlsEx(&init);
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX) | WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            hwnd,
            None,
            HINSTANCE::default(),
            None,
        )
    };
    let Ok(tip) = tip else {
        return;
    };
    let tool = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd,
        uId: hwnd.0 as usize,
        // LPSTR_TEXTCALLBACKW
        lpszText: PWSTR(-1isize as *mut u16),
        ..Default::default()
    };
    unsafe {
        SendMessageW(
            tip,
            TTM_ADDTOOLW,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&tool) as isize),
        );
    }
}

/// Fills in the drag tooltip's text when the pointer is over the draggable part of the card.
fn answer_tip(hwnd: HWND, state: &State, info: &mut windows::Win32::UI::Controls::NMTTDISPINFOW) {
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::core::PWSTR;
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
        let _ = ScreenToClient(hwnd, &mut point);
    }
    info.szText = [0; 80];
    if draggable(state, hwnd, point) {
        let text = crate::i18n::t("Drag the image into another app");
        for (slot, unit) in info.szText.iter_mut().zip(text.encode_utf16().take(79)) {
            *slot = unit;
        }
    }
    info.lpszText = PWSTR(info.szText.as_mut_ptr());
}

/// Drags the uploaded image (a copy of its file) and the share link out of the card into
/// another app.
fn start_drag(hwnd: HWND) {
    let Some(state) = state_of(hwnd) else {
        return;
    };
    let Some(link) = state.card.link().map(str::to_owned) else {
        return;
    };
    let staged = crate::drag::staged_copy(
        &mut state.staged,
        state.prepared.path(),
        &crate::drag::directory(),
        &crate::drag::file_stem_now(),
        state.prepared.extension(),
    );
    // Without a copy of the image the drop still carries the link.
    let file = match staged {
        Ok(path) => Some(path),
        Err(error) => {
            crate::diagnostics::record("drag", &error.to_string());
            None
        }
    };
    let payload = crate::drag::Payload::new(file.as_deref(), &link);
    let dropped = hold(hwnd, || {
        crate::drag::run(payload).unwrap_or_else(|error| {
            crate::diagnostics::record("drag", &error.to_string());
            false
        })
    });
    if dropped && let Some(state) = state_of(hwnd) {
        state.dropped = true;
    }
}

fn point_from(lparam: LPARAM) -> POINT {
    POINT {
        x: (lparam.0 & 0xffff) as i16 as i32,
        y: ((lparam.0 >> 16) & 0xffff) as i16 as i32,
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    if pointer.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *pointer };
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut paint_struct = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint_struct) };
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
                // Double-buffered so the progress animation never flickers.
                let memory = CreateCompatibleDC(hdc);
                let bitmap = CreateCompatibleBitmap(hdc, client.right, client.bottom);
                let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
                paint(hwnd, state, memory);
                let _ = BitBlt(
                    hdc,
                    0,
                    0,
                    client.right,
                    client.bottom,
                    memory,
                    0,
                    0,
                    SRCCOPY,
                );
                SelectObject(memory, previous);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(memory);
                let _ = EndPaint(hwnd, &paint_struct);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ANIMATE => {
            // Fading and sliding are composited; only the moving bar repaints.
            let repaint = state.indeterminate();
            state.frame = state.frame.wrapping_add(1);
            // May destroy the window at the end of a fade-out.
            advance_motion(hwnd, state);
            if repaint {
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_CLOSE => {
            close(hwnd, state);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_COPIED => {
            unsafe {
                let _ = KillTimer(hwnd, TIMER_COPIED);
                let _ = InvalidateRect(hwnd, None, false);
            }
            state.copied_flash = false;
            LRESULT(0)
        }
        WM_UPLOAD_PROGRESS => {
            if state.card.progressed(wparam.0.min(1000) as u16) {
                run_animation(hwnd, state);
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_UPLOAD_DONE => {
            // Empty when `end_session` has taken the result already.
            let result = state
                .job
                .as_ref()
                .and_then(|job| job.results.try_recv().ok());
            if let Some(result) = result {
                settle(hwnd, state, result);
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            crate::pin::session_may_end();
            LRESULT(1)
        }
        WM_ENDSESSION if wparam.0 != 0 => {
            end_session(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            request_close(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let point = point_from(lparam);
            if let Some(origin) = state.drag_press
                && crate::overlay::exceeds_drag_threshold(
                    (origin.x, origin.y),
                    (point.x, point.y),
                    crate::overlay::drag_threshold(state.dpi),
                )
            {
                state.drag_press = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                // Runs the drag loop; `state` must not be used afterwards.
                start_drag(hwnd);
                return LRESULT(0);
            }
            if !state.hovering {
                state.hovering = true;
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                arm_close(hwnd, state);
            }
            let hot = hit(state, hwnd, point_from(lparam));
            if hot != state.hot {
                state.hot = hot;
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.hovering = false;
            state.hot = None;
            state.pressed = None;
            arm_close(hwnd, state);
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let point = point_from(lparam);
            state.pressed = hit(state, hwnd, point);
            if draggable(state, hwnd, point) {
                state.drag_press = Some(point);
                unsafe {
                    SetCapture(hwnd);
                }
            }
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state.drag_press.take().is_some() {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            let action = hit(state, hwnd, point_from(lparam));
            let pressed = state.pressed.take();
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            if let Some(action) = action.filter(|action| Some(*action) == pressed) {
                // Can run a dialog or destroy the window; `state` must not be used afterwards.
                run(hwnd, action);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.drag_press = None;
            LRESULT(0)
        }
        WM_NOTIFY => {
            use windows::Win32::UI::Controls::{NMHDR, NMTTDISPINFOW, TTN_GETDISPINFOW};
            let header = unsafe { &*(lparam.0 as *const NMHDR) };
            if header.code == TTN_GETDISPINFOW {
                answer_tip(hwnd, state, unsafe {
                    &mut *(lparam.0 as *mut NMTTDISPINFOW)
                });
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            crate::theme::invalidate_theme_cache();
            apply_frame_theme(hwnd);
            // The work area may have changed.
            relocate(hwnd, state);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            relocate(hwnd, state);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let mut owned = unsafe {
                let _ = KillTimer(hwnd, TIMER_ANIMATE);
                let _ = KillTimer(hwnd, TIMER_CLOSE);
                let _ = KillTimer(hwnd, TIMER_COPIED);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                Box::from_raw(pointer)
            };
            if let Some(services) = owned.live_region.take() {
                use windows::Win32::UI::Accessibility::LiveSetting_Property_GUID;
                unsafe {
                    let _ = services.ClearHwndProps(
                        hwnd,
                        OBJID_CLIENT.0 as u32,
                        CHILDID_SELF,
                        &[LiveSetting_Property_GUID],
                    );
                }
            }
            if let Some(copy) = owned.staged.take() {
                crate::drag::release(&copy, owned.dropped);
            }
            // Drops the prepared file unless a request still reads it.
            drop(owned);
            // The temporary folders' old files go too.
            crate::drag::sweep_in_background();
            let moved = CARDS.with_borrow_mut(|cards| {
                cards.retain(|slot| slot.window != hwnd.0 as isize);
                card::restack(cards)
            });
            move_cards(&moved);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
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
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: HINSTANCE::default(),
        hCursor: unsafe { LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default() },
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
pub(crate) mod tests {
    use super::*;
    use crate::settings::SaveFormat;
    use crate::settings::test_env::{TempDir, lock};
    use crate::ui::test_dialog::TestDialog;
    use crate::upload::tests::prepared;
    use std::sync::Mutex;

    #[test]
    fn permille_covers_the_body_and_clamps() {
        assert_eq!(permille(0, 100), 0);
        assert_eq!(permille(50, 100), 500);
        assert_eq!(permille(1, 3), 333);
        assert_eq!(permille(100, 100), 1000);
        assert_eq!(permille(150, 100), 1000);
        assert_eq!(permille(5, 0), 1000);
    }

    #[test]
    fn entrance_fades_in_and_settles_with_an_ease_out() {
        assert_eq!(fade_in_alpha(0), 0);
        assert_eq!(fade_in_alpha(FADE_IN_MS), 255);
        assert_eq!(fade_in_alpha(FADE_IN_MS * 4), 255);
        assert_eq!(slide_offset(0, 8), 8);
        assert_eq!(slide_offset(FADE_IN_MS, 8), 0);
        // Ease-out: most of the way is covered in the first half.
        assert!(fade_in_alpha(FADE_IN_MS / 2) > 200);
        assert_eq!(slide_offset(FADE_IN_MS / 2, 8), 1);
        let steps: Vec<u8> = (0..=FADE_IN_MS).step_by(30).map(fade_in_alpha).collect();
        assert!(steps.windows(2).all(|pair| pair[0] <= pair[1]), "{steps:?}");
    }

    #[test]
    fn exit_fades_linearly_from_where_it_started() {
        assert_eq!(fade_out_alpha(255, 0), 255);
        assert_eq!(fade_out_alpha(100, FADE_OUT_MS / 2), 50);
        assert_eq!(fade_out_alpha(255, FADE_OUT_MS), 0);
        assert_eq!(fade_out_alpha(255, FADE_OUT_MS * 3), 0);
    }

    /// Serializes the tests that count running requests.
    static REQUESTS: Mutex<()> = Mutex::new(());

    /// A card behind a window that is never shown, and without an upload.
    pub(crate) struct TestCard(TestDialog);

    impl TestCard {
        /// Tells the card that the session ends.
        pub(crate) fn end_session(&self) {
            end_session(self.0.window);
        }

        pub(crate) fn open(prepared: Prepared) -> Self {
            let dialog = TestDialog::new();
            let state = Box::into_raw(Box::new(State {
                card: prepared.card(),
                prepared,
                job: None,
                frame: 0,
                dpi: 96,
                hot: None,
                pressed: None,
                hovering: false,
                animated: false,
                motion: None,
                copied_flash: false,
                drag_press: None,
                staged: None,
                dropped: false,
                held: false,
                live_region: None,
            }));
            unsafe {
                SetWindowLongPtrW(dialog.window, GWLP_USERDATA, state as isize);
            }
            let slot = slot_on(dialog.window, RECT::default(), 96);
            CARDS.with_borrow_mut(|cards| cards.push(slot));
            Self(dialog)
        }

        fn state(&self) -> &'static mut State {
            state_of(self.0.window).expect("an open card")
        }
    }

    impl Drop for TestCard {
        fn drop(&mut self) {
            let window = self.0.window;
            CARDS.with_borrow_mut(|cards| cards.retain(|slot| slot.window != window.0 as isize));
            unsafe {
                let state = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *mut State;
                drop(Box::from_raw(state));
            }
        }
    }

    #[test]
    fn the_end_of_the_session_saves_every_screenshot_before_it_waits_for_an_upload() {
        const SECOND: &[u8] = b"the second image";
        let _requests = lock(&REQUESTS);
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("toast_session_end");
        let open = |image: &[u8]| TestCard::open(prepared(&dir, SaveFormat::Png, None, image));
        let uploading = open(b"the first image");
        let other = open(SECOND);
        let (answer, results) = std::sync::mpsc::channel();
        uploading.state().job = Some(Job {
            results,
            cancel: Arc::default(),
            _in_flight: InFlight::begin(),
        });
        // Stands for the running upload: it ends once the other screenshot is saved, and
        // gives up on that after a while.
        let folder = dir.path().join("shots");
        let upload = std::thread::spawn(move || {
            let saved = || {
                std::fs::read_dir(&folder).is_ok_and(|files| {
                    files
                        .flatten()
                        .any(|file| std::fs::read(file.path()).is_ok_and(|image| image == SECOND))
                })
            };
            let end = Instant::now() + Duration::from_secs(5);
            // Seen once is enough: the file is renamed when it is complete.
            let mut in_time = saved();
            while !in_time && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
                in_time = saved();
            }
            drop(answer);
            in_time
        });
        end_session(uploading.0.window);
        assert!(upload.join().expect("the upload ended"));
        assert!(!uploading.state().card.holds_only_copy());
        assert!(!other.state().card.holds_only_copy());
    }

    #[test]
    fn overlapping_uploads_keep_the_flag_until_the_last_one_ends() {
        let _requests = lock(&REQUESTS);
        assert!(!upload_in_flight());
        let first = InFlight::begin();
        let second = InFlight::begin();
        assert!(upload_in_flight());
        drop(first);
        assert!(upload_in_flight());
        drop(second);
        assert!(!upload_in_flight());
    }
}
