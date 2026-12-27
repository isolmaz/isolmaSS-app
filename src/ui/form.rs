//! What the dialogs draw themselves, so that they look alike: their colors, links, buttons and
//! switches, their combo boxes ([`combo`]), text fields ([`edit`]) and lists ([`list`]), and the
//! rows that all of these stand in ([`rows`]). A drawn control leaves [`PAD`] free around what it
//! shows, where its focus ring goes.
use crate::capture::Rect;
use crate::drawing::{
    Align, Look, TextStyle, colored_focus_ring, corner_diameter, focus_extent, icon, rounded,
    sized_text, solid, text_width, with_pen,
};
use crate::theme::{FONT_BODY_PX, FONT_WEIGHT_SECTION, RADIUS_CONTROL, Theme, rgb};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{HDC, PS_SOLID, Polyline};

pub mod combo;
pub mod edit;
pub mod list;
pub mod rows;

/// The name of what a dialog shows, in the type of the key caps of the shortcut.
pub const TITLE: TextStyle = (20, FONT_WEIGHT_SECTION);
pub const LABEL: TextStyle = (FONT_BODY_PX, 400);
pub const HEADING: TextStyle = (FONT_BODY_PX, FONT_WEIGHT_SECTION);
pub const SMALL: TextStyle = (12, 400);

/// Room that a drawn control has around what it shows, for its focus ring.
pub const PAD: i32 = 4;
/// Height of a combo box, a text field, a button and a switch with its label.
pub const CONTROL: i32 = 32;

/// The steps of a [`Canvas::progress`] on its way to and fro.
pub const PROGRESS_STEPS: u8 = 36;

/// Device pixels for a `value` in 96-DPI pixels.
pub fn scale(value: i32, dpi: u32) -> i32 {
    value * dpi as i32 / 96
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub page: COLORREF,
    /// Combo boxes and buttons, and the same under the pointer.
    pub control: COLORREF,
    pub control_hover: COLORREF,
    pub key_cap: COLORREF,
    pub outline: COLORREF,
    /// Between the rows.
    pub line: COLORREF,
    pub text: COLORREF,
    pub secondary: COLORREF,
    pub tertiary: COLORREF,
    pub critical: COLORREF,
    /// The accent color of Windows as a fill, the same under the pointer and while pressed, and
    /// what stands on it.
    pub accent: COLORREF,
    pub accent_hover: COLORREF,
    pub accent_pressed: COLORREF,
    pub on_accent: COLORREF,
    /// Behind the selected row of a list. In a contrast theme `on_accent` stands on it.
    pub selection: COLORREF,
    /// The accent color for links and the focus.
    pub link: COLORREF,
}

/// `color` with `percent` of `other` in it.
fn blended(color: COLORREF, other: COLORREF, percent: u32) -> COLORREF {
    let channel = |shift: u32| {
        let of = |color: COLORREF| (color.0 >> shift) & 0xff;
        ((of(color) * (100 - percent) + of(other) * percent) / 100) << shift
    };
    COLORREF(channel(0) | channel(8) | channel(16))
}

