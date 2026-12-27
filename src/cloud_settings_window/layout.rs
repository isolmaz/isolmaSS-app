//! Where the controls of the Cloudflare window and of the upload options go: one arrangement for
//! each view, which grows with its texts.
use super::View;
use super::controls::*;
use super::model::LIMITS;
use crate::ui::form::rows::{LEFT, LINE, ROW, Rows, TEXT, WIDTH, before_link, link_at};
use crate::ui::form::{CONTROL, list};

/// Height of a line of small text.
pub(super) const SMALL_LINE: i32 = 16;

const TITLE_TOP: i32 = 30;
const TITLE: i32 = 28;
/// Top of what stands under the title.
const UNDER_TITLE: i32 = TITLE_TOP + TITLE + 8;
/// Least height of the head of the page: the first heading has the same place as in Settings.
const HEAD: i32 = 93;
/// Room under the last row, and around a list and the notes before a button.
const MARGIN: i32 = 16;
/// Room between two notes.
const NOTE_GAP: i32 = 4;
/// Least width of the main button, and the width of the progress.
const BUTTON: i32 = 192;
const WIDE_BUTTON: i32 = 150;
const SHORT_BUTTON: i32 = 80;
const BUTTON_GAP: i32 = 8;
const PROGRESS: i32 = 3;
/// Left edge and width of the steps of the setup, which have their numbers before them.
const GUIDE_LEFT: i32 = LEFT + 28;
const GUIDE: i32 = LEFT + TEXT - GUIDE_LEFT;
/// Width of a label before a value and a link.
const VALUE_LABEL: i32 = 80;
/// The lists reach the edge of the window, where the page has its scroll bar.
const LIST: i32 = WIDTH + 17 - list::LEFT;
/// Least height of a list: two items.
const LIST_MIN: i32 = 2 * list::ITEM;

/// What the layout depends on.
#[derive(Clone, Copy)]
pub(super) struct Measured<'a> {
    pub view: View,
    /// Height of the visible part.
    pub visible: i32,
    /// The main button of the view, or else the one that cancels.
    pub button: Option<i32>,
    /// Whether the steps of the setup show.
    pub guide: bool,
    /// Whether the groups with the images and the limits show, and the one with the password.
    pub numbers: bool,
    pub password: bool,
    /// Whether the app may delete the Worker.
    pub deletable: bool,
    /// Whether there is no image.
    pub empty: bool,
    /// The height that the text of a control needs at a width, 0 without a text.
    pub text_height: &'a dyn Fn(i32, i32) -> i32,
    /// The width of the text that a control shows.
    pub text_width: &'a dyn Fn(i32) -> i32,
}

impl Measured<'_> {
    fn height(&self, id: i32, width: i32) -> i32 {
        (self.text_height)(id, width)
    }

    fn width(&self, id: i32) -> i32 {
        (self.text_width)(id)
    }

    /// The heights of what is wrong and of what to know before the button is pressed.
    fn notes(&self) -> [i32; 2] {
        [ID_ALERT, ID_NOTE].map(|id| self.height(id, TEXT))
    }
}

/// The content of the window, down to its lower margin.
pub(super) fn arrange(measured: &Measured) -> Rows {
    let mut rows = Rows::default();
    if measured.view == View::Images {
        images(&mut rows, measured);
        return rows;
    }
    let title = (LEFT, TITLE_TOP, TEXT, TITLE);
    rows.controls.push((ID_TITLE, title));
    if measured.view == View::Page {
        page(&mut rows, measured);
    } else {
        step(&mut rows, measured);
    }
    rows
}

/// The height of both notes together.
fn height_of([alert, note]: [i32; 2]) -> i32 {
    let gap = if alert > 0 && note > 0 { NOTE_GAP } else { 0 };
    alert + gap + note
}

/// Adds the notes that there are from `top` on.
fn add_notes(rows: &mut Rows, notes: [i32; 2], top: i32) {
    let [alert, note] = notes;
    if alert > 0 {
        rows.controls.push((ID_ALERT, (LEFT, top, TEXT, alert)));
    }
    if note > 0 {
        let top = top + height_of(notes) - note;
        rows.controls.push((ID_NOTE, (LEFT, top, TEXT, note)));
    }
}

