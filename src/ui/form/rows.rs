//! Rows of labelled controls in groups, each group under a heading. Positions are in 96-DPI pixels
//! from the top left of the content, and bounds are those of what shows; [`in_window`] adds the
//! room for the focus ring.
use super::{CONTROL, PAD, scale};

/// Left, top, width and height.
pub type Bounds = (i32, i32, i32, i32);

/// Width of a dialog.
pub const WIDTH: i32 = 420;
/// Height that a dialog shows of its content.
pub const VIEW: i32 = 580;
pub const LEFT: i32 = 28;
const RIGHT: i32 = WIDTH - LEFT;
/// Left and right edge of the rows.
pub const EDGES: (i32, i32) = (LEFT, RIGHT);
/// Width of the rows.
pub const TEXT: i32 = RIGHT - LEFT;
/// Height of a line of body text.
pub const LINE: i32 = 20;
pub const ROW: i32 = 48;
const COMBO: i32 = 168;
/// Width of the text field of a number.
const NUMBER: i32 = 96;
/// Room between a link, a number or a value and the text before it.
const GAP: i32 = 12;
const ABOVE_HEADING: i32 = 24;
const BELOW_HEADING: i32 = 4;

/// The content of a dialog, which grows downwards with every heading and row.
#[derive(Default)]
pub struct Rows {
    /// The controls that show.
    pub controls: Vec<(i32, Bounds)>,
    /// The lines between the rows of a group.
    pub lines: Vec<i32>,
    /// The lower edge of what is there so far.
    pub bottom: i32,
    /// Whether the last addition is a row, which the next one is divided from.
    after_row: bool,
}

impl Rows {
    /// Starts a group of rows.
    pub fn heading(&mut self, id: i32) {
        let top = self.bottom + ABOVE_HEADING;
        self.controls.push((id, (LEFT, top, TEXT, LINE)));
        self.bottom = top + LINE + BELOW_HEADING;
        self.after_row = false;
    }

    /// Adds an empty row of this `height` and returns its top.
    pub fn row(&mut self, height: i32) -> i32 {
        let top = self.bottom;
        if self.after_row {
            // The last pixel of the row above.
            self.lines.push(top - 1);
        }
        self.bottom = top + height;
        self.after_row = true;
        top
    }

    pub fn switch(&mut self, id: i32) {
        let top = self.row(ROW) + (ROW - CONTROL) / 2;
        self.controls.push((id, (LEFT, top, TEXT, CONTROL)));
    }

    /// The label is as high as the combo box, so that rounding moves both texts alike.
    pub fn combo(&mut self, label: i32, id: i32) {
        let top = self.row(ROW) + (ROW - CONTROL) / 2;
        self.controls.extend([
            (label, (LEFT, top, TEXT - COMBO - PAD, CONTROL)),
            (id, (RIGHT - COMBO, top, COMBO, CONTROL)),
        ]);
    }

    /// A label of this `width`, a value at the right and the link after it, whose text has the
    /// width `text`.
    pub fn link(&mut self, [label, value, link]: [i32; 3], width: i32, text: i32) {
        let top = self.row(ROW) + (ROW - LINE) / 2;
        let value_width = before_link(text) - width;
        self.controls.extend([
            (label, (LEFT, top, width, LINE)),
            (value, (LEFT + width, top, value_width, LINE)),
            (link, link_at(top, text)),
        ]);
    }

    /// A label and a link for what it names. The text of the link has the width `text`.
    pub fn action(&mut self, [label, link]: [i32; 2], text: i32) {
        let top = self.row(ROW) + (ROW - LINE) / 2;
        self.controls.extend([
            (label, (LEFT, top, before_link(text), LINE)),
            (link, link_at(top, text)),
        ]);
    }

    /// A label and a text field for a number, with a value of the width `text` between them. One
    /// without a width does not show.
    pub fn number(&mut self, [value, label, field]: [i32; 3], text: i32) {
        let top = self.row(ROW) + (ROW - CONTROL) / 2;
        let mut width = TEXT - NUMBER - GAP;
        if text > 0 {
            width -= text;
            let place = (LEFT + width, top, text, CONTROL);
            self.controls.push((value, place));
            width -= GAP;
        }
        self.controls.extend([
            (label, (LEFT, top, width, CONTROL)),
            (field, (RIGHT - NUMBER, top, NUMBER, CONTROL)),
        ]);
    }