pub fn palette() -> Palette {
    const DARK_PAGE: COLORREF = rgb(0x202020);
    const LIGHT_PAGE: COLORREF = rgb(0xF3F3F3);
    let tokens = crate::theme::tokens();
    if crate::theme::high_contrast() {
        return Palette {
            page: tokens.page,
            control: tokens.control_fill,
            control_hover: tokens.control_hover,
            key_cap: tokens.control_fill,
            outline: tokens.stroke,
            line: tokens.stroke,
            text: tokens.text,
            secondary: tokens.text_secondary,
            tertiary: tokens.text_secondary,
            critical: tokens.critical,
            accent: tokens.accent,
            accent_hover: tokens.accent,
            accent_pressed: tokens.accent,
            on_accent: tokens.accent_text,
            selection: tokens.accent,
            link: tokens.accent_ink,
        };
    }
    let (accent, on_accent) = crate::theme::accent();
    match crate::theme::theme() {
        Theme::Dark => Palette {
            page: DARK_PAGE,
            control: rgb(0x373737),
            control_hover: rgb(0x3E3E3E),
            key_cap: rgb(0x2D2D2D),
            outline: rgb(0x434343),
            line: rgb(0x333333),
            text: rgb(0xFFFFFF),
            secondary: rgb(0xC5C5C5),
            tertiary: rgb(0x9A9A9A),
            critical: tokens.critical,
            accent,
            accent_hover: blended(accent, DARK_PAGE, 10),
            accent_pressed: blended(accent, DARK_PAGE, 20),
            on_accent,
            selection: rgb(0x333333),
            link: accent,
        },
        Theme::Light => Palette {
            page: LIGHT_PAGE,
            control: rgb(0xFEFEFE),
            control_hover: rgb(0xF9F9F9),
            key_cap: rgb(0xFFFFFF),
            outline: rgb(0xD6D6D6),
            line: rgb(0xE3E3E3),
            text: rgb(0x1A1A1A),
            secondary: rgb(0x5C5C5C),
            tertiary: rgb(0x6B6B6B),
            critical: tokens.critical,
            accent,
            accent_hover: blended(accent, LIGHT_PAGE, 10),
            accent_pressed: blended(accent, LIGHT_PAGE, 20),
            on_accent,
            selection: rgb(0xE6E6E6),
            link: accent,
        },
    }
}

/// What the drawn controls have in common: where they draw, at which scale and in which state.
pub struct Canvas<'a> {
    pub hdc: HDC,
    /// All of the control.
    pub rect: RECT,
    pub dpi: u32,
    pub look: Look,
    pub palette: &'a Palette,
}

