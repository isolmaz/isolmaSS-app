//! Combo boxes whose closed state is drawn like the other controls. The native control keeps its
//! list, its keys and its accessibility.
use super::{CONTROL, field, focus_inside, glyph, palette, scale};
use crate::drawing::{Align, Look, ui_text};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DC_BRUSH, EndPaint, FillRect, GetStockObject, HBRUSH, HDC, InvalidateRect,
    PAINTSTRUCT, SetDCBrushColor,
};
use windows::Win32::UI::Controls::{BPBF_COMPATIBLEBITMAP, BeginBufferedPaint, EndBufferedPaint};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CB_GETDROPPEDSTATE, CB_GETITEMHEIGHT, CB_SETCURSEL, CB_SETITEMHEIGHT, GetClientRect,
    GetCursorPos, GetParent, GetWindowTextW, SendMessageW, UISF_HIDEFOCUS, WM_ERASEBKGND,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_PRINTCLIENT, WM_QUERYUISTATE, WM_SETFOCUS,
    WM_SETFONT, WM_SIZE, WM_THEMECHANGED, WM_UPDATEUISTATE, WindowFromPoint,
};

const SUBCLASS_ID: usize = 1;
const CHEVRON_DOWN: u16 = 0xe70d;
/// What Windows adds to the item height of a closed combo box, at every DPI.
const FRAME: i32 = 6;
/// Room before the text, and after it for the chevron.
pub const TEXT_INSETS: (i32, i32) = (12, 36);

/// Draws the closed state of `combo` at the scale `dpi`. Called again, it takes the new scale.
pub fn attach(combo: HWND, dpi: u32) {
    unsafe {
        let _ = SetWindowSubclass(combo, Some(combo_proc), SUBCLASS_ID, dpi as usize);
    }
    fit(combo, dpi);
}

/// Gives the closed combo box its height in the layout.
fn fit(combo: HWND, dpi: u32) {
    let height = (scale(CONTROL, dpi) - FRAME) as isize;
    // The item −1 is the closed combo box.
    let closed = WPARAM(usize::MAX);
    unsafe {
        if SendMessageW(combo, CB_GETITEMHEIGHT, closed, LPARAM(0)).0 != height {
            SendMessageW(combo, CB_SETITEMHEIGHT, closed, LPARAM(height));
        }
    }
}

fn is_open(combo: HWND) -> bool {
    unsafe { SendMessageW(combo, CB_GETDROPPEDSTATE, WPARAM(0), LPARAM(0)) }.0 != 0
}

unsafe extern "system" fn combo_proc(
    combo: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    dpi: usize,
) -> LRESULT {
    let dpi = dpi as u32;
    match msg {
        WM_PAINT => {
            paint(combo, dpi);
            return LRESULT(0);
        }
        WM_PRINTCLIENT => {
            draw(combo, HDC(wparam.0 as *mut _), dpi);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        // The wheel scrolls the window and must not change a value in passing.
        WM_MOUSEWHEEL if !is_open(combo) => unsafe {
            let window = GetParent(combo).unwrap_or_default();
            return SendMessageW(window, msg, wparam, lparam);
        },
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(combo, Some(combo_proc), SUBCLASS_ID);
        },
        _ => {}
    }
    let answer = unsafe { DefSubclassProc(combo, msg, wparam, lparam) };
    match msg {
        // Windows fits the height to the font again with each of these.
        WM_SETFONT | WM_SIZE | WM_THEMECHANGED => fit(combo, dpi),
        // Windows draws a selection made by code itself, repaints only the field without the edges,
        // where the ring is, when the focus comes, and nothing when the keyboard cues change. For
        // the pointer, the end of the focus and the list it repaints everything.
        CB_SETCURSEL | WM_SETFOCUS | WM_UPDATEUISTATE => unsafe {
            let _ = InvalidateRect(combo, None, false);
        },
        _ => {}
    }
    answer
}

