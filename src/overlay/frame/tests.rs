//! Partly drawn frames, compared byte for byte with the same frames drawn as a whole.
use super::super::test_support::{TestWindow, backbuffer_state, count_color, pixel};
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::MOD_SHIFT;

const WIDTH: i32 = 800;
const HEIGHT: i32 = 700;
/// The toolbar has a place that covers nothing of it in every scale.
const REGION: Rect = Rect::new(220, 80, 560, 330);
const RED: [u8; 4] = [49, 49, 224, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// An editor over a capture in which no pixel resembles the ones around it, so that anything
/// left over or blended twice shows.
fn editor() -> OverlayState {
    let mut state = backbuffer_state(WIDTH, HEIGHT);
    let mut pixels = vec![255u8; (WIDTH * HEIGHT * 4) as usize];
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index as i32 % WIDTH, index as i32 / WIDTH);
        pixel[0] = (x * 37 + y * 11) as u8;
        pixel[1] = (x * 5 + y * 83) as u8;
        pixel[2] = ((x * 3) ^ (y * 29)) as u8;
    }
    let mut capture = CaptureBuffer::from_original(WIDTH, HEIGHT, pixels);
    for (index, value) in capture.dimmed.iter_mut().enumerate() {
        *value = if index % 4 == 3 {
            255
        } else {
            capture.original[index] / 2
        };
    }
    state.capture = Rc::new(capture);
    state
}

/// An editor with a finished region.
fn session() -> OverlayState {
    let mut state = editor();
    state.set_selection_active(REGION);
    state
}

fn pixels(state: &OverlayState) -> Vec<u8> {
    unsafe {
        let _ = GdiFlush();
        std::slice::from_raw_parts(state.bits_ptr, (WIDTH * HEIGHT * 4) as usize).to_vec()
    }
}

/// The smallest area that holds every pixel in which two frames differ.
fn differing(a: &[u8], b: &[u8]) -> Rect {
    let stride = WIDTH as usize * 4;
    let rows = a.chunks_exact(stride).zip(b.chunks_exact(stride));
    let mut area = Rect::default();
    for (y, (a, b)) in rows.enumerate().filter(|(_, (a, b))| a != b) {
        let differs = |x: &usize| a[*x] != b[*x];
        let first = (0..stride).find(differs).unwrap_or(0) as i32 / 4;
        let last = (0..stride).rev().find(differs).unwrap_or(0) as i32 / 4;
        area = area.union(&Rect::new(first, y as i32, last + 1, y as i32 + 1));
    }
    area
}

/// Two editors that get the same input. The first draws what has changed, the second always
/// everything.
struct Twins {
    window: TestWindow,
    partial: OverlayState,
    whole: OverlayState,
}

impl Twins {
    fn new(state: impl Fn() -> OverlayState) -> Self {
        let mut twins = Self {
            window: TestWindow::new(),
            partial: state(),
            whole: state(),
        };
        let first = twins.edit("the first frame", |_, _| {});
        assert_eq!(first, Rect::new(0, 0, WIDTH, HEIGHT));
        twins
    }

    /// Runs `edit` on both, compares their next frames and returns the area that the first one
    /// drew again.
    fn edit(&mut self, name: &str, edit: impl Fn(&mut OverlayState, HWND)) -> Rect {
        let before = pixels(&self.partial);
        edit(&mut self.partial, self.window.0);
        edit(&mut self.whole, self.window.0);
        let exported = self.partial.painted.is_none();
        self.partial.unshown = Rect::default();
        self.partial.composite_scene();
        self.whole.painted = None;
        self.whole.composite_scene();
        let after = pixels(&self.partial);
        let wrong = differing(&after, &pixels(&self.whole));
        assert!(wrong.is_empty(), "{name}: stale pixels in {wrong:?}");
        let drawn = self.partial.unshown;
        let changed = differing(&before, &after);
        assert!(
            exported || changed.is_empty() || drawn.union(&changed) == drawn,
            "{name}: the window is not told about {changed:?}, only about {drawn:?}"
        );
        drawn
    }

