//! Pin to screen: the selection stays on the desktop as a borderless, always-on-top window
//! that the user can move, zoom, copy and close. This module decides what needs no window:
//! where a pin sits and how big it is at a zoom level, how the wheel zooms around the
//! pointer, which keys and menu rows a pin answers to. `window.rs` creates and drives the
//! windows.
//!
//! A pin also carries the saves of the editor: it stays hidden while the file is written in the
//! background and appears when that fails. A pin that then holds the only copy of its image is
//! closed only after a question, and Quit and updates wait for it.
use crate::capture::Rect;
use crate::save::Destination;
use crate::settings::SaveFormat;
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

mod window;
pub use window::{
    close_all, close_shown, end_session, focus_next, has_unsaved, save, saving, session_may_end,
    show, show_unsaved, shown_count, wait_until_closed,
};

/// Zoom limits and the levels the wheel steps through, in percent.
const ZOOM_STEPS: [u32; 12] = [25, 33, 50, 67, 75, 100, 125, 150, 200, 250, 300, 400];
/// Wheel units of one notch.
const WHEEL_NOTCH: i32 = 120;
/// Letter key `C`.
const VK_C: u32 = 0x43;
/// Pixels of a pin that must be on a screen, across and down, for the pointer to reach it.
const REACHABLE: i32 = 32;

/// The pixels of a pin and where they were on screen.
pub struct PinImage {
    /// Opaque 32-bit BGRA rows, top-down: `width * height * 4` bytes.
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// Screen position of the image's top-left corner.
    pub origin: (i32, i32),
    /// The format Save as offers first.
    pub format: SaveFormat,
    pub jpeg_quality: u8,
    /// The screenshots folder of the settings the image was taken with.
    pub save_directory: PathBuf,
}

impl PinImage {
    /// Encodes the image as `format` and writes it to `destination`.
    pub fn save(&self, destination: &Destination, format: SaveFormat) -> Result<PathBuf, String> {
        let encoded = crate::save::encode(
            &self.pixels,
            self.width,
            self.height,
            format,
            self.jpeg_quality,
        )?;
        crate::save::store(&encoded, destination, format)
    }
}

/// Where the user learns that a save failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureReport {
    /// In the editor that asked for the save. It is still open and has the image.
    Editor(HWND),
    /// Over the pin the user saved from.
    Pin,
    /// Over the hidden pin, which appears because no other window has the image.
    RevealedPin,
    /// Logged and notified without revealing a pin: the image is already on the clipboard.
    Background,
}

impl FailureReport {
    /// `editor` is the window that asked for the save, while it is open.
    fn of(editor: Option<HWND>, pin_visible: bool, keep_on_failure: bool) -> Self {
        match editor {
            Some(window) => Self::Editor(window),
            None if pin_visible => Self::Pin,
            None if keep_on_failure => Self::RevealedPin,
            None => Self::Background,
        }
    }

    /// The message for a save that failed with `error`.
    fn message(self, error: &str) -> String {
        if self == Self::RevealedPin {
            crate::i18n::tf(
                "{}\n\nThe screenshot stays on the screen. Right-click it to save it to another folder or to copy it.",
                &[&error],
            )
        } else {
            error.to_string()
        }
    }
}

/// What would be lost if a pin went.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Custody {
    /// Nothing the user wanted a file of.
    #[default]
    Glance,
    /// Nothing: a file has the image.
    Saved,
    /// The image. Saving it failed, and no other window has it.
    OnlyCopy,
}

impl Custody {
    /// The custody after a save has ended: well, or with a `failure` that was reported there.
    fn after_save(self, failure: Option<FailureReport>) -> Self {
        match failure {
            None => Self::Saved,
            Some(FailureReport::Editor(_) | FailureReport::Background) => self,
            Some(_) if self == Self::Saved => self,
            Some(_) => Self::OnlyCopy,
        }
    }

    /// What closing the pin does, with a save of the image running or not.
    fn closing(self, saving: bool) -> Closing {
        if saving {
            Closing::AfterSave
        } else if self == Self::OnlyCopy {
            Closing::AfterConfirmation
        } else {
            Closing::Now
        }
    }
}