/// Adds the button of the view in the middle.
fn add_button(rows: &mut Rows, measured: &Measured, id: i32, top: i32) {
    let width = (measured.width(id) + 48).max(BUTTON);
    let place = ((WIDTH - width) / 2, top, width, CONTROL);
    rows.controls.push((id, place));
}

/// Adds a small text over all of the width.
fn add_text(rows: &mut Rows, measured: &Measured, id: i32) {
    let height = measured.height(id, TEXT);
    rows.controls.push((id, (LEFT, rows.bottom, TEXT, height)));
    rows.bottom += height;
}

/// A step of the setup, a running task or its end: texts at the top and the button at the bottom,
/// where it stays through all of them. Only what does not fit over it pushes it down.
fn step(rows: &mut Rows, measured: &Measured) {
    rows.bottom = UNDER_TITLE;
    add_text(rows, measured, ID_TEXT);
    if measured.guide {
        rows.bottom += 12;
        for id in GUIDES {
            let height = measured.height(id, GUIDE);
            let top = rows.row(height + ROW - LINE) + (ROW - LINE) / 2;
            rows.controls.push((id, (GUIDE_LEFT, top, GUIDE, height)));
        }
    }
    if measured.view == View::Busy {
        let progress = ((WIDTH - BUTTON) / 2, rows.bottom + 24, BUTTON, PROGRESS);
        rows.controls.push((ID_PROGRESS, progress));
        rows.bottom += 24 + PROGRESS;
    }

    let notes = measured.notes();
    let above_button = match height_of(notes) {
        0 => 0,
        height => height + MARGIN,
    };
    let list_top = rows.bottom + MARGIN;
    let has_list = matches!(measured.view, View::Account | View::Worker);
    let end = if has_list {
        list_top + LIST_MIN + MARGIN
    } else {
        list_top
    };
    let button = (measured.visible - LEFT - CONTROL).max(end + above_button);
    let notes_top = button - above_button;
    if has_list {
        let height = notes_top - MARGIN - list_top;
        let list = (list::LEFT, list_top, LIST, height);
        rows.controls.push((ID_CHOICE, list));
    }
    add_notes(rows, notes, notes_top);
    if let Some(id) = measured.button {
        add_button(rows, measured, id, button);
    }
    rows.bottom = button + CONTROL + LEFT;
}

/// The connection: its state at the top, and under it the groups.
fn page(rows: &mut Rows, measured: &Measured) {
    let address = (LEFT, UNDER_TITLE, TEXT, SMALL_LINE);
    rows.controls.push((ID_ADDRESS, address));
    let mut end = UNDER_TITLE + SMALL_LINE;
    let notes = measured.notes();
    if notes != [0, 0] {
        add_notes(rows, notes, end + 12);
        end += 12 + height_of(notes);
    }
    if let Some(id) = measured.button {
        add_button(rows, measured, id, end + 14);
        end += 14 + CONTROL;
    }
    rows.bottom = end.max(HEAD);

    if measured.numbers {
        rows.heading(ID_HEAD_IMAGES);
        for ids in [
            [ID_LABEL_STORED, ID_STORED, ID_SHOW_IMAGES],
            [ID_LABEL_MONTH, ID_MONTH, ID_REFRESH],
        ] {
            rows.link(ids, VALUE_LABEL, measured.width(ids[2]));
        }
        rows.heading(ID_HEAD_LIMITS);
        for index in 0..LIMITS.len() as i32 {
            let firsts = [ID_USAGE_FIRST, ID_LIMIT_LABEL_FIRST, ID_LIMIT_FIRST];
            let ids = firsts.map(|first| first + index);
            rows.number(ids, measured.width(ids[0]));
        }
        // A longer message makes the row higher.
        let width = before_link(WIDE_BUTTON);
        let status = measured.height(ID_LIMITS_STATUS, width);
        let height = ROW.max(status + MARGIN);
        let top = rows.row(height);
        if status > 0 {
            let place = (LEFT, top + (height - status) / 2, width, status);
            rows.controls.push((ID_LIMITS_STATUS, place));
        }
        add_save(rows, ID_SAVE_LIMITS, top);
        rows.switch(ID_STOP_AT_LIMIT);
        add_text(rows, measured, ID_COST_NOTE);
    }
    if measured.password {
        rows.heading(ID_PASSWORD_LABEL);
        let top = rows.row(ROW);
        let width = TEXT - WIDE_BUTTON - BUTTON_GAP;
        let field = (LEFT, top + (ROW - CONTROL) / 2, width, CONTROL);
        rows.controls.push((ID_PASSWORD, field));
        add_save(rows, ID_SAVE_PASSWORD, top);
        add_text(rows, measured, ID_PASSWORD_NOTE);
    }
    rows.heading(ID_HEAD_CONNECTION);
    let forget = measured.width(ID_FORGET);
    rows.action([ID_LABEL_FORGET, ID_FORGET], forget);
    if measured.deletable {
        let delete = measured.width(ID_DELETE_WORKER);
        rows.action([ID_LABEL_DELETE, ID_DELETE_WORKER], delete);
    }
    rows.bottom += MARGIN;
}

