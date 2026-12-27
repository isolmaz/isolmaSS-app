//! The mouse handling, driven by real messages through the window procedure of a hidden window:
//! choosing, resizing and replacing regions, drawing, moving objects, text boxes, the toolbar
//! and its width wheel, a mouse taken away in the middle of a press, and what the window does
//! with dialogs open, on a display change and with exports asked for during a redaction.
use super::test_support::*;
use super::window::overlay_wnd_proc;
use super::*;
use std::sync::Arc;
use windows::Win32::UI::WindowsAndMessaging::{GWLP_WNDPROC, SendMessageW};

/// A hidden window that runs the editor's window procedure on `state`. The window goes first
/// when it is dropped, while its state still exists.
struct Editor {
    window: TestWindow,
    state: Box<OverlayState>,
}

impl Editor {
    fn new(state: OverlayState) -> Self {
        MOUSE_HELD.set(false);
        let mut editor = Self {
            window: TestWindow::new(),
            state: Box::new(state),
        };
        unsafe {
            SetWindowLongPtrW(
                editor.window.0,
                GWLP_USERDATA,
                editor.state.as_mut() as *mut OverlayState as isize,
            );
            SetWindowLongPtrW(
                editor.window.0,
                GWLP_WNDPROC,
                overlay_wnd_proc as *const () as isize,
            );
        }
        editor
    }

    fn send(&mut self, message: u32, wparam: usize, lparam: isize) {
        unsafe {
            SendMessageW(self.window.0, message, WPARAM(wparam), LPARAM(lparam));
        }
    }

    fn mouse(&mut self, message: u32, at: (i32, i32)) {
        self.mouse_with(message, at, 0);
    }

    /// A mouse message with `wparam`: the keys held or how far the wheel was turned.
    fn mouse_with(&mut self, message: u32, at: (i32, i32), wparam: usize) {
        let packed = (at.0 as u16 as u32) | ((at.1 as u16 as u32) << 16);
        self.send(message, wparam, packed as i32 as isize);
    }

    fn press(&mut self, at: (i32, i32)) {
        self.mouse(WM_LBUTTONDOWN, at);
    }

    fn move_to(&mut self, at: (i32, i32)) {
        self.mouse(WM_MOUSEMOVE, at);
    }

    fn release(&mut self, at: (i32, i32)) {
        self.mouse(WM_LBUTTONUP, at);
    }

    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.press(from);
        self.move_to(to);
        self.release(to);
    }

    fn click(&mut self, at: (i32, i32)) {
        self.press(at);
        self.release(at);
    }

    /// Drags with Shift held down.
    fn shift_drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.mouse_with(WM_LBUTTONDOWN, from, MK_SHIFT);
        self.mouse_with(WM_MOUSEMOVE, to, MK_SHIFT);
        self.mouse_with(WM_LBUTTONUP, to, MK_SHIFT);
    }

    /// Turns the mouse wheel by `delta`, 120 for a notch, with the pointer at `at`.
    fn wheel(&mut self, at: (i32, i32), delta: i16) {
        let mut point = windows::Win32::Foundation::POINT { x: at.0, y: at.1 };
        unsafe {
            let _ = ClientToScreen(self.window.0, &mut point);
        }
        let turned = usize::from(delta as u16) << 16;
        self.mouse_with(WM_MOUSEWHEEL, (point.x, point.y), turned);
    }

    /// The middle of a toolbar button, with the toolbar laid out for the current state.
    fn button(&mut self, item: ToolbarItem) -> (i32, i32) {
        self.state.composite_scene();
        let toolbar = self.state.toolbar.as_ref().expect("a toolbar is laid out");
        let button = toolbar.buttons.iter().find(|button| button.item == item);
        let rect = button.expect("the button is shown").rect;
        ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2)
    }

    fn ctrl(&mut self, letter: char) {
        self.send(WM_OVERLAY_KEYDOWN, letter as usize, MOD_CONTROL.0 as isize);
    }

    /// Another window takes the mouse.
    fn lose_mouse(&mut self) {
        self.send(WM_CAPTURECHANGED, 0, 0);
    }
}

/// The state of [`state_with_rectangle`] with Select/move active.
fn selecting() -> OverlayState {
    let mut state = state_with_rectangle();
    state.active_tool = ToolKind::Select;
    state
}

fn frame(state: &OverlayState) -> Rect {
    state.objects[0].geometry_bounds()
}

const FRAME: Rect = Rect::new(150, 150, 250, 250);
/// The color a test state draws in.
const RED: [u8; 4] = [49, 49, 224, 255];
const REGION: Rect = Rect::new(100, 100, 500, 400);

/// An empty region with `tool` active.
fn drawing(tool: ToolKind) -> OverlayState {
    let mut state = plain_state();
    state.set_selection_active(REGION);
    state.active_tool = tool;
    state
}

/// A state with a back buffer, so that the toolbar is laid out, and one rectangle.
fn with_toolbar() -> OverlayState {
    let mut state = backbuffer_state(640, 480);
    state.set_selection_active(REGION);
    state.add_test_rectangle(FRAME);
    state.active_thickness = 10;
    state
}

fn text_box(text: &str) -> TextEditState {
    TextEditState::new((200, 200), text.to_string(), [0, 0, 0, 255], 22, None)
}

// ---- choosing a region --------------------------------------------------------------

