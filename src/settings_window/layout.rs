//! Where the controls of the Settings window go, in 96-DPI pixels from the top left of its content.
//! The bounds are those of what shows; [`in_window`] adds the room for the focus ring.
use super::*;

/// Left, top, width and height.
type Bounds = (i32, i32, i32, i32);
/// Top and height of a row.
type Row = (i32, i32);

pub(super) const WIDTH: i32 = 420;
const LEFT: i32 = 28;
const RIGHT: i32 = WIDTH - LEFT;
/// Left and right edge of the rows.
pub(super) const EDGES: (i32, i32) = (LEFT, RIGHT);
/// Width of the rows, which the notes wrap to.
pub(super) const TEXT: i32 = RIGHT - LEFT;
/// Room that a drawn control has around what it shows, for its focus ring.
pub(super) const PAD: i32 = 4;

/// Top of the key caps.
const TOP: i32 = 30;
pub(super) const KEY_CAP: i32 = 47;
/// From the top of the key caps to the line of text under them.
pub(super) const CAPTION_Y: i32 = KEY_CAP + 12;
/// Height of a line of small and of body text.
pub(super) const SMALL_LINE: i32 = 16;
const LINE: i32 = 20;
/// Room above a note and above the button of the PrintScreen option.
const NOTE_GAP: i32 = 8;
/// Room between the shortcut with its notes and the rows.
const SHORTCUT_END: i32 = 26;

const ROW: i32 = 48;
const MORE_ROW: i32 = 52;
/// Height of a row that "More settings" shows.
const OPEN_ROW: i32 = 44;
/// Height of a combo box, a button and a switch with its label.
pub(super) const CONTROL: i32 = 32;
const BUTTON: i32 = 192;
/// Width of the magnifier's combo box, and of those that "More settings" shows.
const COMBO: i32 = 96;
const WIDE_COMBO: i32 = 168;
/// Width of the label before a value and a link.
const VALUE_LABEL: i32 = 132;
/// Room between a link and the text before it.
const LINK_GAP: i32 = 12;

/// Room between the rows and the version, and between the version and the progress of a check.
const VERSION_GAP: i32 = 6;
const PROGRESS: i32 = 8;
const BOTTOM: i32 = 20;

/// The rows that "More settings" shows: a label with a combo box, or a switch.
pub(super) const OPEN_ROWS: [(Option<i32>, i32); 8] = [
    (Some(ID_LABEL_FORMAT), ID_FORMAT),
    (Some(ID_LABEL_QUALITY), ID_QUALITY),
    (None, ID_CLOSE_AFTER_ACTION),
    (None, ID_NOTIFY_AFTER_SAVE),
    (None, ID_WINDOW_SNAP),
    (Some(ID_LABEL_THEME), ID_THEME),
    (Some(ID_LABEL_LANGUAGE), ID_LANGUAGE),
    (None, ID_CHECK_UPDATES),
];

/// What the layout depends on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Measured {
    /// Heights of the notes under the shortcut, 0 while there is none.
    pub hotkey_note: i32,
    pub print_screen_note: i32,
    /// Height of the version with the update status.
    pub version: i32,
    /// Widths of the texts of the links.
    pub folder_link: i32,
    pub cloud_link: i32,
    pub check_link: i32,
    /// Whether "More settings" is open.
    pub open: bool,
    /// Whether the format is JPEG, which has a quality.
    pub jpeg: bool,
    /// Whether an update is being looked for or downloaded.
    pub busy: bool,
}

pub(super) struct Layout {
    /// The controls that show.
    pub controls: Vec<(i32, Bounds)>,
    /// The lines between the rows.
    pub lines: Vec<i32>,
    /// Height of the content.
    pub height: i32,
}

/// The width of the text before a link whose text has the width `link`.
pub(super) const fn before_link(link: i32) -> i32 {
    TEXT - link - LINK_GAP
}

