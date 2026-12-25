//! The magnifier shows the pixels around the pointer enlarged while a region or a color of the
//! screen is chosen. It belongs to the editor and is never part of an export.
use super::*;

/// Captured pixels in a row and in a column; an odd number, so that one is in the middle.
const PIXELS: i32 = 15;
// Lengths at 96 DPI.
/// Side of an enlarged pixel.
const CELL: i32 = 8;
const PADDING: i32 = 8;
const LINE: i32 = 20;
/// Air between the pointer and the panel.
const DISTANCE: i32 = 24;
/// Air between the panel and the edge of the monitor.
const MARGIN: i32 = 8;

#[derive(PartialEq)]
pub(super) struct Magnifier {
    /// The pixel in the middle, in capture coordinates.
    pixel: (i32, i32),
    panel: Rect,
    dpi: u32,
}

fn scaled(length: i32, dpi: u32) -> i32 {
    (length * dpi as i32 / 96).max(1)
}

/// Where a panel of `size` begins on one axis: after the pointer at `at`, or before it when
/// there is no room up to `high`. It stays between `low` and `high`.
fn beside(at: i32, distance: i32, size: i32, low: i32, high: i32) -> i32 {
    let after = at + distance;
    let start = if after + size <= high {
        after
    } else {
        at - distance - size
    };
    start.min(high - size).max(low)
}

impl Magnifier {
    /// Places the magnifier for `pixel` beside it, inside `monitor`.
    fn new(pixel: (i32, i32), monitor: Rect, dpi: u32) -> Self {
        let (margin, distance) = (scaled(MARGIN, dpi), scaled(DISTANCE, dpi));
        let safe = monitor.inflate(-margin, -margin);
        let width = PIXELS * scaled(CELL, dpi) + 2 * scaled(PADDING, dpi);
        let height = width + 2 * scaled(LINE, dpi);
        let left = beside(pixel.0, distance, width, safe.left, safe.right);
        let top = beside(pixel.1, distance, height, safe.top, safe.bottom);
        Self {
            pixel,
            panel: Rect::new(left, top, left + width, top + height),
            dpi,
        }
    }

    /// The area that [`render`](Self::render) draws in.
    pub(super) fn area(&self) -> Rect {
        crate::drawing::elevation_extent(self.panel, self.dpi)
    }

    fn scale(&self, length: i32) -> i32 {
        scaled(length, self.dpi)
    }

    /// Where the pixel `column` to the right and `row` below the one in the middle is shown.
    fn cell(&self, column: i32, row: i32) -> Rect {
        let (side, padding) = (self.scale(CELL), self.scale(PADDING));
        let left = self.panel.left + padding + (column + PIXELS / 2) * side;
        let top = self.panel.top + padding + (row + PIXELS / 2) * side;
        Rect::new(left, top, left + side, top + side)
    }

    /// Draws the panel into `buffer`, the pixels of the bitmap in `hdc`.
    pub(super) fn render(&self, hdc: HDC, buffer: &mut [u8], capture: &CaptureBuffer) {
        let tokens = crate::theme::tokens();
        let radius = crate::theme::RADIUS_OVERLAY;
        crate::drawing::elevation(hdc, self.panel, self.scale(radius), self.dpi);
        crate::drawing::rounded(
            hdc,
            self.panel,
            crate::drawing::corner_diameter(radius, self.dpi),
            tokens.card,
            tokens.stroke,
        );
        unsafe {
            let _ = GdiFlush();
        }
        let (width, height) = (capture.width, capture.height);
        for row in -(PIXELS / 2)..=PIXELS / 2 {
            for column in -(PIXELS / 2)..=PIXELS / 2 {
                // Beyond the edge of the capture the panel stays empty.
                if let Some(color) = capture.color_at(self.pixel.0 + column, self.pixel.1 + row) {
                    let cell = self.cell(column, row);
                    CaptureBuffer::fill_rect(buffer, width, height, &cell, color);
                }
            }
        }
        // A light and a dark ring around the middle: one of them shows on any color.
        let ring = self.scale(1);
        let inner = self.cell(0, 0).inflate(ring, ring);
        let outer = inner.inflate(ring, ring);
        for (rect, color) in [
            (inner, [255, 255, 255, 255]),
            (outer, crate::theme::BRAND_INK_BGRA),
        ] {
            CaptureBuffer::draw_border(buffer, width, height, &rect, color, ring, &self.panel);
        }
        let position = format!("{}, {}", capture.x + self.pixel.0, capture.y + self.pixel.1);
        let color = capture.color_hex_at(self.pixel.0, self.pixel.1);
        let mut line = Rect {
            top: self.panel.bottom - self.scale(PADDING) / 2 - 2 * self.scale(LINE),
            ..self.panel
        };
        for text in [position, color.unwrap_or_default()] {
            line.bottom = line.top + self.scale(LINE);
            crate::drawing::label(hdc, line, &text, self.scale(13), tokens.text, true);
            line.top = line.bottom;
        }
    }
}