    fn key(&mut self, vk: usize, mods: u32) -> Rect {
        self.edit(&format!("key {vk:#x} with {mods}"), |state, hwnd| {
            state.handle_key_down(hwnd, vk, mods as isize);
        })
    }

    fn press(&mut self, at: (i32, i32)) -> Rect {
        // It would run a command, and some reach beyond the editor.
        assert!(!self.on_toolbar(at), "{at:?} is on the toolbar");
        self.edit(&format!("press at {at:?}"), |state, hwnd| {
            state.mouse_move(hwnd, at, false);
            state.mouse_down(hwnd, at, false);
        })
    }

    fn move_to(&mut self, at: (i32, i32)) -> Rect {
        self.edit(&format!("pointer at {at:?}"), |state, hwnd| {
            state.mouse_move(hwnd, at, false);
        })
    }

    fn release(&mut self, at: (i32, i32)) -> Rect {
        self.edit(&format!("release at {at:?}"), |state, hwnd| {
            state.mouse_up(hwnd, at, false);
        })
    }

    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.press(from);
        self.move_to(((from.0 + 2 * to.0) / 3, (2 * from.1 + to.1) / 3));
        self.move_to(to);
        self.release(to);
    }

    fn tool(&mut self, tool: ToolKind) -> Rect {
        self.edit(&format!("{tool:?}"), |state, hwnd| {
            state.select_tool(tool);
            state.redraw(hwnd);
        })
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.edit(&format!("typing {ch:?}"), |state, hwnd| {
                state.handle_char(hwnd, ch as u32);
            });
        }
    }

    fn on_toolbar(&self, at: (i32, i32)) -> bool {
        let toolbar = self.partial.toolbar.as_ref();
        toolbar.is_some_and(|toolbar| toolbar.contains_point(at))
    }
}

const TAB: usize = 9;
const ESCAPE: usize = 27;
const DELETE: usize = 46;
const LEFT: usize = 37;
const RIGHT: usize = 39;
const DOWN: usize = 40;
const CTRL: u32 = MOD_CONTROL.0;
const SHIFT: u32 = MOD_SHIFT.0;

// ---- partial frames -----------------------------------------------------------------

#[test]
fn choosing_a_region_leaves_nothing_behind() {
    let mut twins = Twins::new(editor);
    for at in [(50, 60), (57, 60), (760, 540), (5, 550), (320, 240)] {
        let drawn = twins.move_to(at);
        assert!(!drawn.is_empty(), "the magnifier follows to {at:?}");
    }
    twins.edit("a window to snap to", |state, _| {
        state.hover_snap_rect = Some(Rect::new(40, 50, 380, 300));
    });
    twins.edit("another window", |state, _| {
        state.hover_snap_rect = Some(Rect::new(200, 10, WIDTH, HEIGHT));
    });
    twins.edit("no window", |state, _| state.hover_snap_rect = None);
    twins.press((560, 330));
    for at in [(400, 200), (90, 60), (700, 400), (220, 80)] {
        twins.move_to(at);
    }
    twins.release((220, 80));
    assert_eq!(twins.partial.committed_selection, Some(REGION));
    twins.move_to((350, 200));
    // The grip in the corner, the one on the left edge and the border.
    twins.drag((562, 332), (520, 290));
    twins.drag((218, 184), (270, 190));
    twins.tool(ToolKind::Select);
    twins.drag((320, 78), (350, 120));
    assert_eq!(
        twins.partial.committed_selection,
        Some(Rect::new(302, 122, 548, 330))
    );
}