/// A capture that starts left of and below the origin of the screen, with a program window at
/// (100, 100) to (500, 300) of it in front of the desktop.
fn choosing() -> OverlayState {
    let mut capture = CaptureBuffer::dummy(800, 600);
    (capture.x, capture.y) = (-1000, 200);
    capture.monitors = vec![crate::capture::Monitor {
        bounds: Rect::new(-1000, 200, -200, 800),
        primary: true,
    }];
    let mut state = OverlayState::create_test_state(Rc::new(capture));
    state.settings.enable_window_snap = true;
    let window = |class_name: &str, bounds| WindowInfo {
        hwnd: HWND::default(),
        class_name: class_name.to_string(),
        bounds,
    };
    state.visible_windows = vec![
        window("Notepad", Rect::new(-900, 300, -500, 500)),
        window("Progman", Rect::new(-1000, 200, 2000, 1400)),
    ];
    state
}

const PROGRAM: Rect = Rect::new(100, 100, 500, 300);

#[test]
fn a_click_selects_the_highlighted_window_or_the_monitor() {
    for (at, area) in [
        ((150, 150), PROGRAM),
        ((700, 500), Rect::new(0, 0, 800, 600)),
    ] {
        let mut editor = Editor::new(choosing());
        editor.move_to(at);
        assert_eq!(editor.state.hover_snap_rect, Some(area));
        assert!(editor.state.scene_dirty);
        editor.press(at);
        // A hand is not perfectly still.
        editor.move_to((at.0 + 1, at.1 + 1));
        assert_eq!(editor.state.committed_selection(), None, "still a click");
        editor.release((at.0 + 1, at.1 + 1));
        assert_eq!(editor.state.committed_selection(), Some(area));
        assert_eq!(editor.state.mode(), OverlayMode::SelectionActive);
    }
}

#[test]
fn a_click_selects_nothing_without_a_window_or_with_snapping_off() {
    let mut editor = Editor::new(choosing());
    editor.state.settings.enable_window_snap = false;
    editor.state.hover_snap_rect = Some(PROGRAM);
    editor.move_to((150, 150));
    assert_eq!(editor.state.hover_snap_rect, None);
    editor.click((150, 150));
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);

    let mut editor = Editor::new(choosing());
    editor.state.visible_windows.clear();
    editor.click((150, 150));
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);
    assert_eq!(editor.state.committed_selection(), None);
}

#[test]
fn a_region_needs_eight_pixels_and_shift_makes_it_square() {
    let mut editor = Editor::new(plain_state());
    editor.drag((100, 100), (107, 180));
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);
    assert_eq!(editor.state.committed_selection(), None);
    editor.shift_drag((100, 100), (300, 180));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(100, 100, 300, 300))
    );
}

#[test]
fn a_release_without_a_press_and_a_second_press_change_nothing() {
    let mut editor = Editor::new(plain_state());
    editor.release((50, 50));
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);
    editor.press((100, 100));
    editor.press((180, 180));
    editor.move_to((300, 300));
    editor.release((300, 300));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(100, 100, 300, 300))
    );
    editor.release((300, 300));
    assert!(!editor.state.can_undo());
}

#[test]
fn the_pointer_can_leave_the_window_to_the_left_and_above() {
    let mut editor = Editor::new(plain_state());
    editor.drag((200, 150), (-30, -40));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(0, 0, 200, 150))
    );
}

// ---- the finished region ------------------------------------------------------------

#[test]
fn every_grip_moves_its_own_edges_by_as_much_as_the_pointer() {
    // The grips sit on a frame two pixels outside the region.
    for (grip, resized) in [
        ((98, 98), Rect::new(120, 130, 500, 400)),
        ((502, 98), Rect::new(100, 130, 520, 400)),
        ((98, 402), Rect::new(120, 100, 500, 430)),
        ((502, 402), Rect::new(100, 100, 520, 430)),
        ((300, 98), Rect::new(100, 130, 500, 400)),
        ((502, 250), Rect::new(100, 100, 520, 400)),
        ((300, 402), Rect::new(100, 100, 500, 430)),
        ((98, 250), Rect::new(120, 100, 500, 400)),
    ] {
        let mut editor = Editor::new(selecting());
        editor.drag(grip, (grip.0 + 20, grip.1 + 30));
        assert_eq!(
            editor.state.committed_selection(),
            Some(resized),
            "{grip:?}"
        );
        assert_eq!(frame(&editor.state), FRAME, "annotations stay");
        editor.ctrl('Z');
        assert_eq!(editor.state.committed_selection(), Some(REGION));
    }
}

#[test]
fn an_edge_stops_eight_pixels_before_the_opposite_one() {
    for (grip, to, smallest) in [
        ((98, 98), (700, 550), Rect::new(492, 392, 500, 400)),
        ((502, 402), (20, 30), Rect::new(100, 100, 108, 108)),
    ] {
        let mut editor = Editor::new(selecting());
        editor.drag(grip, to);
        assert_eq!(editor.state.committed_selection(), Some(smallest));
    }
}

#[test]
fn the_border_moves_the_region_with_its_annotations() {
    let mut editor = Editor::new(selecting());
    editor.drag((200, 98), (230, 88));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(130, 90, 530, 390))
    );
    assert_eq!(frame(&editor.state), Rect::new(180, 140, 280, 240));
    editor.ctrl('Z');
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
    // A click on the border is no step of its own.
    editor.click((200, 98));
    editor.ctrl('Z');
    assert_eq!(editor.state.object_count(), 0);
}