    /// Where the control `id` goes, `None` when it does not show.
    pub fn bounds(&self, id: i32) -> Option<Bounds> {
        let placed = self.controls.iter().find(|(placed, _)| *placed == id);
        placed.map(|(_, bounds)| *bounds)
    }
}

/// The width of the text before a link whose text has the width `link`.
pub const fn before_link(link: i32) -> i32 {
    TEXT - link - GAP
}

/// The bounds of a link at the right edge whose text has the width `text`.
pub const fn link_at(top: i32, text: i32) -> Bounds {
    (RIGHT - text, top, text, LINE)
}

/// The bounds of a control in device pixels. One that is `drawn` has [`PAD`] around what it shows.
/// That room is scaled by itself, as the drawing takes it off again: what shows then has the place
/// of a label with the same `bounds` at every scale.
pub fn in_window(bounds: Bounds, drawn: bool, dpi: u32) -> Bounds {
    let (x, y, width, height) = bounds;
    let room = if drawn { scale(PAD, dpi) } else { 0 };
    (
        scale(x, dpi) - room,
        scale(y, dpi) - room,
        scale(width, dpi) + 2 * room,
        scale(height, dpi) + 2 * room,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two groups, the first of them with a row of each kind, under 100 pixels of other content.
    fn groups() -> Rows {
        let mut rows = Rows {
            bottom: 100,
            ..Rows::default()
        };
        rows.heading(1);
        rows.switch(2);
        rows.combo(3, 4);
        rows.link([5, 6, 7], 132, 48);
        rows.heading(8);
        rows.switch(9);
        rows
    }

    #[test]
    fn a_group_has_a_heading_and_rows_of_48_with_lines_between_them() {
        let rows = groups();
        let expected = [
            // 24 above the heading, 4 below it.
            (1, (28, 124, 364, 20)),
            // Rows from 148, 196 and 244, each with its content in the middle.
            (2, (28, 156, 364, 32)),
            (3, (28, 204, 192, 32)),
            (4, (224, 204, 168, 32)),
            (5, (28, 258, 132, 20)),
            (6, (160, 258, 172, 20)),
            (7, (344, 258, 48, 20)),
            (8, (28, 316, 364, 20)),
            (9, (28, 348, 364, 32)),
        ];
        assert_eq!(rows.controls, expected);
        assert_eq!(rows.lines, [195, 243], "none under the last row of a group");
        assert_eq!(rows.bottom, 388);
        assert_eq!(rows.bounds(7), Some((344, 258, 48, 20)));
        assert_eq!(rows.bounds(10), None);
    }

    #[test]
    fn a_number_has_its_label_on_the_left_and_a_value_beside_it_when_there_is_one() {
        let mut rows = Rows::default();
        rows.number([1, 2, 3], 50);
        rows.number([4, 5, 6], 0);
        rows.action([7, 8], 98);
        let expected = [
            // The field of 96 ends at the margin, 12 after the value, which is 12 after the label.
            (1, (234, 8, 50, 32)),
            (2, (28, 8, 194, 32)),
            (3, (296, 8, 96, 32)),
            (5, (28, 56, 256, 32)),
            (6, (296, 56, 96, 32)),
            (7, (28, 110, 254, 20)),
            (8, (294, 110, 98, 20)),
        ];
        assert_eq!(rows.controls, expected);
        assert_eq!(
            (rows.lines.as_slice(), rows.bottom),
            ([47, 95].as_slice(), 144)
        );
    }

    #[test]
    fn a_drawn_control_and_the_label_beside_it_show_at_the_same_height_at_every_scale() {
        for dpi in 96..=288 {
            let bounds = (344, 258, 48, 20);
            let (x, y, width, height) = in_window(bounds, true, dpi);
            // What the drawing takes off again.
            let room = scale(PAD, dpi);
            let shown = (x + room, y + room, width - 2 * room, height - 2 * room);
            assert_eq!(shown, in_window(bounds, false, dpi), "at {dpi} DPI");
        }
    }
}