#[test]
fn drawing_moving_and_restyling_leaves_nothing_behind() {
    let mut twins = Twins::new(session);
    let strokes = [
        (ToolKind::Rectangle, (240, 100), (380, 220)),
        (ToolKind::Blur, (270, 120), (420, 260)),
        (ToolKind::Ellipse, (320, 150), (520, 300)),
        (ToolKind::Arrow, (500, 100), (250, 310)),
        (ToolKind::Redact, (350, 180), (450, 240)),
        (ToolKind::Line, (245, 110), (530, 320)),
        (ToolKind::Highlight, (245, 200), (530, 215)),
        (ToolKind::Pen, (420, 90), (300, 320)),
        (ToolKind::Step, (360, 200), (360, 200)),
        (ToolKind::Blur, (330, 170), (410, 230)),
    ];
    for (tool, from, to) in strokes {
        twins.tool(tool);
        twins.drag(from, to);
    }
    assert_eq!(twins.partial.object_count(), strokes.len());

    for index in 0..strokes.len() {
        twins.key(TAB, 0);
        twins.key(RIGHT, 0);
        twins.key(DOWN, SHIFT);
        twins.edit("a color", |state, _| {
            state.change_color([200, 180, 20, 255])
        });
        twins.edit("a width", |state, _| {
            state.change_thickness(3 + 6 * index as i32, true);
        });
    }
    twins.key(TAB, SHIFT);
    twins.key(DELETE, 0);
    twins.drag((370, 200), (420, 240));
    twins.drag((420, 240), (210, 60));
    for _ in 0..12 {
        twins.key('Z' as usize, CTRL);
    }
    for _ in 0..6 {
        twins.key('Y' as usize, CTRL);
    }
    // Moving and resizing the region cuts the annotations off elsewhere.
    twins.tool(ToolKind::Select);
    twins.drag((320, 78), (380, 100));
    twins.drag((622, 354), (470, 250));
    twins.edit("an export", |state, _| state.composite_export());
    twins.key('Z' as usize, CTRL);
}

#[test]
fn typing_leaves_nothing_behind() {
    let mut twins = Twins::new(session);
    twins.tool(ToolKind::Redact);
    twins.drag((300, 130), (380, 160));
    twins.tool(ToolKind::Text);
    twins.press((280, 120));
    twins.release((280, 120));
    twins.type_text("Wäffle jgy|");
    twins.key(13, SHIFT);
    // A letter with marks above it, and a word too long for the region.
    twins.type_text("a\u{301}\u{302}\u{303}\u{304} WWWWWWWWWWWWWWWW");
    twins.edit("the caret blinks", |state, _| {
        let edit = state.text_edit.as_mut().expect("a text box");
        edit.caret_visible = !edit.caret_visible;
    });
    for _ in 0..4 {
        twins.key(LEFT, SHIFT);
    }
    twins.key(LEFT, CTRL | SHIFT);
    twins.key('B' as usize, CTRL);
    twins.key(DELETE, 0);
    twins.key('Z' as usize, CTRL);
    twins.edit("the text ends", |state, hwnd| state.commit_text(hwnd));
    assert!(twins.partial.text_edit.is_none());
    twins.tool(ToolKind::Text);
    twins.edit("the text opens again", |state, hwnd| {
        assert!(state.begin_text_reedit(hwnd, (285, 125), true));
    });
    twins.type_text("x");
    twins.edit("the edit is given up", |state, hwnd| state.step_back(hwnd));
    twins.key('Z' as usize, CTRL);
}