#[test]
fn a_region_without_a_size_readout_moves_by_its_border_and_the_arrow_keys() {
    let mut state = with_toolbar();
    state.active_tool = ToolKind::Select;
    state.set_selection_active(Rect::new(20, 10, 620, 470));
    state.composite_scene();
    assert_eq!(state.hud_rect, None, "no room for it outside");
    let mut editor = Editor::new(state);
    assert_eq!(editor.state.cursor_at((18, 100)), IDC_SIZEALL);
    editor.drag((18, 100), (23, 104));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(25, 14, 625, 474))
    );
    // The right arrow key, with a drawing tool too.
    editor.state.active_tool = ToolKind::Rectangle;
    editor.send(WM_OVERLAY_KEYDOWN, 39, 0);
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(26, 14, 626, 474))
    );
}

#[test]
fn what_a_redaction_covers_stays_under_it_when_the_region_is_dragged() {
    let redaction = AnnotationKind::Redact {
        rect: Rect::new(140, 140, 260, 260),
    };
    let covering = || {
        let mut state = selecting();
        state
            .objects
            .push(AnnotationObject::new(9, redaction.clone()));
        Editor::new(state)
    };
    let mut editor = covering();
    editor.drag((200, 98), (230, 88));
    let moved = Rect::new(130, 90, 530, 390);
    assert_eq!(editor.state.committed_selection(), Some(moved));
    assert_eq!(frame(&editor.state), FRAME);
    editor.ctrl('Z');
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
    editor.ctrl('Y');
    assert_eq!(editor.state.committed_selection(), Some(moved));
    assert_eq!(frame(&editor.state), FRAME);

    // The same with a move that Esc takes back.
    let mut editor = covering();
    editor.press((200, 98));
    editor.move_to((230, 88));
    editor.state.handle_escape_action();
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
}

#[test]
fn a_drawing_that_passes_a_redaction_during_a_drag_goes_on_with_the_region() {
    let mut state = selecting();
    let redaction = AnnotationKind::Redact {
        rect: Rect::new(270, 150, 290, 250),
    };
    state.objects.push(AnnotationObject::new(9, redaction));
    let mut editor = Editor::new(state);
    editor.press((200, 98));
    for x in [230, 260, 290] {
        editor.move_to((x, 98));
    }
    editor.release((290, 98));
    assert_eq!(frame(&editor.state), Rect::new(240, 150, 340, 250));
    editor.ctrl('Z');
    assert_eq!(frame(&editor.state), FRAME);
}

#[test]
fn the_size_readout_lights_up_only_when_the_pointer_enters_or_leaves_it() {
    let mut state = selecting();
    state.hud_rect = Some(Rect::new(100, 40, 240, 70));
    let mut editor = Editor::new(state);
    for (at, redrawn) in [((130, 50), true), ((140, 55), false), ((130, 90), true)] {
        editor.state.scene_dirty = false;
        editor.move_to(at);
        assert_eq!(editor.state.scene_dirty, redrawn, "{at:?}");
    }
}

#[test]
fn a_press_beside_the_region_deselects_first_and_replaces_it_only_by_dragging() {
    let mut editor = Editor::new(selecting());
    let id = editor.state.objects[0].id;
    editor.state.set_selected_id(Some(id));
    editor.press((600, 450));
    assert_eq!(editor.state.selected_id(), None);
    editor.move_to((700, 550));
    editor.release((700, 550));
    assert_eq!(editor.state.committed_selection(), Some(REGION));

    editor.press((600, 450));
    editor.move_to((601, 451));
    editor.release((601, 451));
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(editor.state.object_count(), 1);
    editor.drag((600, 450), (700, 550));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(600, 450, 700, 550))
    );
}

// ---- drawing ------------------------------------------------------------------------

#[test]
fn every_drawing_tool_leaves_its_annotation_as_one_step() {
    let (from, to) = ((120, 120), (300, 250));
    let area = Rect::new(120, 120, 300, 250);
    let (color, thickness) = {
        let state = plain_state();
        (state.active_color, state.active_thickness)
    };
    let points = vec![from, to];
    let (start, end) = (from, to);
    for (tool, expected) in [
        (
            ToolKind::Rectangle,
            AnnotationKind::Rectangle {
                rect: area,
                color,
                thickness,
            },
        ),
        (
            ToolKind::Ellipse,
            AnnotationKind::Ellipse {
                rect: area,
                color,
                thickness,
            },
        ),
        (
            ToolKind::Arrow,
            AnnotationKind::Arrow {
                start,
                end,
                color,
                thickness,
            },
        ),
        (
            ToolKind::Line,
            AnnotationKind::Line {
                start,
                end,
                color,
                thickness,
            },
        ),
        (
            ToolKind::Pen,
            AnnotationKind::Pen {
                points: points.clone(),
                color,
                thickness,
            },
        ),
        (
            ToolKind::Highlight,
            AnnotationKind::Highlight {
                points,
                color,
                thickness,
            },
        ),
        (
            ToolKind::Blur,
            AnnotationKind::Blur {
                rect: area,
                block_size: DEFAULT_BLUR_BLOCK,
            },
        ),
        (ToolKind::Redact, AnnotationKind::Redact { rect: area }),
    ] {
        let mut editor = Editor::new(drawing(tool));
        editor.drag(from, to);
        assert_eq!(editor.state.object_count(), 1, "{tool:?}");
        assert_eq!(editor.state.objects[0].kind, expected, "{tool:?}");
        editor.ctrl('Z');
        assert_eq!(editor.state.object_count(), 0, "{tool:?}");

        // A click draws nothing, and neither does a drag from outside the region.
        editor.press(from);
        editor.move_to((121, 121));
        editor.release((121, 121));
        editor.press((50, 50));
        assert!(!editor.state.has_active_gesture(), "{tool:?}");
        editor.release((300, 250));
        assert_eq!(editor.state.object_count(), 0, "{tool:?}");
    }
}

