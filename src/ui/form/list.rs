//! Lists of rows with two lines of text. The native control keeps its keys, its scroll bar and its
//! accessibility, which reads both lines; its rows are drawn here, and it tells its window when the
//! user scrolls it.
use super::rows::{self, LINE};
use super::{Align, LABEL, Palette, SMALL, area, focus_inside, glyph, line, palette, scale};
use crate::drawing::{TextStyle, corner_diameter, sized_text, solid};
use crate::theme::RADIUS_CONTROL;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DC_BRUSH, FillRect, GetStockObject, HBRUSH, HDC, SetDCBrushColor,
};
use windows::Win32::UI::Controls::{
    BPBF_COMPATIBLEBITMAP, BeginBufferedPaint, DRAWITEMSTRUCT, EndBufferedPaint, ODS_FOCUS,
    ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_END, VK_NEXT};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetDlgCtrlID, GetParent, GetWindowLongW, LB_GETCOUNT, LB_GETCURSEL,
    LB_GETITEMHEIGHT, LB_GETITEMRECT, LB_GETTEXT, LB_GETTEXTLEN, LB_GETTOPINDEX, LB_SETCURSEL,
    LB_SETITEMHEIGHT, LBS_HASSTRINGS, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LBS_OWNERDRAWFIXED,
    SendMessageW, WM_COMMAND, WM_KEYDOWN, WM_MOUSEWHEEL, WM_NCDESTROY, WM_VSCROLL, WS_VISIBLE,
    WS_VSCROLL,
};

/// The style of the native control. An item is one string, with a line break between its lines.
pub const STYLE: u32 =
    WS_VSCROLL.0 | (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32;
/// The code with which a list tells its window that the user has scrolled it, or has pressed a key
/// that leads to its end. Windows itself only tells of another selection.
pub const SCROLLED: u32 = 0x8000;
const SUBCLASS_ID: usize = 1;
/// Height of an item.
pub const ITEM: i32 = 56;
/// Windows has no higher items, in device pixels.
const HIGHEST: i32 = 255;
/// Left edge of the list, so that its text starts where all other text does.
pub const LEFT: i32 = rows::LEFT - TEXT.0;
/// Width of what a selected item is filled with.
const FILL: i32 = 388;
/// Left and right edge of the text and of the line under an item.
const TEXT: (i32, i32) = (12, 376);
/// Width of the check mark at the right edge.
const CHECK: i32 = 20;
const CHECK_GLYPH: u16 = 0xe73e;

/// The scale of the height of an item and of its text: `dpi`, as far as Windows has such items.
fn item_dpi(dpi: u32) -> u32 {
    dpi.min((HIGHEST * 96 / ITEM) as u32)
}

/// The height of an item in device pixels.
pub fn item_height(dpi: u32) -> i32 {
    scale(ITEM, item_dpi(dpi))
}

fn ask(list: HWND, msg: u32) -> isize {
    unsafe { SendMessageW(list, msg, WPARAM(0), LPARAM(0)) }.0
}

fn visible_height(list: HWND) -> i32 {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(list, &mut client) };
    client.bottom
}

/// Gives the items of `list` their height at the scale `dpi` and has the list tell its window when
/// the user scrolls it. Called again, it takes the new scale.
pub fn attach(list: HWND, dpi: u32) {
    let height = LPARAM(item_height(dpi) as isize);
    unsafe {
        let _ = SetWindowSubclass(list, Some(list_proc), SUBCLASS_ID, 0);
        SendMessageW(list, LB_SETITEMHEIGHT, WPARAM(0), height);
    }
}

unsafe extern "system" fn list_proc(
    list: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(list, Some(list_proc), SUBCLASS_ID) };
    }
    let answer = unsafe { DefSubclassProc(list, msg, wparam, lparam) };
    let scrolls = match msg {
        WM_VSCROLL | WM_MOUSEWHEEL => true,
        // At the last item, Windows tells of nothing for these.
        WM_KEYDOWN => matches!(VIRTUAL_KEY(wparam.0 as u16), VK_DOWN | VK_END | VK_NEXT),
        _ => false,
    };
    if scrolls {
        unsafe {
            let event = WPARAM(GetDlgCtrlID(list) as usize | (SCROLLED as usize) << 16);
            let window = GetParent(list).unwrap_or_default();
            SendMessageW(window, WM_COMMAND, event, LPARAM(list.0 as isize));
        }
    }
    answer
}