/// Adds the button that saves what stands before it, in the row that starts at `top`.
fn add_save(rows: &mut Rows, id: i32, top: i32) {
    let left = LEFT + TEXT - WIDE_BUTTON;
    let place = (left, top + (ROW - CONTROL) / 2, WIDE_BUTTON, CONTROL);
    rows.controls.push((id, place));
}

/// The images: only the list scrolls, between the title and what can be done with an image.
fn images(rows: &mut Rows, measured: &Measured) {
    const LIST_TOP: i32 = 64;
    const GAP: i32 = 12;
    let status = measured.height(ID_STATUS, TEXT);
    // The line keeps its room without a text, so that the list does not jump.
    let line = status.max(SMALL_LINE);
    let least = LIST_TOP + LIST_MIN + GAP + line + GAP + CONTROL + MARGIN;
    let height = measured.visible.max(least);
    let buttons = height - MARGIN - CONTROL;
    let status_top = buttons - GAP - line;

    let title = (60, 22, LEFT + TEXT - 60, TITLE);
    rows.controls.push((ID_IMAGES_LABEL, title));
    if measured.empty {
        let text = measured.height(ID_IMAGES_EMPTY, TEXT);
        let place = (LEFT, LIST_TOP + MARGIN, TEXT, text);
        rows.controls.push((ID_IMAGES_EMPTY, place));
    } else {
        let list = (list::LEFT, LIST_TOP, LIST, status_top - GAP - LIST_TOP);
        rows.controls.push((ID_IMAGES, list));
    }
    if status > 0 {
        let place = (LEFT, status_top, TEXT, status);
        rows.controls.push((ID_STATUS, place));
    }
    if !measured.empty {
        let open = LEFT + WIDE_BUTTON + BUTTON_GAP;
        let delete = LEFT + TEXT - SHORT_BUTTON;
        rows.controls.extend([
            (ID_COPY_IMAGE, (LEFT, buttons, WIDE_BUTTON, CONTROL)),
            (ID_OPEN_IMAGE, (open, buttons, SHORT_BUTTON, CONTROL)),
            (ID_DELETE, (delete, buttons, SHORT_BUTTON, CONTROL)),
        ]);
    }
    rows.controls.push((ID_BACK, (20, 20, CONTROL, CONTROL)));
    rows.bottom = height;
}