impl Canvas<'_> {
    pub fn scale(&self, value: i32) -> i32 {
        scale(value, self.dpi)
    }

    /// The control without the room for its focus ring.
    pub fn inner(&self) -> RECT {
        grown(self.rect, -self.scale(PAD))
    }

    pub fn text(&self, text: &str, rect: RECT, style: TextStyle, color: COLORREF, align: Align) {
        let (mut text, mut rect) = (utf16(text), rect);
        sized_text(
            self.hdc, &mut text, &mut rect, self.dpi, style, color, align,
        );
    }

    pub fn width_of(&self, text: &str, style: TextStyle) -> i32 {
        text_width(self.hdc, &utf16(text), self.dpi, style)
    }

    /// The ring around `rect` with this corner `radius`, while the control has the focus.
    pub fn focus(&self, rect: RECT, radius: i32) {
        if self.look.focus {
            let colors = (self.palette.page, self.palette.link);
            colored_focus_ring(self.hdc, rect, self.scale(radius), self.dpi, colors);
        }
    }

    /// The color of what the control says: `color`, unless it does nothing for now.
    fn ink(&self, color: COLORREF) -> COLORREF {
        if self.look.disabled {
            self.palette.tertiary
        } else {
            color
        }
    }

    /// The `text` of a link in its `color` inside `rect`, underlined under the pointer.
    pub fn link_text(
        &self,
        text: &str,
        rect: RECT,
        style: TextStyle,
        align: Align,
        color: COLORREF,
    ) {
        if text.is_empty() {
            return;
        }
        let color = self.ink(color);
        self.text(text, rect, style, color, align);
        if self.look.hot && !self.look.disabled {
            let width = self.width_of(text, style);
            let left = if align == Align::Right {
                rect.right - width
            } else {
                rect.left
            };
            let y = (rect.top + rect.bottom) / 2 + self.scale(style.0 / 2);
            line(self.hdc, (left, left + width), y, self.dpi, color);
        }
    }

    /// A link in this `color` with its text at the right edge.
    pub fn link(&self, text: &str, color: COLORREF) {
        let rect = self.inner();
        self.link_text(text, rect, LABEL, Align::Right, color);
        self.focus(rect, RADIUS_CONTROL);
    }

    /// A button with its `text` in this `color`.
    pub fn button(&self, text: &str, color: COLORREF) {
        let rect = self.inner();
        field(self.hdc, rect, self.dpi, self.look, self.palette);
        self.text(text, rect, LABEL, self.ink(color), Align::Center);
        self.focus(rect, RADIUS_CONTROL);
    }

    /// The button for what the view is there for. While it does nothing, it looks like any other.
    pub fn main_button(&self, text: &str) {
        let palette = self.palette;
        if self.look.disabled {
            self.button(text, palette.text);
            return;
        }
        let fill = if self.look.pressed {
            palette.accent_pressed
        } else if self.look.hot {
            palette.accent_hover
        } else {
            palette.accent
        };
        let rect = self.inner();
        let corner = corner_diameter(RADIUS_CONTROL, self.dpi);
        solid(self.hdc, area(rect), corner, fill);
        self.text(text, rect, LABEL, palette.on_accent, Align::Center);
        self.focus(rect, RADIUS_CONTROL);
    }

    /// A button of nothing but the glyph `code` of the icon font, which is a box under the pointer.
    pub fn icon_button(&self, code: u16) {
        let rect = self.inner();
        if self.look.hot || self.look.pressed {
            field(self.hdc, rect, self.dpi, self.look, self.palette);
        }
        glyph(self.hdc, rect, code, self.scale(16), self.palette.text);
        self.focus(rect, RADIUS_CONTROL);
    }

    /// A bar for a task whose end is not known: a part of it goes to and fro. `step` counts up to
    /// [`PROGRESS_STEPS`].
    pub fn progress(&self, step: u8) {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = self.rect;
        let height = self.scale(3).max(2);
        let top = (top + bottom - height) / 2;
        let corner = corner_diameter(RADIUS_CONTROL, self.dpi);
        let bar = |left, right, color| {
            let rect = Rect::new(left, top, right, top + height);
            solid(self.hdc, rect, corner, color);
        };
        bar(left, right, self.palette.outline);
        let width = right - left;
        let part = (width / 5).max(self.scale(32)).min(width);
        let (step, half) = (i32::from(step), i32::from(PROGRESS_STEPS) / 2);
        let left = left + (width - part) * (half - (step - half).abs()) / half;
        bar(left, left + part, self.palette.link);
    }

    /// A label with a 40 × 20 switch at the right edge.
    pub fn switch(&self, label: &str) {
        let palette = self.palette;
        let rests = self.look.disabled;
        let inner = self.inner();
        let (width, height) = (self.scale(40), self.scale(20));
        let left = inner.right - width;
        let top = (inner.top + inner.bottom - height) / 2;
        let on = self.look.selected;
        let track = Rect::new(left, top, left + width, top + height);
        let knob_color = if on {
            solid(self.hdc, track, height, self.ink(palette.accent));
            if rests {
                palette.page
            } else {
                palette.on_accent
            }
        } else {
            rounded(self.hdc, track, height, palette.page, palette.tertiary);
            palette.tertiary
        };
        let grown_knob = (self.look.hot || self.look.pressed) && !rests;
        let knob = self.scale(if grown_knob { 14 } else { 12 });
        let inset = (height - knob) / 2;
        let x = if on {
            left + width - inset - knob
        } else {
            left + inset
        };
        let knob_rect = Rect::new(x, top + inset, x + knob, top + inset + knob);
        solid(self.hdc, knob_rect, knob, knob_color);
        let text = RECT {
            right: left - self.scale(12),
            ..inner
        };
        self.text(label, text, LABEL, self.ink(palette.text), Align::Left);
        let switch = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        self.focus(switch, 10);
    }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn area(rect: RECT) -> Rect {
    Rect::new(rect.left, rect.top, rect.right, rect.bottom)
}

fn grown(rect: RECT, by: i32) -> RECT {
    RECT {
        left: rect.left - by,
        top: rect.top - by,
        right: rect.right + by,
        bottom: rect.bottom + by,
    }
}

