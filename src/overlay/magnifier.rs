//! The magnifier shows the pixels around the pointer enlarged while a region or a color of the
//! screen is chosen. It belongs to the editor and is never part of an export.
use super::*;

// Lengths at 96 DPI.
/// Longest side of the square of enlarged pixels.
const SIDE: i32 = 120;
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
    /// Side of an enlarged pixel at 96 DPI.
    zoom: i32,
    dpi: u32,
}

/// Captured pixels in a row and in a column at `zoom`; an odd number, so that one is in the
/// middle.
fn pixels(zoom: i32) -> i32 {
    (SIDE / zoom - 1) | 1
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
    fn new(pixel: (i32, i32), monitor: Rect, zoom: i32, dpi: u32) -> Self {
        let (margin, distance) = (scaled(MARGIN, dpi), scaled(DISTANCE, dpi));
        let safe = monitor.inflate(-margin, -margin);
        let width = pixels(zoom) * scaled(zoom, dpi) + 2 * scaled(PADDING, dpi);
        let height = width + 2 * scaled(LINE, dpi);
        let left = beside(pixel.0, distance, width, safe.left, safe.right);
        let top = beside(pixel.1, distance, height, safe.top, safe.bottom);
        Self {
            pixel,
            panel: Rect::new(left, top, left + width, top + height),
            zoom,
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
        let (side, padding) = (self.scale(self.zoom), self.scale(PADDING));
        let reach = pixels(self.zoom) / 2;
        let left = self.panel.left + padding + (column + reach) * side;
        let top = self.panel.top + padding + (row + reach) * side;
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
        let reach = pixels(self.zoom) / 2;
        for row in -reach..=reach {
            for column in -reach..=reach {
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
    /// The pixel to enlarge: the one under the pointer while a color of the screen is being
    /// chosen or, unless the magnifier is switched off, a region.
    pub(super) fn magnified_pixel(&self) -> Option<(i32, i32)> {
        let (x, y) = self.pointer;
        let choosing = match self.mode {
            OverlayMode::Hovering | OverlayMode::DraggingSelection => {
                self.settings.magnifier_zoom != 0
            }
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
        // Switched off, it is still the readout of the color picker.
        let zoom = match self.settings.magnifier_zoom {
            0 => crate::settings::DEFAULT_MAGNIFIER_ZOOM,
            zoom => zoom,
        };
        Some(Magnifier::new((x, y), monitor, i32::from(zoom), dpi))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{TestWindow, backbuffer_state, pixel};
    use super::*;

    /// Every zoom that the settings offer besides Off.
    const ZOOMS: [u8; 3] = [4, 8, 12];

    #[test]
    fn it_stays_inside_the_monitor_and_off_the_pointer() {
        for zoom in ZOOMS.map(i32::from) {
            for (monitor, dpi) in [
                (Rect::new(0, 0, 1920, 1040), 96),
                (Rect::new(-1280, 40, 0, 760), 144),
                (Rect::new(1920, 0, 5760, 2100), 192),
            ] {
                let air = scaled(DISTANCE, dpi) - 1;
                for y in (monitor.top..monitor.bottom).step_by(7) {
                    for x in (monitor.left..monitor.right).step_by(7) {
                        let what = (zoom, dpi, x, y);
                        let panel = Magnifier::new((x, y), monitor, zoom, dpi).panel;
                        assert_eq!(monitor.union(&panel), monitor, "{what:?}");
                        assert!(!panel.inflate(air, air).contains(x, y), "{what:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn it_grows_with_the_scale_and_fits_on_a_tiny_monitor() {
        let monitor = Rect::new(0, 0, 3840, 2100);
        // The zoom, the pixels in a row, and the size of the panel at 96 DPI.
        for (zoom, in_a_row, width, height) in
            [(4, 29, 132, 172), (8, 15, 136, 176), (12, 9, 124, 164)]
        {
            assert_eq!(pixels(zoom), in_a_row, "{zoom}");
            let size = |dpi| {
                let panel = Magnifier::new((500, 500), monitor, zoom, dpi).panel;
                (panel.width(), panel.height())
            };
            assert_eq!(size(96), (width, height), "{zoom}");
            assert_eq!(size(144), (width * 3 / 2, height * 3 / 2), "{zoom}");
            assert_eq!(size(192), (2 * width, 2 * height), "{zoom}");
            let corner = Magnifier::new((40, 40), Rect::new(0, 0, 90, 90), zoom, 96).panel;
            assert_eq!((corner.left, corner.top), (MARGIN, MARGIN), "{zoom}");
        }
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
        for zoom in ZOOMS {
            let mut state = colorful();
            state.settings.magnifier_zoom = zoom;
            state.pointer = (300, 200);
            state.composite_scene();
            let magnifier = state.magnifier().expect("a region is being chosen");
            assert_eq!(magnifier.zoom, i32::from(zoom));
            let reach = pixels(magnifier.zoom) / 2;
            for row in -reach..=reach {
                for column in -reach..=reach {
                    // The rings cover the edges of the cells next to the middle, which at 4×
                    // is as far as the centre of some.
                    if zoom == 4 && row.abs().max(column.abs()) == 1 {
                        continue;
                    }
                    let (x, y) = middle(magnifier.cell(column, row));
                    assert_eq!(
                        pixel(&state, x, y)[..3],
                        [(300 + column) as u8, (200 + row) as u8, 77],
                        "({column}, {row}) at {zoom}"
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
                magnifier.cell(0, reach).bottom + 2,
                magnifier.panel.right - 8,
                magnifier.panel.bottom - 4,
            );
            let card = pixel(&state, text.left, text.top);
            let written = (text.top..text.bottom)
                .flat_map(|y| (text.left..text.right).map(move |x| (x, y)))
                .filter(|&(x, y)| pixel(&state, x, y) != card)
                .count();
            assert!(written > 40, "{written} at {zoom}");
        }
    }

    #[test]
    fn the_cell_in_the_middle_is_the_pointers_pixel_in_every_scale() {
        let (monitor, pointer) = (Rect::new(0, 0, 640, 480), (300, 200));
        for zoom in ZOOMS.map(i32::from) {
            for dpi in [96, 144, 192] {
                let what = format!("{zoom} at {dpi} DPI");
                let state = colorful();
                let magnifier = Magnifier::new(pointer, monitor, zoom, dpi);
                // SAFETY: the only slice of the pixels, which the state owns.
                let buffer =
                    unsafe { std::slice::from_raw_parts_mut(state.bits_ptr, 640 * 480 * 4) };
                magnifier.render(state.mem_dc, buffer, &state.capture);

                let panel = magnifier.panel;
                assert_eq!(monitor.union(&panel), monitor, "{what}");
                let cell = magnifier.cell(0, 0);
                let side = zoom * dpi as i32 / 96;
                assert_eq!((cell.width(), cell.height()), (side, side), "{what}");
                // The square has the same air on the left, on the right and above.
                let around = (pixels(zoom) / 2) * side + 8 * dpi as i32 / 96;
                assert_eq!(cell.left - panel.left, around, "{what}");
                assert_eq!(panel.right - cell.right, around, "{what}");
                assert_eq!(cell.top - panel.top, around, "{what}");
                let (x, y) = middle(cell);
                assert_eq!(
                    pixel(&state, x, y)[..3],
                    [pointer.0 as u8, pointer.1 as u8, 77],
                    "{what}"
                );
            }
        }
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
    fn switched_off_it_is_left_to_the_color_picker() {
        let window = TestWindow::new();
        let mut state = colorful();
        state.settings.magnifier_zoom = 0;
        state.settings.enable_window_snap = false;
        state.mouse_move(window.0, (50, 60), false);
        state.mouse_move(window.0, (90, 80), false);
        assert!(state.magnifier().is_none());
        assert!(!state.scene_dirty, "nothing follows the pointer");
        state.mouse_down(window.0, (50, 60), false);
        state.mouse_move(window.0, (300, 300), false);
        assert_eq!(state.mode(), OverlayMode::DraggingSelection);
        assert!(state.magnifier().is_none());
        state.mouse_up(window.0, (300, 300), false);

        state.select_tool(ToolKind::ColorPicker);
        state.mouse_move(window.0, (200, 200), false);
        let shown = |state: &OverlayState| {
            let magnifier = state.magnifier().expect("the readout of the color picker");
            (magnifier.pixel, magnifier.zoom)
        };
        assert_eq!(shown(&state), ((200, 200), 8));
        state.settings.magnifier_zoom = 12;
        assert_eq!(shown(&state), ((200, 200), 12));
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
