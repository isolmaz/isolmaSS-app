//! Where the controls of the Settings window go, in 96-DPI pixels from the top left of its content.
use super::*;

/// Left, top, width and height.
type Bounds = (i32, i32, i32, i32);

pub(super) const WIDTH: i32 = 480;
pub(super) const TAB_BAR: i32 = 48;
pub(super) const FOOTER: i32 = 60;
/// A one-line note under a control.
pub(super) const NOTE: i32 = 20;
/// Fluent text box around the line width edit: the edit sits this far inside its painted frame
/// (horizontal, vertical).
pub(super) const EDIT_FRAME_INSET: (i32, i32) = (3, 4);
const MARGIN: i32 = 20;
const RIGHT: i32 = WIDTH - MARGIN;
const FULL: i32 = RIGHT - MARGIN;
const CONTROL_X: i32 = 170;
/// Width of the controls and notes next to the labels.
pub(super) const COLUMN: i32 = RIGHT - CONTROL_X;
const ROW: i32 = 30;
const PITCH: i32 = 36;
/// Room between a note and what follows it.
const NOTE_END: i32 = 4;
/// Room below the row above that a note under the line width takes.
const NOTE_GAP: i32 = 18;
/// Height of a combo box together with its open list.
const LIST: i32 = 200;
const SWATCHES_PER_ROW: i32 = 10;

/// What the layout takes from the texts: their size in the current language, 0 for a hidden note.
pub(super) struct Measured {
    pub tabs: [i32; TAB_COUNT],
    pub hotkey_note: i32,
    pub print_screen_note: i32,
    pub language_note: i32,
}

pub(super) struct Layout {
    pub controls: Vec<(i32, Bounds)>,
    /// Height of the content with the footer.
    pub height: i32,
}

fn label(id: i32, y: i32) -> (i32, Bounds) {
    (id, (MARGIN, y + 6, CONTROL_X - MARGIN - 8, 20))
}

/// Height of a note of `height` with the room after it; nothing while it is hidden.
fn note_room(height: i32) -> i32 {
    if height == 0 { 0 } else { height + NOTE_END }
}

/// Height of the shortcut row with the notes and the button under it, up to the next row.
fn shortcut_rows(hotkey_note: i32, print_screen_note: i32) -> i32 {
    let button = if print_screen_note == 0 { 0 } else { PITCH };
    (ROW + note_room(hotkey_note) + note_room(print_screen_note) + button).max(PITCH)
}

