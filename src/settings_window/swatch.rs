//! A color swatch on the Editor tab: a round chip, the ring of the selected one and the focus
//! visual around both.
use super::scale;
use crate::drawing::{Look, focus_ring, rounded};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::HDC;

/// Height of a swatch in 96-DPI pixels. The focus visual of a selected one needs all of it.
pub(super) const HEIGHT: i32 = 34;
const CHIP: i32 = 20;
/// How far the ring of a selected swatch is outside its chip, and how wide it is.
const RING: i32 = 4;
const RING_WIDTH: i32 = 2;

/// Draws a swatch centered in `cell`.
pub(super) fn draw(hdc: HDC, cell: RECT, color: COLORREF, dpi: u32, look: Look) {
    let tokens = crate::theme::tokens();
    let circle = |diameter: i32, fill: COLORREF, stroke: COLORREF| {
        let left = (cell.left + cell.right - diameter) / 2;
        let top = (cell.top + cell.bottom - diameter) / 2;
        let (right, bottom) = (left + diameter, top + diameter);
        rounded(
            hdc,
            crate::capture::Rect::new(left, top, right, bottom),
            diameter,
            fill,
            stroke,
        );
        RECT {
            left,
            top,
            right,
            bottom,
        }
    };
    let chip = scale(CHIP, dpi);
    let ring = chip + 2 * scale(RING, dpi);
    let mut outline = None;
    if look.selected {
        outline = Some(circle(ring, tokens.accent_ink, tokens.accent_ink));
        let inside = ring - 2 * scale(RING_WIDTH, dpi);
        circle(inside, tokens.card, tokens.card);
    } else if look.hot {
        outline = Some(circle(ring, tokens.card, tokens.stroke));
    }
    let chip = circle(chip, color, tokens.stroke);
    if look.focus {
        let outline = outline.unwrap_or(chip);
        focus_ring(hdc, outline, (outline.right - outline.left) / 2, dpi);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::canvas::{Canvas, assert_color, distance, rgb};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;

    /// The chip color, unlike every color of the themes.
    const COLOR: COLORREF = COLORREF(0x0040_A0C0);
    const DPIS: [u32; 8] = [96, 120, 144, 168, 192, 216, 240, 288];
    const PLAIN: Look = Look {
        primary: false,
        selected: false,
        disabled: false,
        hot: false,
        pressed: false,
        focus: false,
    };

    fn themes() -> [fn() -> ForcedTheme; 3] {
        [
            || ForcedTheme::new(ThemePreference::Light),
            || ForcedTheme::new(ThemePreference::Dark),
            || ForcedTheme::with_contrast(ThemePreference::Light),
        ]
    }

    /// A swatch in a cell with a margin of `MARGIN` pixels around it.
    const MARGIN: i32 = 10;
    fn drawn(dpi: u32, look: Look) -> (Canvas, RECT) {
        let cell = RECT {
            left: MARGIN,
            top: MARGIN,
            right: MARGIN + scale(44, dpi),
            bottom: MARGIN + scale(HEIGHT, dpi),
        };
        let size = (cell.right + MARGIN, cell.bottom + MARGIN);
        let canvas = Canvas::new(size.0, size.1, crate::theme::tokens().card);
        draw(canvas.hdc, cell, COLOR, dpi, look);
        (canvas, cell)
    }

    #[test]
    fn the_focus_shows_on_a_selected_swatch_as_on_any_other() {
        for theme in themes() {
            let _theme = theme();
            let text = rgb(crate::theme::tokens().text);
            for dpi in DPIS {
                for selected in [false, true] {
                    // The focus stroke crosses the middle of the cell above the chip.
                    let stroke = |focus: bool| {
                        let look = Look {
                            selected,
                            focus,
                            ..PLAIN
                        };
                        let (canvas, cell) = drawn(dpi, look);
                        let middle = (cell.left + cell.right) / 2;
                        let chip = (cell.top + cell.bottom - scale(CHIP, dpi)) / 2;
                        canvas.closest(middle, cell.top, middle + 1, chip, text)
                    };
                    assert!(stroke(true) <= 6, "{dpi} DPI, selected: {selected}");
                    assert!(stroke(false) > 60, "{dpi} DPI, selected: {selected}");
                }
            }
        }
    }

    #[test]
    fn a_swatch_stays_inside_its_cell() {
        let _theme = ForcedTheme::new(ThemePreference::Light);
        for dpi in DPIS {
            for (selected, hot) in [(false, false), (false, true), (true, false), (true, true)] {
                let look = Look {
                    selected,
                    hot,
                    focus: true,
                    ..PLAIN
                };
                let (canvas, cell) = drawn(dpi, look);
                let empty = Canvas::new(canvas.width, canvas.height, crate::theme::tokens().card);
                let (left, top, right, bottom) = canvas
                    .changed_since(&empty.pixels())
                    .expect("a drawn swatch");
                assert!(
                    left >= cell.left
                        && top >= cell.top
                        && right <= cell.right
                        && bottom <= cell.bottom,
                    "{dpi} DPI, selected: {selected}: {left} {top} {right} {bottom}"
                );
            }
        }
    }

    #[test]
    fn the_selected_swatch_has_an_accent_ring_around_its_color() {
        const DPI: u32 = 288;
        for theme in themes() {
            let _theme = theme();
            let tokens = crate::theme::tokens();
            // One pixel inside the outer edge of the ring, and the middle of the chip.
            let probe = |look: Look| {
                let (canvas, cell) = drawn(DPI, look);
                let middle = (cell.left + cell.right) / 2;
                let center = (cell.top + cell.bottom) / 2;
                assert_color(canvas.pixel(middle, center), COLOR, 0, "the chip");
                canvas.pixel(middle - scale(CHIP / 2 + RING, DPI) + 1, center)
            };
            let selected = probe(Look {
                selected: true,
                ..PLAIN
            });
            assert_color(selected, tokens.accent_ink, 12, "the ring");
            assert!(distance(probe(PLAIN), rgb(tokens.card)) <= 12, "no ring");
        }
    }
}