/// Paints the combo box into its window.
fn paint(combo: HWND, dpi: u32) {
    let mut paint = PAINTSTRUCT::default();
    let mut bounds = RECT::default();
    let mut buffer = HDC::default();
    unsafe {
        let hdc = BeginPaint(combo, &mut paint);
        let _ = GetClientRect(combo, &mut bounds);
        // The fill, the text and the ring are drawn one over the other, which would flicker.
        let buffered = BeginBufferedPaint(hdc, &bounds, BPBF_COMPATIBLEBITMAP, None, &mut buffer);
        draw(combo, if buffered == 0 { hdc } else { buffer }, dpi);
        let _ = EndBufferedPaint(buffered, true);
        let _ = EndPaint(combo, &paint);
    }
}

fn draw(combo: HWND, hdc: HDC, dpi: u32) {
    let palette = palette();
    let mut bounds = RECT::default();
    let mut cursor = POINT::default();
    let mut text = [0u16; 64];
    let (length, look) = unsafe {
        let _ = GetClientRect(combo, &mut bounds);
        let _ = GetCursorPos(&mut cursor);
        let cues = SendMessageW(combo, WM_QUERYUISTATE, WPARAM(0), LPARAM(0)).0 as u32;
        let look = Look {
            hot: WindowFromPoint(cursor) == combo,
            pressed: is_open(combo),
            disabled: !IsWindowEnabled(combo).as_bool(),
            focus: GetFocus() == combo && cues & UISF_HIDEFOCUS == 0,
            ..Look::default()
        };
        SetDCBrushColor(hdc, palette.page);
        let _ = FillRect(hdc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0));
        (GetWindowTextW(combo, &mut text).max(0) as usize, look)
    };
    field(hdc, bounds, dpi, look, &palette);
    let (ink, chevron_ink) = if look.disabled {
        (palette.tertiary, palette.tertiary)
    } else {
        (palette.text, palette.secondary)
    };
    let (before, after) = TEXT_INSETS;
    let chevron_left = bounds.right - scale(after, dpi);
    let mut label = RECT {
        left: bounds.left + scale(before, dpi),
        right: chevron_left,
        ..bounds
    };
    let text = &mut text[..length];
    ui_text(hdc, text, &mut label, dpi, ink, Align::Left);
    let chevron = RECT {
        left: chevron_left,
        ..bounds
    };
    glyph(hdc, chevron, CHEVRON_DOWN, scale(10, dpi), chevron_ink);
    if look.focus {
        focus_inside(hdc, bounds, dpi, &palette);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::canvas::{Canvas, assert_color, rgb};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, DeleteObject, GetDC, GetUpdateRect, HGDIOBJ, RDW_INVALIDATE, RDW_UPDATENOW,
        RedrawWindow, ReleaseDC, SRCCOPY, ValidateRect,
    };
    use windows::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        CB_ADDSTRING, CB_GETCURSEL, CBS_DROPDOWNLIST, GetWindowRect, MoveWindow, PRF_CLIENT,
        UIS_CLEAR, UIS_SET, WINDOW_STYLE, WM_KILLFOCUS, WM_MOUSEMOVE,
    };
    use windows::core::w;

    /// The scale of the drawing tests: strokes are wide enough to hold their full color.
    const DPI: u32 = 288;
    /// Narrow enough for the dialog, which cuts off what can be painted.
    const WIDTH: i32 = 360;
    const HEIGHT: i32 = 96;
    /// A color that no theme uses.
    const EMPTY: COLORREF = COLORREF(0x00FF_00FF);

    fn combo(dialog: &TestDialog, width: i32, height: i32) -> HWND {
        let style = WINDOW_STYLE(CBS_DROPDOWNLIST as u32);
        dialog.control(w!("COMBOBOX"), style, (0, 0, width, height))
    }

    /// A combo box at `DPI` that shows the second of its two entries.
    fn filled_combo(dialog: &TestDialog) -> HWND {
        let combo = combo(dialog, WIDTH, HEIGHT);
        attach(combo, DPI);
        for text in [w!("Off"), w!("Hello")] {
            send(combo, CB_ADDSTRING, 0, text.0 as isize);
        }
        send(combo, CB_SETCURSEL, 1, 0);
        combo
    }

    fn send(window: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
        unsafe { SendMessageW(window, msg, WPARAM(wparam), LPARAM(lparam)) }.0
    }

    /// What the combo box draws for a program that asks for its picture.
    fn printed(combo: HWND) -> Canvas {
        let canvas = Canvas::new(WIDTH, HEIGHT, EMPTY);
        let hdc = canvas.hdc.0 as usize;
        send(combo, WM_PRINTCLIENT, hdc, PRF_CLIENT as isize);
        canvas
    }

    /// What the combo box has in its window after a repaint. The dialog has to be shown.
    fn painted(combo: HWND) -> Canvas {
        let canvas = Canvas::new(WIDTH, HEIGHT, EMPTY);
        unsafe {
            let _ = RedrawWindow(combo, None, None, RDW_INVALIDATE | RDW_UPDATENOW);
            let window = GetDC(combo);
            let copied = BitBlt(canvas.hdc, 0, 0, WIDTH, HEIGHT, window, 0, 0, SRCCOPY);
            ReleaseDC(combo, window);
            copied.expect("the window can be read");
        }
        canvas
    }

    #[test]
    fn a_closed_combo_box_keeps_its_height() {
        let dialog = TestDialog::new();
        let combo = combo(&dialog, 216, CONTROL);
        let height = || {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(combo, &mut rect) }.expect("the combo box has a place");
            rect.bottom - rect.top
        };
        let resize = |width, height| {
            unsafe { MoveWindow(combo, 0, 0, width, height, false) }.expect("it moves");
        };
        attach(combo, 96);
        assert_eq!(height(), 32);

        let font = crate::theme::create_ui_font(192, crate::theme::FONT_BODY_PX, 400);
        send(combo, WM_SETFONT, font.0 as usize, 0);
        assert_eq!(height(), 32, "with a larger font");
        resize(300, CONTROL);
        assert_eq!(height(), 32, "with another width");
        for dark in [true, false] {
            crate::theme::apply_control_theme(combo, dark, true);
            assert_eq!(height(), 32, "after a change of the theme");
        }

        attach(combo, 192);
        assert_eq!(height(), 64, "at another scale");
        resize(432, 64);
        assert_eq!(height(), 64);
        send(combo, WM_SETFONT, 0, 0);
        let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
    }

    #[test]
    fn a_closed_combo_box_is_a_box_with_its_text_on_the_left_and_a_chevron() {
        let dialog = TestDialog::new();
        let combo = filled_combo(&dialog);
        dialog.show_unseen();
        for preference in [ThemePreference::Light, ThemePreference::Dark] {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            for canvas in [printed(combo), painted(combo)] {
                assert_color(canvas.pixel(0, 0), palette.page, 0, "behind the corner");
                assert_color(canvas.pixel(0, 48), palette.outline, 4, "the outline");
                for x in [20, 230, 352] {
                    assert_color(canvas.pixel(x, 48), palette.control, 2, "the fill");
                }
                let nearest =
                    |(left, right): (i32, i32), ink| canvas.closest(left, 10, right, 86, rgb(ink));
                assert!(nearest((36, 252), palette.text) <= 4, "the entry");
                // Its middle is 18 before the right edge.
                assert!(nearest((287, 325), palette.secondary) <= 4, "the chevron");
            }
        }
    }

    #[test]
    fn the_chevron_has_the_contrast_of_a_control_at_the_smallest_scale() {
        for preference in [ThemePreference::Light, ThemePreference::Dark] {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let canvas = Canvas::new(32, 32, palette.control);
            let all = RECT {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            };
            glyph(canvas.hdc, all, CHEVRON_DOWN, 10, palette.secondary);
            let ratios = canvas.pixels().into_iter().map(|[red, green, blue]| {
                let color = COLORREF(u32::from_le_bytes([red, green, blue, 0]));
                crate::theme::contrast(color, palette.control)
            });
            let ratio = ratios.fold(1.0, f64::max);
            assert!(ratio >= 3.0, "{preference:?}: {ratio}");
        }
    }

    #[test]
    fn a_combo_box_without_a_choice_is_pale() {
        let dialog = TestDialog::new();
        let combo = filled_combo(&dialog);
        let _ = unsafe { EnableWindow(combo, false) };
        for preference in [ThemePreference::Light, ThemePreference::Dark] {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let canvas = printed(combo);
            let has = |ink| canvas.closest(20, 10, 340, 86, rgb(ink)) <= 4;
            assert!(has(palette.tertiary));
            assert!(!has(palette.text) && !has(palette.secondary));
        }
    }

    #[test]
    fn the_focus_shows_only_with_the_keyboard_cues() {
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let dialog = TestDialog::new();
        let combo = filled_combo(&dialog);
        let palette = palette();
        let edge = || printed(combo).pixel(0, 48);
        let show_cues = |action: u32| {
            let change = (UISF_HIDEFOCUS << 16) | action;
            send(combo, WM_UPDATEUISTATE, change as usize, 0);
        };
        show_cues(UIS_CLEAR);
        assert_color(edge(), palette.outline, 4, "without the focus");
        let _ = unsafe { SetFocus(combo) };
        assert_color(edge(), palette.link, 4, "the focus ring");
        show_cues(UIS_SET);
        assert_color(edge(), palette.outline, 4, "after a click");
    }

    #[test]
    fn whatever_changes_the_look_repaints_all_of_the_combo_box() {
        let dialog = TestDialog::new();
        // Small enough for the window, which cuts off what can be repainted.
        let combo = combo(&dialog, 216, CONTROL);
        attach(combo, 96);
        dialog.show_unseen();
        // The part that has to be painted again after `change`.
        let repainted = |change: &dyn Fn()| {
            let _ = unsafe { ValidateRect(combo, None) };
            change();
            let mut part = RECT::default();
            let _ = unsafe { GetUpdateRect(combo, Some(&mut part), false) };
            (part.left, part.top, part.right, part.bottom)
        };
        let all = (0, 0, 216, CONTROL);
        let at = |x: isize| (16 << 16) | x;
        let hide_cues = ((UISF_HIDEFOCUS << 16) | UIS_SET) as usize;
        for (msg, wparam, lparam, expected, what) in [
            (WM_SETFOCUS, 0, 0, all, "the focus comes"),
            (WM_UPDATEUISTATE, hide_cues, 0, all, "the cues go"),
            (WM_KILLFOCUS, 0, 0, all, "the focus goes"),
            (WM_MOUSEMOVE, 0, at(60), all, "the pointer comes"),
            (
                WM_MOUSEMOVE,
                0,
                at(70),
                (0, 0, 0, 0),
                "the pointer moves on",
            ),
            (WM_MOUSELEAVE, 0, 0, all, "the pointer goes"),
        ] {
            let part = repainted(&|| {
                send(combo, msg, wparam, lparam);
            });
            assert_eq!(part, expected, "{what}");
        }
        for enabled in [false, true] {
            let part = repainted(&|| {
                let _ = unsafe { EnableWindow(combo, enabled) };
            });
            assert_eq!(part, all, "enabled: {enabled}");
        }
    }

    #[test]
    fn the_wheel_does_not_change_a_closed_combo_box() {
        let dialog = TestDialog::new();
        let combo = filled_combo(&dialog);
        dialog.take_commands();
        // Downwards there is no entry left; upwards there is one.
        for notch in [-120i16, 120] {
            let turned = usize::from(notch as u16) << 16;
            send(combo, WM_MOUSEWHEEL, turned, 0);
            assert_eq!(send(combo, CB_GETCURSEL, 0, 0), 1);
        }
        assert!(dialog.take_commands().is_empty(), "no change is reported");
    }

    #[test]
    fn painting_again_and_again_keeps_no_gdi_objects() {
        const TIMES: u32 = 300;
        let dialog = TestDialog::new();
        let combo = filled_combo(&dialog);
        dialog.show_unseen();
        let objects = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        let paint = || {
            painted(combo);
            printed(combo);
        };
        paint();
        let before = objects();
        for _ in 0..TIMES {
            paint();
        }
        assert!(objects() < before + TIMES / 2);
    }
}