/// Whether no more than another page of items follows those that show.
pub fn nears_end(list: HWND) -> bool {
    let page = visible_height(list) as isize / ask(list, LB_GETITEMHEIGHT).max(1);
    ask(list, LB_GETTOPINDEX) + 2 * page >= ask(list, LB_GETCOUNT)
}

/// Whether all of the selected item shows.
fn shows_selection(list: HWND) -> bool {
    let selected = WPARAM(ask(list, LB_GETCURSEL) as usize);
    let mut item = RECT::default();
    let place = LPARAM(&raw mut item as isize);
    unsafe { SendMessageW(list, LB_GETITEMRECT, selected, place) };
    item.top >= 0 && item.bottom <= visible_height(list)
}

/// Whether the selected item has to show after a layout: it does before it, or the list opens. The
/// user can also have scrolled away from it.
pub fn keeps_selection(list: HWND) -> bool {
    let style = unsafe { GetWindowLongW(list, GWL_STYLE) } as u32;
    style & WS_VISIBLE.0 == 0 || shows_selection(list)
}

/// Scrolls `list` to its selected item if that does not show. A list without a height scrolls past
/// an item that is selected in it.
pub fn show_selection(list: HWND) {
    if !shows_selection(list) {
        let selected = WPARAM(ask(list, LB_GETCURSEL) as usize);
        unsafe { SendMessageW(list, LB_SETCURSEL, selected, LPARAM(0)) };
    }
}

/// Draws what a `WM_DRAWITEM` of a list asks for. `checks`: the selected item has a check mark.
pub fn draw(item: &DRAWITEMSTRUCT, dpi: u32, checks: bool) {
    let mut buffer = HDC::default();
    unsafe {
        // The fill, the text and the ring are drawn one over the other, which would flicker.
        let buffered = BeginBufferedPaint(
            item.hDC,
            &item.rcItem,
            BPBF_COMPATIBLEBITMAP,
            None,
            &mut buffer,
        );
        let hdc = if buffered == 0 { item.hDC } else { buffer };
        draw_on(hdc, item, dpi, checks);
        let _ = EndBufferedPaint(buffered, true);
    }
}

