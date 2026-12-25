//! Keyboard handling of the editor: `handle_key_down` and `handle_char`.
use super::test_support::*;
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::MOD_SHIFT;

const CTRL: isize = MOD_CONTROL.0 as isize;
const SHIFT: isize = MOD_SHIFT.0 as isize;
const BACK: usize = 8;
const TAB: usize = 9;
const RETURN: usize = 13;
const ESCAPE: usize = 27;
const END: usize = 35;
const HOME: usize = 36;
const LEFT: usize = 37;
const UP: usize = 38;
const RIGHT: usize = 39;
const DOWN: usize = 40;
const DELETE: usize = 46;
const COMMA: usize = 0xbc;
const F10: usize = 0x79;
const APPS: usize = 0x5d;

fn key(letter: char) -> usize {
    letter.to_ascii_uppercase() as usize
}

fn press(state: &mut OverlayState, window: &TestWindow, vk: usize, mods: isize) {
    assert_eq!(state.handle_key_down(window.0, vk, mods).0, 0);
}

fn editing_state(text: &str) -> OverlayState {
    let mut state = state_with_rectangle();
    state.set_text_edit(Some(TextEditState::new(
        (200, 200),
        text.to_string(),
        [0, 0, 0, 255],
        22,
        None,
    )));
    state
}

fn edit(state: &OverlayState) -> &TextEditState {
    state.text_edit().expect("a text box is open")
}

fn rectangle_of(object: &AnnotationObject) -> Rect {
    match &object.kind {
        AnnotationKind::Rectangle { rect, .. } => *rect,
        other => panic!("expected a rectangle, found {other:?}"),
    }
}

fn wheel_state(digits: &str) -> OverlayState {
    let mut state = state_with_rectangle();
    state.thickness_input = Some(digits.to_string());
    state
}

#[test]
fn wheel_backspace_removes_the_last_digit() {
    let window = TestWindow::new();
    let mut state = wheel_state("12");
    press(&mut state, &window, BACK, 0);
    assert_eq!(state.thickness_input.as_deref(), Some("1"));
    assert!(state.scene_dirty);
}

#[test]
fn wheel_return_applies_the_typed_width() {
    let window = TestWindow::new();
    let mut state = wheel_state("12");
    set_overlay_text_editing(true);
    press(&mut state, &window, RETURN, 0);
    assert_eq!(state.thickness_input, None);
    assert_eq!(state.active_thickness, 12);
    assert_eq!(state.settings.default_thickness, 12);
    assert!(!crate::hotkey::is_overlay_text_editing());
}

#[test]
fn wheel_return_without_digits_just_closes_it() {
    let window = TestWindow::new();
    let mut state = wheel_state("");
    let before = state.active_thickness;
    press(&mut state, &window, RETURN, 0);
    assert_eq!(state.thickness_input, None);
    assert_eq!(state.active_thickness, before);
}

#[test]
fn wheel_return_keeps_the_wheel_open_for_an_impossible_width() {
    let window = TestWindow::new();
    let mut state = wheel_state("0");
    let before = state.active_thickness;
    press(&mut state, &window, RETURN, 0);
    assert_eq!(state.thickness_input.as_deref(), Some("0"));
    assert_eq!(state.active_thickness, before);
}

#[test]
fn wheel_arrows_step_the_width_and_clear_the_digits() {
    let window = TestWindow::new();
    let mut state = wheel_state("7");
    state.active_thickness = 10;
    press(&mut state, &window, UP, 0);
    assert_eq!(state.active_thickness, 9);
    assert_eq!(state.thickness_input.as_deref(), Some(""));
    press(&mut state, &window, DOWN, 0);
    press(&mut state, &window, DOWN, 0);
    assert_eq!(state.active_thickness, 11);
}

#[test]
fn wheel_arrows_stop_at_the_ends_of_the_range() {
    let window = TestWindow::new();
    let mut state = wheel_state("");
    state.active_thickness = 1;
    press(&mut state, &window, UP, 0);
    assert_eq!(state.active_thickness, 1);
    state.active_thickness = 64;
    press(&mut state, &window, DOWN, 0);
    assert_eq!(state.active_thickness, 64);
}

#[test]
fn wheel_escape_cancels_a_drag_first_and_then_closes() {
    let window = TestWindow::new();
    let mut state = wheel_state("");
    state.thickness_drag = Some(ThicknessDrag {
        start_y: 0,
        start_value: state.active_thickness,
        picked: state.active_thickness,
        moved: true,
    });
    press(&mut state, &window, ESCAPE, 0);
    assert!(state.thickness_drag.is_none());
    assert!(state.thickness_input.is_some());
    press(&mut state, &window, ESCAPE, 0);
    assert!(state.thickness_input.is_none());
    assert!(window.exists());
}

#[test]
fn wheel_ignores_unrelated_keys() {
    let window = TestWindow::new();
    let mut state = wheel_state("3");
    press(&mut state, &window, key('q'), 0);
    assert_eq!(state.thickness_input.as_deref(), Some("3"));
}

#[test]
fn keys_that_are_not_editor_shortcuts_do_nothing() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('q'), 0);
    assert!(!state.scene_dirty);
    assert_eq!(state.active_tool, ToolKind::Rectangle);
}

#[test]
fn f10_and_the_menu_key_need_a_laid_out_toolbar() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    assert!(state.toolbar.is_none());
    press(&mut state, &window, F10, 0);
    press(&mut state, &window, APPS, 0);
    assert!(!window.has(WM_LBUTTONDOWN));
    assert!(!state.scene_dirty);
}

#[test]
fn f10_and_the_menu_key_ask_for_the_command_menu_outside_a_text_box() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-menu");
    let mut state = export_state(&folder);
    state.composite_scene();
    for vk in [F10, APPS] {
        press(&mut state, &window, vk, 0);
        assert!(window.take(WM_EDITOR_MENU).is_some(), "vk {vk:#x}");
    }
    state.set_text_edit(editing_state("abc").text_edit.clone());
    press(&mut state, &window, F10, 0);
    assert!(!window.has(WM_EDITOR_MENU));
}

#[test]
fn f10_and_the_menu_key_work_before_a_region_exists() {
    let window = TestWindow::new();
    let mut state = plain_state();
    assert_eq!(state.mode(), OverlayMode::Hovering);
    for vk in [F10, APPS] {
        press(&mut state, &window, vk, 0);
        assert!(window.take(WM_EDITOR_MENU).is_some(), "vk {vk:#x}");
    }
    // While a region is dragged the pointer is busy.
    state.mode = OverlayMode::DraggingSelection;
    press(&mut state, &window, F10, 0);
    assert!(!window.has(WM_EDITOR_MENU));
}

/// Two frames and a blur in the region, and a frame outside of it.
fn four_drawings() -> OverlayState {
    let mut state = backbuffer_state(640, 480);
    state.set_selection_active(Rect::new(100, 100, 500, 400));
    state.add_test_rectangle(Rect::new(150, 150, 250, 250));
    state.add_test_rectangle(Rect::new(10, 10, 50, 50));
    let blur = AnnotationKind::Blur {
        rect: Rect::new(300, 200, 350, 260),
        block_size: 12,
    };
    state
        .objects
        .push(AnnotationObject::new(state.next_id, blur));
    state.next_id += 1;
    state.add_test_rectangle(Rect::new(200, 300, 280, 360));
    state.active_tool = ToolKind::Pen;
    state
}