pub(super) fn arrange(measured: &Measured) -> Layout {
    let mut controls = Vec::with_capacity(ALL_CONTROLS.len() + PALETTE.len() + 2);

    // Selector bar: content-width tabs.
    let mut x = MARGIN - 10;
    for (id, width) in (ID_TAB_FIRST..).zip(measured.tabs) {
        controls.push((id, (x, 6, width, 40)));
        x += width;
    }
    let top = TAB_BAR + 16;
    let mut bottom = top;

    // General
    let mut y = top;
    let hotkey_note = y + ROW;
    let print_screen_note = hotkey_note + note_room(measured.hotkey_note);
    controls.extend([
        label(ID_LABEL_HOTKEY, y),
        (ID_HOTKEY_RECORD, (CONTROL_X, y, COLUMN, ROW)),
        (
            ID_HOTKEY_NOTE,
            (CONTROL_X, hotkey_note, COLUMN, measured.hotkey_note),
        ),
        (
            ID_PRINT_SCREEN_NOTE,
            (
                CONTROL_X,
                print_screen_note,
                COLUMN,
                measured.print_screen_note,
            ),
        ),
    ]);
    if measured.print_screen_note > 0 {
        let button = print_screen_note + note_room(measured.print_screen_note);
        controls.push((ID_PRINT_SCREEN, (CONTROL_X, button, 190, ROW)));
    }
    let shortcut = shortcut_rows(measured.hotkey_note, measured.print_screen_note);
    // The window always has the room that one line of the shortcut note needs, so showing it does
    // not resize the dialog.
    let reserved =
        shortcut_rows(measured.hotkey_note.max(NOTE), measured.print_screen_note) - shortcut;
    y += shortcut;
    controls.extend([
        label(ID_LABEL_DELAY, y),
        (ID_DELAY, (CONTROL_X, y, 150, LIST)),
    ]);
    y += PITCH;
    controls.extend([
        label(ID_LABEL_THEME, y),
        (ID_THEME, (CONTROL_X, y, 150, LIST)),
    ]);
    y += PITCH;
    controls.extend([
        label(ID_LABEL_LANGUAGE, y),
        (ID_LANGUAGE, (CONTROL_X, y, 150, LIST)),
        (
            ID_LANGUAGE_NOTE,
            (CONTROL_X, y + ROW, COLUMN, measured.language_note),
        ),
    ]);
    y += ROW + measured.language_note + 8;
    controls.push((ID_START_WITH_WINDOWS, (MARGIN, y, FULL, ROW)));
    y += PITCH;
    controls.push((ID_NOTIFY_AFTER_SAVE, (MARGIN, y, FULL, ROW)));
    bottom = bottom.max(y + PITCH + reserved);

    // Saving
    let mut y = top;
    controls.extend([
        label(ID_LABEL_FOLDER, y),
        (ID_FOLDER_LABEL, (CONTROL_X, y + 6, COLUMN - 96, 20)),
        (ID_BROWSE, (RIGHT - 88, y, 88, ROW)),
    ]);
    y += PITCH;
    controls.extend([
        label(ID_LABEL_FORMAT, y),
        (ID_FORMAT, (CONTROL_X, y, 150, LIST)),
    ]);
    y += PITCH;
    controls.extend([
        label(ID_LABEL_QUALITY, y),
        (ID_QUALITY, (CONTROL_X, y, 150, LIST)),
    ]);
    y += PITCH;
    controls.push((ID_SAVE_COPIES, (MARGIN, y, FULL, ROW)));
    bottom = bottom.max(y + PITCH);

    // Editor
    let mut y = top;
    controls.extend([
        (ID_LABEL_COLOR, (MARGIN, y + 6, FULL - 100, 20)),
        (ID_COLOR_CUSTOM, (RIGHT - 92, y, 92, ROW)),
    ]);
    y += PITCH;
    let cell = FULL / SWATCHES_PER_ROW;
    for index in 0..PALETTE.len() as i32 {
        let left = MARGIN + index % SWATCHES_PER_ROW * cell;
        let swatch_top = y + index / SWATCHES_PER_ROW * swatch::HEIGHT;
        controls.push((
            ID_COLOR_FIRST + index,
            (left, swatch_top, cell, swatch::HEIGHT),
        ));
    }
    y += 2 * swatch::HEIGHT + 10;
    // The edit sits inside the 40 × 28 text box painted around it.
    let (inset_x, inset_y) = EDIT_FRAME_INSET;
    controls.extend([
        label(ID_LABEL_THICKNESS, y),
        (ID_THICKNESS_SLIDER, (CONTROL_X - 6, y, COLUMN - 64, ROW)),
        (
            ID_THICKNESS_EDIT,
            (
                RIGHT - 62 + inset_x,
                y + 1 + inset_y,
                40 - 2 * inset_x,
                28 - 2 * inset_y,
            ),
        ),
        (ID_LABEL_PX, (RIGHT - 18, y + 6, 18, 20)),
        (ID_THICKNESS_NOTE, (CONTROL_X, y + ROW, COLUMN, NOTE)),
    ]);
    y += PITCH + 4 + NOTE_GAP;
    controls.push((ID_WINDOW_SNAP, (MARGIN, y, FULL, ROW)));
    y += PITCH;
    controls.push((ID_CLOSE_AFTER_ACTION, (MARGIN, y, FULL, ROW)));
    bottom = bottom.max(y + PITCH);

    // Sharing
    let mut y = top;
    controls.push((ID_CLOUD_NOTE, (MARGIN, y, FULL, 60)));
    y += 70;
    controls.extend([
        (ID_CLOUD_STATUS, (MARGIN, y + 6, FULL - 190, 20)),
        (ID_OPEN_CLOUD, (RIGHT - 180, y, 180, ROW)),
    ]);
    bottom = bottom.max(y + PITCH);

    // Updates
    let mut y = top;
    controls.push((ID_CHECK_UPDATES, (MARGIN, y, FULL, ROW)));
    y += PITCH + 4;
    controls.extend([
        (ID_VERSION, (MARGIN, y + 6, FULL - 140, 20)),
        (ID_CHECK_UPDATE, (RIGHT - 128, y, 128, ROW)),
    ]);
    y += PITCH;
    controls.extend([
        (ID_UPDATE_STATUS, (MARGIN, y, FULL, 40)),
        (ID_UPDATE_PROGRESS, (MARGIN, y + 44, FULL, 8)),
    ]);
    bottom = bottom.max(y + 56);

    let footer = bottom + 8;
    let y = footer + (FOOTER - ROW - 2) / 2;
    // Primary action first, as in Windows 11 dialogs.
    controls.extend([
        (ID_SAVE, (RIGHT - 196, y, 96, ROW + 2)),
        (ID_CANCEL, (RIGHT - 92, y, 92, ROW + 2)),
    ]);
    Layout {
        controls,
        height: footer + FOOTER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The heights of the shortcut note and of the PrintScreen note, hidden to several lines.
    const NOTES: [(i32, i32); 6] = [
        (0, 0),
        (NOTE, 0),
        (4 * NOTE, 0),
        (0, 3 * NOTE),
        (NOTE, 3 * NOTE),
        (4 * NOTE, 3 * NOTE),
    ];

    fn with_notes((hotkey_note, print_screen_note): (i32, i32)) -> Layout {
        arrange(&Measured {
            tabs: [74, 70, 64, 72, 78],
            hotkey_note,
            print_screen_note,
            language_note: 2 * NOTE,
        })
    }

    /// The bounds of a control while no list is open.
    fn bounds(layout: &Layout, id: i32) -> Bounds {
        let (_, (x, y, width, height)) = layout
            .controls
            .iter()
            .find(|(placed, _)| *placed == id)
            .expect("the control is placed");
        (*x, *y, *width, if *height == LIST { ROW } else { *height })
    }

    fn overlap(a: Bounds, b: Bounds) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn every_control_of_the_window_has_one_place() {
        let mut expected: Vec<i32> = ALL_CONTROLS
            .iter()
            .copied()
            .chain(ID_COLOR_FIRST..=ID_COLOR_LAST)
            .chain([ID_THICKNESS_SLIDER, ID_UPDATE_PROGRESS])
            .collect();
        let layout = with_notes((NOTE, NOTE));
        let mut placed: Vec<i32> = layout.controls.iter().map(|(id, _)| *id).collect();
        expected.sort_unstable();
        placed.sort_unstable();
        assert_eq!(placed, expected);
    }

    #[test]
    fn no_control_overlaps_another_one_that_shows_at_the_same_time() {
        for notes in NOTES {
            let layout = with_notes(notes);
            let ids: Vec<i32> = layout.controls.iter().map(|(id, _)| *id).collect();
            for (index, &a) in ids.iter().enumerate() {
                for &b in &ids[index + 1..] {
                    let together = match (tab_of(a), tab_of(b)) {
                        (Some(a), Some(b)) => a == b,
                        _ => true,
                    };
                    assert!(
                        !together || !overlap(bounds(&layout, a), bounds(&layout, b)),
                        "{a} and {b} with notes {notes:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn scrolling_to_the_end_of_the_content_shows_save_and_cancel() {
        for notes in NOTES {
            let layout = with_notes(notes);
            let footer = layout.height - FOOTER;
            for &(id, _) in &layout.controls {
                let (x, y, width, height) = bounds(&layout, id);
                assert!(x >= 0 && x + width <= WIDTH, "{id} is not cut off");
                if in_footer(id) {
                    assert!(y > footer && y + height < layout.height, "{id}");
                } else {
                    assert!(y >= 0 && y + height <= footer, "{id} with {notes:?}");
                }
            }
        }
    }

    #[test]
    fn one_line_of_the_shortcut_note_does_not_resize_the_window() {
        for print_screen_note in [0, 3 * NOTE] {
            let height = |hotkey_note| with_notes((hotkey_note, print_screen_note)).height;
            assert_eq!(height(NOTE), height(0));
            assert_eq!(height(3 * NOTE), height(0) + 2 * NOTE);
        }
    }

    #[test]
    fn the_notes_follow_the_shortcut_and_push_the_next_row_down() {
        let plain = with_notes((0, 0));
        let row = bounds(&plain, ID_HOTKEY_RECORD).1;
        assert_eq!(bounds(&plain, ID_DELAY).1, row + PITCH);
        assert!(
            plain.controls.iter().all(|(id, _)| *id != ID_PRINT_SCREEN),
            "the button belongs to its note"
        );

        let explained = with_notes((NOTE, 3 * NOTE));
        let top = |id| bounds(&explained, id).1;
        let order = [
            ID_HOTKEY_RECORD,
            ID_HOTKEY_NOTE,
            ID_PRINT_SCREEN_NOTE,
            ID_PRINT_SCREEN,
            ID_DELAY,
        ];
        assert!(order.is_sorted_by_key(|id| top(*id)));
        assert_eq!(top(ID_HOTKEY_NOTE), row + ROW, "right under the button");
        assert_eq!(top(ID_DELAY), top(ID_PRINT_SCREEN) + PITCH);
    }
}