#[test]
fn shift_draws_a_square_and_a_level_line() {
    let mut editor = Editor::new(drawing(ToolKind::Rectangle));
    editor.shift_drag((120, 120), (220, 180));
    assert_eq!(frame(&editor.state), Rect::new(120, 120, 220, 220));

    let mut editor = Editor::new(drawing(ToolKind::Line));
    editor.shift_drag((120, 120), (320, 130));
    let AnnotationKind::Line { start, end, .. } = editor.state.objects[0].kind else {
        panic!("a line is drawn");
    };
    assert_eq!((start.1, end.1), (120, 120));
}

#[test]
fn steps_count_up_and_stay_inside_the_region() {
    let steps = |state: &OverlayState| -> Vec<((i32, i32), u32)> {
        let step = |object: &AnnotationObject| match object.kind {
            AnnotationKind::Step { pos, number, .. } => Some((pos, number)),
            _ => None,
        };
        state.objects.iter().filter_map(step).collect()
    };
    let mut state = drawing(ToolKind::Step);
    state.add_test_rectangle(FRAME);
    let mut editor = Editor::new(state);
    editor.click((105, 390));
    editor.click((300, 200));
    assert_eq!(
        steps(&editor.state),
        [((114, 385), 1), ((300, 200), 2)],
        "the whole badge fits"
    );
    // In a region smaller than a badge it is centred.
    let mut editor = Editor::new(drawing(ToolKind::Step));
    editor
        .state
        .set_selection_active(Rect::new(100, 100, 120, 124));
    editor.click((108, 115));
    assert_eq!(steps(&editor.state), [((110, 112), 1)]);
}

// ---- objects under the pointer ------------------------------------------------------

#[test]
fn a_grip_of_the_selected_object_resizes_it() {
    let mut editor = Editor::new(selecting());
    let id = editor.state.objects[0].id;
    editor.state.set_selected_id(Some(id));
    // At 96 DPI a grip is centered 4 px outside the stroke.
    let grip = 250 + (editor.state.active_thickness + 1) / 2 + 4;
    editor.drag((grip, grip), (grip + 50, grip + 70));
    assert_eq!(frame(&editor.state), Rect::new(150, 150, 300, 320));
    editor.ctrl('Z');
    assert_eq!(frame(&editor.state), FRAME);
}

#[test]
fn a_click_on_nothing_deselects_and_the_inside_of_a_selected_object_drags_it() {
    let mut editor = Editor::new(selecting());
    let id = editor.state.objects[0].id;
    editor.state.set_selected_id(Some(id));
    editor.drag((200, 200), (220, 210));
    assert_eq!(frame(&editor.state), Rect::new(170, 160, 270, 260));
    assert_eq!(editor.state.selected_id(), Some(id));
    editor.click((400, 350));
    assert_eq!(editor.state.selected_id(), None);
    assert!(!editor.state.has_active_gesture());
}

// ---- text ---------------------------------------------------------------------------

#[test]
fn the_text_tool_opens_a_box_and_a_press_elsewhere_keeps_the_text() {
    let mut editor = Editor::new(drawing(ToolKind::Text));
    editor.click((200, 200));
    assert_eq!(editor.state.text_edit().expect("a box").pos, (200, 200));
    assert!(crate::hotkey::is_overlay_text_editing());
    editor.send(WM_CHAR, 'a' as usize, 0);
    editor.click((400, 350));
    assert_eq!(editor.state.object_count(), 1);
    assert_eq!(editor.state.text_edit().expect("a new box").pos, (400, 350));

    // A press on a finished text opens that one again and selects while dragging.
    editor.press((201, 210));
    assert!(editor.state.text_dragging);
    let edit = editor.state.text_edit().expect("the first box");
    assert_eq!((edit.pos, edit.text.as_str()), ((200, 200), "a"));
    editor.release((201, 210));
    assert!(!editor.state.has_active_gesture());
}

#[test]
fn the_pointer_places_the_caret_and_selects_text() {
    let mut state = selecting();
    state.set_text_edit(Some(text_box("abc")));
    let mut editor = Editor::new(state);
    let right = 200 + crate::drawing::measure_text("abc", 22).0;
    let selection = |editor: &Editor| editor.state.text_edit().expect("a box").selection();
    editor.click((200, 210));
    assert_eq!(editor.state.text_edit().expect("a box").caret, 0);
    assert_eq!(selection(&editor), None);
    editor.mouse_with(WM_LBUTTONDOWN, (right, 210), MK_SHIFT);
    editor.release((right, 210));
    assert_eq!(selection(&editor), Some(0..3), "Shift extends");
    editor.press((right, 210));
    assert_eq!(selection(&editor), None);
    editor.move_to((right, 211));
    assert_eq!(selection(&editor), None, "still at the same character");
    editor.move_to((200, 210));
    assert_eq!(selection(&editor), Some(0..3), "dragging selects");
}

#[test]
fn a_double_click_opens_a_text_and_is_otherwise_a_second_press() {
    let mut state = selecting();
    state.objects = vec![AnnotationObject::new(
        5,
        AnnotationKind::Text {
            pos: (200, 200),
            text: "abc".to_string(),
            color: [0, 0, 0, 255],
            font_size: 22,
            background: false,
        },
    )];
    let mut editor = Editor::new(state);
    editor.click((205, 210));
    editor.mouse(WM_LBUTTONDBLCLK, (205, 210));
    let edit = editor.state.text_edit().expect("the text is open");
    assert_eq!((edit.caret, edit.editing_id), (3, Some(5)));

    // Two quick strokes both draw.
    let mut editor = Editor::new(drawing(ToolKind::Rectangle));
    editor.click((120, 120));
    editor.mouse(WM_LBUTTONDBLCLK, (120, 120));
    assert!(editor.state.has_active_gesture());

    // The second click on a window that the first one selected does not draw in it.
    let mut editor = Editor::new(choosing());
    editor.click((150, 150));
    editor.mouse(WM_LBUTTONDBLCLK, (150, 150));
    assert_eq!(editor.state.committed_selection(), Some(PROGRAM));
    assert!(!editor.state.has_active_gesture());
}

