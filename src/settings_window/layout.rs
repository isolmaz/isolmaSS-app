//! Where the controls of the Settings window go: the shortcut with its notes, and under it the
//! settings in the order in which a capture goes.
use super::*;
use crate::ui::form::rows::{LEFT, ROW, Rows, TEXT, before_link, link_at};
use crate::ui::form::{CONTROL, PAD};

/// Top of the key caps.
const TOP: i32 = 18;
pub(super) const KEY_CAP: i32 = 47;
/// From the top of the key caps to the line of text under them.
pub(super) const CAPTION_Y: i32 = KEY_CAP + 12;
/// Height of a line of small text.
pub(super) const SMALL_LINE: i32 = 16;
/// Room above a note and above the button of the PrintScreen option.
const NOTE_GAP: i32 = 8;
const BUTTON: i32 = 192;
/// Width of the label before the folder and before the state of the connection.
const VALUE_LABEL: i32 = 132;
/// Height of the progress of an update check, in the room under the version.
const PROGRESS: i32 = 8;
const BOTTOM: i32 = 16;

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
    /// Whether the format is JPEG, which has a quality.
    pub jpeg: bool,
    /// Whether an update is being looked for or downloaded.
    pub busy: bool,
}

/// Whether the window draws the control `id` itself, with room around what it shows.
pub(super) fn is_drawn(id: i32) -> bool {
    LINK_IDS.contains(&id) || TOGGLES.contains(&id) || id == ID_PRINT_SCREEN
}

