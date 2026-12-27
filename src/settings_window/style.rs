//! The colors of the Settings window and the controls that it draws itself. Each of them leaves
//! [`layout::PAD`] free around what it shows, where its focus ring goes.
use super::{layout, scale};
use crate::capture::Rect;
use crate::drawing::{
    Align, Look, TextStyle, colored_focus_ring, corner_diameter, focus_extent, icon, rounded,
    sized_text, solid, text_width, with_pen,
};
use crate::theme::{RADIUS_CONTROL, Theme, rgb};
use windows::Win32::Foundation::{COLORREF, POINT, RECT};
use windows::Win32::Graphics::Gdi::{HDC, PS_SOLID, Polyline};

pub(super) const LABEL: TextStyle = (crate::theme::FONT_BODY_PX, 400);
pub(super) const SMALL: TextStyle = (12, 400);

pub(super) const CHEVRON_DOWN: u16 = 0xe70d;
const CHEVRON_UP: u16 = 0xe70e;

#[derive(Clone, Copy)]
pub(super) struct Palette {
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
    /// The accent color of Windows as a fill, and what stands on it.
    pub accent: COLORREF,
    pub on_accent: COLORREF,
    /// The accent color for links and the focus.
    pub link: COLORREF,
}

pub(super) fn palette() -> Palette {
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
            on_accent: tokens.accent_text,
            link: tokens.accent_ink,
        };
    }
    let (accent, on_accent) = crate::theme::accent();
    match crate::theme::theme() {
        Theme::Dark => Palette {
            page: rgb(0x202020),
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
            on_accent,
            link: accent,
        },
        Theme::Light => Palette {
            page: rgb(0xF3F3F3),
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
            on_accent,
            link: accent,
        },
    }
}

/// What the drawn controls have in common: where they draw, at which scale and in which state.
pub(super) struct Canvas<'a> {
    pub hdc: HDC,
    /// All of the control.
    pub rect: RECT,
    pub dpi: u32,
    pub look: Look,
    pub palette: &'a Palette,
}