#[test]
fn the_toolbar_notices_and_the_magnifier_leave_nothing_behind() {
    let mut twins = Twins::new(session);
    twins.tool(ToolKind::Rectangle);
    twins.drag((240, 100), (420, 250));
    let open_wheel = |state: &mut OverlayState, hwnd| {
        state.activate_toolbar_item(hwnd, ToolbarItem::Thickness, (0, 0));
    };
    let expand = |state: &mut OverlayState, hwnd| {
        state.activate_toolbar_item(hwnd, ToolbarItem::MoreTools, (0, 0));
    };
    twins.edit("more tools", expand);
    twins.edit("the wheel", open_wheel);
    let toolbar = twins.partial.toolbar.clone().expect("a toolbar");
    for button in &toolbar.buttons {
        let rect = button.rect;
        twins.move_to(((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2));
    }
    twins.type_text("12");
    twins.edit("the wheel closes", open_wheel);
    for text in [
        "Copied",
        "A much longer notice about something else",
        "Short",
    ] {
        twins.edit(text, |state, hwnd| state.show_notice(hwnd, text.to_owned()));
    }
    twins.edit("the notice goes", |state, hwnd| state.clear_notice(hwnd));
    twins.edit("fewer tools", expand);
    twins.tool(ToolKind::ColorPicker);
    for at in [(320, 200), (327, 203), (125, 5), (759, 479), (520, 90)] {
        twins.move_to(at);
    }
    // As Settings, opened from the editor, changes it. Off is the usual zoom for the picker.
    for zoom in [4, 12, 0] {
        let drawn = twins.edit(&format!("zoom {zoom}"), |state, _| {
            state.settings.magnifier_zoom = zoom;
        });
        assert!(!drawn.is_empty(), "the magnifier changes to {zoom}");
    }
    twins.edit("the picker ends", |state, hwnd| state.step_back(hwnd));
    twins.edit("the session ends", |state, hwnd| {
        state.discard_session();
        state.redraw(hwnd);
    });
    twins.key('Z' as usize, CTRL);
}

/// A repeatable sequence of numbers.
struct Random(u32);

impl Random {
    fn below(&mut self, limit: i32) -> i32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) % limit as u32) as i32
    }

    fn point(&mut self) -> (i32, i32) {
        (self.below(WIDTH), self.below(HEIGHT))
    }

    fn point_in(&mut self, area: Rect) -> (i32, i32) {
        (
            area.left + self.below(area.width()),
            area.top + self.below(area.height()),
        )
    }
}

#[test]
fn a_long_random_session_never_shows_a_stale_pixel() {
    const TOOLS: [ToolKind; 10] = [
        ToolKind::Select,
        ToolKind::Rectangle,
        ToolKind::Arrow,
        ToolKind::Ellipse,
        ToolKind::Line,
        ToolKind::Pen,
        ToolKind::Highlight,
        ToolKind::Step,
        ToolKind::Blur,
        ToolKind::Redact,
    ];
    let mut twins = Twins::new(session);
    let mut random = Random(20_260_401);
    for round in 0..90 {
        let region = twins.partial.committed_selection.expect("a region");
        match random.below(12) {
            0..=4 => {
                twins.tool(TOOLS[random.below(TOOLS.len() as i32) as usize]);
                // A press on a button would run its command.
                let from = random.point_in(region);
                if !twins.on_toolbar(from) {
                    twins.press(from);
                    for _ in 0..2 {
                        let to = random.point();
                        twins.move_to(to);
                    }
                    let to = random.point();
                    twins.release(to);
                }
            }
            5 | 6 => {
                twins.key(TAB, 0);
            }
            7 => {
                let key = [LEFT, RIGHT, DOWN, DELETE][random.below(4) as usize];
                twins.key(key, SHIFT);
            }
            8 => {
                let (color, width) = (random.below(256) as u8, 1 + random.below(40));
                twins.edit("a new style", |state, _| {
                    state.change_color([color, 255 - color, 90, 255]);
                    state.change_thickness(width, true);
                });
            }
            9 => {
                let key = if random.below(3) == 0 { 'Y' } else { 'Z' };
                // Without a step to undo, the region would be replaced.
                if twins.partial.history.can_undo() {
                    twins.key(key as usize, CTRL);
                }
            }
            10 => {
                let resized = Rect::new(
                    20 + random.below(200),
                    20 + random.below(150),
                    300 + random.below(320),
                    220 + random.below(240),
                );
                twins.edit("another region", |state, _| {
                    state.committed_selection = Some(resized);
                });
            }
            _ => {
                let text = format!("notice {round}");
                twins.edit(&text, |state, hwnd| state.show_notice(hwnd, text.clone()));
            }
        }
    }
    assert!(
        twins.partial.object_count() > 5,
        "the session drew something"
    );
}

// ---- how much is drawn --------------------------------------------------------------