fn draw_on(hdc: HDC, item: &DRAWITEMSTRUCT, dpi: u32, checks: bool) {
    let palette = palette();
    let bounds = item.rcItem;
    // From top to bottom; from left to right, the item stands under the texts of the page.
    let item_dpi = item_dpi(dpi);
    unsafe {
        SetDCBrushColor(hdc, palette.page);
        let _ = FillRect(hdc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
    // An empty list asks for the focus alone.
    if item.itemID == u32::MAX {
        return;
    }
    let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
    let fill = RECT {
        left: bounds.left,
        top: bounds.top + scale(2, item_dpi),
        // The scroll bar of the page can leave the list a little less.
        right: (bounds.left + scale(FILL, dpi)).min(bounds.right),
        bottom: bounds.bottom - scale(2, item_dpi),
    };
    let (left, right) = (
        bounds.left + scale(TEXT.0, dpi),
        bounds.left + scale(TEXT.1, dpi),
    );
    let last = ask(item.hwndItem, LB_GETCOUNT) - 1;
    if selected {
        let corner = corner_diameter(RADIUS_CONTROL, dpi);
        solid(hdc, area(fill), corner, palette.selection);
    } else if item.itemID as isize != last {
        let ends = (left, right);
        line(hdc, ends, bounds.bottom - 1, dpi, palette.line);
    }
    let [first, second, check] = inks(&palette, selected);
    let text_right = if checks {
        let mark = RECT {
            left: right - scale(CHECK, dpi),
            right,
            ..bounds
        };
        if selected {
            glyph(hdc, mark, CHECK_GLYPH, scale(14, item_dpi), check);
        }
        mark.left - scale(8, dpi)
    } else {
        right
    };
    let mut text = item_text(item.hwndItem, item.itemID as usize);
    let line_break = text.iter().position(|&unit| unit == u16::from(b'\n'));
    let end = line_break.unwrap_or(text.len());
    let (upper, lower) = text.split_at_mut(end);
    let write = |text: &mut [u16], top: i32, style: TextStyle, height: i32, ink: COLORREF| {
        let top = bounds.top + scale(top, item_dpi);
        let mut rect = RECT {
            left,
            top,
            right: text_right,
            bottom: top + scale(height, item_dpi),
        };
        sized_text(hdc, text, &mut rect, item_dpi, style, ink, Align::Left);
    };
    write(upper, 9, LABEL, LINE, first);
    if let [_, lower @ ..] = lower {
        write(lower, 30, SMALL, 16, second);
    }
    let cues = item.itemState.0 & (ODS_FOCUS.0 | ODS_NOFOCUSRECT.0);
    if cues == ODS_FOCUS.0 {
        focus_inside(hdc, fill, dpi, &palette);
    }
}

/// The colors of the two lines of an item and of its check mark.
fn inks(palette: &Palette, selected: bool) -> [COLORREF; 3] {
    if selected && crate::theme::high_contrast() {
        // Nothing else can be read on the selection color of a contrast theme for sure.
        return [palette.on_accent; 3];
    }
    [palette.text, palette.secondary, palette.link]
}

fn item_text(list: HWND, index: usize) -> Vec<u16> {
    let item = WPARAM(index);
    let length = unsafe { SendMessageW(list, LB_GETTEXTLEN, item, LPARAM(0)) }.0;
    let mut text = vec![0u16; length.max(0) as usize + 1];
    let buffer = LPARAM(text.as_mut_ptr() as isize);
    let copied = unsafe { SendMessageW(list, LB_GETTEXT, item, buffer) }.0;
    text.truncate(copied.max(0) as usize);
    text
}

#[cfg(test)]
mod tests {
    use super::super::tests::{DPI, THEMES};
    use super::*;
    use crate::drawing::canvas::{Canvas, assert_color, rgb};
    use crate::theme::ThemePreference;
    use crate::theme::tests::ForcedTheme;
    use crate::ui::test_dialog::TestDialog;
    use windows::Win32::UI::Controls::ODS_FLAGS;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_UP};
    use windows::Win32::UI::WindowsAndMessaging::{
        LB_ADDSTRING, LB_SETTOPINDEX, SB_BOTTOM, SB_LINEDOWN, SW_HIDE, SW_SHOWNA, SWP_NOMOVE,
        SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_STYLE,
    };
    use windows::core::{HSTRING, w};

    const WIDTH: i32 = 404 * 3;
    const HEIGHT: i32 = ITEM * 3;
    const PLAIN: u32 = 0;
    const SELECTED: u32 = ODS_SELECTED.0;
    const FOCUSED: u32 = ODS_SELECTED.0 | ODS_FOCUS.0;

    fn list(dialog: &TestDialog, items: &[&str]) -> HWND {
        let list = dialog.control(w!("LISTBOX"), WINDOW_STYLE(STYLE), (0, 0, 300, 200));
        for item in items {
            let text = HSTRING::from(*item);
            let text = LPARAM(text.as_ptr() as isize);
            unsafe { SendMessageW(list, LB_ADDSTRING, WPARAM(0), text) };
        }
        list
    }

    /// What `list` shows for its item `index` in this state.
    fn drawn(list: HWND, index: u32, state: u32, checks: bool) -> Canvas {
        drawn_at(list, index, state, checks, (WIDTH, HEIGHT), DPI)
    }

    fn drawn_at(
        list: HWND,
        index: u32,
        state: u32,
        checks: bool,
        (width, height): (i32, i32),
        dpi: u32,
    ) -> Canvas {
        let canvas = Canvas::new(width, height, COLORREF(0x00FF_00FF));
        let item = DRAWITEMSTRUCT {
            itemID: index,
            itemState: ODS_FLAGS(state),
            hwndItem: list,
            hDC: canvas.hdc,
            rcItem: RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            ..Default::default()
        };
        draw(&item, dpi, checks);
        canvas
    }

    /// Whether the part of the picture, in pixels of the design, has something in this color.
    fn has_ink(canvas: &Canvas, (x, y): ((i32, i32), (i32, i32)), color: COLORREF) -> bool {
        canvas.closest(x.0 * 3, y.0 * 3, x.1 * 3, y.1 * 3, rgb(color)) <= 4
    }

    const LEFT_HALF: (i32, i32) = (12, 200);
    const UPPER: (i32, i32) = (9, 29);
    const LOWER: (i32, i32) = (30, 46);
    const MARK: (i32, i32) = (356, 376);

    #[test]
    fn an_item_has_a_line_in_the_text_color_and_a_paler_one_under_it() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld", "Only one line"]);
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            for state in [PLAIN, SELECTED] {
                let item = drawn(list, 0, state, false);
                assert!(has_ink(&item, (LEFT_HALF, UPPER), palette.text));
                assert!(has_ink(&item, (LEFT_HALF, LOWER), palette.secondary));
                assert!(!has_ink(&item, (LEFT_HALF, LOWER), palette.text));
            }
            let single = drawn(list, 1, PLAIN, false);
            assert!(has_ink(&single, (LEFT_HALF, UPPER), palette.text));
            assert!(!has_ink(&single, (LEFT_HALF, LOWER), palette.secondary));
        }
    }

    #[test]
    fn only_the_selected_item_is_filled_and_only_the_others_are_divided() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["First\none", "Second\none", "Last\none"]);
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            // Between the texts and the right edge of the fill, which is at 388.
            let (inside, outside) = (380 * 3, 392 * 3);
            for index in 0..3 {
                let plain = drawn(list, index, PLAIN, false);
                assert_color(plain.pixel(inside, 84), palette.page, 0, "no fill");
                let divided = if index < 2 {
                    palette.line
                } else {
                    palette.page
                };
                assert_color(plain.pixel(600, HEIGHT - 1), divided, 0, "the line");
                let selected = drawn(list, index, SELECTED, false);
                assert_color(selected.pixel(inside, 84), palette.selection, 0, "the fill");
                assert_color(selected.pixel(outside, 84), palette.page, 0, "beside it");
                assert_color(selected.pixel(600, HEIGHT - 1), palette.page, 0, "no line");
            }
        }
    }

    #[test]
    fn a_list_to_choose_from_marks_what_is_chosen() {
        let dialog = TestDialog::new();
        let long = "A name that is much longer than the list is wide ".repeat(3);
        let list = list(&dialog, &[&long]);
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            let all = (0, ITEM);
            let ink = |state, checks| {
                let item = drawn(list, 0, state, checks);
                let mark = has_ink(&item, (MARK, all), palette.link);
                (mark, has_ink(&item, (MARK, all), palette.text))
            };
            assert_eq!(
                ink(SELECTED, true),
                (true, false),
                "the text ends before it"
            );
            assert_eq!(ink(PLAIN, true), (false, false));
            assert_eq!(
                ink(SELECTED, false),
                (false, true),
                "the text takes the room"
            );
        }
    }

    #[test]
    fn a_contrast_theme_has_one_color_on_its_selection() {
        let _theme = ForcedTheme::with_contrast(ThemePreference::Dark);
        let own = palette();
        assert_eq!(inks(&own, true), [own.on_accent; 3]);
        assert_eq!(inks(&own, false), [own.text, own.secondary, own.link]);
    }

    #[test]
    fn the_focus_ring_shows_only_with_the_cues_of_the_keyboard() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"]);
        for preference in THEMES {
            let _theme = ForcedTheme::new(preference);
            let palette = palette();
            // The outer stroke covers the first two pixels of the design inside the fill.
            let edge = |state| drawn(list, 0, state, false).pixel(600, 2 * 3 + 2);
            assert_color(edge(FOCUSED), palette.link, 4, "the ring");
            for state in [SELECTED, FOCUSED | ODS_NOFOCUSRECT.0] {
                assert_color(edge(state), palette.selection, 0, "no ring");
            }
        }
    }

    #[test]
    fn an_empty_list_shows_the_page() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &[]);
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let nothing = drawn(list, u32::MAX, FOCUSED, true);
        let page = rgb(palette().page);
        assert!(nothing.pixels().iter().all(|&pixel| pixel == page));
    }

    #[test]
    fn the_items_grow_with_the_scale_as_far_as_windows_lets_them() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"]);
        for (dpi, height) in [(96, 56), (144, 84), (192, 112), (437, 254), (600, 254)] {
            attach(list, dpi);
            assert_eq!(ask(list, LB_GETITEMHEIGHT), height, "at {dpi} DPI");
            assert_eq!(item_height(dpi) as isize, height, "the layout knows it");
        }
    }

    #[test]
    fn the_text_stays_in_an_item_that_cannot_grow_with_it() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"]);
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let (width, height) = (2600, item_height(600));
        let item = drawn_at(list, 0, PLAIN, false, (width, height), 600);
        let second = rgb(palette().secondary);
        assert!(item.closest(0, height / 2, width, height, second) <= 4);
        let page = rgb(palette().page);
        let below = (width * (height - scale(4, item_dpi(600)))) as usize;
        assert!(item.pixels()[below..].iter().all(|&pixel| pixel == page));
    }

    #[test]
    fn the_ring_shows_all_around_an_item_that_is_a_little_narrower() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"]);
        let _theme = ForcedTheme::new(ThemePreference::Dark);
        let width = 387 * 3;
        let item = drawn_at(list, 0, FOCUSED, false, (width, HEIGHT), DPI);
        assert_color(item.pixel(width - 3, 84), palette().link, 4, "the edge");
    }

    fn top_item(list: HWND) -> isize {
        ask(list, LB_GETTOPINDEX)
    }

    #[test]
    fn the_list_tells_when_the_user_scrolls_it_and_when_its_end_is_near() {
        let dialog = TestDialog::new();
        // Three items of 56 show in 200 pixels.
        let list = list(&dialog, &["Hello\nworld"; 10]);
        attach(list, 96);
        let send = |msg: u32, wparam: usize| {
            unsafe { SendMessageW(list, msg, WPARAM(wparam), LPARAM(0)) };
        };
        send(LB_SETTOPINDEX, 3);
        assert!(!nears_end(list), "four items follow");
        dialog.take_commands();
        send(WM_VSCROLL, SB_LINEDOWN.0 as usize);
        assert_eq!(dialog.take_commands(), [(list, SCROLLED)]);
        assert_eq!(top_item(list), 4);
        assert!(nears_end(list), "a page follows, and no more");
        send(WM_MOUSEWHEEL, usize::from(-120i16 as u16) << 16);
        assert_eq!(dialog.take_commands(), [(list, SCROLLED)]);
        send(WM_VSCROLL, SB_BOTTOM.0 as usize);
        assert_eq!(top_item(list), 7);
        assert!(nears_end(list));
    }

    #[test]
    fn the_keys_that_lead_to_the_end_are_told_of_at_the_last_item_too() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"; 10]);
        attach(list, 96);
        for (key, tells) in [
            (VK_DOWN, true),
            (VK_END, true),
            (VK_NEXT, true),
            (VK_UP, false),
            (VK_DELETE, false),
        ] {
            unsafe { SendMessageW(list, LB_SETCURSEL, WPARAM(9), LPARAM(0)) };
            dialog.take_commands();
            unsafe { SendMessageW(list, WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(0)) };
            let (told, scrolled) = (dialog.take_commands(), (list, SCROLLED));
            let times = told.iter().filter(|&&event| event == scrolled).count();
            assert_eq!(times, usize::from(tells), "{key:?}");
        }
    }

    #[test]
    fn the_selected_item_shows_when_the_list_opens_and_stays_in_sight() {
        let dialog = TestDialog::new();
        let list = list(&dialog, &["Hello\nworld"; 10]);
        attach(list, 96);
        let select = |item: usize| {
            unsafe { SendMessageW(list, LB_SETCURSEL, WPARAM(item), LPARAM(0)) };
        };
        let resize = |height: i32| {
            let flags = SWP_NOMOVE | SWP_NOZORDER;
            unsafe { SetWindowPos(list, None, 0, 0, 300, height, flags) }.expect("another size");
        };
        let _ = unsafe { ShowWindow(list, SW_HIDE) };
        resize(0);
        select(0);
        assert!(keeps_selection(list), "it is about to open");
        resize(168);
        let _ = unsafe { ShowWindow(list, SW_SHOWNA) };
        show_selection(list);
        assert_eq!(top_item(list), 0);

        select(6);
        assert!(keeps_selection(list));
        resize(56);
        show_selection(list);
        assert_eq!(top_item(list), 6, "in a list that is lower now");

        unsafe { SendMessageW(list, LB_SETTOPINDEX, WPARAM(2), LPARAM(0)) };
        assert!(!keeps_selection(list), "the user has scrolled away");
    }
}