impl Canvas<'_> {
    fn scale(&self, value: i32) -> i32 {
        scale(value, self.dpi)
    }

    /// The control without the room for its focus ring.
    fn inner(&self) -> RECT {
        grown(self.rect, -self.scale(layout::PAD))
    }

    fn text(&self, text: &str, rect: RECT, style: TextStyle, color: COLORREF, align: Align) {
        let (mut text, mut rect) = (utf16(text), rect);
        sized_text(
            self.hdc, &mut text, &mut rect, self.dpi, style, color, align,
        );
    }

    fn width_of(&self, text: &str, style: TextStyle) -> i32 {
        text_width(self.hdc, &utf16(text), self.dpi, style)
    }

    /// The ring around `rect` with this corner `radius`, while the control has the focus.
    fn focus(&self, rect: RECT, radius: i32) {
        if self.look.focus {
            let colors = (self.palette.page, self.palette.link);
            colored_focus_ring(self.hdc, rect, self.scale(radius), self.dpi, colors);
        }
    }

    /// `text` in the link color inside `rect`, underlined under the pointer.
    fn link_text(&self, text: &str, rect: RECT, style: TextStyle, align: Align) {
        if text.is_empty() {
            return;
        }
        let color = if self.look.disabled {
            self.palette.tertiary
        } else {
            self.palette.link
        };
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

    /// A link with its text at the right edge.
    pub fn link(&self, text: &str, style: TextStyle) {
        let rect = self.inner();
        self.link_text(text, rect, style, Align::Right);
        self.focus(rect, RADIUS_CONTROL);
    }

    pub fn button(&self, text: &str) {
        let rect = self.inner();
        field(self.hdc, rect, self.dpi, self.look, self.palette);
        self.text(text, rect, LABEL, self.palette.text, Align::Center);
        self.focus(rect, RADIUS_CONTROL);
    }

    /// A label with a 40 × 20 switch at the right edge.
    pub fn switch(&self, label: &str) {
        let palette = self.palette;
        let inner = self.inner();
        let (width, height) = (self.scale(40), self.scale(20));
        let left = inner.right - width;
        let top = (inner.top + inner.bottom - height) / 2;
        let on = self.look.selected;
        let track = Rect::new(left, top, left + width, top + height);
        let knob_color = if on {
            solid(self.hdc, track, height, palette.accent);
            palette.on_accent
        } else {
            rounded(self.hdc, track, height, palette.page, palette.tertiary);
            palette.tertiary
        };
        let grown_knob = self.look.hot || self.look.pressed;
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
        self.text(label, text, LABEL, palette.text, Align::Left);
        let switch = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        self.focus(switch, 10);
    }

    /// The row that shows and hides more of the window: its label and a chevron, and while the rest
    /// is hidden a `hint` at what that is.
    pub fn disclosure(&self, label: &str, hint: &str) {
        let inner = self.inner();
        let open = self.look.selected;
        self.text(label, inner, LABEL, self.palette.text, Align::Left);
        let chevron_left = inner.right - self.scale(12);
        if !open {
            let hint_rect = RECT {
                left: inner.left + self.width_of(label, LABEL) + self.scale(12),
                right: chevron_left - self.scale(12),
                ..inner
            };
            self.text(hint, hint_rect, SMALL, self.palette.tertiary, Align::Left);
        }
        chevron(
            self.hdc,
            Rect::new(chevron_left, inner.top, inner.right, inner.bottom),
            if open { CHEVRON_UP } else { CHEVRON_DOWN },
            self.scale(12),
            self.palette.text,
        );
        self.focus(inner, RADIUS_CONTROL);
    }

    /// The `keys` of the shortcut as key caps, with `caption` and the text of a link under them.
    /// While it is `listening` for a new shortcut, the outline of the caps has the accent color.
    pub fn shortcut(&self, keys: &[&str], (caption, link): (&str, &str), listening: bool) {
        let inner = self.inner();
        let gap = self.scale(CAP_GAP);
        let (size, widths) = self.fit_caps(keys, inner.right - inner.left);
        let total = widths.iter().sum::<i32>() + gap * (widths.len() as i32 - 1);
        let caps = RECT {
            left: (inner.left + inner.right - total) / 2,
            right: (inner.left + inner.right + total) / 2,
            top: inner.top,
            bottom: inner.top + self.scale(layout::KEY_CAP),
        };
        let mut left = caps.left;
        for (key, width) in keys.iter().zip(widths) {
            let cap = RECT {
                left,
                right: left + width,
                ..caps
            };
            self.key_cap(key, cap, size, listening);
            left = cap.right + gap;
        }
        self.focus(caps, CAP_RADIUS);

        let top = inner.top + self.scale(layout::CAPTION_Y);
        let caption_width = self.width_of(caption, SMALL);
        let both = caption_width + self.width_of(link, SMALL);
        let caption_rect = RECT {
            left: (inner.left + inner.right - both) / 2,
            top,
            right: inner.right,
            bottom: top + self.scale(layout::SMALL_LINE),
        };
        let color = self.palette.secondary;
        self.text(caption, caption_rect, SMALL, color, Align::Left);
        let link_rect = RECT {
            left: caption_rect.left + caption_width,
            ..caption_rect
        };
        self.link_text(link, link_rect, SMALL, Align::Left);
    }

    /// The largest type for the `keys` with which their caps fit into `room`, and the widths of the
    /// caps. A cap is at least as wide as it is high.
    fn fit_caps(&self, keys: &[&str], room: i32) -> (i32, Vec<i32>) {
        let gaps = self.scale(CAP_GAP) * (keys.len() as i32 - 1);
        let widths = |(size, padding): (i32, i32)| -> Vec<i32> {
            keys.iter()
                .map(|key| {
                    let text = self.width_of(key, (size, CAP_WEIGHT));
                    (text + 2 * self.scale(padding)).max(self.scale(layout::KEY_CAP))
                })
                .collect()
        };
        let [others @ .., smallest] = CAP_SIZES;
        for size in others {
            let widths = widths(size);
            if widths.iter().sum::<i32>() + gaps <= room {
                return (size.0, widths);
            }
        }
        (smallest.0, widths(smallest))
    }

    fn key_cap(&self, key: &str, rect: RECT, size: i32, listening: bool) {
        let palette = self.palette;
        let outline = if listening {
            palette.link
        } else {
            palette.outline
        };
        let corner = corner_diameter(CAP_RADIUS, self.dpi);
        // One on the other, each a pixel shorter: their outlines make the thicker lower edge.
        let edge = self.scale(CAP_EDGE);
        for raised in 0..edge {
            rounded(
                self.hdc,
                Rect::new(rect.left, rect.top, rect.right, rect.bottom - raised),
                corner,
                palette.key_cap,
                outline,
            );
        }
        // The face between the outline at the top and that edge.
        let face = RECT {
            top: rect.top + 1,
            bottom: rect.bottom - edge,
            ..rect
        };
        self.text(key, face, (size, CAP_WEIGHT), palette.text, Align::Center);
    }
}