#[test]
fn tab_selects_the_drawings_in_the_region_one_after_the_other() {
    let window = TestWindow::new();
    let mut state = four_drawings();
    let ids: Vec<usize> = state.objects.iter().map(|object| object.id).collect();
    let (frame, blur) = (crate::i18n::t("Frame"), crate::i18n::t("Blur"));
    let mut tab = |mods, index: usize, name, position: usize| {
        press(&mut state, &window, TAB, mods);
        assert_eq!(state.selected_id(), Some(ids[index]));
        assert_eq!(state.active_tool, ToolKind::Select);
        // The notice also tells a screen reader what is selected.
        let said = crate::i18n::tf("{}, {} of {}", &[&name, &position, &3]);
        assert_eq!(state.notice, Some(said));
    };
    tab(0, 0, frame, 1);
    tab(0, 2, blur, 2);
    tab(0, 3, frame, 3);
    tab(0, 0, frame, 1);
    tab(SHIFT, 3, frame, 3);
    tab(SHIFT, 2, blur, 2);

    let mut state = four_drawings();
    press(&mut state, &window, TAB, SHIFT);
    assert_eq!(state.selected_id(), Some(ids[3]), "backwards from the end");
}

#[test]
fn a_drawing_selected_with_tab_is_moved_restyled_and_deleted_with_the_keyboard() {
    let window = TestWindow::new();
    let mut state = four_drawings();
    press(&mut state, &window, TAB, 0);
    press(&mut state, &window, RIGHT, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(151, 150, 251, 250)
    );
    state.change_color([1, 2, 3, 255]);
    state.change_thickness(9, true);
    assert_eq!(state.objects[0].get_color(), Some([1, 2, 3, 255]));
    assert_eq!(state.objects[0].get_thickness(), Some(9));
    assert_ne!(state.objects[3].get_thickness(), Some(9), "only that one");
    press(&mut state, &window, DELETE, 0);
    assert_eq!(state.object_count(), 3);
    assert_eq!(state.selected_id(), None);
}

#[test]
fn tab_without_a_drawing_in_a_region_changes_nothing() {
    let window = TestWindow::new();
    let mut hovering = plain_state();
    let mut empty = plain_state();
    empty.set_selection_active(Rect::new(100, 100, 500, 400));
    empty.add_test_rectangle(Rect::new(10, 10, 50, 50));
    for state in [&mut hovering, &mut empty] {
        state.active_tool = ToolKind::Pen;
        press(state, &window, TAB, 0);
        assert_eq!(state.selected_id(), None);
        assert_eq!(state.active_tool, ToolKind::Pen);
        assert!(!state.scene_dirty);
    }
}

#[test]
fn tab_is_a_shortcut_of_the_editor_unless_text_is_typed() {
    let tab = TAB as u32;
    let alt = windows::Win32::UI::Input::KeyboardAndMouse::MOD_ALT.0;
    assert!(is_editor_shortcut(tab, 0, false));
    assert!(is_editor_shortcut(tab, SHIFT as u32, false));
    assert!(!is_editor_shortcut(tab, 0, true));
    for mods in [alt, alt | SHIFT as u32, CTRL as u32] {
        assert!(!is_editor_shortcut(tab, mods, false), "{mods}");
    }
}

#[test]
fn every_kind_of_drawing_has_a_name() {
    let rect = Rect::new(1, 1, 9, 9);
    let (start, end, color, thickness) = ((1, 1), (9, 9), [0; 4], 1);
    let points = vec![start, end];
    let kinds = [
        AnnotationKind::Rectangle {
            rect,
            color,
            thickness,
        },
        AnnotationKind::Arrow {
            start,
            end,
            color,
            thickness,
        },
        AnnotationKind::Ellipse {
            rect,
            color,
            thickness,
        },
        AnnotationKind::Line {
            start,
            end,
            color,
            thickness,
        },
        AnnotationKind::Pen {
            points: points.clone(),
            color,
            thickness,
        },
        AnnotationKind::Highlight {
            points,
            color,
            thickness,
        },
        AnnotationKind::Step {
            pos: start,
            number: 1,
            color,
            radius: 5,
        },
        AnnotationKind::Text {
            pos: start,
            text: "x".to_owned(),
            color,
            font_size: 22,
            background: false,
        },
        AnnotationKind::Blur {
            rect,
            block_size: 12,
        },
        AnnotationKind::Redact { rect },
    ];
    let mut names: Vec<_> = kinds.iter().map(annotation_name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), kinds.len());
}

#[test]
fn a_ctrl_shortcut_closes_the_width_wheel_and_does_its_work() {
    let window = TestWindow::new();
    let mut state = wheel_state("5");
    let width = state.active_thickness;
    set_overlay_text_editing(true);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.object_count(), 0, "the rectangle is undone");
    assert_eq!(state.thickness_input, None);
    assert_eq!(state.active_thickness, width, "the digits are not applied");
    assert!(!crate::hotkey::is_overlay_text_editing());

    let mut state = wheel_state("5");
    press(&mut state, &window, key('t'), CTRL);
    assert!(window.take(WM_EDITOR_PIN).is_some());
}

#[test]
fn ctrl_shift_z_redoes_in_the_editor_and_in_a_text_box() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.object_count(), 0);
    press(&mut state, &window, key('z'), CTRL | SHIFT);
    assert_eq!(state.object_count(), 1);

    let mut state = editing_state("abc");
    press(&mut state, &window, BACK, 0);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(edit(&state).text, "abc");
    press(&mut state, &window, key('z'), CTRL | SHIFT);
    assert_eq!(edit(&state).text, "ab");
}

#[test]
fn a_held_key_repeats_editing_but_no_command_in_the_window_itself() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    // The Enter that is still held after opening the box does not close it again.
    assert!(state.handle_window_key(window.0, RETURN, 0, true));
    assert!(state.text_edit().is_some());
    for repeat in [false, true] {
        assert!(state.handle_window_key(window.0, BACK, 0, repeat));
    }
    assert_eq!(edit(&state).text, "a");
    assert!(state.handle_window_key(window.0, RETURN, 0, false));
    assert!(state.text_edit().is_none());
}

#[test]
fn escape_with_the_windows_key_is_left_to_windows() {
    let window = TestWindow::new();
    let win = windows::Win32::UI::Input::KeyboardAndMouse::MOD_WIN.0;
    let mut state = editing_state("abc");
    assert!(!state.handle_window_key(window.0, ESCAPE, win, false));
    assert!(state.text_edit().is_some());
    assert!(state.handle_window_key(window.0, ESCAPE, 0, false));
    assert!(state.text_edit().is_none());
}