#[test]
fn small_changes_draw_a_small_area() {
    // Wide enough for a frame that is away from the toolbar, whose area is the box around the
    // rail and the bar, and from the readout: they would be drawn again with it.
    let mut twins = Twins::new(|| {
        let mut state = editor();
        state.set_selection_active(Rect::new(60, 80, 560, 330));
        state
    });
    twins.tool(ToolKind::Rectangle);
    twins.drag((72, 110), (102, 150));
    twins.drag((420, 250), (480, 300));
    assert!(twins.edit("nothing", |_, _| {}).is_empty());

    let toolbar = twins.partial.toolbar.clone().expect("a toolbar");
    let button = toolbar.buttons[0].rect;
    let drawn = twins.move_to((button.left + 4, button.top + 4));
    let hovered = twins.partial.toolbar.as_ref().expect("a toolbar");
    assert!(hovered.hovered_item.is_some());
    // The shadow of the toolbar can reach the readout, which is then drawn again too.
    let readout = twins.partial.hud_rect.expect("a readout");
    let area = hovered
        .painted_area()
        .union(&crate::drawing::elevation_extent(
            readout,
            twins.partial.dpi,
        ));
    assert_eq!(drawn.union(&area), area, "only the chrome: {drawn:?}");

    twins.move_to((370, 200));
    twins.key(TAB, 0);
    let near = Rect::new(72, 110, 102, 150).inflate(24, 24);
    let drawn = twins.key(RIGHT, 0);
    assert_eq!(drawn.union(&near), near, "only the frame: {drawn:?}");
}

#[test]
fn annotations_are_kept_ready_however_large_the_capture_is() {
    // More than 32 MB of pixels, as a pair of 4K monitors has.
    let mut state = backbuffer_state(8192, 1088);
    state.set_selection_active(Rect::new(1000, 200, 7000, 900));
    state.composite_scene();
    assert!(state.base_cache.is_empty(), "nothing to keep yet");
    state.add_test_rectangle(Rect::new(1200, 300, 1300, 400));
    state.composite_scene();
    assert_eq!(state.base_cache.len(), 8192 * 1088 * 4);
    // The next frames take them from there: this color comes from nowhere else.
    let kept = (1200, 350);
    let offset = (350 * 8192 + 1200) * 4;
    state.base_cache[offset..offset + 4].copy_from_slice(&[1, 2, 3, 255]);
    state.text_edit = Some(TextEditState::new(
        (1190, 340),
        "over it".to_owned(),
        RED,
        22,
        None,
    ));
    state.text_edit.as_mut().expect("a text box").caret_visible = false;
    state.composite_scene();
    state.text_edit = None;
    state.composite_scene();
    assert_eq!(pixel(&state, kept.0, kept.1), [1, 2, 3, 255]);
}

#[test]
fn everything_an_annotation_draws_lies_in_its_area() {
    let whole = Rect::new(0, 0, WIDTH, HEIGHT);
    let points = vec![(200, 200), (260, 310), (330, 180), (331, 181)];
    let mut kinds = vec![
        AnnotationKind::Blur {
            rect: Rect::new(200, 150, 300, 260),
            block_size: 12,
        },
        AnnotationKind::Redact {
            rect: Rect::new(200, 150, 300, 260),
        },
        AnnotationKind::Step {
            pos: (250, 200),
            number: 1234,
            color: RED,
            radius: 14,
        },
    ];
    for thickness in [1, 2, 5, 24, 64] {
        let rect = Rect::new(200, 180, 330, 300);
        let (start, end, color) = ((210, 300), (330, 190), RED);
        kinds.extend([
            AnnotationKind::Rectangle {
                rect,
                color,
                thickness,
            },
            AnnotationKind::Ellipse {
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
                points: points.clone(),
                color,
                thickness,
            },
        ]);
    }
    for text in [
        "jÄgy|",
        "f\nWj",
        "\u{e01}\u{e33}\u{e35}\u{e49}",
        "a\u{301}\u{302}\u{303}",
    ] {
        for (font_size, background) in [(12, false), (22, true), (60, false)] {
            kinds.push(AnnotationKind::Text {
                pos: (200, 200),
                text: text.to_owned(),
                color: RED,
                font_size,
                background,
            });
        }
    }
    for kind in kinds {
        let state = editor();
        // SAFETY: each slice of the buffer is gone after its call.
        state.restore_capture(unsafe { state.back_buffer() }, whole, whole);
        let before = pixels(&state);
        let object = AnnotationObject::new(1, kind);
        state.draw_object(unsafe { state.back_buffer() }, &object, whole);
        let drawn = differing(&before, &pixels(&state));
        assert!(!drawn.is_empty(), "{object:?}");
        let area = object_area(&object, whole);
        assert_eq!(drawn.union(&area), area, "{object:?} draws in {drawn:?}");
    }
}