#[test]
fn a_double_click_on_the_toolbar_does_not_open_a_text_below_it() {
    for shown in [true, false] {
        let mut editor = Editor::new(with_toolbar());
        let at = editor.button(ToolbarItem::Thickness);
        editor.state.active_tool = ToolKind::Select;
        editor.state.objects = vec![AnnotationObject::new(
            5,
            AnnotationKind::Text {
                pos: (at.0 - 10, at.1 - 10),
                text: "abc".to_string(),
                color: [0, 0, 0, 255],
                font_size: 22,
                background: false,
            },
        )];
        if !shown {
            editor.state.toolbar = None;
        }
        editor.mouse(WM_LBUTTONDBLCLK, at);
        assert_eq!(
            editor.state.text_edit().is_some(),
            !shown,
            "toolbar {shown}"
        );
    }
}

// ---- the toolbar --------------------------------------------------------------------

#[test]
fn a_button_acts_when_it_is_released_over_itself() {
    let mut editor = Editor::new(with_toolbar());
    let pen = ToolbarItem::Tool(ToolKind::Pen);
    let at = editor.button(pen);
    let pressed = |editor: &Editor| editor.state.toolbar.as_ref().unwrap().pressed_item;
    editor.press(at);
    assert_eq!(pressed(&editor), Some(pen));
    editor.release((300, 250));
    assert_eq!(pressed(&editor), None);
    assert_eq!(editor.state.active_tool, ToolKind::Rectangle);
    editor.click(at);
    assert_eq!(editor.state.active_tool, ToolKind::Pen);
    assert_eq!(editor.state.object_count(), 1, "nothing is drawn below it");
}

#[test]
fn the_toolbar_shows_what_can_be_clicked() {
    let mut editor = Editor::new(with_toolbar());
    let pen = ToolbarItem::Tool(ToolKind::Pen);
    let button = editor.button(pen);
    let bar = editor.state.toolbar.as_ref().unwrap().action_bounds;
    let padding = (bar.left + 1, bar.top + 1);
    editor.state.scene_dirty = false;
    editor.move_to(button);
    assert_eq!(
        editor.state.toolbar.as_ref().unwrap().hovered_item,
        Some(pen)
    );
    assert!(editor.state.scene_dirty);
    assert_eq!(editor.state.cursor_at(button), IDC_HAND);
    assert_eq!(editor.state.cursor_at(padding), IDC_ARROW);
    assert_eq!(editor.state.cursor_at((300, 300)), IDC_CROSS);
    // A press on the padding goes to nothing below it.
    editor.press(padding);
    assert!(!editor.state.has_active_gesture());
    assert_eq!(editor.state.toolbar.as_ref().unwrap().pressed_item, None);
}

/// An editor with the width wheel open and its rectangle selected.
fn with_open_wheel() -> Editor {
    let mut editor = Editor::new(with_toolbar());
    let at = editor.button(ToolbarItem::Thickness);
    editor.click(at);
    assert!(editor.state.thickness_input.is_some());
    let id = editor.state.objects[0].id;
    editor.state.set_selected_id(Some(id));
    editor.state.objects[0].set_thickness(10);
    editor
}

fn width_of_rectangle(editor: &Editor) -> i32 {
    match editor.state.objects[0].kind {
        AnnotationKind::Rectangle { thickness, .. } => thickness,
        _ => panic!("the first object is the rectangle"),
    }
}

#[test]
fn a_click_on_the_width_wheel_picks_a_row_and_closes_it() {
    let mut editor = with_open_wheel();
    let row = editor.button(ToolbarItem::ThicknessOption(12));
    editor.click(row);
    assert_eq!(editor.state.active_thickness, 12);
    assert_eq!(width_of_rectangle(&editor), 12);
    assert_eq!(editor.state.thickness_input, None);
    assert!(!crate::hotkey::is_overlay_text_editing());
    editor.ctrl('Z');
    assert_eq!(width_of_rectangle(&editor), 10, "one step");
}

#[test]
fn dragging_the_width_wheel_scrolls_it_and_leaves_it_open() {
    let mut editor = with_open_wheel();
    let row = editor.button(ToolbarItem::ThicknessOption(10));
    let height = editor.state.toolbar.as_ref().unwrap().wheel_row_height();
    editor.send(WM_CHAR, '7' as usize, 0);
    editor.press(row);
    editor.move_to((row.0, row.1 - 1));
    assert_eq!(editor.state.active_thickness, 10, "still a click");
    editor.move_to((row.0, row.1 - 3 * height));
    assert_eq!(editor.state.active_thickness, 13);
    assert_eq!(editor.state.thickness_input.as_deref(), Some(""));
    editor.release((row.0, row.1 - 3 * height));
    assert_eq!(width_of_rectangle(&editor), 13);
    assert!(editor.state.thickness_input.is_some());
    editor.ctrl('Z');
    assert_eq!(width_of_rectangle(&editor), 10, "one step for the drag");
}