#[test]
fn the_caret_stops_while_another_window_is_active() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    set_caret_timer(window.0, Some(15));
    state.window_activated(window.0, false);
    assert!(!edit(&state).caret_visible);
    assert!(state.scene_dirty, "the caret is gone from the picture");
    assert!(!window.wait_for_timer(CARET_TIMER, std::time::Duration::from_millis(120)));
    state.window_activated(window.0, true);
    assert!(edit(&state).caret_visible);

    let mut state = state_with_rectangle();
    state.window_activated(window.0, true);
    assert!(!state.scene_dirty, "without a text box nothing blinks");
}

#[test]
fn escape_closes_a_text_box_before_anything_else() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    set_overlay_text_editing(true);
    set_caret_timer(window.0, Some(15));
    press(&mut state, &window, ESCAPE, 0);
    assert!(state.text_edit().is_none());
    assert!(!crate::hotkey::is_overlay_text_editing());
    assert!(state.scene_dirty);
    assert!(
        !window.wait_for_timer(CARET_TIMER, std::time::Duration::from_millis(120)),
        "the caret timer must stop with the text box"
    );
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
}

#[test]
fn escape_deselects_then_cancels_the_selection_then_closes_the_editor() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, ESCAPE, 0);
    assert_eq!(state.selected_id(), None);
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    press(&mut state, &window, ESCAPE, 0);
    assert_eq!(state.mode(), OverlayMode::Hovering);
    assert!(window.exists());
    press(&mut state, &window, ESCAPE, 0);
    assert!(!window.exists(), "Esc on an empty editor closes it");
}

#[test]
fn escape_cancels_a_gesture_in_progress() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.begin_test_rectangle_gesture((300, 300), (350, 350));
    press(&mut state, &window, ESCAPE, 0);
    assert!(!state.has_active_gesture());
    assert!(state.scene_dirty);
}

#[test]
fn ctrl_comma_asks_for_settings_even_while_typing() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    press(&mut state, &window, COMMA, CTRL);
    assert!(window.take(WM_EDITOR_SETTINGS).is_some());
    assert_eq!(edit(&state).text, "abc");
}

#[test]
fn backspace_and_delete_edit_the_text() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    press(&mut state, &window, BACK, 0);
    assert_eq!(edit(&state).text, "ab");
    state.text_edit.as_mut().unwrap().caret = 0;
    press(&mut state, &window, DELETE, 0);
    assert_eq!(edit(&state).text, "b");
    assert!(edit(&state).caret_visible);
    assert!(state.scene_dirty);
}

#[test]
fn ctrl_backspace_and_ctrl_delete_remove_whole_words() {
    let window = TestWindow::new();
    let mut state = editing_state("one two three");
    press(&mut state, &window, BACK, CTRL);
    assert_eq!(edit(&state).text, "one two ");
    state.text_edit.as_mut().unwrap().caret = 4;
    press(&mut state, &window, DELETE, CTRL);
    assert_eq!(edit(&state).text, "one ");
}

#[test]
fn arrows_move_the_caret_and_shift_extends_the_selection() {
    let window = TestWindow::new();
    let mut state = editing_state("one two");
    press(&mut state, &window, LEFT, 0);
    assert_eq!(edit(&state).caret, 6);
    press(&mut state, &window, LEFT, SHIFT);
    assert_eq!((edit(&state).caret, edit(&state).anchor), (5, Some(6)));
    press(&mut state, &window, RIGHT, 0);
    assert_eq!((edit(&state).caret, edit(&state).anchor), (6, None));
    press(&mut state, &window, LEFT, CTRL);
    assert_eq!(edit(&state).caret, 4);
    press(&mut state, &window, RIGHT, CTRL);
    assert_eq!(edit(&state).caret, 7);
    press(&mut state, &window, UP, 0);
    assert_eq!(edit(&state).caret, 7);
}

#[test]
fn home_and_end_jump_to_the_ends_of_the_text() {
    let window = TestWindow::new();
    let mut state = editing_state("hello");
    press(&mut state, &window, HOME, 0);
    assert_eq!(edit(&state).caret, 0);
    press(&mut state, &window, END, SHIFT);
    assert_eq!((edit(&state).caret, edit(&state).anchor), (5, Some(0)));
}

#[test]
fn ctrl_a_selects_everything_and_ctrl_z_ctrl_y_walk_the_undo_history() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    press(&mut state, &window, key('a'), CTRL);
    assert_eq!(edit(&state).selection(), Some(0..3));
    press(&mut state, &window, BACK, 0);
    assert_eq!(edit(&state).text, "");
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(edit(&state).text, "abc");
    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(edit(&state).text, "");
}

#[test]
fn text_keys_restart_the_caret_blink() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    state.text_edit.as_mut().unwrap().caret_visible = false;
    press(&mut state, &window, LEFT, 0);
    assert!(edit(&state).caret_visible);
    // The blink timer was (re)started at the system rate, 500 ms by default.
    assert!(window.wait_for_timer(CARET_TIMER, std::time::Duration::from_millis(1500)));
}

#[test]
fn ctrl_v_pastes_the_clipboard_text_at_the_caret() {
    let window = TestWindow::new();
    crate::clipboard::copy_text_to_clipboard(None, "pasted").expect("a text clipboard");
    let mut state = editing_state("abc");
    press(&mut state, &window, key('v'), CTRL);
    assert_eq!(edit(&state).text, "abcpasted");
    assert!(take_action_error().is_none());
}

#[test]
fn ctrl_v_reports_a_clipboard_that_another_program_holds() {
    let window = TestWindow::new();
    crate::clipboard::copy_text_to_clipboard(None, "pasted").expect("a text clipboard");
    let mut state = editing_state("abc");
    {
        let _held = ClipboardHold::new();
        press(&mut state, &window, key('v'), CTRL);
    }
    assert_eq!(edit(&state).text, "abc");
    let (title, _) = take_action_error().expect("the failure is reported");
    assert_eq!(title, crate::i18n::t("Paste failed"));
    assert!(window.take(WM_EDITOR_ERROR).is_some());
}

#[test]
fn ctrl_x_moves_the_selected_text_to_the_clipboard() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    state.text_edit.as_mut().unwrap().anchor = Some(1);
    press(&mut state, &window, key('x'), CTRL);
    assert_eq!(edit(&state).text, "a");
    assert_eq!(clipboard_text().as_deref(), Some("bc"));
}

#[test]
fn ctrl_x_without_a_selection_leaves_text_and_clipboard_alone() {
    let window = TestWindow::new();
    crate::clipboard::copy_text_to_clipboard(None, "kept").expect("a text clipboard");
    let mut state = editing_state("abc");
    press(&mut state, &window, key('x'), CTRL);
    assert_eq!(edit(&state).text, "abc");
    assert_eq!(clipboard_text().as_deref(), Some("kept"));
}

#[test]
fn ctrl_x_keeps_the_text_when_the_clipboard_is_unavailable() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    state.text_edit.as_mut().unwrap().anchor = Some(1);
    {
        let _held = ClipboardHold::new();
        press(&mut state, &window, key('x'), CTRL);
    }
    assert_eq!(edit(&state).text, "abc");
    let (title, _) = take_action_error().expect("the failure is reported");
    assert_eq!(title, crate::i18n::t("Cut failed"));
}

fn text_of(state: &OverlayState, index: usize) -> (String, bool) {
    match &state.objects[index].kind {
        AnnotationKind::Text {
            text, background, ..
        } => (text.clone(), *background),
        other => panic!("expected text, found {other:?}"),
    }
}