/// What closing a pin does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    Now,
    /// The pin leaves the screen, but its window waits for the running save: if that fails, the
    /// image is needed again.
    AfterSave,
    /// The pin holds the only copy of the image, so the user confirms first.
    AfterConfirmation,
}

/// Width of the amber border: one pixel at 96 DPI, scaled with the display, and three times
/// that around the pin with the keyboard focus.
fn border_width(dpi: u32, focused: bool) -> i32 {
    (dpi as i32 / 96).max(1) * if focused { 3 } else { 1 }
}

/// The pin that takes the keyboard next: the one opened after `last`, which had it last. The
/// first one follows the newest, and a pin that is closed.
fn next_pin(shown: &[isize], last: isize) -> Option<isize> {
    let after = shown
        .iter()
        .position(|pin| *pin == last)
        .map_or(0, |at| at + 1);
    shown.get(after).or(shown.first()).copied()
}

/// `len` pixels at `zoom` percent, never less than one.
fn scaled(len: i32, zoom: u32) -> i32 {
    (round_div(i64::from(len) * i64::from(zoom), 100) as i32).max(1)
}

/// `numerator / denominator` rounded to the nearest integer, halves up; `denominator > 0`.
fn round_div(numerator: i64, denominator: i64) -> i64 {
    (numerator * 2 + denominator).div_euclid(denominator * 2)
}

/// The zoom level `steps` wheel notches from `zoom` (positive zooms in), kept between the
/// first and last level. Any starting zoom works: a step goes to the next level above or
/// below it.
fn step_zoom(zoom: u32, steps: i32) -> u32 {
    let first = ZOOM_STEPS[0];
    let last = ZOOM_STEPS[ZOOM_STEPS.len() - 1];
    let mut zoom = zoom.clamp(first, last);
    for _ in 0..steps.unsigned_abs() {
        zoom = if steps > 0 {
            ZOOM_STEPS
                .into_iter()
                .find(|&level| level > zoom)
                .unwrap_or(last)
        } else {
            ZOOM_STEPS
                .into_iter()
                .rev()
                .find(|&level| level < zoom)
                .unwrap_or(first)
        };
    }
    zoom
}

/// Whole wheel notches in `delta` after adding what earlier messages left in `remainder`.
/// Wheels and touchpads that report fractions of a notch zoom as steadily as notched ones.
pub fn wheel_steps(remainder: &mut i32, delta: i32) -> i32 {
    *remainder += delta;
    let steps = *remainder / WHEEL_NOTCH;
    *remainder %= WHEEL_NOTCH;
    steps
}

/// Where a pin is and how it is zoomed. The window is the image, scaled, plus the border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinView {
    /// Size of the image in pixels at 100 %.
    image: (i32, i32),
    /// Screen position of the zoomed image's top-left corner.
    origin: (i32, i32),
    zoom: u32,
    dpi: u32,
    /// Whether the pin has the keyboard focus.
    focused: bool,
    border: i32,
}

impl PinView {
    /// A pin at 100 % over the screen area `selection`, on a display of `dpi`.
    pub fn over(selection: Rect, dpi: u32) -> Self {
        Self {
            image: (selection.width(), selection.height()),
            origin: (selection.left, selection.top),
            zoom: 100,
            dpi,
            focused: false,
            border: border_width(dpi, false),
        }
    }