#[test]
fn a_press_beside_the_open_width_wheel_closes_it() {
    let mut editor = with_open_wheel();
    editor.state.toolbar = None;
    editor.click((400, 350));
    assert_eq!(editor.state.thickness_input, None);
    assert!(!crate::hotkey::is_overlay_text_editing());
}

#[test]
fn an_open_width_wheel_leaves_the_screen_when_it_closes() {
    // A button that opens a window or a menu, which draws nothing in the editor itself.
    for action in [ToolbarAction::AllCommands, ToolbarAction::Settings] {
        let mut editor = with_open_wheel();
        let window = editor.window.0;
        editor.state.scene_dirty = false;
        let item = ToolbarItem::Action(action);
        editor.state.activate_toolbar_item(window, item, (0, 0));
        assert_eq!(editor.state.thickness_input, None);
        assert!(editor.state.scene_dirty, "{action:?}");
    }

    // A press outside the region with a drawing tool, which does nothing else.
    let mut editor = with_open_wheel();
    editor.state.toolbar = None;
    editor.state.set_selected_id(None);
    editor.state.select_tool(ToolKind::Pen);
    editor.state.scene_dirty = false;
    let region = editor.state.committed_selection().unwrap();
    editor.press((region.right + 60, region.bottom + 60));
    assert_eq!(editor.state.thickness_input, None);
    assert!(editor.state.scene_dirty);
}

#[test]
fn the_mouse_wheel_changes_the_width_over_its_button_only() {
    let mut editor = with_open_wheel();
    let button = editor.button(ToolbarItem::Thickness);
    editor.send(WM_CHAR, '7' as usize, 0);
    editor.wheel(button, 60);
    assert_eq!(editor.state.active_thickness, 10, "half a notch");
    editor.wheel(button, 60);
    assert_eq!(editor.state.active_thickness, 9);
    assert_eq!(editor.state.thickness_input.as_deref(), Some(""));
    editor.wheel(button, -240);
    assert_eq!(editor.state.active_thickness, 11);
    editor.wheel(button, 60);
    // Turned elsewhere, the wheel does nothing and the half notch is forgotten.
    editor.wheel((120, 120), 120);
    editor.wheel(button, 60);
    assert_eq!(editor.state.active_thickness, 11);
}

#[test]
fn the_colour_picker_takes_a_press_outside_the_region_too() {
    let mut state = drawing(ToolKind::Rectangle);
    state.select_tool(ToolKind::ColorPicker);
    let mut editor = Editor::new(state);
    editor.click((700, 500));
    assert_eq!(clipboard_text().as_deref(), Some("#000000"));
    assert_eq!(editor.state.active_tool, ToolKind::Rectangle);
    assert_eq!(editor.state.committed_selection(), Some(REGION));
}

#[test]
fn the_right_button_leaves_one_thing_after_the_other() {
    let mut state = selecting();
    state.set_text_edit(Some(text_box("abc")));
    let mut editor = Editor::new(state);
    editor.mouse(WM_RBUTTONUP, (300, 300));
    assert!(editor.state.text_edit().is_none());
    assert_eq!(editor.state.mode(), OverlayMode::SelectionActive);
    editor.mouse(WM_RBUTTONUP, (300, 300));
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);
    assert!(editor.window.exists());
    editor.mouse(WM_RBUTTONUP, (300, 300));
    assert!(!editor.window.exists());
}

// ---- the last pixel -----------------------------------------------------------------

#[test]
fn a_region_dragged_into_the_corner_of_the_screen_includes_the_last_pixels() {
    for (from, to) in [((100, 100), (799, 599)), ((799, 599), (100, 100))] {
        let mut editor = Editor::new(plain_state());
        editor.press(from);
        editor.move_to(to);
        let whole = Some(Rect::new(100, 100, 800, 600));
        assert_eq!(editor.state.committed_selection(), whole, "while dragging");
        editor.release(to);
        assert_eq!(editor.state.committed_selection(), whole);
        assert_eq!(editor.state.mode(), OverlayMode::SelectionActive);
    }
}

#[test]
fn a_region_is_resized_to_the_last_pixels() {
    let mut editor = Editor::new(plain_state());
    editor.state.set_selection_active(REGION);
    // The grip sits two pixels outside the corner.
    editor.drag((502, 402), (799, 599));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(100, 100, 800, 600))
    );
}

#[test]
fn a_redaction_drawn_to_or_from_the_edge_covers_the_last_pixels() {
    let mut state = plain_state();
    state.set_selection_active(Rect::new(0, 0, 800, 600));
    state.active_tool = ToolKind::Redact;
    let mut editor = Editor::new(state);
    editor.drag((700, 500), (799, 599));
    assert_eq!(frame(&editor.state), Rect::new(700, 500, 800, 600));

    let mut state = plain_state();
    state.set_selection_active(REGION);
    state.active_tool = ToolKind::Redact;
    let mut editor = Editor::new(state);
    editor.drag((499, 150), (300, 220));
    assert_eq!(frame(&editor.state), Rect::new(300, 150, 500, 220));
}

// ---- objects ------------------------------------------------------------------------

#[test]
fn a_click_selects_an_object_without_moving_it() {
    let mut editor = Editor::new(selecting());
    let id = editor.state.objects[0].id;
    editor.press((150, 200));
    editor.move_to((152, 201));
    editor.release((152, 201));
    assert_eq!(editor.state.selected_id(), Some(id));
    assert_eq!(frame(&editor.state), FRAME);
    // The only step is the one that added the object.
    editor.ctrl('Z');
    assert_eq!(editor.state.object_count(), 0);

    let mut editor = Editor::new(selecting());
    editor.drag((150, 200), (170, 190));
    assert_eq!(frame(&editor.state), Rect::new(170, 140, 270, 240));
    editor.ctrl('Z');
    assert_eq!(frame(&editor.state), FRAME);
}