impl OverlayState {
    /// The pixel to enlarge: the one under the pointer while a region or a color of the screen
    /// is being chosen.
    pub(super) fn magnified_pixel(&self) -> Option<(i32, i32)> {
        let (x, y) = self.pointer;
        let choosing = match self.mode {
            OverlayMode::Hovering | OverlayMode::DraggingSelection => true,
            OverlayMode::SelectionActive => {
                self.active_tool == ToolKind::ColorPicker
                    && !self
                        .toolbar
                        .as_ref()
                        .is_some_and(|toolbar| toolbar.contains_point((x, y)))
            }
        };
        let capture = Rect::new(0, 0, self.capture.width, self.capture.height);
        (choosing && capture.contains(x, y)).then_some((x, y))
    }

    /// The magnifier of this frame, on the monitor that the pointer is on and in its scale.
    pub(super) fn magnifier(&self) -> Option<Magnifier> {
        let (x, y) = self.magnified_pixel()?;
        let pixel = Rect::new(x, y, x + 1, y + 1);
        let monitor = selection_work_viewport(self.window_area(), pixel);
        let dpi = selection_monitor_dpi(self.window_area(), pixel, self.dpi);
        Some(Magnifier::new((x, y), monitor, dpi))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{TestWindow, backbuffer_state, pixel};
    use super::*;

    #[test]
    fn it_stays_inside_the_monitor_and_off_the_pointer() {
        for (monitor, dpi) in [
            (Rect::new(0, 0, 1920, 1040), 96),
            (Rect::new(-1280, 40, 0, 760), 144),
            (Rect::new(1920, 0, 5760, 2100), 192),
        ] {
            for y in (monitor.top..monitor.bottom).step_by(7) {
                for x in (monitor.left..monitor.right).step_by(7) {
                    let panel = Magnifier::new((x, y), monitor, dpi).panel;
                    assert_eq!(monitor.union(&panel), monitor, "({x}, {y}) at {dpi}");
                    let air = scaled(DISTANCE, dpi) - 1;
                    assert!(!panel.inflate(air, air).contains(x, y), "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn it_grows_with_the_scale_and_fits_on_a_tiny_monitor() {
        let monitor = Rect::new(0, 0, 3840, 2100);
        let size = |dpi| {
            let panel = Magnifier::new((500, 500), monitor, dpi).panel;
            (panel.width(), panel.height())
        };
        let (width, height) = size(96);
        assert_eq!(size(192), (2 * width, 2 * height));
        let corner = Magnifier::new((40, 40), Rect::new(0, 0, 90, 90), 96).panel;
        assert_eq!((corner.left, corner.top), (MARGIN, MARGIN));
    }

    /// An editor over a capture with a different color in every pixel around (300, 200).
    fn colorful() -> OverlayState {
        let mut state = backbuffer_state(640, 480);
        let pixels = (0..640 * 480)
            .flat_map(|index| [(index % 640) as u8, (index / 640) as u8, 77, 255])
            .collect();
        state.capture = Rc::new(CaptureBuffer::from_original(640, 480, pixels));
        state
    }

    fn middle(cell: Rect) -> (i32, i32) {
        ((cell.left + cell.right) / 2, (cell.top + cell.bottom) / 2)
    }

    #[test]
    fn it_shows_the_pixels_around_the_pointer_with_the_middle_marked() {
        let mut state = colorful();
        state.pointer = (300, 200);
        state.composite_scene();
        let magnifier = state.magnifier().expect("a region is being chosen");
        for row in -(PIXELS / 2)..=PIXELS / 2 {
            for column in -(PIXELS / 2)..=PIXELS / 2 {
                // The rings cover the edges of the cells next to the middle.
                let (x, y) = middle(magnifier.cell(column, row));
                assert_eq!(
                    pixel(&state, x, y)[..3],
                    [(300 + column) as u8, (200 + row) as u8, 77],
                    "({column}, {row})"
                );
            }
        }
        let ring = magnifier.scale(1);
        let cell = magnifier.cell(0, 0);
        assert_eq!(
            pixel(&state, cell.left - ring, cell.top)[..3],
            [255, 255, 255]
        );
        let ink = crate::theme::BRAND_INK_BGRA;
        assert_eq!(pixel(&state, cell.left - 2 * ring, cell.top)[..3], ink[..3]);
        // The position and the color are written below the pixels.
        let text = Rect::new(
            magnifier.panel.left + 8,
            magnifier.cell(0, PIXELS / 2).bottom + 2,
            magnifier.panel.right - 8,
            magnifier.panel.bottom - 4,
        );
        let card = pixel(&state, text.left, text.top);
        let written = (text.top..text.bottom)
            .flat_map(|y| (text.left..text.right).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&state, x, y) != card)
            .count();
        assert!(written > 40, "{written}");
    }

    #[test]
    fn beyond_the_edge_of_the_capture_it_is_empty() {
        let mut state = colorful();
        state.pointer = (0, 0);
        state.composite_scene();
        let magnifier = state.magnifier().expect("a region is being chosen");
        let at = |column, row| {
            let (x, y) = middle(magnifier.cell(column, row));
            pixel(&state, x, y)
        };
        let card = crate::theme::tokens().card.0;
        let empty = [(card >> 16) as u8, (card >> 8) as u8, card as u8];
        assert_eq!(at(-3, 2)[..3], empty);
        assert_eq!(at(2, -3)[..3], empty);
        assert_eq!(at(2, 3)[..3], [2, 3, 77]);
    }

    #[test]
    fn it_is_there_only_while_a_region_or_a_color_is_chosen() {
        let window = TestWindow::new();
        let mut state = colorful();
        assert_eq!(state.magnified_pixel(), None, "the pointer has not moved");
        state.mouse_move(window.0, (50, 60), false);
        assert_eq!(state.magnified_pixel(), Some((50, 60)));
        assert!(state.scene_dirty);
        state.scene_dirty = false;
        state.mouse_move(window.0, (50, 60), false);
        assert!(!state.scene_dirty, "the pointer is still there");

        state.mouse_down(window.0, (50, 60), false);
        state.mouse_move(window.0, (300, 300), false);
        assert_eq!(state.magnified_pixel(), Some((300, 300)));
        state.mouse_move(window.0, (300, 900), false);
        assert_eq!(state.magnified_pixel(), None, "outside the capture");
        state.mouse_up(window.0, (300, 300), false);
        state.mouse_move(window.0, (200, 200), false);
        assert_eq!(state.magnified_pixel(), None, "the region is chosen");

        state.select_tool(ToolKind::ColorPicker);
        state.composite_scene();
        assert_eq!(state.magnified_pixel(), Some((200, 200)));
        let toolbar = state.toolbar.as_ref().expect("a toolbar");
        let bar = toolbar.action_bounds;
        state.mouse_move(window.0, (bar.left + 1, bar.top + 1), false);
        assert_eq!(state.magnified_pixel(), None, "on the toolbar");
    }

    #[test]
    fn it_is_never_part_of_an_export() {
        let mut state = colorful();
        let region = Rect::new(100, 80, 560, 400);
        state.set_selection_active(region);
        state.select_tool(ToolKind::ColorPicker);
        state.pointer = (300, 200);
        let differs = |state: &OverlayState| {
            (region.top..region.bottom)
                .flat_map(|y| (region.left..region.right).map(move |x| (x, y)))
                .any(|(x, y)| Some(pixel(state, x, y)) != state.capture.color_at(x, y))
        };
        state.composite_scene();
        assert!(differs(&state), "the editor shows it");
        state.composite_export();
        assert!(!differs(&state));
    }
}