/// The content of the window, down to its lower margin.
pub(super) fn arrange(measured: &Measured) -> Rows {
    let mut rows = Rows::default();
    let shortcut_height = CAPTION_Y + SMALL_LINE;
    let shortcut = (LEFT, TOP, TEXT, shortcut_height);
    rows.controls.push((ID_HOTKEY_RECORD, shortcut));
    rows.bottom = TOP + shortcut_height;
    for (id, height) in [
        (ID_HOTKEY_NOTE, measured.hotkey_note),
        (ID_PRINT_SCREEN_NOTE, measured.print_screen_note),
    ] {
        if height > 0 {
            let top = rows.bottom + NOTE_GAP;
            rows.controls.push((id, (LEFT, top, TEXT, height)));
            rows.bottom = top + height;
        }
    }
    if measured.print_screen_note > 0 {
        let top = rows.bottom + NOTE_GAP;
        let button = ((WIDTH - BUTTON) / 2, top, BUTTON, CONTROL);
        rows.controls.push((ID_PRINT_SCREEN, button));
        rows.bottom = top + CONTROL;
    }

    rows.heading(ID_HEADING_CAPTURE);
    rows.switch(ID_WINDOW_SNAP);
    rows.combo(ID_LABEL_MAGNIFIER, ID_MAGNIFIER);

    rows.heading(ID_HEADING_SAVING);
    let folder = [ID_LABEL_FOLDER, ID_FOLDER_LABEL, ID_BROWSE];
    rows.link(folder, VALUE_LABEL, measured.folder_link);
    rows.combo(ID_LABEL_FORMAT, ID_FORMAT);
    if measured.jpeg {
        rows.combo(ID_LABEL_QUALITY, ID_QUALITY);
    }
    rows.switch(ID_SAVE_COPIES);
    rows.switch(ID_NOTIFY_AFTER_SAVE);
    rows.switch(ID_CLOSE_AFTER_ACTION);

    rows.heading(ID_HEADING_SHARING);
    let cloud = [ID_LABEL_CLOUD, ID_CLOUD_STATUS, ID_OPEN_CLOUD];
    rows.link(cloud, VALUE_LABEL, measured.cloud_link);

    rows.heading(ID_HEADING_APP);
    rows.combo(ID_LABEL_LANGUAGE, ID_LANGUAGE);
    rows.combo(ID_LABEL_THEME, ID_THEME);
    rows.switch(ID_START_WITH_WINDOWS);
    rows.switch(ID_CHECK_UPDATES);
    let (check, version) = (measured.check_link, measured.version);
    // The link stands beside the first line of a longer message.
    let top = rows.row(ROW - LINE + version) + (ROW - LINE) / 2;
    let status = (LEFT, top, before_link(check), version);
    rows.controls.push((ID_UPDATE_STATUS, status));
    rows.controls.push((ID_CHECK_UPDATE, link_at(top, check)));
    if measured.busy {
        // Below the room for the focus ring of the link.
        let progress = (LEFT, top + version + PAD, TEXT, PROGRESS);
        rows.controls.push((ID_UPDATE_PROGRESS, progress));
    }
    rows.bottom += BOTTOM;
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form::rows::{Bounds, VIEW, in_window};

    /// What the window looks like when it opens and nothing is wrong.
    const PLAIN: Measured = Measured {
        hotkey_note: 0,
        print_screen_note: 0,
        version: LINE,
        folder_link: 48,
        cloud_link: 36,
        check_link: 42,
        jpeg: false,
        busy: false,
    };
    /// Everything that can show does.
    const FULL: Measured = Measured {
        hotkey_note: 2 * SMALL_LINE,
        print_screen_note: 3 * SMALL_LINE,
        version: 3 * LINE,
        jpeg: true,
        busy: true,
        ..PLAIN
    };

    /// Every mix of what comes and goes, from hidden to several lines, with its layout.
    fn mixes() -> Vec<(Measured, Rows)> {
        let mut mixes = Vec::new();
        for hotkey_note in [0, SMALL_LINE, 5 * SMALL_LINE] {
            for print_screen_note in [0, 3 * SMALL_LINE] {
                for version in [LINE, 3 * LINE] {
                    for flags in 0..4 {
                        let measured = Measured {
                            hotkey_note,
                            print_screen_note,
                            version,
                            jpeg: flags & 1 != 0,
                            busy: flags & 2 != 0,
                            ..PLAIN
                        };
                        mixes.push((measured, arrange(&measured)));
                    }
                }
            }
        }
        mixes
    }

    #[track_caller]
    fn bounds(layout: &Rows, id: i32) -> Bounds {
        layout.bounds(id).expect("the control shows")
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
            // Key caps of 47 at 18, 12 below them a line of 16.
            (ID_HOTKEY_RECORD, (28, 18, 364, 75)),
            // Rows of 48 from 141.
            (ID_HEADING_CAPTURE, (28, 117, 364, 20)),
            (ID_WINDOW_SNAP, (28, 149, 364, 32)),
            (ID_LABEL_MAGNIFIER, (28, 197, 192, 32)),
            (ID_MAGNIFIER, (224, 197, 168, 32)),
            // From 285.
            (ID_HEADING_SAVING, (28, 261, 364, 20)),
            (ID_LABEL_FOLDER, (28, 299, 132, 20)),
            (ID_FOLDER_LABEL, (160, 299, 172, 20)),
            (ID_BROWSE, (344, 299, 48, 20)),
            (ID_LABEL_FORMAT, (28, 341, 192, 32)),
            (ID_FORMAT, (224, 341, 168, 32)),
            (ID_SAVE_COPIES, (28, 389, 364, 32)),
            (ID_NOTIFY_AFTER_SAVE, (28, 437, 364, 32)),
            (ID_CLOSE_AFTER_ACTION, (28, 485, 364, 32)),
            // From 573.
            (ID_HEADING_SHARING, (28, 549, 364, 20)),
            (ID_LABEL_CLOUD, (28, 587, 132, 20)),
            (ID_CLOUD_STATUS, (160, 587, 184, 20)),
            (ID_OPEN_CLOUD, (356, 587, 36, 20)),
            // From 669.
            (ID_HEADING_APP, (28, 645, 364, 20)),
            (ID_LABEL_LANGUAGE, (28, 677, 192, 32)),
            (ID_LANGUAGE, (224, 677, 168, 32)),
            (ID_LABEL_THEME, (28, 725, 192, 32)),
            (ID_THEME, (224, 725, 168, 32)),
            (ID_START_WITH_WINDOWS, (28, 773, 364, 32)),
            (ID_CHECK_UPDATES, (28, 821, 364, 32)),
            (ID_UPDATE_STATUS, (28, 875, 310, 20)),
            (ID_CHECK_UPDATE, (350, 875, 42, 20)),
        ];
        // The places also stand in the order of Tab.
        assert_eq!(layout.controls, expected);
        assert_eq!(layout.lines, [188, 332, 380, 428, 476, 716, 764, 812, 860]);
        assert_eq!(layout.bottom, 925);

        let (_, top, _, height) = bounds(&layout, ID_HEADING_SHARING);
        assert!(top + height <= VIEW, "it is whole at the lower edge");
        let (_, below, ..) = bounds(&layout, ID_LABEL_CLOUD);
        assert!(below >= VIEW, "what it names is still to come");
    }

    #[test]
    fn the_quality_is_a_row_under_the_format_for_jpeg_only() {
        let png = arrange(&PLAIN);
        let jpeg = arrange(&Measured {
            jpeg: true,
            ..PLAIN
        });
        assert_eq!(png.bounds(ID_QUALITY), None);
        assert_eq!(png.bounds(ID_LABEL_QUALITY), None);
        assert_eq!(bounds(&jpeg, ID_LABEL_QUALITY), (28, 389, 192, 32));
        assert_eq!(bounds(&jpeg, ID_QUALITY), (224, 389, 168, 32));
        let (_, format, ..) = bounds(&png, ID_FORMAT);
        for &(id, (x, y, width, height)) in &png.controls {
            let moved = if y > format { 48 } else { 0 };
            assert_eq!(bounds(&jpeg, id), (x, y + moved, width, height), "{id}");
        }
        assert_eq!(jpeg.bottom, png.bottom + 48);
    }

    #[test]
    fn no_control_overlaps_another_one_or_is_crossed_by_a_line() {
        for (measured, layout) in mixes() {
            for (index, &(a, bounds)) in layout.controls.iter().enumerate() {
                let place = in_window(bounds, is_drawn(a), 96);
                for &(b, other) in &layout.controls[index + 1..] {
                    let other = in_window(other, is_drawn(b), 96);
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
                let (_, y, _, height) = in_window(bounds, is_drawn(id), 96);
                assert!(width > 0 && height > 0 && y > 0, "{id} with {measured:?}");
                assert!(y + height <= layout.bottom - 6, "{id} with {measured:?}");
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
            assert_eq!(layout.bottom, plain.bottom + expected);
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
            let above_the_rows = order.iter().take_while(|id| **id != ID_WINDOW_SNAP);
            assert!(above_the_rows.is_sorted_by_key(|id| top(*id)));
        }
    }

    #[test]
    fn the_last_row_grows_with_the_status_and_has_room_for_the_progress() {
        for version in [LINE, 3 * LINE] {
            let idle = arrange(&Measured { version, ..PLAIN });
            let busy = arrange(&Measured {
                version,
                busy: true,
                ..PLAIN
            });
            assert_eq!(idle.bounds(ID_UPDATE_PROGRESS), None);
            let (_, status, _, height) = bounds(&busy, ID_UPDATE_STATUS);
            assert_eq!(height, version, "all lines of the status show");
            assert_eq!(bounds(&busy, ID_UPDATE_PROGRESS).1, status + height + 4);
            assert_eq!(busy.bottom, idle.bottom);
            assert_eq!(busy.bottom, arrange(&PLAIN).bottom + version - 20);
            let link = bounds(&busy, ID_CHECK_UPDATE);
            assert_eq!((link.1, link.3), (status, 20), "beside the first line");
        }
    }
}