// ---- a new region -------------------------------------------------------------------

#[test]
fn an_accidental_new_region_is_undone_after_its_release() {
    let mut editor = Editor::new(selecting());
    editor.drag((600, 450), (700, 550));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(600, 450, 700, 550))
    );
    assert_eq!(editor.state.object_count(), 0);
    editor.ctrl('Z');
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
}

// ---- keys and the mouse together ----------------------------------------------------

#[test]
fn undo_pressed_during_a_second_move_of_the_region_shifts_nothing() {
    let mut state = selecting();
    let redaction = AnnotationKind::Redact {
        rect: Rect::new(300, 300, 360, 320),
    };
    state
        .objects
        .push(AnnotationObject::new(9, redaction.clone()));
    // The size readout is the handle that moves the region.
    state.hud_rect = Some(Rect::new(100, 40, 240, 70));
    let mut editor = Editor::new(state);
    editor.drag((130, 50), (140, 50));
    editor.press((130, 50));
    editor.move_to((160, 50));
    editor.ctrl('Z');
    editor.release((160, 50));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(140, 100, 540, 400))
    );
    assert_eq!(frame(&editor.state), Rect::new(190, 150, 290, 250));
    editor.ctrl('Z');
    editor.ctrl('Z');
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
    assert_eq!(editor.state.objects[1].kind, redaction);
}

// ---- a mouse taken away -------------------------------------------------------------

#[test]
fn losing_the_mouse_puts_a_dragged_object_back() {
    let mut editor = Editor::new(selecting());
    editor.press((150, 200));
    editor.move_to((200, 230));
    assert_eq!(frame(&editor.state), Rect::new(200, 180, 300, 280));
    editor.lose_mouse();
    assert!(!editor.state.has_active_gesture());
    assert_eq!(frame(&editor.state), FRAME);
    assert!(editor.state.scene_dirty);
    // The pointer comes back without a button held.
    editor.move_to((300, 300));
    assert_eq!(frame(&editor.state), FRAME);
    editor.ctrl('Z');
    assert_eq!(editor.state.object_count(), 0, "the drag left no step");
}

#[test]
fn losing_the_mouse_drops_a_region_being_dragged() {
    let mut editor = Editor::new(plain_state());
    editor.press((100, 100));
    editor.move_to((300, 300));
    editor.lose_mouse();
    assert_eq!(editor.state.mode(), OverlayMode::Hovering);
    assert_eq!(editor.state.committed_selection(), None);
    assert!(!editor.state.can_undo());

    // A new region gives way to the session it was about to replace.
    let mut editor = Editor::new(selecting());
    editor.press((600, 450));
    editor.move_to((700, 550));
    assert_eq!(editor.state.object_count(), 0);
    editor.lose_mouse();
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
}

#[test]
fn losing_the_mouse_ends_selecting_text() {
    let mut state = selecting();
    state.set_text_edit(Some(TextEditState::new(
        (200, 200),
        "abc".to_string(),
        [0, 0, 0, 255],
        22,
        None,
    )));
    let mut editor = Editor::new(state);
    editor.press((205, 208));
    assert!(editor.state.text_dragging);
    editor.lose_mouse();
    assert!(!editor.state.has_active_gesture());
    assert!(editor.state.text_edit().is_some(), "the text stays open");
}

#[test]
fn releasing_the_mouse_is_not_taken_for_losing_it() {
    // Letting go sends the same message before the release is handled.
    let mut editor = Editor::new(selecting());
    editor.drag((150, 200), (200, 230));
    assert_eq!(frame(&editor.state), Rect::new(200, 180, 300, 280));
    // Without a press the message means nothing, and the picker stays on.
    editor.state.select_tool(ToolKind::ColorPicker);
    editor.lose_mouse();
    assert_eq!(editor.state.active_tool, ToolKind::ColorPicker);
    editor.state.select_tool(ToolKind::Select);

    // Taking the mouse again for the same window does not end the gesture either.
    editor.press((200, 230));
    editor.move_to((210, 230));
    let own_window = editor.window.0.0 as isize;
    editor.send(WM_CAPTURECHANGED, 0, own_window);
    assert!(editor.state.has_active_gesture());
    editor.release((210, 230));
    assert_eq!(frame(&editor.state), Rect::new(210, 180, 310, 280));
}

// ---- painting -----------------------------------------------------------------------

#[test]
fn a_paint_draws_what_changed_and_leaves_nothing_to_show() {
    let mut state = with_toolbar();
    state.composite_scene();
    state.unshown = Rect::default();
    let mut editor = Editor::new(state);
    editor.state.active_tool = ToolKind::Select;
    editor.press((150, 200));
    editor.move_to((200, 230));
    assert!(editor.state.scene_dirty);
    editor.send(WM_PAINT, 0, 0);
    assert!(!editor.state.scene_dirty);
    assert!(editor.state.unshown.is_empty());
    let moved = count_color(&editor.state, Rect::new(194, 180, 206, 270), RED);
    assert!(
        moved > 100,
        "the frame is where the pointer took it: {moved}"
    );
}

// ---- exports asked of the window ----------------------------------------------------