    /// The pin moved to a display of another `dpi`: only the border changes.
    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = dpi;
        self.border = border_width(dpi, self.focused);
    }

    /// The pin got or lost the keyboard focus, which its border shows; the image stays where it
    /// is.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        self.border = border_width(self.dpi, focused);
    }

    /// The window is now at `corner`, the screen position of its top-left corner.
    pub fn moved_to(&mut self, corner: (i32, i32)) {
        self.origin = (corner.0 + self.border, corner.1 + self.border);
    }

    /// Brings a pin that the pointer cannot reach back into `work`, the work area of the
    /// nearest display. False when enough of it is there already.
    pub fn bring_into(&mut self, work: Rect) -> bool {
        let frame = self.window_rect();
        let reachable = |start: i32, end: i32, low: i32, high: i32| {
            end.min(high) - start.max(low) >= REACHABLE.min(end - start)
        };
        if reachable(frame.left, frame.right, work.left, work.right)
            && reachable(frame.top, frame.bottom, work.top, work.bottom)
        {
            return false;
        }
        // Of a pin larger than the display the top-left corner is shown.
        self.moved_to((
            frame.left.min(work.right - frame.width()).max(work.left),
            frame.top.min(work.bottom - frame.height()).max(work.top),
        ));
        true
    }

    /// Size of the zoomed image in pixels.
    pub fn image_size(&self) -> (i32, i32) {
        (
            scaled(self.image.0, self.zoom),
            scaled(self.image.1, self.zoom),
        )
    }

    /// Where the zoomed image is painted, in client coordinates.
    pub fn image_rect(&self) -> Rect {
        let (width, height) = self.image_size();
        Rect::new(
            self.border,
            self.border,
            self.border + width,
            self.border + height,
        )
    }

    /// The window on screen: the zoomed image with the border around it.
    pub fn window_rect(&self) -> Rect {
        let (width, height) = self.image_size();
        Rect::new(
            self.origin.0 - self.border,
            self.origin.1 - self.border,
            self.origin.0 + width + self.border,
            self.origin.1 + height + self.border,
        )
    }

    /// Zooms `steps` wheel notches (positive zooms in) around `cursor`, a screen position:
    /// the image point under the cursor stays under it. False when the zoom is already at
    /// its limit and nothing changed.
    pub fn zoom_by(&mut self, steps: i32, cursor: (i32, i32)) -> bool {
        let previous = self.zoom;
        let next = step_zoom(previous, steps);
        if next == previous {
            return false;
        }
        let keep_under_cursor = |origin: i32, cursor: i32| {
            let offset = i64::from(origin - cursor) * i64::from(next);
            cursor + round_div(offset, i64::from(previous)) as i32
        };
        self.origin = (
            keep_under_cursor(self.origin.0, cursor.0),
            keep_under_cursor(self.origin.1, cursor.1),
        );
        self.zoom = next;
        true
    }

    /// The distance from `cursor` to the image's corner, kept while the pin is dragged.
    pub fn grab_offset(&self, cursor: (i32, i32)) -> (i32, i32) {
        (self.origin.0 - cursor.0, self.origin.1 - cursor.1)
    }

    /// Moves the pin so that `cursor` stays `offset` away from the image's corner.
    pub fn move_with(&mut self, cursor: (i32, i32), offset: (i32, i32)) {
        self.origin = (cursor.0 + offset.0, cursor.1 + offset.1);
    }
}

/// What a pin can be told to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinCommand {
    Copy,
    SaveAs,
    Close,
}

/// The right-click menu, top to bottom. A row's command id is its position plus one.
const MENU: [PinCommand; 3] = [PinCommand::Copy, PinCommand::SaveAs, PinCommand::Close];

/// The command a key press runs in a pin: Esc closes it, Ctrl+C copies the image. A key that is
/// held down, `repeated`, can have been meant for the window that had the keyboard before.
pub fn command_for_key(vk: u32, ctrl: bool, repeated: bool) -> Option<PinCommand> {
    if repeated {
        None
    } else if vk == u32::from(VK_ESCAPE.0) {
        Some(PinCommand::Close)
    } else if vk == VK_C && ctrl {
        Some(PinCommand::Copy)
    } else {
        None
    }
}

/// The text of the right-click menu rows, in menu order; a tab separates the shortcut.
pub fn menu_labels() -> [String; 3] {
    MENU.map(|command| match command {
        PinCommand::Copy => format!("{}\tCtrl+C", crate::i18n::t("Copy")),
        PinCommand::SaveAs => crate::i18n::t("Save as…").to_owned(),
        PinCommand::Close => format!("{}\tEsc", crate::i18n::t("Close")),
    })
}