/// A glyph of the icon font in the middle of `rect`. At small scales its strokes are thinner than a
/// pixel, and antialiasing makes them pale; the second pass gives them the contrast of a control.
fn glyph(hdc: HDC, rect: RECT, code: u16, size: i32, color: COLORREF) {
    for _ in 0..2 {
        icon(hdc, area(rect), code, size, color, true);
    }
}

/// A horizontal line from `left` to `right` at the height `y`.
pub fn line(hdc: HDC, (left, right): (i32, i32), y: i32, dpi: u32, color: COLORREF) {
    let ends = [POINT { x: left, y }, POINT { x: right, y }];
    with_pen(hdc, PS_SOLID, scale(1, dpi).max(1), color, || unsafe {
        let _ = Polyline(hdc, &ends);
    });
}

/// The box of a button, a closed combo box or a text field.
pub fn field(hdc: HDC, rect: RECT, dpi: u32, look: Look, palette: &Palette) {
    let fill = if (look.hot || look.pressed) && !look.disabled {
        palette.control_hover
    } else {
        palette.control
    };
    let corner = corner_diameter(RADIUS_CONTROL, dpi);
    rounded(hdc, area(rect), corner, fill, palette.outline);
}

/// The focus ring on the outermost pixels of a native control, which has no room around it.
pub fn focus_inside(hdc: HDC, rect: RECT, dpi: u32, palette: &Palette) {
    let extent = focus_extent(dpi);
    let radius = (scale(RADIUS_CONTROL, dpi) - extent).max(0);
    let colors = (palette.page, palette.link);
    colored_focus_ring(hdc, grown(rect, -extent), radius, dpi, colors);
}

/// The color of the title bar: that of the page, but a contrast theme has one of its own.
fn caption_color() -> u32 {
    if crate::theme::high_contrast() {
        DWMWA_COLOR_DEFAULT
    } else {
        palette().page.0
    }
}