fn state_with_selected_text() -> OverlayState {
    let mut state = state_with_rectangle();
    state.objects.push(AnnotationObject::new(
        5,
        AnnotationKind::Text {
            pos: (100, 100),
            text: "Hi".to_string(),
            color: [0, 0, 0, 255],
            font_size: 22,
            background: false,
        },
    ));
    state.active_tool = ToolKind::Select;
    state.set_selected_id(Some(5));
    state
}

#[test]
fn shift_return_adds_a_line_while_plain_return_commits_every_line() {
    let window = TestWindow::new();
    let mut state = editing_state("ab");
    state.text_edit.as_mut().unwrap().caret = 1;
    press(&mut state, &window, RETURN, SHIFT);
    assert_eq!(
        (edit(&state).text.as_str(), edit(&state).caret),
        ("a\nb", 2)
    );
    assert_eq!(state.object_count(), 1, "the text box is still open");
    press(&mut state, &window, RETURN, 0);
    assert!(state.text_edit().is_none());
    assert_eq!(text_of(&state, 1), ("a\nb".to_string(), false));
}

#[test]
fn up_down_home_and_end_move_between_and_within_lines() {
    let window = TestWindow::new();
    // Offsets: "abcd" 0..4, "ab" 5..7, "abcd" 8..12.
    let mut state = editing_state("abcd\nab\nabcd");
    state.text_edit.as_mut().unwrap().caret = 3;
    press(&mut state, &window, DOWN, 0);
    assert_eq!(edit(&state).caret, 7, "the short line ends before column 3");
    press(&mut state, &window, DOWN, 0);
    assert_eq!(edit(&state).caret, 10, "column 2 again on the long line");
    press(&mut state, &window, HOME, 0);
    assert_eq!(edit(&state).caret, 8);
    press(&mut state, &window, END, 0);
    assert_eq!(edit(&state).caret, 12);
    press(&mut state, &window, UP, 0);
    assert_eq!(edit(&state).caret, 7);
    press(&mut state, &window, UP, 0);
    assert_eq!(edit(&state).caret, 2);
    press(&mut state, &window, DOWN, SHIFT);
    assert_eq!((edit(&state).caret, edit(&state).anchor), (7, Some(2)));
    assert!(edit(&state).caret_visible);
}

#[test]
fn ctrl_v_keeps_the_line_breaks_of_the_clipboard_text() {
    let window = TestWindow::new();
    crate::clipboard::copy_text_to_clipboard(None, "one\r\ntwo\rthree\tx").expect("a clipboard");
    let mut state = editing_state("");
    press(&mut state, &window, key('v'), CTRL);
    assert_eq!(edit(&state).text, "one\ntwo\nthree    x");
}

#[test]
fn ctrl_x_puts_selected_lines_on_the_clipboard_with_windows_line_breaks() {
    let window = TestWindow::new();
    let mut state = editing_state("ab\ncd");
    state.text_edit.as_mut().unwrap().anchor = Some(1);
    state.text_edit.as_mut().unwrap().caret = 4;
    press(&mut state, &window, key('x'), CTRL);
    assert_eq!(edit(&state).text, "ad");
    assert_eq!(clipboard_text().as_deref(), Some("b\r\nc"));
}

#[test]
fn ctrl_b_toggles_the_box_of_the_text_being_typed_and_remembers_the_choice() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    press(&mut state, &window, key('b'), CTRL);
    assert!(edit(&state).background);
    assert_eq!(edit(&state).text, "abc");
    assert!(state.settings.text_background);
    assert!(state.preferences_dirty);
    press(&mut state, &window, key('b'), CTRL);
    assert!(!edit(&state).background);
    assert!(!state.settings.text_background);
    press(&mut state, &window, key('b'), CTRL);
    press(&mut state, &window, RETURN, 0);
    assert_eq!(text_of(&state, 1), ("abc".to_string(), true));
}

#[test]
fn ctrl_b_toggles_a_selected_text_as_one_undo_step() {
    let window = TestWindow::new();
    let mut state = state_with_selected_text();
    press(&mut state, &window, key('b'), CTRL);
    assert_eq!(text_of(&state, 1), ("Hi".to_string(), true));
    assert!(state.settings.text_background);
    assert!(state.scene_dirty);
    press(&mut state, &window, key('b'), CTRL);
    assert!(!text_of(&state, 1).1);
    press(&mut state, &window, key('b'), CTRL);
    assert!(state.history.undo(&mut state.objects));
    assert!(!text_of(&state, 1).1, "one undo reverts one toggle");
    assert!(state.history.undo(&mut state.objects));
    assert!(text_of(&state, 1).1);
}

#[test]
fn ctrl_b_sets_the_choice_for_new_text_under_the_text_tool_only() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('b'), CTRL);
    assert!(
        !state.settings.text_background,
        "no text tool, no text selected"
    );
    assert!(!state.preferences_dirty);
    state.active_tool = ToolKind::Text;
    press(&mut state, &window, key('b'), CTRL);
    assert!(state.settings.text_background);
    assert!(state.preferences_dirty);
    assert_eq!(state.object_count(), 1);
}

#[test]
fn return_commits_the_text_box_without_copying() {
    let window = TestWindow::new();
    let mut state = editing_state("Hello");
    set_overlay_text_editing(true);
    press(&mut state, &window, RETURN, 0);
    assert!(state.text_edit().is_none());
    assert_eq!(state.object_count(), 2);
    assert!(!state.committed_result);
    assert!(!crate::hotkey::is_overlay_text_editing());
}

#[test]
fn ctrl_u_while_typing_commits_the_text_then_starts_the_upload() {
    let window = TestWindow::new();
    let mut state = editing_state("Hello");
    press(&mut state, &window, key('u'), CTRL);
    assert!(state.text_edit().is_none());
    assert_eq!(state.object_count(), 2);
    assert!(window.take(WM_EDITOR_CLOUD_SETUP).is_some());
    assert!(state.setup_pending);
}

#[test]
fn ctrl_s_while_typing_commits_the_text_and_saves_it() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-save-typing");
    let mut state = export_state(&folder);
    state.set_text_edit(Some(TextEditState::new(
        (200, 200),
        "Hello".to_string(),
        [0, 0, 0, 255],
        22,
        None,
    )));
    press(&mut state, &window, key('s'), CTRL);
    assert_eq!(state.object_count(), 2);
    finish_saves();
    assert_eq!(folder.entries().len(), 1);
}

#[test]
fn ctrl_c_while_typing_commits_the_text_and_copies() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-copy-typing");
    let mut state = export_state(&folder);
    state.set_text_edit(Some(TextEditState::new(
        (200, 200),
        "Hello".to_string(),
        [0, 0, 0, 255],
        22,
        None,
    )));
    press(&mut state, &window, key('c'), CTRL);
    assert_eq!(state.object_count(), 2);
    assert!(state.committed_result);
}

#[test]
fn ctrl_shift_s_asks_for_a_save_location() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('s'), CTRL | SHIFT);
    assert!(window.take(WM_EDITOR_SAVE_AS).is_some());
    assert!(!state.committed_result);
}

