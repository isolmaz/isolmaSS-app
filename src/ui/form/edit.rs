//! Text fields. The native control has no frame, so that its line of text can stand in the middle of
//! a field as high as the other controls; the window paints that field around it.
use super::rows::{Bounds, in_window};
use super::{Palette, field, scale};
use crate::drawing::{Look, corner_diameter, with_brush};
use crate::theme::RADIUS_CONTROL;
use crate::ui::scroll;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HDC, PATCOPY, PatBlt};
use windows::Win32::UI::Controls::EM_SETMARGINS;
use windows::Win32::UI::WindowsAndMessaging::{EC_LEFTMARGIN, EC_RIGHTMARGIN, SendMessageW};

/// Room between the edges of the field and the native control, beside and above it.
const INSET: (i32, i32) = (2, 6);
/// Room before and after the text in the native control. With the inset it is that of a combo box.
const MARGIN: i32 = 10;

/// The device pixels of the native control in the field with these `bounds`.
pub fn place(bounds: Bounds, dpi: u32) -> Bounds {
    let (x, y, width, height) = in_window(bounds, false, dpi);
    let (beside, above) = (scale(INSET.0, dpi), scale(INSET.1, dpi));
    (
        x + beside,
        y + above,
        width - 2 * beside,
        height - 2 * above,
    )
}

/// Sets the room around the text of the native control `edit`; a new font takes it away.
pub fn set_margins(edit: HWND, dpi: u32) {
    let margin = scale(MARGIN, dpi) as isize;
    let sides = WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize);
    unsafe { SendMessageW(edit, EM_SETMARGINS, sides, LPARAM(margin | margin << 16)) };
}

/// The field with these `bounds` as the `window` shows it now.
pub fn frame(window: HWND, bounds: Bounds, dpi: u32) -> RECT {
    let (left, y, width, height) = in_window(bounds, false, dpi);
    let top = y - scroll::offset(window);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Paints the field `frame`, with a line in the accent color while it has the `focus`.
pub fn paint(hdc: HDC, frame: RECT, focus: bool, dpi: u32, palette: &Palette) {
    field(hdc, frame, dpi, Look::default(), palette);
    if focus {
        // Between the round corners, over the lower edge.
        let corner = corner_diameter(RADIUS_CONTROL, dpi) / 2;
        let height = scale(2, dpi).max(1);
        let (left, width) = (frame.left + corner, frame.right - frame.left - 2 * corner);
        with_brush(hdc, palette.link, || unsafe {
            let _ = PatBlt(hdc, left, frame.bottom - height, width, height, PATCOPY);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::palette;
    use super::super::tests::{DPI, THEMES};
    use super::*;
    use crate::drawing::canvas::{Canvas, assert_color};
    use crate::theme::tests::ForcedTheme;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::Controls::EM_GETMARGINS;
    use windows::Win32::UI::WindowsAndMessaging::{
        ES_AUTOHSCROLL, GetClientRect, SB_BOTTOM, WINDOW_STYLE,
    };
    use windows::core::w;

    #[test]
    fn the_text_of_a_field_has_room_for_a_line_and_starts_where_that_of_a_combo_box_does() {
        for dpi in [96, 120, 144, 192, 288] {
            let bounds = (28, 805, 206, 32);
            let (x, y, width, height) = place(bounds, dpi);
            // A line of the body font needs 19 of the 32.
            assert!(height >= scale(19, dpi), "at {dpi} DPI");
            let (left, top, outer_width, outer_height) = in_window(bounds, false, dpi);
            assert_eq!(width + 2 * (x - left), outer_width, "in the middle");
            assert_eq!(height + 2 * (y - top), outer_height, "in the middle");
            let text = x - left + scale(MARGIN, dpi);
            let combo = scale(super::super::combo::TEXT_INSETS.0, dpi);
            assert!((text - combo).abs() <= 1, "at {dpi} DPI");
        }
    }

    #[test]
    fn the_native_control_leaves_room_beside_its_text() {
        let dialog = TestDialog::new();
        let style = WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let edit = dialog.control(w!("EDIT"), style, (0, 0, 200, 20));
        for dpi in [96, 192] {
            set_margins(edit, dpi);
            let margins = unsafe { SendMessageW(edit, EM_GETMARGINS, WPARAM(0), LPARAM(0)) }.0;
            let margin = scale(10, dpi) as isize;
            assert_eq!(margins & 0xffff_ffff, margin | margin << 16, "at {dpi} DPI");
        }
    }

    #[test]
    fn the_field_scrolls_with_the_window() {
        let dialog = TestDialog::new();
        let window = dialog.window;
        let place = scroll::Place::Keep;
        scroll::lay_out(window, &[], (300, 900), Some(200), (96, 96), place);
        let bounds = (28, 100, 206, 32);
        let edges = |frame: RECT| (frame.left, frame.top, frame.right, frame.bottom);
        assert_eq!(edges(frame(window, bounds, 96)), (28, 100, 234, 132));
        let mut client = RECT::default();
        unsafe { GetClientRect(window, &mut client) }.expect("the window has a client area");
        scroll::on_scroll_bar(window, WPARAM(SB_BOTTOM.0 as usize));
        let scrolled = 900 - client.bottom;
        assert!(scrolled > 0);
        assert_eq!(frame(window, bounds, 96).top, 100 - scrolled);
    }

    #[test]
    fn a_field_has_a_line_in_the_accent_color_while_it_has_the_focus() {
        const FRAME: RECT = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 96,
        };
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            for focus in [false, true] {
                let canvas = Canvas::new(300, 96, palette.page);
                paint(canvas.hdc, FRAME, focus, DPI, &palette);
                assert_color(canvas.pixel(0, 0), palette.page, 0, "behind the corner");
                assert_color(canvas.pixel(150, 48), palette.control, 0, "the fill");
                assert_color(canvas.pixel(150, 0), palette.outline, 4, "the outline");
                // The line is 2 pixels of the design high.
                let line = if focus { palette.link } else { palette.control };
                assert_color(canvas.pixel(150, 91), line, 0, "the lower edge");
                assert_color(canvas.pixel(150, 89), palette.control, 0, "over it");
            }
        }
    }
}