/// Gives the native controls the style of the theme, and the title bar the color of the page.
pub fn theme_window(hwnd: HWND) {
    let caption = caption_color();
    unsafe {
        crate::theme::apply_window_theme(hwnd, crate::theme::dark_controls(), false);
        // Windows 10 refuses the color and keeps its title bar.
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            size_of::<u32>() as u32,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drawing::canvas::{Canvas as Bitmap, Rgb, assert_color, distance, rgb as channels};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmGetWindowAttribute};

    /// Three device pixels for one of the design, so that strokes hold their full color.
    pub const DPI: u32 = 288;
    /// The height of the control: a row with the room for the ring.
    pub const HEIGHT: i32 = 40 * 3;
    pub const WIDTH: i32 = 372 * 3;
    pub const PAD: i32 = super::PAD * 3;
    pub const THEMES: [ThemePreference; 2] = [ThemePreference::Light, ThemePreference::Dark];

    /// Draws a control of this `height` on the page.
    pub fn drawn(height: i32, look: Look, draw: impl FnOnce(&Canvas)) -> Bitmap {
        drawn_at(DPI, (WIDTH, height), look, draw)
    }

    pub fn drawn_at(
        dpi: u32,
        (width, height): (i32, i32),
        look: Look,
        draw: impl FnOnce(&Canvas),
    ) -> Bitmap {
        let palette = palette();
        let bitmap = Bitmap::new(width, height, palette.page);
        draw(&Canvas {
            hdc: bitmap.hdc,
            rect: RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            dpi,
            look,
            palette: &palette,
        });
        bitmap
    }

    /// The left and right end of what differs from the page between these rows.
    pub fn extent(bitmap: &Bitmap, (top, bottom): (i32, i32)) -> (i32, i32) {
        let page = vec![channels(palette().page); bitmap.pixels().len()];
        let (left, _, right, _) = bitmap
            .changed_within(&page, (0, top, bitmap.width, bottom))
            .expect("something is drawn");
        (left, right)
    }

    pub fn has_ink(bitmap: &Bitmap, (left, right): (i32, i32), color: COLORREF) -> bool {
        bitmap.closest(left, 0, right, bitmap.height, channels(color)) <= 4
    }

    pub const HOT: Look = Look {
        hot: true,
        primary: false,
        selected: false,
        disabled: false,
        pressed: false,
        focus: false,
    };
    pub const FOCUS: Look = Look {
        hot: false,
        focus: true,
        ..HOT
    };
    pub const SELECTED: Look = Look {
        hot: false,
        selected: true,
        ..HOT
    };
    const PRESSED: Look = Look {
        hot: false,
        pressed: true,
        ..HOT
    };
    /// Under the pointer, which changes nothing then.
    const RESTS: Look = Look {
        disabled: true,
        ..HOT
    };

    #[test]
    fn a_link_ends_at_the_margin_and_is_underlined_under_the_pointer() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let link = |look| drawn(HEIGHT, look, |canvas| canvas.link("Change", palette.link));
            let below = HEIGHT / 2 + 7 * 3;
            let underlined = |bitmap: &Bitmap| {
                // Under the last letter, which has no descender.
                let x = WIDTH - PAD - 12;
                distance(bitmap.pixel(x, below), channels(palette.link)) <= 4
            };
            let plain = link(Look::default());
            assert!(has_ink(&plain, (WIDTH - 200, WIDTH), palette.link));
            let (_, right) = extent(&plain, (0, HEIGHT));
            assert!((right - (WIDTH - PAD)).abs() <= 4, "it ends at {right}");
            assert!(!underlined(&plain));
            assert!(underlined(&link(HOT)));

            let rests = link(RESTS);
            assert!(!has_ink(&rests, (0, WIDTH), palette.link));
            assert!(has_ink(&rests, (WIDTH - 200, WIDTH), palette.tertiary));
        }
    }

    /// The fill of a button without a text.
    fn fill(look: Look, draw: impl FnOnce(&Canvas)) -> Rgb {
        drawn(HEIGHT, look, draw).pixel(WIDTH / 2, HEIGHT / 2)
    }

    #[test]
    fn a_button_changes_its_fill_under_the_pointer_and_while_it_is_pressed() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            assert_ne!(palette.control, palette.control_hover);
            for (look, expected) in [
                (Look::default(), palette.control),
                (HOT, palette.control_hover),
                (PRESSED, palette.control_hover),
                (RESTS, palette.control),
            ] {
                let fill = fill(look, |canvas| canvas.button("", palette.text));
                assert_color(fill, expected, 0, "the fill");
            }
        }
    }

    #[test]
    fn only_the_main_button_has_the_accent_color_and_only_while_it_works() {
        // The accent color with 10 and 20 parts in a hundred of the page.
        for (preference, hot, pressed) in [
            (ThemePreference::Light, 0x1875C5, 0x3083CA),
            (ThemePreference::Dark, 0x47B1E8, 0x43A1D2),
        ] {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            for (look, expected) in [
                (Look::default(), palette.accent),
                (HOT, rgb(hot)),
                (PRESSED, rgb(pressed)),
                (RESTS, palette.control),
            ] {
                let fill = fill(look, |canvas| canvas.main_button(""));
                assert_color(fill, expected, 0, "the fill");
            }
            let middle = (WIDTH / 2 - 150, WIDTH / 2 + 150);
            let text = |look| drawn(HEIGHT, look, |canvas| canvas.main_button("Hello"));
            assert!(has_ink(&text(Look::default()), middle, palette.on_accent));
            assert!(has_ink(&text(RESTS), middle, palette.tertiary));
            // The ring has the color of the fill and stands apart from it.
            for (look, ring) in [(FOCUS, palette.link), (Look::default(), palette.page)] {
                assert_color(text(look).pixel(WIDTH / 2, PAD / 2), ring, 4, "the ring");
            }
        }
        let _theme = ForcedTheme::with_contrast(ThemePreference::Dark);
        let accent = palette().accent;
        for look in [HOT, PRESSED] {
            let fill = fill(look, |canvas| canvas.main_button(""));
            assert_color(fill, accent, 0, "a contrast theme has no shades of it");
        }
    }

    #[test]
    fn what_deletes_something_is_named_in_the_critical_color_while_it_works() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            type Draw = fn(&Canvas);
            let controls: [Draw; 2] = [
                |canvas| canvas.link("Delete", canvas.palette.critical),
                |canvas| canvas.button("Delete", canvas.palette.critical),
            ];
            for draw in controls {
                let works = drawn(HEIGHT, Look::default(), draw);
                assert!(has_ink(&works, (0, WIDTH), palette.critical));
                let rests = drawn(HEIGHT, RESTS, draw);
                assert!(!has_ink(&rests, (0, WIDTH), palette.critical));
            }
        }
    }

    #[test]
    fn the_back_button_is_only_an_arrow_until_the_pointer_is_over_it() {
        const BACK: u16 = 0xe72b;
        const SIZE: i32 = 40 * 3;
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let back = |look| drawn_at(DPI, (SIZE, SIZE), look, |canvas| canvas.icon_button(BACK));
            // Over the arrow, which is 16 high in the middle.
            let (x, y) = (SIZE / 2, PAD + 9);
            let plain = back(Look::default());
            assert_color(plain.pixel(x, y), palette.page, 0, "no box");
            assert!(has_ink(&plain, (0, SIZE), palette.text), "the arrow");
            for look in [HOT, PRESSED] {
                assert_color(back(look).pixel(x, y), palette.control_hover, 0, "the box");
            }
        }
    }

    #[test]
    fn the_progress_goes_from_one_end_to_the_other_and_back() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let moving = |step| {
                let bitmap = drawn_at(DPI, (192 * 3, 9), Look::default(), |canvas| {
                    canvas.progress(step);
                });
                let moves = |x: &i32| distance(bitmap.pixel(*x, 4), channels(palette.link)) <= 4;
                let place: Vec<i32> = (0..bitmap.width).filter(moves).collect();
                (place[0], place.len() as i32)
            };
            let (start, width) = moving(0);
            assert!(start <= 2, "it starts at the left end: {start}");
            // A fifth of the bar; its ends are round.
            assert!((width - 192 * 3 / 5).abs() <= 6, "{width}");
            let (middle, _) = moving(PROGRESS_STEPS / 4);
            let (end, _) = moving(PROGRESS_STEPS / 2);
            assert!(start < middle && middle < end);
            assert!(
                (end + width - 192 * 3).abs() <= 4,
                "it ends at the right end"
            );
            assert_eq!(moving(PROGRESS_STEPS * 3 / 4).0, middle, "on the way back");
        }
    }

    #[test]
    fn a_switch_shows_its_state_with_the_knob_and_the_accent() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let switch = |look| drawn(HEIGHT, look, |canvas| canvas.switch("Hello"));
            let (right, middle) = (WIDTH - PAD, HEIGHT / 2);
            let (knob_off, knob_on) = (right - 120 + 30, right - 30);

            let off = switch(Look::default());
            assert_color(off.pixel(knob_off, middle), palette.tertiary, 4, "knob");
            assert_color(off.pixel(knob_on, middle), palette.page, 0, "track");
            assert!(!has_ink(&off, (0, WIDTH), palette.accent));
            assert!(has_ink(&off, (0, 200), palette.text), "the label");

            let on = switch(SELECTED);
            assert_color(on.pixel(knob_on, middle), palette.on_accent, 4, "knob");
            assert_color(on.pixel(knob_off, middle), palette.accent, 4, "track");

            // While it rests, it still shows its state.
            let rests = switch(Look {
                disabled: true,
                ..SELECTED
            });
            assert_color(rests.pixel(knob_on, middle), palette.page, 4, "knob");
            assert_color(rests.pixel(knob_off, middle), palette.tertiary, 4, "track");
            assert!(!has_ink(&rests, (0, 200), palette.text), "the label");
        }
    }

    #[test]
    fn the_track_and_the_knob_of_a_switch_have_their_full_size() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let on = drawn_at(96, (372, 40), SELECTED, |canvas| canvas.switch(""));
            // The track covers 328..368 × 10..30 with ends of the radius 10. No pixel of its first
            // and last column lies all in the round ends; these do, and would not with 9.5.
            for (x, y) in [(329, 16), (329, 23), (366, 16), (366, 23)] {
                assert_color(on.pixel(x, y), palette.accent, 0, "end of the track");
            }
            for y in [10, 29] {
                assert_color(on.pixel(348, y), palette.accent, 0, "edge of the track");
            }
            // The knob covers 352..364 × 14..26 with the radius 6.
            for (x, y) in [(353, 17), (353, 22), (362, 17), (362, 22), (355, 15)] {
                assert_color(on.pixel(x, y), palette.on_accent, 0, "knob");
            }
            for x in [351, 364] {
                assert_color(on.pixel(x, 20), palette.accent, 0, "around the knob");
            }
        }
    }

    #[test]
    fn the_focus_ring_has_the_accent_color_and_stays_in_the_control() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let accent = palette().link;
            type Draw = fn(&Canvas);
            let controls: [(&str, i32, Draw); 4] = [
                ("link", WIDTH / 2, |canvas| {
                    canvas.link("Change", canvas.palette.link);
                }),
                ("button", WIDTH / 2, |canvas| {
                    canvas.button("Turn off", canvas.palette.text);
                }),
                ("back", WIDTH / 4, |canvas| canvas.icon_button(0xe72b)),
                ("switch", WIDTH - PAD - 60, |canvas| canvas.switch("Hello")),
            ];
            for (name, x, draw) in controls {
                // The outer stroke lies in the room around the control, above its middle.
                let ring = |look| {
                    let bitmap = drawn(HEIGHT, look, draw);
                    (0..HEIGHT / 2).any(|y| distance(bitmap.pixel(x, y), channels(accent)) <= 4)
                };
                assert!(ring(FOCUS), "{name} with the focus");
                assert!(!ring(Look::default()), "{name} without it");
            }
        }
    }

    #[test]
    fn every_text_can_be_read_on_what_it_stands_on() {
        let contrast = crate::theme::contrast;
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let own = palette();
            for (ink, surface) in [
                (own.text, own.page),
                (own.secondary, own.page),
                (own.critical, own.page),
                (own.critical, own.control),
                (own.link, own.page),
                (own.text, own.selection),
                (own.secondary, own.selection),
                (own.on_accent, own.accent),
                (own.on_accent, own.accent_hover),
            ] {
                let ratio = contrast(ink, surface);
                assert!(
                    ratio >= 4.5,
                    "{preference:?} {ink:?} {surface:?}: {ratio:.2}"
                );
            }
            // The check mark of the selected item is no text.
            assert!(contrast(own.link, own.selection) >= 3.0);
        }
    }

    #[test]
    fn a_contrast_theme_brings_its_own_colors() {
        let _theme = ForcedTheme::with_contrast(ThemePreference::Dark);
        let (own, tokens) = (palette(), crate::theme::tokens());
        assert_eq!((own.page, own.text), (tokens.page, tokens.text));
        assert_eq!(own.accent, tokens.accent);
        assert_eq!(own.on_accent, tokens.accent_text);
        assert_eq!(own.selection, own.accent, "what is selected has one color");
        assert_eq!((own.outline, own.line), (tokens.text, tokens.text));
    }

    #[test]
    fn the_title_bar_is_part_of_the_page_unless_a_contrast_theme_colors_it() {
        let dialog = TestDialog::new();
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            assert_eq!(caption_color(), palette().page.0);
            theme_window(dialog.window);
            let mut dark = BOOL::default();
            unsafe {
                DwmGetWindowAttribute(
                    dialog.window,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&raw mut dark).cast(),
                    size_of::<BOOL>() as u32,
                )
            }
            .expect("the window has a title bar");
            assert_eq!(dark.as_bool(), preference == ThemePreference::Dark);
        }
        let _theme = ForcedTheme::with_contrast(ThemePreference::Dark);
        assert_eq!(caption_color(), DWMWA_COLOR_DEFAULT);
    }
}