#[test]
fn ctrl_s_saves_the_selection_and_closes_the_editor() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-save-close");
    let mut state = export_state(&folder);
    state.settings.close_after_action = true;
    state.settings.notify_after_save = true;
    press(&mut state, &window, key('s'), CTRL);
    assert!(state.committed_result);
    assert!(!window.exists(), "the editor does not wait for the file");
    finish_saves();
    assert_eq!(folder.entries().len(), 1);
}

#[test]
fn ctrl_s_can_keep_the_editor_open_after_saving() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-save-stay");
    let mut state = export_state(&folder);
    state.settings.notify_after_save = false;
    press(&mut state, &window, key('s'), CTRL);
    finish_saves();
    assert_eq!(folder.entries().len(), 1);
    assert!(window.exists());
    assert!(state.scene_dirty);
    assert!(state.toolbar.is_some(), "the editor scene is drawn again");
}

#[test]
fn ctrl_s_reports_a_folder_that_cannot_be_written() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-save-fails");
    let blocker = folder.0.join("a-file");
    std::fs::write(&blocker, b"not a folder").unwrap();
    let mut state = export_state(&folder);
    state.settings.save_directory = blocker;
    press(&mut state, &window, key('s'), CTRL);
    finish_saves();
    let (title, _) = take_action_error().expect("the failure is reported");
    assert_eq!(title, crate::i18n::t("Save failed"));
    // The editor still has the image, so the user can choose another folder.
    assert!(window.exists());
    assert_eq!(state.object_count(), 1);
}

#[test]
fn ctrl_u_opens_cloudflare_setup_once_when_no_cloud_is_connected() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('u'), CTRL);
    assert!(window.take(WM_EDITOR_CLOUD_SETUP).is_some());
    assert!(state.setup_pending);
    press(&mut state, &window, key('u'), CTRL);
    assert!(
        !window.has(WM_EDITOR_CLOUD_SETUP),
        "a second request while setup is open is ignored"
    );
}

#[test]
fn ctrl_u_reports_missing_cloud_keys() {
    let _appdata = LocalAppData::new("keys-upload");
    let window = TestWindow::new();
    let folder = TempDir::new("keys-upload-out");
    let mut state = export_state(&folder);
    state.settings.cloud_url = Some("https://share.example.com".to_string());
    press(&mut state, &window, key('u'), CTRL);
    let (title, _) = take_action_error().expect("the failure is reported");
    assert_eq!(title, crate::i18n::t("Upload failed"));
    assert!(window.exists());
    assert!(state.toolbar.is_some(), "the editor scene is drawn again");
}

#[test]
fn ctrl_t_asks_the_window_to_pin_the_selection() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('t'), CTRL);
    assert!(window.take(WM_EDITOR_PIN).is_some());
    assert!(!state.committed_result, "the pin is made by the window");
    assert_eq!(state.active_tool, ToolKind::Rectangle, "not the Text tool");
}

#[test]
fn ctrl_t_needs_an_active_selection() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.discard_session();
    press(&mut state, &window, key('t'), CTRL);
    assert!(!window.has(WM_EDITOR_PIN));
}

#[test]
fn ctrl_t_while_typing_commits_the_text_then_asks_for_the_pin() {
    let window = TestWindow::new();
    let mut state = editing_state("Hello");
    press(&mut state, &window, key('t'), CTRL);
    assert!(state.text_edit().is_none());
    assert_eq!(state.object_count(), 2);
    assert!(window.take(WM_EDITOR_PIN).is_some());
}

#[test]
fn ctrl_c_copies_the_selection_to_the_clipboard() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-copy");
    crate::clipboard::copy_text_to_clipboard(None, "stale").expect("a text clipboard");
    let mut state = export_state(&folder);
    press(&mut state, &window, key('c'), CTRL);
    assert!(state.committed_result);
    assert!(
        unsafe {
            windows::Win32::System::DataExchange::IsClipboardFormatAvailable(
                crate::clipboard::CF_DIB_FORMAT,
            )
        }
        .is_ok(),
        "the image replaced the text"
    );
    assert!(window.exists());
    assert!(state.scene_dirty);
}

#[test]
fn enter_copies_the_selection_and_closes_the_editor() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-enter");
    let mut state = export_state(&folder);
    state.settings.close_after_action = true;
    press(&mut state, &window, RETURN, 0);
    assert!(state.committed_result);
    assert!(!window.exists());
}

#[test]
fn copy_reports_a_clipboard_that_another_program_holds() {
    let window = TestWindow::new();
    let folder = TempDir::new("keys-copy-fails");
    let mut state = export_state(&folder);
    {
        let _held = ClipboardHold::new();
        press(&mut state, &window, key('c'), CTRL);
    }
    let (title, _) = take_action_error().expect("the failure is reported");
    assert_eq!(title, crate::i18n::t("Copy failed"));
    assert!(!state.committed_result);
    assert!(window.exists());
    assert!(state.toolbar.is_some(), "the editor scene is drawn again");
}

#[test]
fn ctrl_z_brings_back_a_cancelled_session_and_then_undoes_edits() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.discard_session();
    assert_eq!(state.mode(), OverlayMode::Hovering);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    assert_eq!(state.object_count(), 1);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.object_count(), 0);
    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(state.object_count(), 1);
    assert_eq!(state.selected_id(), None);
}

#[test]
fn undo_restores_a_moved_selection() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let before = state.committed_selection().unwrap();
    press(&mut state, &window, RIGHT, 0);
    assert_ne!(state.committed_selection(), Some(before));
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.committed_selection(), Some(before));
    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(
        state.committed_selection().map(|r| r.left),
        Some(before.left + 1)
    );
}

#[test]
fn delete_and_backspace_remove_the_selected_object() {
    let window = TestWindow::new();
    for vk in [DELETE, BACK] {
        let mut state = state_with_rectangle();
        let id = state.objects[0].id;
        state.set_selected_id(Some(id));
        press(&mut state, &window, vk, 0);
        assert_eq!(state.object_count(), 0);
        assert_eq!(state.selected_id(), None);
        press(&mut state, &window, key('z'), CTRL);
        assert_eq!(state.object_count(), 1, "the removal is one undo step");
    }
}

#[test]
fn delete_without_a_selected_object_changes_nothing() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, DELETE, 0);
    assert_eq!(state.object_count(), 1);
}

#[test]
fn letter_keys_pick_tools_and_remember_the_choice() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, key('p'), 0);
    assert_eq!(state.active_tool, ToolKind::Pen);
    assert_eq!(state.selected_id(), None);
    assert_eq!(state.settings.last_tool, ToolKind::Pen);
    assert!(state.preferences_dirty);
    press(&mut state, &window, key('b'), 0);
    assert_eq!(state.active_tool, ToolKind::Blur);
    press(&mut state, &window, key('e'), 0);
    assert_eq!(state.active_tool, ToolKind::Ellipse);
    assert_eq!(state.settings.last_tool, ToolKind::Ellipse);
    press(&mut state, &window, key('l'), 0);
    assert_eq!(state.active_tool, ToolKind::Line);
    assert_eq!(state.settings.last_tool, ToolKind::Line);
}