/// Whether the window draws the control `id` itself, with [`PAD`] around what it shows.
fn is_drawn(id: i32) -> bool {
    LINK_IDS.contains(&id) || TOGGLES.contains(&id) || matches!(id, ID_MORE | ID_PRINT_SCREEN)
}

/// The bounds of the control `id` in device pixels. The room around a drawn control is scaled by
/// itself, as `style` takes it off again: what shows then has the place of a label with the same
/// `bounds` at every scale.
pub(super) fn in_window(id: i32, bounds: Bounds, dpi: u32) -> Bounds {
    let (x, y, width, height) = bounds;
    let room = if is_drawn(id) { scale(PAD, dpi) } else { 0 };
    (
        scale(x, dpi) - room,
        scale(y, dpi) - room,
        scale(width, dpi) + 2 * room,
        scale(height, dpi) + 2 * room,
    )
}

/// The top of something of this `height` in the middle of the row.
fn middle((top, row): Row, height: i32) -> i32 {
    top + (row - height) / 2
}

/// The label is as high as the combo box, so that rounding moves both texts alike.
fn labelled_combo([label, combo]: [i32; 2], row: Row, width: i32) -> [(i32, Bounds); 2] {
    let top = middle(row, CONTROL);
    [
        (label, (LEFT, top, TEXT - width - PAD, CONTROL)),
        (combo, (RIGHT - width, top, width, CONTROL)),
    ]
}

fn switch(id: i32, row: Row) -> (i32, Bounds) {
    (id, (LEFT, middle(row, CONTROL), TEXT, CONTROL))
}

/// A label, a value at the right and the link after it, whose text has the width `text`.
fn linked([label, value, link]: [i32; 3], row: Row, text: i32) -> [(i32, Bounds); 3] {
    let top = middle(row, LINE);
    let value_x = LEFT + VALUE_LABEL;
    let value_width = before_link(text) - VALUE_LABEL;
    [
        (label, (LEFT, top, VALUE_LABEL, LINE)),
        (value, (value_x, top, value_width, LINE)),
        (link, (RIGHT - text, top, text, LINE)),
    ]
}

