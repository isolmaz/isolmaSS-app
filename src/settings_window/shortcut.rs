//! The capture shortcut at the top of Settings, drawn as the keys to press.
use super::layout::{CAPTION_Y, KEY_CAP, SMALL_LINE};
use crate::capture::Rect;
use crate::drawing::{Align, corner_diameter, rounded};
use crate::ui::form::{Canvas, SMALL};
use windows::Win32::Foundation::RECT;

/// Type and padding beside the text of the key caps, tried from the first until they fit.
const CAP_SIZES: [(i32, i32); 4] = [(20, 27), (20, 14), (16, 12), (14, 7)];
const CAP_WEIGHT: i32 = crate::theme::FONT_WEIGHT_SECTION;
const CAP_GAP: i32 = 6;
const CAP_RADIUS: i32 = 7;
/// Height of the lower edge of a key cap.
const CAP_EDGE: i32 = 2;

/// The `keys` of the shortcut as key caps, with `caption` and the text of a link under them.
/// While it is `listening` for a new shortcut, the outline of the caps has the accent color.
pub(super) fn draw(canvas: &Canvas, keys: &[&str], (caption, link): (&str, &str), listening: bool) {
    let inner = canvas.inner();
    let gap = canvas.scale(CAP_GAP);
    let (size, widths) = fit_caps(canvas, keys, inner.right - inner.left);
    let total = widths.iter().sum::<i32>() + gap * (widths.len() as i32 - 1);
    let caps = RECT {
        left: (inner.left + inner.right - total) / 2,
        right: (inner.left + inner.right + total) / 2,
        top: inner.top,
        bottom: inner.top + canvas.scale(KEY_CAP),
    };
    let mut left = caps.left;
    for (key, width) in keys.iter().zip(widths) {
        let cap = RECT {
            left,
            right: left + width,
            ..caps
        };
        key_cap(canvas, key, cap, size, listening);
        left = cap.right + gap;
    }
    canvas.focus(caps, CAP_RADIUS);

    let top = inner.top + canvas.scale(CAPTION_Y);
    let caption_width = canvas.width_of(caption, SMALL);
    let both = caption_width + canvas.width_of(link, SMALL);
    let caption_rect = RECT {
        left: (inner.left + inner.right - both) / 2,
        top,
        right: inner.right,
        bottom: top + canvas.scale(SMALL_LINE),
    };
    let color = canvas.palette.secondary;
    canvas.text(caption, caption_rect, SMALL, color, Align::Left);
    let link_rect = RECT {
        left: caption_rect.left + caption_width,
        ..caption_rect
    };
    canvas.link_text(link, link_rect, SMALL, Align::Left, canvas.palette.link);
}

/// The largest type for the `keys` with which their caps fit into `room`, and the widths of the
/// caps. A cap is at least as wide as it is high.
fn fit_caps(canvas: &Canvas, keys: &[&str], room: i32) -> (i32, Vec<i32>) {
    let gaps = canvas.scale(CAP_GAP) * (keys.len() as i32 - 1);
    let widths = |(size, padding): (i32, i32)| -> Vec<i32> {
        keys.iter()
            .map(|key| {
                let text = canvas.width_of(key, (size, CAP_WEIGHT));
                (text + 2 * canvas.scale(padding)).max(canvas.scale(KEY_CAP))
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

fn key_cap(canvas: &Canvas, key: &str, rect: RECT, size: i32, listening: bool) {
    let palette = canvas.palette;
    let outline = if listening {
        palette.link
    } else {
        palette.outline
    };
    let corner = corner_diameter(CAP_RADIUS, canvas.dpi);
    // One on the other, each a pixel shorter: their outlines make the thicker lower edge.
    let edge = canvas.scale(CAP_EDGE);
    for raised in 0..edge {
        rounded(
            canvas.hdc,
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
    canvas.text(key, face, (size, CAP_WEIGHT), palette.text, Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::canvas::{assert_color, distance, rgb as channels};
    use crate::drawing::{Look, text_width};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;
    use crate::ui::form::tests::{DPI, FOCUS, HOT, PAD, THEMES, WIDTH, drawn, drawn_at, extent};
    use crate::ui::form::{self, palette, scale};

    /// The height of the shortcut with the room for the ring.
    const HEIGHT: i32 = 83 * 3;

    #[test]
    fn the_link_under_the_shortcut_is_underlined_under_the_pointer_and_its_caption_is_not() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let accent = channels(palette().link);
        let (caption, link) = ("Press · ", "Change");
        // Under the letters of the line below the key cap.
        let y = PAD + (CAPTION_Y + SMALL_LINE / 2 + 6) * 3;
        let row = |look| {
            let bitmap = drawn(HEIGHT, look, |canvas| {
                draw(canvas, &["Hello"], (caption, link), false);
            });
            let width = |text: &str| {
                let text: Vec<u16> = text.encode_utf16().collect();
                text_width(bitmap.hdc, &text, DPI, SMALL)
            };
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
    fn the_focus_ring_of_the_key_caps_has_the_accent_color() {
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let accent = channels(palette().link);
            // The outer stroke lies in the room above the caps.
            let ring = |look| {
                let bitmap = drawn(HEIGHT, look, |canvas| {
                    draw(canvas, &["PrintScreen"], ("Press · ", "Change"), false);
                });
                (0..HEIGHT / 2).any(|y| distance(bitmap.pixel(WIDTH / 2, y), accent) <= 4)
            };
            assert!(ring(FOCUS));
            assert!(!ring(Look::default()));
        }
    }

    #[test]
    fn every_shortcut_fits_between_the_margins_with_a_cap_for_each_key() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let caps = |shortcut: &str| {
            let keys: Vec<&str> = shortcut.split('+').collect();
            let bitmap = drawn(HEIGHT, Look::default(), |canvas| {
                draw(canvas, &keys, ("Press · ", "Change"), false);
            });
            // A row of pixels under the text crosses the caps and the gaps between them.
            let y = PAD + (KEY_CAP - 5) * 3;
            let fill = channels(palette().key_cap);
            let filled: Vec<bool> = (0..WIDTH).map(|x| bitmap.pixel(x, y) == fill).collect();
            let count = filled.windows(2).filter(|pair| !pair[0] && pair[1]).count();
            (count, extent(&bitmap, (0, PAD + KEY_CAP * 3)))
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
                    draw(canvas, &["Hello"], ("", ""), listening);
                });
                let top = scale(form::PAD, dpi);
                let bottom = top + scale(KEY_CAP, dpi);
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
}