/// Type and padding beside the text of the key caps, tried from the first until they fit.
const CAP_SIZES: [(i32, i32); 4] = [(20, 27), (20, 14), (16, 12), (14, 7)];
const CAP_WEIGHT: i32 = crate::theme::FONT_WEIGHT_SECTION;
const CAP_GAP: i32 = 6;
const CAP_RADIUS: i32 = 7;
/// Height of the lower edge of a key cap.
const CAP_EDGE: i32 = 2;

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn grown(rect: RECT, by: i32) -> RECT {
    RECT {
        left: rect.left - by,
        top: rect.top - by,
        right: rect.right + by,
        bottom: rect.bottom + by,
    }
}

/// A horizontal line from `left` to `right` at the height `y`.
pub(super) fn line(hdc: HDC, (left, right): (i32, i32), y: i32, dpi: u32, color: COLORREF) {
    let ends = [POINT { x: left, y }, POINT { x: right, y }];
    with_pen(hdc, PS_SOLID, scale(1, dpi).max(1), color, || unsafe {
        let _ = Polyline(hdc, &ends);
    });
}

/// The box of a button or a closed combo box.
pub(super) fn field(hdc: HDC, rect: RECT, dpi: u32, look: Look, palette: &Palette) {
    let fill = if look.hot || look.pressed {
        palette.control_hover
    } else {
        palette.control
    };
    rounded(
        hdc,
        Rect::new(rect.left, rect.top, rect.right, rect.bottom),
        corner_diameter(RADIUS_CONTROL, dpi),
        fill,
        palette.outline,
    );
}

/// The focus ring on the outermost pixels of a native control, which has no room around it.
pub(super) fn focus_inside(hdc: HDC, rect: RECT, dpi: u32, palette: &Palette) {
    let extent = focus_extent(dpi);
    let radius = (scale(RADIUS_CONTROL, dpi) - extent).max(0);
    let colors = (palette.page, palette.link);
    colored_focus_ring(hdc, grown(rect, -extent), radius, dpi, colors);
}