pub(super) fn arrange(measured: &Measured) -> Layout {
    let mut controls = Vec::with_capacity(ALL_CONTROLS.len());
    let mut lines = Vec::new();

    let shortcut_height = CAPTION_Y + SMALL_LINE;
    controls.push((ID_HOTKEY_RECORD, (LEFT, TOP, TEXT, shortcut_height)));
    let mut y = TOP + shortcut_height;
    for (id, height) in [
        (ID_HOTKEY_NOTE, measured.hotkey_note),
        (ID_PRINT_SCREEN_NOTE, measured.print_screen_note),
    ] {
        if height > 0 {
            controls.push((id, (LEFT, y + NOTE_GAP, TEXT, height)));
            y += NOTE_GAP + height;
        }
    }
    if measured.print_screen_note > 0 {
        let button = ((WIDTH - BUTTON) / 2, y + NOTE_GAP, BUTTON, CONTROL);
        controls.push((ID_PRINT_SCREEN, button));
        y += NOTE_GAP + CONTROL;
    }
    y += SHORTCUT_END;

    let rows = [0, 1, 2, 3, 4].map(|index| (y + index * ROW, ROW));
    let [folder, magnifier, save_copies, start, cloud] = rows;
    controls.extend(linked(
        [ID_LABEL_FOLDER, ID_FOLDER_LABEL, ID_BROWSE],
        folder,
        measured.folder_link,
    ));
    controls.extend(labelled_combo(
        [ID_LABEL_MAGNIFIER, ID_MAGNIFIER],
        magnifier,
        COMBO,
    ));
    controls.push(switch(ID_SAVE_COPIES, save_copies));
    controls.push(switch(ID_START_WITH_WINDOWS, start));
    controls.extend(linked(
        [ID_LABEL_CLOUD, ID_CLOUD_STATUS, ID_OPEN_CLOUD],
        cloud,
        measured.cloud_link,
    ));
    // Each row has its line as its last pixel.
    lines.extend(rows.map(|(top, height)| top + height - 1));
    y += ROW * rows.len() as i32;

    // With the room for its focus ring it fills the row.
    controls.push((ID_MORE, (LEFT, y + PAD, TEXT, MORE_ROW - 2 * PAD)));
    y += MORE_ROW;
    if measured.open {
        let shown = OPEN_ROWS
            .into_iter()
            .filter(|(_, id)| *id != ID_QUALITY || measured.jpeg);
        for (index, (label, id)) in shown.enumerate() {
            if index > 0 {
                lines.push(y - 1);
            }
            let row = (y, OPEN_ROW);
            match label {
                Some(label) => controls.extend(labelled_combo([label, id], row, WIDE_COMBO)),
                None => controls.push(switch(id, row)),
            }
            y += OPEN_ROW;
        }
    }

    y += VERSION_GAP;
    let check = measured.check_link;
    controls.extend([
        (
            ID_UPDATE_STATUS,
            (LEFT, y, before_link(check), measured.version),
        ),
        (ID_CHECK_UPDATE, (RIGHT - check, y, check, SMALL_LINE)),
    ]);
    y += measured.version;
    if measured.busy {
        let progress = (LEFT, y + VERSION_GAP, TEXT, PROGRESS);
        controls.push((ID_UPDATE_PROGRESS, progress));
    }
    Layout {
        controls,
        lines,
        height: y + BOTTOM,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the window looks like when it opens and nothing is wrong.
    const PLAIN: Measured = Measured {
        hotkey_note: 0,
        print_screen_note: 0,
        version: SMALL_LINE,
        folder_link: 48,
        cloud_link: 36,
        check_link: 42,
        open: false,
        jpeg: false,
        busy: false,
    };
    /// Everything that can show does.
    const FULL: Measured = Measured {
        hotkey_note: 2 * SMALL_LINE,
        print_screen_note: 3 * SMALL_LINE,
        version: 3 * SMALL_LINE,
        open: true,
        jpeg: true,
        busy: true,
        ..PLAIN
    };

    /// Every mix of what comes and goes, from hidden to several lines, with its layout.
    fn mixes() -> Vec<(Measured, Layout)> {
        let mut mixes = Vec::new();
        for hotkey_note in [0, SMALL_LINE, 5 * SMALL_LINE] {
            for print_screen_note in [0, 3 * SMALL_LINE] {
                for version in [SMALL_LINE, 3 * SMALL_LINE] {
                    for flags in 0..8 {
                        let measured = Measured {
                            hotkey_note,
                            print_screen_note,
                            version,
                            open: flags & 1 != 0,
                            jpeg: flags & 2 != 0,
                            busy: flags & 4 != 0,
                            ..PLAIN
                        };
                        mixes.push((measured, arrange(&measured)));
                    }
                }
            }
        }
        mixes
    }

    fn place(layout: &Layout, id: i32) -> Option<Bounds> {
        let placed = layout.controls.iter().find(|(placed, _)| *placed == id);
        placed.map(|(_, bounds)| *bounds)
    }

    #[track_caller]
    fn bounds(layout: &Layout, id: i32) -> Bounds {
        place(layout, id).expect("the control shows")
    }

    fn overlap(a: Bounds, b: Bounds) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn every_control_of_the_window_has_one_place() {
        let mut expected = ALL_CONTROLS.to_vec();
        let mut placed: Vec<i32> = arrange(&FULL).controls.iter().map(|(id, _)| *id).collect();
        expected.sort_unstable();
        placed.sort_unstable();
        assert_eq!(placed, expected);
    }

    #[test]
    fn the_window_opens_as_in_the_design() {
        let layout = arrange(&PLAIN);
        let expected = [
            // Key caps of 47 at 30, 12 below them a line of 16.
            (ID_HOTKEY_RECORD, (28, 30, 364, 75)),
            // Rows of 48 from 131.
            (ID_LABEL_FOLDER, (28, 145, 132, 20)),
            (ID_FOLDER_LABEL, (160, 145, 172, 20)),
            (ID_BROWSE, (344, 145, 48, 20)),
            (ID_LABEL_MAGNIFIER, (28, 187, 264, 32)),
            (ID_MAGNIFIER, (296, 187, 96, 32)),
            (ID_SAVE_COPIES, (28, 235, 364, 32)),
            (ID_START_WITH_WINDOWS, (28, 283, 364, 32)),
            (ID_LABEL_CLOUD, (28, 337, 132, 20)),
            (ID_CLOUD_STATUS, (160, 337, 184, 20)),
            (ID_OPEN_CLOUD, (356, 337, 36, 20)),
            // A row of 52 from 371, then the version.
            (ID_MORE, (28, 375, 364, 44)),
            (ID_UPDATE_STATUS, (28, 429, 310, 16)),
            (ID_CHECK_UPDATE, (350, 429, 42, 16)),
        ];
        for (id, expected) in expected {
            assert_eq!(bounds(&layout, id), expected, "{id}");
        }
        assert_eq!(layout.controls.len(), expected.len(), "nothing else shows");
        let more = in_window(ID_MORE, bounds(&layout, ID_MORE), 96);
        assert_eq!(more, (24, 371, 372, 52), "all of the row reacts to a click");
        assert_eq!(layout.lines, [178, 226, 274, 322, 370]);
        assert_eq!(layout.height, 465);
    }

    #[test]
    fn more_settings_adds_rows_of_44_and_moves_only_the_version() {
        let expected = [
            ID_FORMAT,
            ID_QUALITY,
            ID_CLOSE_AFTER_ACTION,
            ID_NOTIFY_AFTER_SAVE,
            ID_WINDOW_SNAP,
            ID_THEME,
            ID_LANGUAGE,
            ID_CHECK_UPDATES,
        ];
        let closed = arrange(&PLAIN);
        for jpeg in [false, true] {
            let open = arrange(&Measured {
                open: true,
                jpeg,
                ..PLAIN
            });
            let rows: Vec<i32> = expected
                .into_iter()
                .filter(|id| *id != ID_QUALITY || jpeg)
                .collect();
            for (index, id) in rows.iter().enumerate() {
                assert_eq!(place(&closed, *id), None);
                let (_, y, _, height) = bounds(&open, *id);
                // From the end of the row "More settings".
                let row = 423 + 44 * index as i32;
                assert_eq!(2 * y + height, 2 * row + 44, "{id} is in the middle");
            }
            assert_eq!(place(&open, ID_QUALITY).is_some(), jpeg);
            assert_eq!(place(&open, ID_LABEL_QUALITY).is_some(), jpeg);

            let added = 44 * rows.len() as i32;
            assert_eq!(open.height, closed.height + added);
            for &(id, (x, y, width, height)) in &closed.controls {
                let moved = if matches!(id, ID_UPDATE_STATUS | ID_CHECK_UPDATE) {
                    added
                } else {
                    0
                };
                assert_eq!(bounds(&open, id), (x, y + moved, width, height), "{id}");
            }
        }
    }

    #[test]
    fn no_control_overlaps_another_one_or_is_crossed_by_a_line() {
        for (measured, layout) in mixes() {
            for (index, &(a, bounds)) in layout.controls.iter().enumerate() {
                let place = in_window(a, bounds, 96);
                for &(b, other) in &layout.controls[index + 1..] {
                    let other = in_window(b, other, 96);
                    assert!(!overlap(place, other), "{a} and {b} with {measured:?}");
                }
                let (_, y, _, height) = place;
                for line in &layout.lines {
                    assert!(!(y..y + height).contains(line), "{a} with {measured:?}");
                }
            }
        }
    }

    #[test]
    fn the_window_shows_all_of_every_control_between_its_margins() {
        for (measured, layout) in mixes() {
            for &(id, bounds) in &layout.controls {
                let (x, _, width, _) = bounds;
                assert!(x >= 28 && x + width <= 392, "{id} with {measured:?}");
                let (_, y, _, height) = in_window(id, bounds, 96);
                assert!(width > 0 && height > 0 && y > 0, "{id} with {measured:?}");
                assert!(y + height <= layout.height - 6, "{id} with {measured:?}");
            }
        }
    }

    #[test]
    fn a_label_and_what_shows_beside_it_have_the_same_height_and_top_at_every_scale() {
        let layout = arrange(&Measured {
            open: true,
            jpeg: true,
            ..PLAIN
        });
        for dpi in 96..=288 {
            let shown = |id| {
                let (_, y, _, height) = in_window(id, bounds(&layout, id), dpi);
                // What `style` takes off a control that it draws.
                let room = if is_drawn(id) { scale(PAD, dpi) } else { 0 };
                (y + room, height - 2 * room)
            };
            for (label, control) in [
                (ID_LABEL_FOLDER, ID_BROWSE),
                (ID_FOLDER_LABEL, ID_BROWSE),
                (ID_LABEL_MAGNIFIER, ID_MAGNIFIER),
                (ID_LABEL_CLOUD, ID_OPEN_CLOUD),
                (ID_CLOUD_STATUS, ID_OPEN_CLOUD),
                (ID_LABEL_FORMAT, ID_FORMAT),
                (ID_LABEL_QUALITY, ID_QUALITY),
                (ID_LABEL_THEME, ID_THEME),
                (ID_LABEL_LANGUAGE, ID_LANGUAGE),
                (ID_UPDATE_STATUS, ID_CHECK_UPDATE),
            ] {
                assert_eq!(shown(label), shown(control), "{label} at {dpi} DPI");
            }
        }
    }

    #[test]
    fn the_notes_stand_under_the_shortcut_and_push_the_rest_down() {
        let plain = arrange(&PLAIN);
        for (hotkey_note, print_screen_note, expected) in [
            (16, 0, 8 + 16),
            (48, 0, 8 + 48),
            // The option of Windows comes with a button of 32.
            (0, 48, 8 + 48 + 8 + 32),
            (16, 48, 8 + 16 + 8 + 48 + 8 + 32),
        ] {
            let layout = arrange(&Measured {
                hotkey_note,
                print_screen_note,
                ..PLAIN
            });
            assert_eq!(layout.height, plain.height + expected);
            for &(id, (_, y, ..)) in &plain.controls {
                let moved = if id == ID_HOTKEY_RECORD { 0 } else { expected };
                assert_eq!(bounds(&layout, id).1, y + moved, "{id}");
            }
            let order: Vec<i32> = layout.controls.iter().map(|(id, _)| *id).collect();
            let shown = |id| order.contains(&id);
            assert_eq!(shown(ID_HOTKEY_NOTE), hotkey_note > 0);
            assert_eq!(shown(ID_PRINT_SCREEN_NOTE), print_screen_note > 0);
            assert_eq!(shown(ID_PRINT_SCREEN), print_screen_note > 0);
            let top = |id| bounds(&layout, id).1;
            let above_the_rows = order.iter().take_while(|id| **id != ID_LABEL_FOLDER);
            assert!(above_the_rows.is_sorted_by_key(|id| top(*id)));
        }
    }

    #[test]
    fn the_progress_shows_under_the_version_without_resizing_the_window() {
        for version in [SMALL_LINE, 3 * SMALL_LINE] {
            let idle = arrange(&Measured { version, ..PLAIN });
            let busy = arrange(&Measured {
                version,
                busy: true,
                ..PLAIN
            });
            assert_eq!(place(&idle, ID_UPDATE_PROGRESS), None);
            let (_, status, _, height) = bounds(&busy, ID_UPDATE_STATUS);
            assert_eq!(height, version, "all lines of the status show");
            assert_eq!(bounds(&busy, ID_UPDATE_PROGRESS).1, status + height + 6);
            assert_eq!(busy.height, idle.height);
        }
    }
}