#[test]
fn the_window_neither_saves_nor_pins_while_a_redaction_is_running() {
    let mut state = selecting();
    let outcome = Arc::default();
    // The worker's share: the job runs for as long as this exists.
    let _worker = Arc::clone(&outcome);
    state.recognition.job = Some(RecognitionJob {
        id: 1,
        intent: Intent::RedactSensitive,
        area: REGION,
        outcome,
    });
    let mut editor = Editor::new(state);
    let refused =
        crate::i18n::t("Not exported: the redaction is still running. Try again when it finishes.");
    for message in [WM_EDITOR_SAVE_AS, WM_EDITOR_PIN] {
        editor.state.notice = None;
        editor.send(message, 0, 0);
        assert_eq!(editor.state.notice.as_deref(), Some(refused));
        assert!(!editor.state.committed_result);
        assert!(!editor.window.has(WM_CLOSE));
    }
}

// ---- dialogs, other windows and displays --------------------------------------------

#[test]
fn a_dialog_on_top_keeps_input_and_queued_requests_from_the_editor() {
    let mut editor = Editor::new(selecting());
    {
        let _dialog = crate::hotkey::OverlayInputSuspension::new();
        editor.drag((600, 450), (700, 550));
        editor.ctrl('Z');
        for request in [WM_EDITOR_PIN, WM_EDITOR_SAVE_AS, WM_EDITOR_MENU] {
            editor.send(request, 0, 0);
        }
        assert_eq!(editor.state.committed_selection(), Some(REGION));
        assert_eq!(editor.state.object_count(), 1);
        assert!(!editor.state.committed_result);
        assert!(!editor.window.has(WM_CLOSE));
        assert!(is_kept_from_editor(WM_EDITOR_UPLOAD_OPTIONS));
        // What an upload waits for and a failed save go through.
        assert!(!is_kept_from_editor(WM_EDITOR_CLOUD_SETUP));
        assert!(!is_kept_from_editor(WM_EDITOR_ERROR));
    }
    editor.ctrl('Z');
    assert_eq!(editor.state.object_count(), 0);
}

#[test]
fn the_caret_hears_of_a_deactivation_after_the_handler_that_caused_it() {
    use windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE;
    let mut state = selecting();
    state.set_text_edit(Some(text_box("abc")));
    let mut editor = Editor::new(state);
    let caret = |editor: &Editor| editor.state.text_edit().expect("a box").caret_visible;
    editor.send(WM_ACTIVATE, 0, 0);
    assert!(caret(&editor), "only queued");
    let told = editor.window.take(WM_EDITOR_ACTIVATED).expect("a request");
    editor.send(told.message, told.wParam.0, told.lParam.0);
    assert!(!caret(&editor));
}

#[test]
fn after_a_display_went_away_the_window_goes_where_the_region_is_seen() {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let monitor = |left: i32| crate::capture::Monitor {
        bounds: Rect::new(left, 0, left + 1920, 1080),
        primary: left == 0,
    };
    // Left and right edge of the window once it is where it was asked to go.
    let settled = |editor: &mut Editor| {
        while editor.window.take(WM_EDITOR_PLACE).is_some() {
            editor.send(WM_EDITOR_PLACE, 0, 0);
        }
        let mut area = WIN_RECT::default();
        unsafe { GetWindowRect(editor.window.0, &mut area) }.expect("the window is open");
        (area.left, area.right)
    };
    let mut capture = CaptureBuffer::dummy(3840, 1080);
    capture.monitors = vec![monitor(0), monitor(1920)];
    let mut state = OverlayState::create_test_state(Rc::new(capture));
    state.active_tool = ToolKind::Select;
    let region = Rect::new(2000, 100, 2400, 500);
    state.set_selection_active(region);
    state.place_window(&[monitor(0)]);
    let mut editor = Editor::new(state);
    let window = editor.window.0;

    // Without the region the window shows the screenshot from its beginning again.
    editor.state.step_back(window);
    assert_eq!(editor.state.committed_selection(), None);
    assert_eq!(settled(&mut editor), (0, 3840));
    editor.ctrl('Z');
    assert_eq!(editor.state.committed_selection(), Some(region));
    assert_eq!(settled(&mut editor), (-480, 3360));

    // The region is back before the window has gone anywhere.
    editor.state.step_back(window);
    editor.ctrl('Z');
    assert_eq!(settled(&mut editor), (-480, 3360));

    // A new region is drawn where it is seen, so the window neither moves under the pointer nor
    // afterwards.
    editor.press((700, 100));
    editor.move_to((1000, 400));
    assert_eq!(settled(&mut editor), (-480, 3360));
    editor.release((1000, 400));
    assert_eq!(
        editor.state.committed_selection(),
        Some(Rect::new(700, 100, 1000, 400))
    );
    assert_eq!(settled(&mut editor), (-480, 3360));
}

#[test]
fn a_display_change_leaves_the_editor_where_it_was_captured() {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, WM_DISPLAYCHANGE};
    let mut editor = Editor::new(selecting());
    editor.send(WM_DISPLAYCHANGE, 32, 0);
    assert!(editor.window.take(WM_EDITOR_DISPLAYS).is_some());
    editor.send(WM_EDITOR_DISPLAYS, 0, 0);
    let mut placed = WIN_RECT::default();
    unsafe { GetWindowRect(editor.window.0, &mut placed) }.expect("the window is open");
    assert_eq!(
        (placed.left, placed.top, placed.right, placed.bottom),
        (0, 0, 800, 600)
    );
    assert_eq!(editor.state.committed_selection(), Some(REGION));
    assert_eq!(frame(&editor.state), FRAME);
    assert!(editor.state.scene_dirty);
    let notice = crate::i18n::t("The displays changed. The screenshot stays as it was taken.");
    assert_eq!(editor.state.notice.as_deref(), Some(notice));
}