/// The dialog for the password and the expiry of one upload. The notes have the height of the
/// longest texts they can show, and the link that shows the password the width of its longer one,
/// so that nothing moves when they change.
pub(super) fn upload_options([password_note, expiry_note]: [i32; 2], link: i32) -> Rows {
    const ABOVE: i32 = 4;
    let mut rows = Rows::default();
    rows.heading(ID_PASSWORD_LABEL);
    let field = rows.bottom + ABOVE;
    let password = (LEFT, field, before_link(link), CONTROL);
    let show = link_at(field + (CONTROL - LINE) / 2, link);
    let note = field + CONTROL + BUTTON_GAP;
    rows.controls.extend([
        (ID_PASSWORD, password),
        (ID_SHOW_PASSWORD, show),
        (ID_PASSWORD_NOTE, (LEFT, note, TEXT, password_note)),
    ]);
    rows.bottom = note + password_note;

    rows.heading(ID_EXPIRY_LABEL);
    let combo = rows.bottom + ABOVE;
    let note = combo + CONTROL + BUTTON_GAP;
    let buttons = note + expiry_note + 24;
    let width = (TEXT - BUTTON_GAP) / 2;
    rows.controls.extend([
        (ID_EXPIRY, (LEFT, combo, TEXT, CONTROL)),
        (ID_EXPIRY_NOTE, (LEFT, note, TEXT, expiry_note)),
        (ID_UPLOAD, (LEFT, buttons, width, CONTROL)),
        (ID_CANCEL, (LEFT + TEXT - width, buttons, width, CONTROL)),
    ]);
    rows.bottom = buttons + CONTROL + LEFT;
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form::rows::{Bounds, VIEW, in_window};

    /// The usual heights and widths of the texts, without a note.
    fn plain_height(id: i32, _width: i32) -> i32 {
        match id {
            ID_ALERT | ID_NOTE | ID_LIMITS_STATUS => 0,
            ID_STATUS | ID_PASSWORD_NOTE => 16,
            ID_COST_NOTE => 32,
            _ => 40,
        }
    }

    fn plain_width(id: i32) -> i32 {
        match id {
            ID_SHOW_IMAGES => 41,
            ID_REFRESH => 36,
            ID_FORGET => 98,
            ID_DELETE_WORKER => 68,
            // The images, the uploads, the views and the storage are counted.
            ID_USAGE_FIRST.. => [46, 0, 47, 53, 61, 0, 0][(id - ID_USAGE_FIRST) as usize],
            _ => 130,
        }
    }

    /// The connected page without anything special.
    const PLAIN: Measured = Measured {
        view: View::Page,
        visible: VIEW,
        button: None,
        guide: false,
        numbers: true,
        password: true,
        deletable: true,
        empty: false,
        text_height: &plain_height,
        text_width: &plain_width,
    };

    /// The steps with their buttons.
    const STEPS: [(View, Option<i32>, bool); 7] = [
        (View::Consent, Some(ID_CONNECT), true),
        (View::Busy, Some(ID_CANCEL), true),
        (View::Busy, Some(ID_CANCEL), false),
        (View::Busy, None, false),
        (View::Account, Some(ID_INSTALL), false),
        (View::Worker, Some(ID_RECONNECT), false),
        (View::Done, Some(ID_DONE), false),
    ];

    /// Hands every view to `check`, with every mix of what comes and goes and of notes.
    fn every_view(mut check: impl FnMut(&Measured, &Rows, &str)) {
        let mut views: Vec<Measured> = STEPS
            .iter()
            .map(|&(view, button, guide)| Measured {
                view,
                button,
                guide,
                ..PLAIN
            })
            .collect();
        for flags in 0..8 {
            let set = |bit: i32| flags & bit != 0;
            views.push(Measured {
                view: View::Images,
                empty: set(1),
                ..PLAIN
            });
            for button in [
                None,
                Some(ID_RETRY),
                Some(ID_REPAIR),
                Some(ID_UPDATE_WORKER),
            ] {
                views.push(Measured {
                    button,
                    numbers: set(1),
                    password: set(2),
                    deletable: set(4),
                    ..PLAIN
                });
            }
        }
        for view in views {
            for [alert, note, status] in [
                [0, 0, 0],
                [16, 0, 16],
                [0, 48, 32],
                [32, 16, 48],
                [160, 64, 96],
            ] {
                for visible in [VIEW, 455, 300, 120] {
                    let height = |id: i32, width: i32| match id {
                        ID_ALERT => alert,
                        ID_NOTE => note,
                        ID_LIMITS_STATUS | ID_STATUS => status,
                        _ => plain_height(id, width),
                    };
                    let measured = Measured {
                        visible,
                        text_height: &height,
                        ..view
                    };
                    let mix = format!(
                        "{:?} {:?}, notes {alert} {note} {status}, {visible} high",
                        view.view, view.button
                    );
                    check(&measured, &arrange(&measured), &mix);
                }
            }
        }
    }

    #[track_caller]
    fn bounds(rows: &Rows, id: i32) -> Bounds {
        rows.bounds(id).expect("the control shows")
    }

    fn overlap(a: Bounds, b: Bounds) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn every_control_shows_in_a_view_and_in_the_order_of_tab() {
        let mut shown = Vec::new();
        every_view(|_, rows, mix| {
            let order = rows.controls.iter().map(|(id, _)| {
                let place = ALL_CONTROLS.iter().position(|other| other == id);
                place.expect("a control of the window")
            });
            let order: Vec<usize> = order.collect();
            assert!(order.is_sorted_by(|a, b| a < b), "{mix}: {order:?}");
            shown.extend(order);
        });
        shown.sort_unstable();
        shown.dedup();
        assert_eq!(shown.len(), ALL_CONTROLS.len());
    }

    #[test]
    fn no_control_overlaps_another_one_or_is_crossed_by_a_line() {
        every_view(|_, rows, mix| {
            for (index, &(a, bounds)) in rows.controls.iter().enumerate() {
                let place = in_window(bounds, has_ring_room(a), 96);
                for &(b, other) in &rows.controls[index + 1..] {
                    let other = in_window(other, has_ring_room(b), 96);
                    assert!(!overlap(place, other), "{a} and {b}: {mix}");
                }
                let (_, y, _, height) = place;
                for line in &rows.lines {
                    assert!(!(y..y + height).contains(line), "{a}: {mix}");
                }
            }
        });
    }

    #[test]
    fn every_view_shows_all_of_its_controls_between_the_margins() {
        every_view(|measured, rows, mix| {
            assert!(
                measured.view == View::Page || rows.bottom >= measured.visible,
                "{mix}: the button stands at the bottom"
            );
            for &(id, bounds) in &rows.controls {
                let (left, right) = match id {
                    // The text in the list and the arrow stand at the margin.
                    ID_CHOICE | ID_IMAGES => (16, 437),
                    ID_BACK => (20, 392),
                    _ => (28, 392),
                };
                let (x, y, width, height) = bounds;
                assert!(x >= left && x + width <= right, "{id}: {mix}");
                assert!(y >= 20 && width > 0 && height > 0, "{id}: {mix}");
                assert!(y + height <= rows.bottom - 16, "{id}: {mix}");
            }
        });
    }

    #[test]
    fn the_connected_page_opens_as_in_the_design() {
        let rows = arrange(&PLAIN);
        let expected = [
            (ID_TITLE, (28, 30, 364, 28)),
            (ID_ADDRESS, (28, 66, 364, 16)),
            // Rows of 48 from 141.
            (ID_HEAD_IMAGES, (28, 117, 364, 20)),
            (ID_LABEL_STORED, (28, 155, 80, 20)),
            (ID_STORED, (108, 155, 231, 20)),
            (ID_SHOW_IMAGES, (351, 155, 41, 20)),
            (ID_LABEL_MONTH, (28, 203, 80, 20)),
            (ID_MONTH, (108, 203, 236, 20)),
            (ID_REFRESH, (356, 203, 36, 20)),
            // From 285.
            (ID_HEAD_LIMITS, (28, 261, 364, 20)),
            (ID_USAGE_FIRST, (238, 293, 46, 32)),
            (ID_LIMIT_LABEL_FIRST, (28, 293, 198, 32)),
            (ID_LIMIT_FIRST, (296, 293, 96, 32)),
            (ID_LIMIT_LABEL_FIRST + 1, (28, 341, 256, 32)),
            (ID_LIMIT_FIRST + 1, (296, 341, 96, 32)),
        ];
        assert_eq!(rows.controls[..expected.len()], expected);
        for (id, expected) in [
            (ID_LIMIT_FIRST + 6, (296, 581, 96, 32)),
            (ID_SAVE_LIMITS, (242, 629, 150, 32)),
            (ID_STOP_AT_LIMIT, (28, 677, 364, 32)),
            (ID_COST_NOTE, (28, 717, 364, 32)),
            (ID_PASSWORD_LABEL, (28, 773, 364, 20)),
            (ID_PASSWORD, (28, 805, 206, 32)),
            (ID_SAVE_PASSWORD, (242, 805, 150, 32)),
            (ID_PASSWORD_NOTE, (28, 845, 364, 16)),
            (ID_HEAD_CONNECTION, (28, 885, 364, 20)),
            (ID_LABEL_FORGET, (28, 923, 254, 20)),
            (ID_FORGET, (294, 923, 98, 20)),
            (ID_LABEL_DELETE, (28, 971, 284, 20)),
            (ID_DELETE_WORKER, (324, 971, 68, 20)),
        ] {
            assert_eq!(bounds(&rows, id), expected, "{id}");
        }
        assert_eq!(rows.bottom, 1021);
        // The lower edge stands between the line over a row and the row, so that it cuts no text.
        assert!(
            rows.lines
                .iter()
                .any(|line| (VIEW - 8..VIEW).contains(line))
        );
        for &(id, (_, top, _, height)) in &rows.controls {
            assert!(!(top + 1..top + height).contains(&VIEW), "{id} is cut");
        }
    }

    #[test]
    fn the_head_grows_with_its_notes_and_its_button_and_pushes_the_groups_down() {
        let plain = arrange(&PLAIN);
        for (alert, note, button, expected) in [
            // 12 over the notes, 4 between them, 14 over the button.
            (16, 0, None, 82 + 12 + 16),
            (16, 32, None, 82 + 12 + 16 + 4 + 32),
            (0, 32, Some(ID_UPDATE_WORKER), 82 + 12 + 32 + 14 + 32),
            (0, 0, Some(ID_RETRY), 82 + 14 + 32),
        ] {
            let height = |id: i32, width: i32| match id {
                ID_ALERT => alert,
                ID_NOTE => note,
                _ => plain_height(id, width),
            };
            let rows = arrange(&Measured {
                button,
                text_height: &height,
                ..PLAIN
            });
            let moved = expected - 93;
            assert_eq!(rows.bottom, plain.bottom + moved);
            for &(id, (x, y, width, height)) in &plain.controls[2..] {
                assert_eq!(bounds(&rows, id), (x, y + moved, width, height), "{id}");
            }
            if let Some(button) = button {
                assert_eq!(bounds(&rows, button), (114, expected - 32, 192, 32));
            }
        }
    }

    #[test]
    fn a_long_message_makes_the_row_of_its_button_higher() {
        let saved = |status: i32| {
            let height = |id: i32, width: i32| match id {
                ID_LIMITS_STATUS => {
                    assert_eq!(width, 202, "what the button leaves");
                    status
                }
                _ => plain_height(id, width),
            };
            let rows = arrange(&Measured {
                text_height: &height,
                ..PLAIN
            });
            (
                bounds(&rows, ID_LIMITS_STATUS),
                bounds(&rows, ID_STOP_AT_LIMIT).1,
            )
        };
        assert_eq!(saved(16), ((28, 637, 202, 16), 677));
        assert_eq!(saved(32), ((28, 629, 202, 32), 677));
        assert_eq!(saved(80), ((28, 629, 202, 80), 677 + 48));
    }

    #[test]
    fn the_button_has_one_place_in_all_steps_and_the_notes_stand_over_it() {
        for (alert, note) in [(0, 0), (32, 0), (0, 48), (16, 48)] {
            let height = |id: i32, width: i32| match id {
                ID_ALERT => alert,
                ID_NOTE => note,
                _ => plain_height(id, width),
            };
            for (view, button, guide) in STEPS {
                let rows = arrange(&Measured {
                    view,
                    button,
                    guide,
                    text_height: &height,
                    ..PLAIN
                });
                assert_eq!(rows.bottom, VIEW, "there is nothing to scroll");
                assert_eq!(bounds(&rows, ID_TITLE), (28, 30, 364, 28));
                assert_eq!(bounds(&rows, ID_TEXT), (28, 66, 364, 40));
                if let Some(button) = button {
                    assert_eq!(bounds(&rows, button), (114, 520, 192, 32));
                }
                let ends = [ID_ALERT, ID_NOTE].map(|id| {
                    let place = rows.bounds(id);
                    place.map(|(_, top, _, height)| top + height)
                });
                let below = if note > 0 { 504 - note - 4 } else { 504 };
                assert_eq!(ends[0], (alert > 0).then_some(below));
                assert_eq!(ends[1], (note > 0).then_some(504));
            }
        }
    }

    #[test]
    fn a_long_name_makes_the_button_wider() {
        let rows = arrange(&Measured {
            view: View::Account,
            button: Some(ID_INSTALL),
            text_width: &|_| 201,
            ..PLAIN
        });
        assert_eq!(bounds(&rows, ID_INSTALL), (85, 520, 249, 32));
    }

    #[test]
    fn the_setup_tells_its_steps_and_a_task_shows_its_progress_under_them() {
        let guide = arrange(&Measured {
            view: View::Busy,
            button: Some(ID_CANCEL),
            guide: true,
            ..PLAIN
        });
        // Rows of 40 and 28 around it, from 12 under the text.
        let tops = GUIDES.map(|id| bounds(&guide, id));
        let expected = [132, 200, 268].map(|top| (56, top, 336, 40));
        assert_eq!(tops, expected);
        assert_eq!(guide.lines, [185, 253]);
        assert_eq!(bounds(&guide, ID_PROGRESS), (114, 346, 192, 3));
    }

    #[test]
    fn the_choice_takes_the_room_between_the_text_and_what_follows_it() {
        let choice = |view, visible, note| {
            let height = |id: i32, width: i32| match id {
                ID_NOTE => note,
                _ => plain_height(id, width),
            };
            let rows = arrange(&Measured {
                view,
                visible,
                button: Some(ID_INSTALL),
                text_height: &height,
                ..PLAIN
            });
            let button = bounds(&rows, ID_INSTALL).1;
            (bounds(&rows, ID_CHOICE), button, rows.bottom)
        };
        // 16 under the text and 16 over the button or the note.
        let account = choice(View::Account, VIEW, 0);
        assert_eq!(account, ((16, 122, 421, 382), 520, 580));
        let worker = choice(View::Worker, VIEW, 48);
        assert_eq!(worker, ((16, 122, 421, 318), 520, 580));
        // On a low screen two items stay, and the step scrolls.
        let low = choice(View::Worker, 200, 48);
        assert_eq!(low, ((16, 122, 421, 112), 314, 374));
    }

    #[test]
    fn the_images_fill_the_view_and_only_their_list_scrolls() {
        let images = |visible| {
            arrange(&Measured {
                view: View::Images,
                visible,
                ..PLAIN
            })
        };
        let rows = images(VIEW);
        let expected = [
            (ID_IMAGES_LABEL, (60, 22, 332, 28)),
            (ID_IMAGES, (16, 64, 421, 428)),
            (ID_STATUS, (28, 504, 364, 16)),
            (ID_COPY_IMAGE, (28, 532, 150, 32)),
            (ID_OPEN_IMAGE, (186, 532, 80, 32)),
            (ID_DELETE, (312, 532, 80, 32)),
            (ID_BACK, (20, 20, 32, 32)),
        ];
        assert_eq!(rows.controls, expected);
        assert_eq!(rows.bottom, VIEW);
        for (visible, height, list) in [(264, 264, 112), (400, 400, 248), (100, 264, 112)] {
            let rows = images(visible);
            assert_eq!(rows.bottom, height);
            assert_eq!(bounds(&rows, ID_IMAGES).3, list);
        }
    }

    #[test]
    fn a_view_without_images_says_so_and_offers_nothing_for_them() {
        let rows = arrange(&Measured {
            view: View::Images,
            empty: true,
            ..PLAIN
        });
        let expected = [
            (ID_IMAGES_LABEL, (60, 22, 332, 28)),
            (ID_IMAGES_EMPTY, (28, 80, 364, 40)),
            // "Image deleted."
            (ID_STATUS, (28, 504, 364, 16)),
            (ID_BACK, (20, 20, 32, 32)),
        ];
        assert_eq!(rows.controls, expected);
        assert_eq!(rows.bottom, VIEW);
    }

    #[test]
    fn the_upload_options_stand_as_in_the_design() {
        let rows = upload_options([32, 32], 41);
        let expected = [
            (ID_PASSWORD_LABEL, (28, 24, 364, 20)),
            (ID_PASSWORD, (28, 52, 311, 32)),
            (ID_SHOW_PASSWORD, (351, 58, 41, 20)),
            (ID_PASSWORD_NOTE, (28, 92, 364, 32)),
            (ID_EXPIRY_LABEL, (28, 148, 364, 20)),
            (ID_EXPIRY, (28, 176, 364, 32)),
            (ID_EXPIRY_NOTE, (28, 216, 364, 32)),
            (ID_UPLOAD, (28, 272, 178, 32)),
            (ID_CANCEL, (214, 272, 178, 32)),
        ];
        assert_eq!(rows.controls, expected);
        assert_eq!(rows.bottom, 332);
        assert_eq!(upload_options([48, 64], 41).bottom, 332 + 16 + 32);
    }
}
