//! The mouse handling of the window procedure, driven by real messages on a hidden window:
//! dragging regions, shapes and objects, a mouse taken away in the middle of a press, and the
//! exports the window is asked for while a redaction is running.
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
        let packed = (at.0 as u16 as u32) | ((at.1 as u16 as u32) << 16);
        self.send(message, 0, packed as i32 as isize);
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
const REGION: Rect = Rect::new(100, 100, 500, 400);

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