#[test]
fn tool_letters_are_ordinary_characters_inside_a_text_box() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    press(&mut state, &window, key('p'), 0);
    assert_eq!(state.active_tool, ToolKind::Rectangle);
    assert_eq!(edit(&state).text, "abc");
}

#[test]
fn arrows_nudge_the_selected_object_by_one_pixel_or_ten_with_shift() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, LEFT, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(149, 150, 249, 250)
    );
    press(&mut state, &window, DOWN, SHIFT);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(149, 160, 249, 260)
    );
    press(&mut state, &window, UP, 0);
    press(&mut state, &window, RIGHT, SHIFT);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(159, 159, 259, 259)
    );
    assert!(state.scene_dirty);
    // Repeated nudges are one undo step.
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(150, 150, 250, 250)
    );
}

#[test]
fn nudges_stop_at_the_selection_edge() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    // 50 px from the left edge: five shifted nudges reach it, the others are clamped.
    for _ in 0..8 {
        press(&mut state, &window, LEFT, SHIFT);
    }
    assert_eq!(rectangle_of(&state.objects[0]).left, 100);
    state.scene_dirty = false;
    press(&mut state, &window, LEFT, 0);
    assert_eq!(rectangle_of(&state.objects[0]).left, 100);
    assert!(
        !state.scene_dirty,
        "a nudge that moves nothing does not redraw"
    );
}

#[test]
fn an_object_larger_than_the_selection_does_not_nudge_that_way() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.objects[0].kind = AnnotationKind::Rectangle {
        rect: Rect::new(80, 120, 520, 140),
        color: [1, 2, 3, 255],
        thickness: 2,
    };
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, RIGHT, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(80, 120, 520, 140)
    );
    press(&mut state, &window, DOWN, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(80, 121, 520, 141)
    );
}

#[test]
fn arrows_move_the_selection_and_its_objects_together() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, RIGHT, 0);
    press(&mut state, &window, DOWN, SHIFT);
    assert_eq!(
        state.committed_selection(),
        Some(Rect::new(101, 110, 501, 410))
    );
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(151, 160, 251, 260)
    );
}

#[test]
fn a_redaction_keeps_covering_its_pixels_when_the_selection_is_nudged_and_undone() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let start = state.committed_selection().unwrap();
    let redaction = AnnotationKind::Redact {
        rect: Rect::new(120, 120, 220, 140),
    };
    state.history.record(EditCommand::Add(AnnotationObject::new(
        50,
        redaction.clone(),
    )));
    state
        .objects
        .push(AnnotationObject::new(50, redaction.clone()));
    // 100 px of room on the left: the eleventh nudge goes nowhere.
    for _ in 0..11 {
        press(&mut state, &window, LEFT, SHIFT);
    }
    press(&mut state, &window, DOWN, 0);
    let moved = Rect::new(0, 101, 400, 401);
    let moved_frame = Rect::new(50, 151, 150, 251);
    assert_eq!(state.committed_selection(), Some(moved));
    assert_eq!(rectangle_of(&state.objects[0]), moved_frame);
    assert_eq!(state.objects[1].kind, redaction);

    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.committed_selection(), Some(start));
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(150, 150, 250, 250)
    );
    assert_eq!(state.objects[1].kind, redaction);

    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(state.committed_selection(), Some(moved));
    assert_eq!(rectangle_of(&state.objects[0]), moved_frame);
    assert_eq!(state.objects[1].kind, redaction);
}

#[test]
fn text_under_a_redaction_or_a_blur_stays_there_when_the_selection_is_nudged() {
    let window = TestWindow::new();
    let cover = Rect::new(280, 280, 480, 340);
    let text = AnnotationKind::Text {
        pos: (300, 290),
        text: "secret".to_string(),
        color: [0, 0, 0, 255],
        font_size: 22,
        background: false,
    };
    for kind in [
        AnnotationKind::Redact { rect: cover },
        AnnotationKind::Blur {
            rect: cover,
            block_size: DEFAULT_BLUR_BLOCK,
        },
    ] {
        let mut state = state_with_rectangle();
        state.objects.push(AnnotationObject::new(50, text.clone()));
        state.objects.push(AnnotationObject::new(51, kind));
        for _ in 0..3 {
            press(&mut state, &window, UP, SHIFT);
        }
        press(&mut state, &window, LEFT, 0);
        let moved = Rect::new(149, 120, 249, 220);
        assert_eq!(rectangle_of(&state.objects[0]), moved);
        assert_eq!(state.objects[1].kind, text);

        // The four presses are one step, in both directions.
        press(&mut state, &window, key('z'), CTRL);
        assert_eq!(
            rectangle_of(&state.objects[0]),
            Rect::new(150, 150, 250, 250)
        );
        assert_eq!(state.objects[1].kind, text);
        press(&mut state, &window, key('y'), CTRL);
        assert_eq!(rectangle_of(&state.objects[0]), moved);
        assert_eq!(state.objects[1].kind, text);
    }
}

#[test]
fn nudging_an_object_that_sticks_out_moves_it_only_the_way_that_was_asked_for() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.committed_selection = Some(Rect::new(200, 100, 500, 400));
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, UP, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(150, 149, 250, 249)
    );
    press(&mut state, &window, RIGHT, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(151, 149, 251, 249)
    );
}

/// A state whose selection was moved 20 px to the right before, with the first object
/// selected and `gesture` in progress.
fn state_in_gesture(gesture: impl FnOnce(&mut OverlayState)) -> OverlayState {
    let mut state = state_with_rectangle();
    let before = state.committed_selection().unwrap();
    let shift = state.move_region(before, 20, 0, &[]);
    let after = state.committed_selection().unwrap();
    state.history.record(EditCommand::Selection {
        before,
        after,
        shift,
        covered: Vec::new(),
    });
    state.selected_id = Some(state.objects[0].id);
    gesture(&mut state);
    state
}