/// A chevron of the icon font. At small scales its strokes are thinner than a pixel, and
/// antialiasing makes them pale; the second pass gives them the contrast of a control.
pub(super) fn chevron(hdc: HDC, rect: Rect, glyph: u16, size: i32, color: COLORREF) {
    for _ in 0..2 {
        icon(hdc, rect, glyph, size, color, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::canvas::{Canvas as Bitmap, assert_color, distance, rgb as channels};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;

    /// Three device pixels for one of the design, so that strokes hold their full color.
    const DPI: u32 = 288;
    /// The height of the control: a row with the room for the ring.
    const HEIGHT: i32 = 40 * 3;
    const WIDTH: i32 = 372 * 3;
    const PAD: i32 = layout::PAD * 3;
    const THEMES: [ThemePreference; 2] = [ThemePreference::Light, ThemePreference::Dark];

    /// Draws a control of this `height` on the page.
    fn drawn(height: i32, look: Look, draw: impl FnOnce(&Canvas)) -> Bitmap {
        drawn_at(DPI, (WIDTH, height), look, draw)
    }

    fn drawn_at(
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
    fn extent(bitmap: &Bitmap, (top, bottom): (i32, i32)) -> (i32, i32) {
        let page = vec![channels(palette().page); bitmap.pixels().len()];
        let (left, _, right, _) = bitmap
            .changed_within(&page, (0, top, bitmap.width, bottom))
            .expect("something is drawn");
        (left, right)
    }

    fn has_ink(bitmap: &Bitmap, (left, right): (i32, i32), color: COLORREF) -> bool {
        bitmap.closest(left, 0, right, bitmap.height, channels(color)) <= 4
    }

    const HOT: Look = Look {
        hot: true,
        primary: false,
        selected: false,
        disabled: false,
        pressed: false,
        focus: false,
    };
    const FOCUS: Look = Look {
        hot: false,
        focus: true,
        ..HOT
    };
    const SELECTED: Look = Look {
        hot: false,
        selected: true,
        ..HOT
    };

    #[test]
    fn a_link_ends_at_the_margin_and_is_underlined_under_the_pointer() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let link = |look| drawn(HEIGHT, look, |canvas| canvas.link("Change", LABEL));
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

            let disabled = Look {
                disabled: true,
                ..HOT
            };
            let disabled = link(disabled);
            assert!(!has_ink(&disabled, (0, WIDTH), palette.link));
            assert!(has_ink(&disabled, (WIDTH - 200, WIDTH), palette.tertiary));
        }
    }

    #[test]
    fn the_link_under_the_shortcut_is_underlined_under_the_pointer_and_its_caption_is_not() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let accent = channels(palette().link);
        let (caption, link) = ("Press · ", "Change");
        // Under the letters of the line below the key cap.
        let y = PAD + (layout::CAPTION_Y + layout::SMALL_LINE / 2 + 6) * 3;
        let row = |look| {
            let bitmap = drawn(83 * 3, look, |canvas| {
                canvas.shortcut(&["Hello"], (caption, link), false);
            });
            let width = |text| text_width(bitmap.hdc, &utf16(text), DPI, SMALL);
            let colored = (0..WIDTH).filter(|&x| bitmap.pixel(x, y) == accent);
            (colored.collect::<Vec<_>>(), width(caption), width(link))
        };
        let (underline, caption_width, link_width) = row(HOT);
        let left = (WIDTH - caption_width - link_width) / 2 + caption_width;
        let (first, last) = (underline[0], underline[underline.len() - 1]);
        // The ends of the stroke are round and reach a little further.
        assert!((first - left).abs() <= 3, "{first}, not {left}");
        assert!((last - left - link_width).abs() <= 3, "it ends at {last}");
        assert_eq!(underline.len() as i32, last - first + 1, "without a gap");

        let (letters, ..) = row(Look::default());
        assert!((letters.len() as i32) < link_width / 4, "only the letter g");
    }

    #[test]
    fn a_button_changes_its_fill_under_the_pointer_and_while_it_is_pressed() {
        const PRESSED: Look = Look {
            hot: false,
            pressed: true,
            ..HOT
        };
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            assert_ne!(palette.control, palette.control_hover);
            for (look, fill) in [
                (Look::default(), palette.control),
                (HOT, palette.control_hover),
                (PRESSED, palette.control_hover),
            ] {
                let button = drawn(HEIGHT, look, |canvas| canvas.button(""));
                assert_color(button.pixel(WIDTH / 2, HEIGHT / 2), fill, 0, "the fill");
            }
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
    fn the_chevrons_have_the_contrast_of_a_control_at_the_smallest_scale() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            for (name, size, ink, fill) in [
                ("combo box", 10, palette.secondary, palette.control),
                ("more settings", 12, palette.text, palette.page),
            ] {
                let bitmap = Bitmap::new(32, 32, fill);
                chevron(bitmap.hdc, Rect::new(0, 0, 32, 32), CHEVRON_DOWN, size, ink);
                let pixels = bitmap.pixels().into_iter();
                let ratios = pixels.map(|[red, green, blue]| {
                    let color = COLORREF(u32::from_le_bytes([red, green, blue, 0]));
                    crate::theme::contrast(color, fill)
                });
                let ratio = ratios.fold(1.0, f64::max);
                assert!(ratio >= 3.0, "{name}, {preference:?}: {ratio}");
            }
        }
    }

    #[test]
    fn the_hint_shows_only_while_the_rest_is_hidden() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let row = |look| {
            drawn(HEIGHT, look, |canvas| {
                canvas.disclosure("More", "format, theme")
            })
        };
        let (closed, open) = (row(Look::default()), row(SELECTED));
        let hint = (160, WIDTH - 200);
        assert!(has_ink(&closed, hint, palette().tertiary));
        let page = channels(palette().page);
        let empty = (hint.0..hint.1).all(|x| open.pixel(x, HEIGHT / 2) == page);
        assert!(empty, "no hint in the open row");
        let chevron = (WIDTH - PAD - 36, WIDTH - PAD);
        assert!(has_ink(&closed, chevron, palette().text));
        assert!(has_ink(&open, chevron, palette().text));
    }

    #[test]
    fn the_focus_ring_has_the_accent_color_and_stays_in_the_control() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let accent = palette().link;
            type Draw = fn(&Canvas);
            let controls: [(&str, i32, Draw); 5] = [
                ("link", HEIGHT, |canvas| canvas.link("Change", LABEL)),
                ("button", HEIGHT, |canvas| canvas.button("Turn off")),
                ("disclosure", HEIGHT, |canvas| canvas.disclosure("A", "b")),
                ("shortcut", 83 * 3, |canvas| {
                    canvas.shortcut(&["PrintScreen"], ("Press · ", "Change"), false)
                }),
                ("switch", HEIGHT, |canvas| canvas.switch("Hello")),
            ];
            for (name, height, draw) in controls {
                // The outer stroke lies in the room around the control, above its middle.
                let ring = |look| {
                    let bitmap = drawn(height, look, draw);
                    let x = if name == "switch" {
                        WIDTH - PAD - 60
                    } else {
                        WIDTH / 2
                    };
                    (0..height / 2).any(|y| distance(bitmap.pixel(x, y), channels(accent)) <= 4)
                };
                assert!(ring(FOCUS), "{name} with the focus");
                assert!(!ring(Look::default()), "{name} without it");
            }
        }
    }

    #[test]
    fn every_shortcut_fits_between_the_margins_with_a_cap_for_each_key() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let height = 83 * 3;
        let caps = |shortcut: &str| {
            let keys: Vec<&str> = shortcut.split('+').collect();
            let bitmap = drawn(height, Look::default(), |canvas| {
                canvas.shortcut(&keys, ("Press · ", "Change"), false);
            });
            // A row of pixels under the text crosses the caps and the gaps between them.
            let y = PAD + (layout::KEY_CAP - 5) * 3;
            let fill = channels(palette().key_cap);
            let filled: Vec<bool> = (0..WIDTH).map(|x| bitmap.pixel(x, y) == fill).collect();
            let count = filled.windows(2).filter(|pair| !pair[0] && pair[1]).count();
            (count, extent(&bitmap, (0, PAD + layout::KEY_CAP * 3)))
        };
        for (shortcut, keys) in [
            ("PrintScreen", 1),
            ("Ctrl+Shift+S", 3),
            ("Ctrl+Alt+Shift+PrintScreen", 4),
            ("Ctrl+Alt+Shift+Win+PrintScreen", 5),
            // The settings file may spell the modifiers out.
            ("Control+Alt+Shift+Windows+PrintScreen", 5),
        ] {
            let (count, (left, right)) = caps(shortcut);
            assert_eq!(count, keys, "{shortcut}");
            assert!(left >= PAD && right <= WIDTH - PAD, "{shortcut}: {left}");
            assert!(
                (left - (WIDTH - right)).abs() <= 2,
                "{shortcut} is in the middle"
            );
        }
        let (_, (left, right)) = caps("PrintScreen");
        assert!((right - left - 160 * 3).abs() <= 24, "as wide as designed");
    }

    #[test]
    fn a_key_cap_has_a_lower_edge_of_2_at_every_scale_in_the_accent_color_while_listening() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let palette = palette();
        for (listening, outline) in [(false, palette.outline), (true, palette.link)] {
            for (dpi, edge) in [(96, 2), (144, 3), (192, 4), (288, 6)] {
                let size = (scale(372, dpi), scale(83, dpi));
                let bitmap = drawn_at(dpi, size, Look::default(), |canvas| {
                    canvas.shortcut(&["Hello"], ("", ""), listening);
                });
                let top = scale(layout::PAD, dpi);
                let bottom = top + scale(layout::KEY_CAP, dpi);
                let assert_row = |y, color, what: &str| {
                    assert_color(bitmap.pixel(size.0 / 2, y), color, 4, what);
                };
                assert_row(top, outline, "upper edge");
                for y in bottom - edge..bottom {
                    assert_row(y, outline, "lower edge");
                }
                assert_row(bottom - edge - 1, palette.key_cap, "above the lower edge");
                assert_row(bottom, palette.page, "under the key cap");
            }
        }
    }

    #[test]
    fn a_contrast_theme_brings_its_own_colors() {
        let _theme = ForcedTheme::with_contrast(ThemePreference::Dark);
        let (own, tokens) = (palette(), crate::theme::tokens());
        assert_eq!((own.page, own.text), (tokens.page, tokens.text));
        assert_eq!(own.accent, tokens.selection);
        assert_eq!(own.on_accent, tokens.selection_text);
        assert_eq!((own.outline, own.line), (tokens.text, tokens.text));
    }
}