#[test]
fn text_with_marks_may_draw_anywhere_in_the_region() {
    let text = |text: &str| {
        AnnotationObject::new(
            1,
            AnnotationKind::Text {
                pos: (200, 200),
                text: text.to_owned(),
                color: RED,
                font_size: 22,
                background: false,
            },
        )
    };
    // One mark of every block that has some.
    for marked in [
        "a\u{301}",
        "a\u{1ab0}",
        "a\u{1dc4}",
        "a\u{20d7}",
        "a\u{fe20}",
    ] {
        assert_eq!(object_area(&text(marked), REGION), REGION, "{marked:?}");
    }
    let plain = object_area(&text("Çığ é"), REGION);
    assert!(plain.height() < 100, "{plain:?}");
    let mut edit = TextEditState::new((200, 200), "a\u{301}".to_owned(), RED, 22, None);
    let area = text_box_area(&edit, REGION, 96);
    assert_eq!(area.union(&REGION), area);
    edit.text = "a".to_owned();
    assert!(text_box_area(&edit, REGION, 96).height() < 100);
}

#[test]
fn an_area_grows_by_everything_it_touches_in_turn() {
    let parts = [
        Rect::new(40, 0, 60, 10),
        Rect::new(8, 0, 20, 10),
        Rect::new(18, 5, 41, 30),
        Rect::new(100, 100, 110, 110),
    ];
    let area = Rect::new(0, 0, 9, 9);
    assert_eq!(grown(area, &parts), Rect::new(0, 0, 60, 30));
    assert_eq!(grown(area, &parts[2..]), area);
    assert_eq!(grown(Rect::default(), &parts), Rect::default());
}

#[test]
fn lists_differ_from_the_first_to_the_last_change() {
    let object = |id, left| {
        let rect = Rect::new(left, 0, left + 10, 10);
        AnnotationObject::new(id, AnnotationKind::Redact { rect })
    };
    let old = [object(1, 0), object(2, 0), object(3, 0), object(4, 0)];
    assert_eq!(difference(&old, &old), (4..4, 4..4));
    assert_eq!(difference(&old, &[]), (0..4, 0..0));
    assert_eq!(difference(&[], &old), (0..0, 0..4));
    let mut new = old.to_vec();
    new[1] = object(2, 5);
    assert_eq!(difference(&old, &new), (1..2, 1..2));
    new.remove(2);
    assert_eq!(difference(&old, &new), (1..3, 1..2));
    new.push(object(5, 0));
    assert_eq!(difference(&old, &new), (1..4, 1..4));
}

// ---- the chrome during a gesture ----------------------------------------------------

/// Whether the toolbar, the readout and the notice are drawn: all of them or none.
fn chrome_is_shown(state: &OverlayState) -> bool {
    let count = state
        .layers()
        .iter()
        .filter(|layer| {
            matches!(
                layer.look,
                Look::Toolbar(..) | Look::Readout(..) | Look::Notice(..)
            )
        })
        .count();
    assert!(count == 0 || count == 3, "{count} of the three");
    count == 3
}

fn with_notice() -> OverlayState {
    let mut state = session();
    state.add_test_rectangle(Rect::new(270, 120, 370, 200));
    state.notice = Some("Copied".to_owned());
    state
}