#[test]
fn keys_change_nothing_while_the_mouse_is_in_the_middle_of_a_gesture() {
    let window = TestWindow::new();
    let gestures: [fn(&mut OverlayState); 6] = [
        |state| state.begin_test_selection_move(),
        |state| state.begin_test_rectangle_gesture((300, 300), (350, 350)),
        |state| {
            state.dragging_object = Some(DragObjectState {
                id: state.objects[0].id,
                action: DragObjectAction::Move,
                last_pos: (200, 200),
                moved: true,
                original_kind: state.objects[0].kind.clone(),
            });
        },
        |state| {
            state.thickness_input = Some(String::new());
            state.thickness_drag = Some(ThicknessDrag {
                start_y: 0,
                start_value: state.active_thickness,
                picked: state.active_thickness,
                moved: true,
            });
        },
        |state| state.pending_reselect = Some((10, 10)),
        |state| {
            state.set_text_edit(Some(TextEditState::new(
                (200, 200),
                "abc".to_string(),
                [0, 0, 0, 255],
                22,
                None,
            )));
            state.text_dragging = true;
        },
    ];
    for (index, gesture) in gestures.into_iter().enumerate() {
        let mut state = state_in_gesture(gesture);
        let selection = state.committed_selection();
        let kind = state.objects[0].kind.clone();
        let (tool, thickness) = (state.active_tool, state.active_thickness);
        let typed = |state: &OverlayState| {
            let text = state.text_edit().map(|edit| edit.text.clone());
            (state.thickness_input.clone(), text)
        };
        let before = typed(&state);
        for character in ['5', 'x'] {
            state.handle_char(window.0, character as u32);
        }
        assert_eq!(typed(&state), before, "gesture {index}");
        for (vk, mods) in [
            (key('z'), CTRL),
            (key('y'), CTRL),
            (key('a'), CTRL),
            (key('p'), 0),
            (DELETE, 0),
            (BACK, 0),
            (LEFT, 0),
            (UP, SHIFT),
            (DOWN, CTRL),
            (RETURN, 0),
        ] {
            press(&mut state, &window, vk, mods);
        }
        assert!(state.has_active_gesture(), "gesture {index} goes on");
        assert_eq!(state.committed_selection(), selection, "gesture {index}");
        assert_eq!(state.object_count(), 1, "gesture {index}");
        assert_eq!(state.objects[0].kind, kind, "gesture {index}");
        assert_eq!(
            (state.active_tool, state.active_thickness),
            (tool, thickness),
            "gesture {index}"
        );
        assert!(window.exists(), "gesture {index}");
        // The history still holds the two steps from before the gesture, and nothing else.
        assert!(!state.history.can_redo(), "gesture {index}");
        assert!(state.history.undo(&mut state.objects), "gesture {index}");
        assert!(state.history.undo(&mut state.objects), "gesture {index}");
        assert!(!state.history.can_undo(), "gesture {index}");
        assert_eq!(state.object_count(), 0, "gesture {index}");
    }
}

#[test]
fn ctrl_z_after_releasing_a_new_region_brings_the_drawings_back() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    let original = state.committed_selection();
    state.begin_reselect((600, 450));
    // Not while the new region is still being dragged: Esc is the key for that.
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.mode(), OverlayMode::DraggingSelection);
    state.finish_reselect();
    state.commit_selection(window.0, Rect::new(600, 450, 700, 550));
    assert_eq!(state.object_count(), 0);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.committed_selection(), original);
    assert_eq!(state.object_count(), 1);
    assert!(state.scene_dirty);
    // Nothing was undone in the session that came back, so there is nothing to redo.
    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(state.committed_selection(), original);
    assert_eq!(state.object_count(), 1);
}

#[test]
fn the_selection_stays_inside_the_capture_when_moved_with_arrows() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.committed_selection = Some(Rect::new(0, 0, 400, 300));
    state.scene_dirty = false;
    press(&mut state, &window, LEFT, 0);
    press(&mut state, &window, UP, 0);
    assert_eq!(state.committed_selection(), Some(Rect::new(0, 0, 400, 300)));
    assert!(state.scene_dirty);
    // Nothing moved, so nothing was recorded: undo reverts the rectangle, not a nudge.
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(state.object_count(), 0);
    assert_eq!(state.committed_selection(), Some(Rect::new(0, 0, 400, 300)));
}

#[test]
fn ctrl_arrows_resize_the_selection_within_the_capture() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, RIGHT, CTRL | SHIFT);
    press(&mut state, &window, DOWN, CTRL);
    assert_eq!(
        state.committed_selection(),
        Some(Rect::new(100, 100, 510, 401))
    );
    // Never smaller than 8 px, never past the capture.
    for _ in 0..60 {
        press(&mut state, &window, LEFT, CTRL | SHIFT);
        press(&mut state, &window, UP, CTRL | SHIFT);
    }
    assert_eq!(
        state.committed_selection(),
        Some(Rect::new(100, 100, 108, 108))
    );
    for _ in 0..90 {
        press(&mut state, &window, RIGHT, CTRL | SHIFT);
        press(&mut state, &window, DOWN, CTRL | SHIFT);
    }
    assert_eq!(
        state.committed_selection(),
        Some(Rect::new(100, 100, 800, 600))
    );
    // Resizing does not move the objects.
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(150, 150, 250, 250)
    );
}

#[test]
fn arrows_do_nothing_before_a_region_is_chosen() {
    let window = TestWindow::new();
    let mut state = plain_state();
    press(&mut state, &window, LEFT, 0);
    assert!(!state.scene_dirty);
}

#[test]
fn wheel_digits_are_typed_into_the_width_box() {
    let window = TestWindow::new();
    let mut state = wheel_state("");
    assert_eq!(state.handle_char(window.0, '5' as u32).0, 0);
    assert_eq!(state.thickness_input.as_deref(), Some("5"));
    assert!(state.scene_dirty);
    state.handle_char(window.0, '0' as u32);
    assert_eq!(state.thickness_input.as_deref(), Some("50"));
    // A third digit does not fit.
    state.handle_char(window.0, '1' as u32);
    assert_eq!(state.thickness_input.as_deref(), Some("50"));
}

#[test]
fn wheel_rejects_widths_outside_one_to_sixty_four() {
    let window = TestWindow::new();
    let mut state = wheel_state("");
    state.handle_char(window.0, '0' as u32);
    assert_eq!(state.thickness_input.as_deref(), Some(""));
    state.handle_char(window.0, '7' as u32);
    state.handle_char(window.0, '9' as u32);
    assert_eq!(state.thickness_input.as_deref(), Some("7"));
    state.handle_char(window.0, 'x' as u32);
    assert_eq!(state.thickness_input.as_deref(), Some("7"));
}

#[test]
fn typed_characters_go_into_the_text_box() {
    let window = TestWindow::new();
    let mut state = editing_state("ab");
    state.text_edit.as_mut().unwrap().caret_visible = false;
    assert_eq!(state.handle_char(window.0, 'c' as u32).0, 0);
    assert_eq!(edit(&state).text, "abc");
    assert!(edit(&state).caret_visible);
    assert!(state.scene_dirty);
    // An emoji arrives as a surrogate pair.
    state.handle_char(window.0, 0xd83d);
    state.handle_char(window.0, 0xde42);
    assert_eq!(edit(&state).text, "abc🙂");
}

#[test]
fn characters_without_a_text_box_are_ignored() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    assert_eq!(state.handle_char(window.0, 'a' as u32).0, 0);
    assert!(!state.scene_dirty);
}

#[test]
fn an_object_taller_than_the_selection_does_not_nudge_vertically() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    state.objects[0].kind = AnnotationKind::Rectangle {
        rect: Rect::new(150, 90, 200, 420),
        color: [1, 2, 3, 255],
        thickness: 2,
    };
    let id = state.objects[0].id;
    state.set_selected_id(Some(id));
    press(&mut state, &window, DOWN, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(150, 90, 200, 420)
    );
    press(&mut state, &window, RIGHT, 0);
    assert_eq!(
        rectangle_of(&state.objects[0]),
        Rect::new(151, 90, 201, 420)
    );
}

#[test]
fn arrows_with_a_selection_mode_but_no_region_change_nothing() {
    let window = TestWindow::new();
    let mut state = plain_state();
    state.mode = OverlayMode::SelectionActive;
    press(&mut state, &window, LEFT, 0);
    assert_eq!(state.committed_selection(), None);
    assert!(state.scene_dirty);
}