/// The command behind the id `TrackPopupMenuEx` returned; `None` when the menu was
/// dismissed (id 0) or the id names no row.
pub fn command_for_id(id: i32) -> Option<PinCommand> {
    let index = usize::try_from(id).ok()?.checked_sub(1)?;
    MENU.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::test_env::{Sandbox, TempDir};

    fn view() -> PinView {
        PinView::over(Rect::new(100, 50, 300, 250), 96)
    }

    #[test]
    fn a_new_pin_covers_the_selection_exactly_with_the_border_around_it() {
        let pin = view();
        assert_eq!(pin.window_rect(), Rect::new(99, 49, 301, 251));
        assert_eq!(pin.image_size(), (200, 200));
        assert_eq!(pin.image_rect(), Rect::new(1, 1, 201, 201));
        // Inside the window, the image sits where the selection was on screen.
        let window = pin.window_rect();
        assert_eq!(
            (
                window.left + pin.image_rect().left,
                window.top + pin.image_rect().top
            ),
            (100, 50)
        );
    }

    #[test]
    fn the_border_follows_the_display_scale_in_whole_pixels() {
        let border = |dpi| PinView::over(Rect::new(0, 0, 10, 10), dpi).border;
        assert_eq!(border(96), 1);
        assert_eq!(border(120), 1);
        assert_eq!(border(144), 1);
        assert_eq!(border(192), 2);
        assert_eq!(border(288), 3);
        assert_eq!(border(48), 1, "never thinner than a pixel");
    }

    #[test]
    fn the_keyboard_focus_thickens_the_border_around_an_image_that_stays() {
        let screen_image = |pin: &PinView| {
            let (window, image) = (pin.window_rect(), pin.image_rect());
            (window.left + image.left, window.top + image.top)
        };
        let mut pin = view();
        pin.set_focused(true);
        assert_eq!(pin.window_rect(), Rect::new(97, 47, 303, 253));
        assert_eq!(screen_image(&pin), (100, 50));
        // A display of another scale keeps the pin marked.
        pin.set_dpi(192);
        assert_eq!(pin.border, 6);
        pin.set_focused(false);
        assert_eq!(pin.border, 2);
        assert_eq!(screen_image(&pin), (100, 50));
    }

    #[test]
    fn the_keyboard_goes_from_pin_to_pin_and_around() {
        let shown = [11, 22, 33];
        assert_eq!(next_pin(&shown, 0), Some(11), "no pin had it yet");
        assert_eq!(next_pin(&shown, 11), Some(22));
        assert_eq!(next_pin(&shown, 22), Some(33));
        assert_eq!(next_pin(&shown, 33), Some(11));
        assert_eq!(next_pin(&[11, 33], 22), Some(11), "the last one was closed");
        assert_eq!(next_pin(&[11], 11), Some(11));
        assert_eq!(next_pin(&[], 11), None);
    }

    #[test]
    fn a_pin_on_a_scaled_display_keeps_the_image_where_it_was() {
        let pin = PinView::over(Rect::new(-1920, 40, -1520, 340), 192);
        assert_eq!(pin.window_rect(), Rect::new(-1922, 38, -1518, 342));
        assert_eq!(pin.image_rect(), Rect::new(2, 2, 402, 302));
    }

    #[test]
    fn moving_to_another_display_changes_only_the_border() {
        let mut pin = view();
        pin.set_dpi(192);
        assert_eq!(pin.border, 2);
        assert_eq!(pin.window_rect(), Rect::new(98, 48, 302, 252));
        assert_eq!(pin.image_size(), (200, 200));
    }

    #[test]
    fn the_wheel_steps_through_the_levels_between_25_and_400_percent() {
        assert_eq!(step_zoom(100, 1), 125);
        assert_eq!(step_zoom(100, 3), 200);
        assert_eq!(step_zoom(100, -1), 75);
        assert_eq!(step_zoom(100, -2), 67);
        assert_eq!(step_zoom(100, 0), 100);
        assert_eq!(step_zoom(100, 40), 400, "the top level stops the zoom");
        assert_eq!(step_zoom(100, -40), 25, "the bottom level stops the zoom");
        assert_eq!(step_zoom(400, 1), 400);
        assert_eq!(step_zoom(25, -1), 25);
        // A zoom between two levels goes to the neighbouring one.
        assert_eq!(step_zoom(110, 1), 125);
        assert_eq!(step_zoom(110, -1), 100);
        // A zoom outside the range is pulled in first.
        assert_eq!(step_zoom(1000, -1), 300);
        assert_eq!(step_zoom(5, 1), 33);
    }

    #[test]
    fn every_level_can_be_left_and_returned_to() {
        for level in ZOOM_STEPS {
            let up = step_zoom(level, 1);
            let down = step_zoom(level, -1);
            if level < 400 {
                assert_eq!(step_zoom(up, -1), level, "{level} up and back");
            }
            if level > 25 {
                assert_eq!(step_zoom(down, 1), level, "{level} down and back");
            }
        }
    }

    #[test]
    fn the_image_scales_with_the_zoom_and_stays_at_least_one_pixel() {
        assert_eq!(scaled(200, 100), 200);
        assert_eq!(scaled(200, 25), 50);
        assert_eq!(scaled(200, 400), 800);
        assert_eq!(scaled(10, 33), 3, "3.3 rounds down");
        assert_eq!(scaled(10, 67), 7, "6.7 rounds up");
        assert_eq!(scaled(2, 25), 1, "0.5 rounds up");
        assert_eq!(scaled(1, 25), 1, "a sliver never vanishes");
    }

    #[test]
    fn zooming_keeps_the_image_point_under_the_cursor_fixed() {
        let mut pin = view();
        // Image point (50, 100) is under the cursor at (150, 150).
        assert!(pin.zoom_by(3, (150, 150)));
        assert_eq!(pin.zoom, 200);
        assert_eq!(pin.image_size(), (400, 400));
        let image = pin.window_rect();
        let under_cursor = (
            (150 - (image.left + pin.border)) * 100 / pin.zoom as i32,
            (150 - (image.top + pin.border)) * 100 / pin.zoom as i32,
        );
        assert_eq!(under_cursor, (50, 100));
        assert_eq!(image, Rect::new(49, -51, 451, 351));
    }

    #[test]
    fn zooming_out_around_the_cursor_returns_to_the_start() {
        let mut pin = view();
        let start = pin.window_rect();
        assert!(pin.zoom_by(1, (180, 90)));
        assert!(pin.zoom_by(-1, (180, 90)));
        assert_eq!(pin.window_rect(), start);
        assert_eq!(pin.zoom, 100);
    }

    #[test]
    fn zooming_around_a_cursor_outside_the_image_moves_the_image_away_from_it() {
        let mut pin = view();
        // The cursor is 60 px left of the image; at 200 % the image is 120 px away.
        assert!(pin.zoom_by(3, (40, 50)));
        let window = pin.window_rect();
        assert_eq!(
            (window.left + pin.border, window.top + pin.border),
            (160, 50)
        );
    }

    #[test]
    fn zooming_at_the_limit_changes_nothing() {
        let mut pin = view();
        assert!(pin.zoom_by(100, (150, 150)));
        assert_eq!(pin.zoom, 400);
        let at_limit = pin.window_rect();
        assert!(!pin.zoom_by(1, (10, 10)));
        assert_eq!(pin.window_rect(), at_limit);
        assert!(pin.zoom_by(-100, (150, 150)));
        assert_eq!(pin.zoom, 25);
        assert!(!pin.zoom_by(-1, (150, 150)));
        assert!(!pin.zoom_by(0, (150, 150)));
    }

    #[test]
    fn a_zoomed_out_image_shrinks_towards_the_cursor() {
        let mut pin = view();
        assert!(pin.zoom_by(-100, (100, 50)));
        assert_eq!(pin.image_size(), (50, 50));
        // The cursor was on the image's corner, which therefore stays put.
        assert_eq!(pin.window_rect(), Rect::new(99, 49, 151, 101));
    }

    #[test]
    fn dragging_keeps_the_grabbed_point_under_the_cursor() {
        let mut pin = view();
        let offset = pin.grab_offset((130, 70));
        assert_eq!(offset, (-30, -20));
        pin.move_with((500, 400), offset);
        assert_eq!(pin.window_rect(), Rect::new(469, 379, 671, 581));
        pin.move_with((130, 70), offset);
        assert_eq!(pin.window_rect(), view().window_rect());
    }

    #[test]
    fn a_pin_follows_a_window_that_windows_moved() {
        let mut pin = view();
        pin.set_dpi(192);
        pin.moved_to((-300, 40));
        assert_eq!(pin.window_rect(), Rect::new(-300, 40, -96, 244));
        assert_eq!(pin.image_size(), (200, 200));
        // The next drag starts from there.
        let offset = pin.grab_offset((-200, 100));
        pin.move_with((-190, 100), offset);
        assert_eq!(pin.window_rect(), Rect::new(-290, 40, -86, 244));
    }

    #[test]
    fn a_pin_on_a_display_that_is_gone_comes_back() {
        let work = Rect::new(0, 0, 1920, 1040);
        let back = |left: i32, top: i32| {
            let mut pin = view();
            pin.moved_to((left, top));
            let moved = pin.bring_into(work);
            let frame = pin.window_rect();
            (moved, (frame.left, frame.top))
        };
        // The pin with its border is 202 x 202.
        assert_eq!(back(2500, 300), (true, (1718, 300)));
        assert_eq!(back(-900, -900), (true, (0, 0)));
        assert_eq!(back(500, 1035), (true, (500, 838)), "behind the taskbar");
        // Partly off the edge, but the pointer reaches it.
        assert_eq!(back(1888, 300), (false, (1888, 300)));
        assert_eq!(back(1889, 300), (true, (1718, 300)));
        assert_eq!(back(-170, -170), (false, (-170, -170)));

        let mut large = PinView::over(Rect::new(3000, 0, 6000, 2000), 96);
        assert!(large.bring_into(work));
        assert_eq!(large.window_rect(), Rect::new(0, 0, 3002, 2002));
        let mut sliver = PinView::over(Rect::new(10, 10, 14, 14), 96);
        assert!(!sliver.bring_into(work), "smaller than the reachable part");
    }

    #[test]
    fn a_zoomed_pin_is_moved_by_the_same_distance() {
        let mut pin = view();
        assert!(pin.zoom_by(3, (150, 150)));
        let before = pin.window_rect();
        let offset = pin.grab_offset((200, 200));
        pin.move_with((210, 190), offset);
        let after = pin.window_rect();
        assert_eq!(
            (after.width(), after.height()),
            (before.width(), before.height())
        );
        assert_eq!((after.left, after.top), (before.left + 10, before.top - 10));
    }

    #[test]
    fn wheel_deltas_accumulate_into_whole_notches() {
        let mut remainder = 0;
        assert_eq!(wheel_steps(&mut remainder, 120), 1);
        assert_eq!(wheel_steps(&mut remainder, -240), -2);
        assert_eq!(remainder, 0);
        // A wheel that reports 30 units at a time needs four messages per notch.
        for _ in 0..3 {
            assert_eq!(wheel_steps(&mut remainder, 30), 0);
        }
        assert_eq!(wheel_steps(&mut remainder, 30), 1);
        assert_eq!(remainder, 0);
        assert_eq!(wheel_steps(&mut remainder, -50), 0);
        assert_eq!(wheel_steps(&mut remainder, -100), -1);
        assert_eq!(remainder, -30, "the rest carries over");
    }

    #[test]
    fn an_image_is_saved_in_the_format_asked_for() {
        let _recent = crate::save::recent::isolated();
        let dir = TempDir::new("pin_save");
        let mut image = PinImage {
            pixels: vec![200; 4 * 2 * 4],
            width: 4,
            height: 2,
            origin: (0, 0),
            format: SaveFormat::Png,
            jpeg_quality: 90,
            save_directory: dir.path().to_owned(),
        };
        let jpeg = Destination::Chosen(dir.path().join("shot.jpg"));
        let path = image.save(&jpeg, SaveFormat::Jpeg).expect("a saved image");
        assert_eq!(std::fs::read(path).unwrap()[..2], [0xFF, 0xD8]);

        image.pixels.clear();
        let png = Destination::Chosen(dir.path().join("shot.png"));
        assert!(image.save(&png, SaveFormat::Png).is_err());
        assert!(!dir.path().join("shot.png").exists());
    }

    #[test]
    fn a_failed_save_is_reported_where_the_image_still_is() {
        let _sandbox = Sandbox::new("pin_failure");
        let window = HWND(0x1234 as *mut _);
        let editor = FailureReport::of(Some(window), false, true);
        assert_eq!(editor, FailureReport::Editor(window));
        assert_eq!(editor.message("The disk is full."), "The disk is full.");
        let pin = FailureReport::of(None, true, true);
        assert_eq!(pin, FailureReport::Pin);
        assert_eq!(pin.message("The disk is full."), "The disk is full.");

        // The editor has closed: the pin that carried the save shows the image.
        let revealed = FailureReport::of(None, false, true);
        assert_eq!(revealed, FailureReport::RevealedPin);
        let message = revealed.message("The disk is full.");
        assert!(message.starts_with("The disk is full.\n\n"), "{message}");
        assert!(message.contains("stays on the screen"), "{message}");

        // A Copy-triggered save that fails after the editor closed does not pop up a pin.
        let background = FailureReport::of(None, false, false);
        assert_eq!(background, FailureReport::Background);
        assert_eq!(background.message("The disk is full."), "The disk is full.");
    }

    #[test]
    fn a_failed_save_makes_the_pin_the_only_copy_until_one_succeeds() {
        let editor = Some(FailureReport::Editor(HWND(0x1234 as *mut _)));
        // The save of an editor that has closed, and Save as from a pin on the screen.
        for failure in [FailureReport::RevealedPin, FailureReport::Pin] {
            let only_copy = Custody::Glance.after_save(Some(failure));
            assert_eq!(only_copy, Custody::OnlyCopy);
            assert_eq!(only_copy.after_save(Some(failure)), Custody::OnlyCopy);
            assert_eq!(only_copy.after_save(None), Custody::Saved);
        }
        assert_eq!(Custody::Glance.after_save(editor), Custody::Glance);
        assert_eq!(
            Custody::Glance.after_save(Some(FailureReport::Background)),
            Custody::Glance
        );
        assert_eq!(Custody::Glance.after_save(None), Custody::Saved);
        // A second file that cannot be written leaves the first one.
        let saved = Custody::Saved.after_save(Some(FailureReport::Pin));
        assert_eq!(saved, Custody::Saved);
    }

    #[test]
    fn a_pin_with_the_only_copy_asks_before_it_closes() {
        for custody in [Custody::Glance, Custody::Saved] {
            assert_eq!(custody.closing(false), Closing::Now);
            assert_eq!(custody.closing(true), Closing::AfterSave);
        }
        assert_eq!(Custody::OnlyCopy.closing(false), Closing::AfterConfirmation);
        assert_eq!(
            Custody::OnlyCopy.closing(true),
            Closing::AfterSave,
            "the running save may keep it"
        );
    }

    #[test]
    fn escape_closes_and_ctrl_c_copies() {
        let pressed = |vk, ctrl| command_for_key(vk, ctrl, false);
        assert_eq!(pressed(27, false), Some(PinCommand::Close));
        assert_eq!(pressed(VK_C, true), Some(PinCommand::Copy));
        assert_eq!(pressed(VK_C, false), None, "a plain C does nothing");
        assert_eq!(pressed(0x53, true), None);
        assert_eq!(pressed(13, false), None);
    }

    #[test]
    fn a_key_held_down_runs_no_command() {
        assert_eq!(command_for_key(27, false, true), None);
        assert_eq!(command_for_key(VK_C, true, true), None);
    }

    #[test]
    fn the_menu_lists_copy_save_as_and_close_with_their_shortcuts() {
        let _sandbox = Sandbox::new("pin_menu");
        assert_eq!(
            menu_labels(),
            ["Copy\tCtrl+C", "Save as…", "Close\tEsc"].map(String::from)
        );
    }

    #[test]
    fn the_menu_is_translated() {
        let _sandbox = Sandbox::new("pin_menu_tr");
        crate::i18n::set_preference(crate::i18n::LanguagePreference::Turkish);
        assert_eq!(
            menu_labels(),
            ["Kopyala\tCtrl+C", "Farklı kaydet…", "Kapat\tEsc"].map(String::from)
        );
    }

    #[test]
    fn a_menu_id_selects_the_row_behind_it() {
        assert_eq!(command_for_id(1), Some(PinCommand::Copy));
        assert_eq!(command_for_id(2), Some(PinCommand::SaveAs));
        assert_eq!(command_for_id(3), Some(PinCommand::Close));
        assert_eq!(
            command_for_id(0),
            None,
            "TrackPopupMenuEx returns 0 when dismissed"
        );
        assert_eq!(command_for_id(4), None);
        assert_eq!(command_for_id(-1), None);
    }
}