#[test]
fn the_chrome_steps_aside_while_a_shape_is_drawn() {
    for tool in [
        ToolKind::Rectangle,
        ToolKind::Ellipse,
        ToolKind::Arrow,
        ToolKind::Line,
        ToolKind::Pen,
        ToolKind::Highlight,
        ToolKind::Blur,
        ToolKind::Redact,
    ] {
        let mut twins = Twins::new(with_notice);
        twins.tool(tool);
        let bar = twins.partial.toolbar.as_ref().expect("a toolbar");
        let probe = (bar.action_bounds.left + 5, bar.action_bounds.top + 12);
        let hidden = |twins: &Twins| {
            let state = &twins.partial;
            let bare = state.capture.color_at(probe.0, probe.1).expect("a pixel");
            let shown = pixel(state, probe.0, probe.1);
            shown[..3] == [bare[0] / 2, bare[1] / 2, bare[2] / 2] || shown == bare
        };
        twins.press((420, 220));
        twins.move_to((421, 221));
        assert!(chrome_is_shown(&twins.partial), "{tool:?}: still a click");
        twins.move_to((500, 300));
        assert!(!chrome_is_shown(&twins.partial), "{tool:?}");
        assert!(hidden(&twins), "{tool:?}: the capture shows there");
        // Back where it began, a stroke has still been drawn.
        if matches!(tool, ToolKind::Pen | ToolKind::Highlight) {
            twins.move_to((420, 220));
            assert!(!chrome_is_shown(&twins.partial), "{tool:?}");
        }
        twins.release((500, 300));
        assert!(chrome_is_shown(&twins.partial), "{tool:?}: released");
        assert!(!hidden(&twins));

        twins.press((420, 220));
        twins.move_to((500, 300));
        twins.key(ESCAPE, 0);
        assert!(chrome_is_shown(&twins.partial), "{tool:?}: cancelled");
        assert!(!hidden(&twins));
    }
}

#[test]
fn the_chrome_steps_aside_while_an_annotation_is_moved_or_resized() {
    let mut twins = Twins::new(with_notice);
    twins.tool(ToolKind::Select);
    twins.press((270, 160));
    assert!(chrome_is_shown(&twins.partial), "a click only selects");
    twins.move_to((320, 200));
    assert!(!chrome_is_shown(&twins.partial));
    twins.edit("the mouse is taken away", |state, hwnd| {
        state.lose_mouse(hwnd);
    });
    assert!(chrome_is_shown(&twins.partial));

    let object = twins.partial.objects[0].clone();
    let corner = (0..400)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .find(|&at| object.hit_resize_handle(at, 4, twins.partial.dpi).is_some())
        .expect("a grip");
    twins.press(corner);
    twins.move_to((corner.0 + 40, corner.1 + 30));
    assert!(!chrome_is_shown(&twins.partial));
    twins.release((corner.0 + 40, corner.1 + 30));
    assert!(chrome_is_shown(&twins.partial));
}

#[test]
fn moving_the_region_keeps_the_readout() {
    let mut twins = Twins::new(with_notice);
    twins.tool(ToolKind::Select);
    twins.press((320, 78));
    twins.move_to((360, 100));
    assert!(chrome_is_shown(&twins.partial));
    twins.release((360, 100));
}

#[test]
fn the_readout_goes_with_the_room_for_it_and_leaves_nothing_behind() {
    let mut twins = Twins::new(with_notice);
    assert!(twins.partial.hud_rect.is_some());
    for (region, shown) in [(Rect::new(0, 0, WIDTH, HEIGHT), false), (REGION, true)] {
        twins.edit("another region", |state, _| {
            state.committed_selection = Some(region);
        });
        assert_eq!(twins.partial.hud_rect.is_some(), shown, "{region:?}");
        assert!(twins.partial.notice_rect.is_some(), "{region:?}");
    }
}

#[test]
fn an_annotation_selected_with_the_keyboard_shows_its_grips() {
    let mut twins = Twins::new(with_notice);
    let near = Rect::new(270, 120, 370, 200).inflate(24, 24);
    let corners = |twins: &Twins| count_color(&twins.partial, near, WHITE);
    let before = corners(&twins);
    twins.key(TAB, 0);
    assert!(corners(&twins) >= before + 4 * 36, "four white grips");
}