// ---- Ctrl+A and the colour picker ----------------------------------------------------

const LEFT_MONITOR: Rect = Rect::new(0, 0, 1000, 600);
const RIGHT_MONITOR: Rect = Rect::new(1000, 0, 1600, 400);

/// A 1000x600 primary monitor with a shorter 600x400 one to its right.
fn two_monitor_state() -> OverlayState {
    let mut capture = CaptureBuffer::dummy(1600, 600);
    capture.monitors = vec![
        crate::capture::Monitor {
            bounds: LEFT_MONITOR,
            primary: true,
        },
        crate::capture::Monitor {
            bounds: RIGHT_MONITOR,
            primary: false,
        },
    ];
    OverlayState::create_test_state(Rc::new(capture))
}

#[test]
fn ctrl_a_selects_the_whole_monitor_under_the_cursor_and_can_be_undone() {
    let window = TestWindow::new();
    let mut state = two_monitor_state();
    state.set_selection_active(Rect::new(100, 100, 300, 300));
    state.add_test_rectangle(Rect::new(120, 120, 200, 200));
    let rectangle = state.objects[0].kind.clone();
    state.select_whole_monitor(window.0, (1200, 100));
    assert_eq!(state.committed_selection(), Some(RIGHT_MONITOR));
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    assert_eq!(state.objects[0].kind, rectangle, "annotations stay put");
    assert!(state.scene_dirty);
    press(&mut state, &window, key('z'), CTRL);
    assert_eq!(
        state.committed_selection(),
        Some(Rect::new(100, 100, 300, 300))
    );
    assert_eq!(state.object_count(), 1);
    press(&mut state, &window, key('y'), CTRL);
    assert_eq!(state.committed_selection(), Some(RIGHT_MONITOR));
}

#[test]
fn ctrl_a_picks_the_monitor_by_cursor_then_selection_centre_then_primary() {
    let window = TestWindow::new();
    let mut state = two_monitor_state();
    state.select_whole_monitor(window.0, (500, 500));
    assert_eq!(state.committed_selection(), Some(LEFT_MONITOR));
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    assert!(!state.history.can_undo(), "a first region has no history");

    // The cursor is in the strip under the right monitor: the selection decides.
    let mut state = two_monitor_state();
    state.set_selection_active(Rect::new(1100, 50, 1300, 250));
    state.select_whole_monitor(window.0, (1200, 500));
    assert_eq!(state.committed_selection(), Some(RIGHT_MONITOR));

    // Without a selection the primary monitor is taken.
    let mut state = two_monitor_state();
    state.select_whole_monitor(window.0, (1200, 500));
    assert_eq!(state.committed_selection(), Some(LEFT_MONITOR));
}

#[test]
fn ctrl_a_changes_nothing_when_the_monitor_is_selected_or_a_gesture_runs() {
    let window = TestWindow::new();
    let mut state = two_monitor_state();
    state.set_selection_active(LEFT_MONITOR);
    state.select_whole_monitor(window.0, (10, 10));
    assert!(!state.history.can_undo());

    let region = Rect::new(100, 100, 300, 300);
    state.set_selection_active(region);
    state.begin_test_rectangle_gesture((120, 120), (150, 150));
    state.select_whole_monitor(window.0, (10, 10));
    state.drawing_shape = None;
    state.pending_reselect = Some((5, 5));
    state.select_whole_monitor(window.0, (10, 10));
    state.pending_reselect = None;
    state.mode = OverlayMode::DraggingSelection;
    state.select_whole_monitor(window.0, (10, 10));
    assert_eq!(state.committed_selection(), Some(region));
    assert_eq!(state.mode(), OverlayMode::DraggingSelection);
    assert!(!state.history.can_undo());
}

#[test]
fn the_ctrl_a_key_selects_a_monitor_while_plain_a_stays_the_arrow_tool() {
    let window = TestWindow::new();
    let mut state = plain_state();
    press(&mut state, &window, key('a'), CTRL);
    assert_eq!(state.committed_selection(), Some(Rect::new(0, 0, 800, 600)));
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    assert!(state.scene_dirty);
    press(&mut state, &window, key('a'), 0);
    assert_eq!(state.active_tool, ToolKind::Arrow);
}

#[test]
fn ctrl_a_in_a_text_box_still_selects_the_text() {
    let window = TestWindow::new();
    let mut state = editing_state("abc");
    let selection = state.committed_selection();
    press(&mut state, &window, key('a'), CTRL);
    assert_eq!(edit(&state).selection(), Some(0..3));
    assert_eq!(state.committed_selection(), selection);
}

#[test]
fn i_starts_the_colour_picker_and_escape_goes_back_to_the_previous_tool() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('i'), 0);
    assert_eq!(state.active_tool, ToolKind::ColorPicker);
    assert_eq!(state.tool_before_pick, Some(ToolKind::Rectangle));
    assert_eq!(state.settings.last_tool, ToolKind::Rectangle);
    // Pressing I again keeps the tool to return to.
    press(&mut state, &window, key('i'), 0);
    assert_eq!(state.tool_before_pick, Some(ToolKind::Rectangle));
    state.scene_dirty = false;
    press(&mut state, &window, ESCAPE, 0);
    assert_eq!(state.active_tool, ToolKind::Rectangle);
    assert_eq!(state.tool_before_pick, None);
    assert_eq!(state.mode(), OverlayMode::SelectionActive);
    assert_eq!(state.object_count(), 1);
    assert!(state.scene_dirty);
}

#[test]
fn choosing_another_tool_ends_the_picker_and_saves_that_tool() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('i'), 0);
    press(&mut state, &window, key('p'), 0);
    assert_eq!(state.active_tool, ToolKind::Pen);
    assert_eq!(state.tool_before_pick, None);
    assert_eq!(state.settings.last_tool, ToolKind::Pen);
}

#[test]
fn i_without_a_region_does_not_arm_the_picker_so_escape_still_closes_the_editor() {
    let window = TestWindow::new();
    let mut state = plain_state();
    assert_eq!(state.mode(), OverlayMode::Hovering);
    press(&mut state, &window, key('i'), 0);
    assert_eq!(state.active_tool, ToolKind::Rectangle);
    assert_eq!(state.tool_before_pick, None);
    assert!(!state.preferences_dirty);
    press(&mut state, &window, ESCAPE, 0);
    assert!(!window.exists(), "Esc from idle closes the editor");
}

#[test]
fn discarding_the_region_while_picking_disarms_the_picker() {
    let window = TestWindow::new();
    let mut state = state_with_rectangle();
    press(&mut state, &window, key('i'), 0);
    assert_eq!(state.active_tool, ToolKind::ColorPicker);
    state.activate_toolbar_item(window.0, ToolbarItem::Action(ToolbarAction::Cancel), (0, 0));
    assert_eq!(state.mode(), OverlayMode::Hovering);
    assert_eq!(state.active_tool, ToolKind::Rectangle);
    assert_eq!(state.tool_before_pick, None);
    press(&mut state, &window, ESCAPE, 0);
    assert!(
        !window.exists(),
        "the first Esc is not swallowed by the picker"
    );
}
