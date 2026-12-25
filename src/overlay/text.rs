use crate::capture::Rect;
use std::borrow::Cow;
use std::ops::Range;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{DEFAULT_CHARSET, LOGFONTW};

/// The few `imm32` calls needed here; the `windows` crate exposes them only behind the
/// `Win32_UI_Input_Ime` feature.
mod ime {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::LOGFONTW;

    pub const CFS_POINT: u32 = 0x0002;
    pub const GCS_COMPSTR: u32 = 0x0008;
    pub const IACE_DEFAULT: u32 = 0x0010;
    pub const NI_COMPOSITIONSTR: u32 = 0x0015;
    pub const CPS_CANCEL: u32 = 0x0004;

    #[repr(C)]
    pub struct CompositionForm {
        pub style: u32,
        pub current_pos: POINT,
        pub area: RECT,
    }

    #[link(name = "imm32")]
    unsafe extern "system" {
        pub fn ImmGetContext(hwnd: HWND) -> *mut c_void;
        pub fn ImmReleaseContext(hwnd: HWND, himc: *mut c_void) -> i32;
        pub fn ImmSetCompositionWindow(himc: *mut c_void, form: *const CompositionForm) -> i32;
        pub fn ImmSetCompositionFontW(himc: *mut c_void, font: *const LOGFONTW) -> i32;
        pub fn ImmAssociateContextEx(hwnd: HWND, himc: *mut c_void, flags: u32) -> i32;
        pub fn ImmGetCompositionStringW(
            himc: *mut c_void,
            index: u32,
            buffer: *mut c_void,
            bytes: u32,
        ) -> i32;
        pub fn ImmNotifyIME(himc: *mut c_void, action: u32, index: u32, value: u32) -> i32;
        #[cfg(test)]
        pub fn ImmGetCompositionWindow(himc: *mut c_void, form: *mut CompositionForm) -> i32;
    }
}

/// Turns the input method of `hwnd` on or off.
pub(super) fn enable_ime(hwnd: HWND, enabled: bool) {
    // Without a context and flags the call detaches the one the window has.
    let flags = if enabled { ime::IACE_DEFAULT } else { 0 };
    unsafe {
        let _ = ime::ImmAssociateContextEx(hwnd, std::ptr::null_mut(), flags);
    }
}

/// Ends the composition in `hwnd` and returns the text it had come to, empty without one. The
/// input method drops its copy, so the text cannot arrive a second time.
pub(super) fn take_composition(hwnd: HWND) -> String {
    // A window whose input method is off has no context; every call then fails harmlessly.
    let context = unsafe { ime::ImmGetContext(hwnd) };
    let text = composition_text(|buffer| unsafe {
        ime::ImmGetCompositionStringW(
            context,
            ime::GCS_COMPSTR,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(buffer) as u32,
        )
    });
    unsafe {
        let _ = ime::ImmNotifyIME(context, ime::NI_COMPOSITIONSTR, ime::CPS_CANCEL, 0);
        let _ = ime::ImmReleaseContext(hwnd, context);
    }
    text
}

/// The text `read` gives for a composition. Like `ImmGetCompositionStringW`, `read` fills the
/// buffer and returns the size of the text in bytes, whatever fits, or a negative error.
fn composition_text(mut read: impl FnMut(&mut [u16]) -> i32) -> String {
    let units = |bytes: i32| usize::try_from(bytes).unwrap_or(0) / 2;
    let mut text = vec![0; units(read(&mut []))];
    let length = units(read(&mut text)).min(text.len());
    String::from_utf16_lossy(&text[..length])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Space
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

/// Start of the word before `caret`: the spaces left of it are skipped, then one run of
/// word characters or of punctuation.
fn word_start(chars: &[char], caret: usize) -> usize {
    let mut at = caret.min(chars.len());
    while at > 0 && char_class(chars[at - 1]) == CharClass::Space {
        at -= 1;
    }
    if at > 0 {
        let class = char_class(chars[at - 1]);
        while at > 0 && char_class(chars[at - 1]) == class {
            at -= 1;
        }
    }
    at
}

/// Start of the word after `caret`: the rest of the current run is skipped, then the
/// spaces that follow it.
fn next_word_start(chars: &[char], caret: usize) -> usize {
    let mut at = caret.min(chars.len());
    if at < chars.len() && char_class(chars[at]) != CharClass::Space {
        let class = char_class(chars[at]);
        while at < chars.len() && char_class(chars[at]) == class {
            at += 1;
        }
    }
    while at < chars.len() && char_class(chars[at]) == CharClass::Space {
        at += 1;
    }
    at
}

/// Character boundary nearest to `x` (distance from the text origin) among `0..=count`.
/// `prefix_width(n)` is the width of the first `n` characters and never decreases with `n`.
fn nearest_boundary(count: usize, x: i32, prefix_width: impl Fn(usize) -> i32) -> usize {
    if x <= 0 {
        return 0;
    }
    // Smallest boundary whose prefix reaches `x`; `count` when the click is past the end.
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = (low + high) / 2;
        if prefix_width(middle) >= x {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    if low > 0 && x - prefix_width(low - 1) < prefix_width(low) - x {
        low - 1
    } else {
        low
    }
}

/// Width of the first `columns` characters of one `line`.
fn columns_width(line: &str, columns: usize, font_size: i32) -> i32 {
    let end = line
        .char_indices()
        .nth(columns)
        .map_or(line.len(), |(index, _)| index);
    if end == 0 {
        0
    } else {
        crate::drawing::measure_text(&line[..end], font_size).0
    }
}

/// Text as the editor stores it: line breaks as LF (CRLF and CR are one break each) and
/// tabs as four spaces.
fn normalize(text: &str) -> Cow<'_, str> {
    if text.contains(['\r', '\t']) {
        Cow::Owned(
            text.replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\t', "    "),
        )
    } else {
        Cow::Borrowed(text)
    }
}

/// Air between the text and the frame drawn around the box being edited.
pub(super) fn text_box_margin(dpi: u32) -> i32 {
    (4 * dpi as i32 / 96).max(1)
}

/// Longest pause between two characters typed into the same undo step.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

/// The position of the caret and the other end of the selection.
type Caret = (usize, Option<usize>);

/// One undo step: the text `inserted` at byte `at` in place of `removed`.
#[derive(Debug, Clone)]
struct TextChange {
    at: usize,
    removed: String,
    inserted: String,
    before: Caret,
    after: Caret,
}

/// Everything the picture of a text box depends on.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextLook {
    pos: (i32, i32),
    text: String,
    color: [u8; 4],
    font_size: i32,
    background: bool,
    caret: Option<usize>,
    selection: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct TextEditState {
    pub pos: (i32, i32),
    /// Lines separated by `\n`.
    pub text: String,
    pub(super) original_text: String,
    pub caret: usize,
    pub color: [u8; 4],
    pub font_size: i32,
    /// Draws the box behind the text, which is then black or white.
    pub background: bool,
    pub editing_id: Option<usize>,
    pub caret_visible: bool,
    pub anchor: Option<usize>,
    pending_surrogate: Option<u16>,
    undo: Vec<TextChange>,
    redo: Vec<TextChange>,
    /// When the last character was typed, while the last undo step is the typing it went to.
    typed: Option<Instant>,
}

impl TextEditState {
    pub fn new(
        pos: (i32, i32),
        text: String,
        color: [u8; 4],
        font_size: i32,
        editing_id: Option<usize>,
    ) -> Self {
        let caret = text.chars().count();
        let original_text = text.clone();
        Self {
            pos,
            text,
            original_text,
            caret,
            color,
            font_size,
            background: false,
            editing_id,
            caret_visible: true,
            anchor: None,
            pending_surrogate: None,
            undo: Vec::new(),
            redo: Vec::new(),
            typed: None,
        }
    }

    pub(super) fn look(&self) -> TextLook {
        TextLook {
            pos: self.pos,
            text: self.text.clone(),
            color: self.color,
            font_size: self.font_size,
            background: self.background,
            caret: self.caret_visible.then_some(self.caret),
            selection: self.selection(),
        }
    }

    /// The same box with the background box on or off.
    pub fn with_background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }

    /// Replaces the bytes `range` of the text by `inserted` as one undo step, and puts the
    /// caret behind it.
    fn replace(&mut self, range: Range<usize>, inserted: &str) {
        let before = (self.caret, self.anchor);
        let removed = self.text[range.clone()].to_owned();
        let at = range.start;
        self.text.replace_range(range, inserted);
        self.caret = self.text[..at + inserted.len()].chars().count();
        self.anchor = None;
        self.caret_visible = true;
        self.undo.push(TextChange {
            at,
            removed,
            inserted: inserted.to_owned(),
            before,
            after: (self.caret, None),
        });
        self.redo.clear();
        self.typed = None;
    }

    pub fn undo(&mut self) {
        if let Some(change) = self.undo.pop() {
            let inserted = change.at..change.at + change.inserted.len();
            self.text.replace_range(inserted, &change.removed);
            (self.caret, self.anchor) = change.before;
            self.caret_visible = true;
            self.typed = None;
            self.redo.push(change);
        }
    }

    pub fn redo(&mut self) {
        if let Some(change) = self.redo.pop() {
            let removed = change.at..change.at + change.removed.len();
            self.text.replace_range(removed, &change.inserted);
            (self.caret, self.anchor) = change.after;
            self.caret_visible = true;
            self.typed = None;
            self.undo.push(change);
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        let text = normalize(text);
        let text: &str = &text;
        if text.is_empty() {
            return;
        }
        let range = self.selected_bytes().unwrap_or_else(|| {
            let at = self.byte_index(self.caret);
            at..at
        });
        let available = 16_384usize.saturating_sub(self.text.len() - range.len());
        let mut end = text.len().min(available);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end > 0 {
            self.replace(range, &text[..end]);
        }
    }

    /// Types `ch` at the time `now`. Without a pause, the characters of a word and the spaces
    /// after it are one undo step.
    fn type_char(&mut self, ch: char, now: Instant) {
        let steps = self.undo.len();
        let goes_on = self
            .typed
            .is_some_and(|last| now.saturating_duration_since(last) < TYPING_PAUSE);
        self.insert_text(ch.encode_utf8(&mut [0; 4]));
        if self.undo.len() == steps {
            // The text is full.
            return;
        }
        if goes_on && let [.., word, typed] = self.undo.as_mut_slice() {
            let next_word = !ch.is_whitespace() && word.inserted.ends_with(char::is_whitespace);
            let behind = typed.removed.is_empty() && typed.at == word.at + word.inserted.len();
            if behind && !next_word {
                word.inserted.push_str(&typed.inserted);
                word.after = typed.after;
                self.undo.pop();
            }
        }
        self.typed = Some(now);
    }

    pub fn insert_char(&mut self, ch: char) {
        self.type_char(ch, Instant::now());
    }

    /// Removes the selection or, without one, the characters between `from` and `to`; false
    /// when there is nothing to remove.
    fn remove(&mut self, from: usize, to: usize) -> bool {
        let range = self
            .selected_bytes()
            .unwrap_or_else(|| self.byte_index(from)..self.byte_index(to));
        if range.is_empty() {
            return false;
        }
        self.replace(range, "");
        true
    }

    pub fn backspace(&mut self) -> bool {
        let caret = self.caret.min(self.text.chars().count());
        self.remove(caret.saturating_sub(1), caret)
    }

    pub fn delete(&mut self) -> bool {
        self.remove(self.caret, self.caret + 1)
    }

    pub fn move_left(&mut self) -> bool {
        if self.caret > 0 {
            self.caret -= 1;
            self.caret_visible = true;
            true
        } else {
            false
        }
    }

    pub fn move_right(&mut self) -> bool {
        if self.caret < self.text.chars().count() {
            self.caret += 1;
            self.caret_visible = true;
            true
        } else {
            false
        }
    }

    /// One character left or right. Without `extend`, a selection collapses to the edge
    /// in that direction instead of moving from the caret.
    pub fn step(&mut self, forward: bool, extend: bool) {
        if !extend && let Some(range) = self.selection() {
            self.move_to(if forward { range.end } else { range.start }, false);
        } else {
            let target = if forward {
                self.caret + 1
            } else {
                self.caret.saturating_sub(1)
            };
            self.move_to(target, extend);
        }
    }

    /// Jumps to the start of the previous or next word.
    pub fn move_word(&mut self, forward: bool, extend: bool) {
        let chars: Vec<char> = self.text.chars().collect();
        let caret = self.caret.min(chars.len());
        let target = if forward {
            next_word_start(&chars, caret)
        } else {
            word_start(&chars, caret)
        };
        self.move_to(target, extend);
    }

    /// Deletes the selection, else the word before or after the caret.
    pub fn delete_word(&mut self, forward: bool) -> bool {
        let chars: Vec<char> = self.text.chars().collect();
        let caret = self.caret.min(chars.len());
        if forward {
            self.remove(caret, next_word_start(&chars, caret))
        } else {
            self.remove(word_start(&chars, caret), caret)
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|range| {
            self.text
                .chars()
                .skip(range.start)
                .take(range.end - range.start)
                .collect()
        })
    }

    /// Removes the selected characters as one undoable edit.
    pub fn delete_selected(&mut self) -> bool {
        self.remove(self.caret, self.caret)
    }

    fn byte_index(&self, character: usize) -> usize {
        self.text
            .char_indices()
            .nth(character)
            .map_or(self.text.len(), |(index, _)| index)
    }

    pub fn selection(&self) -> Option<std::ops::Range<usize>> {
        self.anchor
            .filter(|anchor| *anchor != self.caret)
            .map(|anchor| anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// The selection as a range of bytes.
    fn selected_bytes(&self) -> Option<Range<usize>> {
        self.selection()
            .map(|range| self.byte_index(range.start)..self.byte_index(range.end))
    }

    pub fn move_to(&mut self, position: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = position.min(self.text.chars().count());
        self.caret_visible = true;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.chars().count();
        self.caret_visible = true;
    }

    /// Every line with the range of characters it holds, its line break excluded.
    fn lines(&self) -> impl Iterator<Item = (Range<usize>, &str)> {
        let mut start = 0;
        self.text.split('\n').map(move |line| {
            let end = start + line.chars().count();
            let span = start..end;
            start = end + 1;
            (span, line)
        })
    }

    /// Height of one line.
    pub(super) fn line_height(&self) -> i32 {
        crate::drawing::line_height(self.font_size)
    }

    /// The line that holds character offset `at`: its index, character range and text. An
    /// offset just before a line break belongs to the line that break ends.
    fn line_of(&self, at: usize) -> (usize, Range<usize>, &str) {
        let at = at.min(self.text.chars().count());
        self.lines()
            .enumerate()
            .find(|(_, (span, _))| at <= span.end)
            .map(|(row, (span, line))| (row, span, line))
            .expect("every offset of the text lies on a line")
    }

    /// Distance from the box origin to the caret: along its line, and down to the line's top.
    pub(super) fn caret_offset(&self) -> (i32, i32) {
        let (row, span, line) = self.line_of(self.caret);
        let column = self.caret.min(span.end) - span.start;
        (
            columns_width(line, column, self.font_size),
            row as i32 * self.line_height(),
        )
    }

    /// The extent of the text and its background box, at least one em wide so an empty box
    /// is still a target.
    pub(super) fn bounds(&self) -> Rect {
        let (width, height) = crate::drawing::measure_text(&self.text, self.font_size);
        let padding = crate::annotation::text_padding(self.font_size, self.background);
        Rect::new(
            self.pos.0 - padding,
            self.pos.1 - padding,
            self.pos.0 + width.max(self.font_size) + padding,
            self.pos.1 + height + padding,
        )
    }

    /// Whether `pt` is inside the box, including the margin its frame is drawn in.
    pub(super) fn contains(&self, pt: (i32, i32), dpi: u32) -> bool {
        let margin = text_box_margin(dpi);
        self.bounds().inflate(margin, margin).contains(pt.0, pt.1)
    }

    /// Character boundary nearest to `pt`: on the line at its height (the first line above
    /// the text, the last below it), at the column nearest its horizontal position.
    pub(super) fn caret_at(&self, pt: (i32, i32)) -> usize {
        let row = ((pt.1 - self.pos.1).max(0) / self.line_height()) as usize;
        let (span, line) = self
            .lines()
            .nth(row)
            .or_else(|| self.lines().last())
            .expect("a text has a first line");
        span.start + self.column_at(line, span.end - span.start, pt.0 - self.pos.0)
    }

    /// Column of `line`, of `count` characters, nearest to `x`; the line is measured once.
    fn column_at(&self, line: &str, count: usize, x: i32) -> usize {
        crate::drawing::with_caret_stops(line, self.font_size, |stops| {
            nearest_boundary(count, x, |columns| stops[columns])
        })
    }

    /// Moves the caret one line up or down, to the column nearest its horizontal position.
    /// It stays where it is above the first line and below the last one.
    pub fn move_line(&mut self, down: bool, extend: bool) {
        let (row, _, _) = self.line_of(self.caret);
        let x = self.caret_offset().0;
        let neighbour = if down {
            Some(row + 1)
        } else {
            row.checked_sub(1)
        };
        let target = match neighbour.and_then(|neighbour| self.lines().nth(neighbour)) {
            Some((span, line)) => span.start + self.column_at(line, span.end - span.start, x),
            None => self.caret,
        };
        self.move_to(target, extend);
    }

    /// Moves the caret to the start or the end of its line.
    pub fn move_line_edge(&mut self, end: bool, extend: bool) {
        let (_, span, _) = self.line_of(self.caret);
        self.move_to(if end { span.end } else { span.start }, extend);
    }

    /// Calls `each` with the highlight rectangle of the selection on every line it touches,
    /// and the text of that line. A selected line break widens the highlight of its line a
    /// little so that empty lines show as well. The text is measured once for all lines.
    pub(super) fn for_each_selection_line(&self, mut each: impl FnMut(Rect, &str)) {
        let Some(range) = self.selection() else {
            return;
        };
        let (origin, font_size, height) = (self.pos, self.font_size, self.line_height());
        let break_width = (font_size / 4).max(2);
        crate::drawing::with_caret_stops(&self.text, font_size, |stops| {
            for (row, (span, line)) in self.lines().enumerate() {
                let from = range.start.clamp(span.start, span.end);
                let to = range.end.clamp(span.start, span.end);
                let breaks = range.start <= span.end && span.end < range.end;
                if from == to && !breaks {
                    continue;
                }
                let top = origin.1 + row as i32 * height;
                let left = origin.0 + stops[from];
                let right = origin.0 + stops[to] + if breaks { break_width } else { 0 };
                each(Rect::new(left, top, right, top + height), line);
            }
        });
    }

    /// Moves the IME composition window to the caret; otherwise Windows opens it, and
    /// the candidate list, at the origin of the virtual screen.
    pub(super) fn place_ime_window(&self, hwnd: HWND) {
        let (x, y) = self.caret_offset();
        let form = ime::CompositionForm {
            style: ime::CFS_POINT,
            current_pos: POINT {
                x: self.pos.0 + x,
                y: self.pos.1 + y,
            },
            area: RECT::default(),
        };
        let mut font = LOGFONTW {
            lfHeight: self.font_size,
            lfWeight: 700,
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        for (slot, unit) in font
            .lfFaceName
            .iter_mut()
            .zip(crate::theme::ui_face().encode_utf16().take(31))
        {
            *slot = unit;
        }
        unsafe {
            let context = ime::ImmGetContext(hwnd);
            if context.is_null() {
                return;
            }
            let _ = ime::ImmSetCompositionWindow(context, &form);
            let _ = ime::ImmSetCompositionFontW(context, &font);
            let _ = ime::ImmReleaseContext(hwnd, context);
        }
    }

    pub fn insert_utf16(&mut self, unit: u32) {
        if (0xd800..=0xdbff).contains(&unit) {
            self.pending_surrogate = Some(unit as u16);
            return;
        }
        let code = if (0xdc00..=0xdfff).contains(&unit) {
            let Some(high) = self.pending_surrogate.take() else {
                return;
            };
            0x10000 + (((high as u32 - 0xd800) << 10) | (unit - 0xdc00))
        } else {
            self.pending_surrogate = None;
            unit
        };
        if let Some(ch) = char::from_u32(code).filter(|ch| !ch.is_control() || *ch == '\t') {
            self.insert_char(ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(text: &str) -> TextEditState {
        TextEditState::new((0, 0), text.to_string(), [0, 0, 0, 255], 22, None)
    }

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    #[test]
    fn word_start_skips_spaces_then_one_run() {
        let text = chars("foo  bar.baz");
        assert_eq!(word_start(&text, 12), 9);
        assert_eq!(word_start(&text, 9), 8);
        assert_eq!(word_start(&text, 8), 5);
        assert_eq!(word_start(&text, 5), 0);
        assert_eq!(word_start(&text, 0), 0);
    }

    #[test]
    fn next_word_start_finishes_the_run_and_its_spaces() {
        let text = chars("foo  bar.baz");
        assert_eq!(next_word_start(&text, 0), 5);
        assert_eq!(next_word_start(&text, 3), 5);
        assert_eq!(next_word_start(&text, 5), 8);
        assert_eq!(next_word_start(&text, 8), 9);
        assert_eq!(next_word_start(&text, 9), 12);
        assert_eq!(next_word_start(&text, 12), 12);
    }

    #[test]
    fn click_position_snaps_to_the_nearest_boundary() {
        // Ten pixels per character, five characters.
        let width = |count: usize| count as i32 * 10;
        assert_eq!(nearest_boundary(5, -3, width), 0);
        assert_eq!(nearest_boundary(5, 0, width), 0);
        assert_eq!(nearest_boundary(5, 4, width), 0);
        assert_eq!(nearest_boundary(5, 6, width), 1);
        assert_eq!(nearest_boundary(5, 14, width), 1);
        assert_eq!(nearest_boundary(5, 16, width), 2);
        assert_eq!(nearest_boundary(5, 50, width), 5);
        assert_eq!(nearest_boundary(5, 400, width), 5);
        assert_eq!(nearest_boundary(0, 25, width), 0);
    }

    #[test]
    fn click_position_follows_proportional_widths() {
        // "i" is narrow, "W" is wide.
        let advances = [4, 20, 4, 20];
        let width = |count: usize| advances[..count].iter().sum::<i32>();
        assert_eq!(nearest_boundary(4, 5, width), 1);
        assert_eq!(nearest_boundary(4, 13, width), 1);
        assert_eq!(nearest_boundary(4, 15, width), 2);
        assert_eq!(nearest_boundary(4, 27, width), 3);
    }

    #[test]
    fn arrows_collapse_a_selection_to_its_edge() {
        let mut state = edit("hello");
        state.anchor = Some(1);
        state.caret = 3;
        state.step(false, false);
        assert_eq!((state.caret, state.anchor), (1, None));

        state.anchor = Some(1);
        state.caret = 3;
        state.step(true, false);
        assert_eq!((state.caret, state.anchor), (3, None));
    }

    #[test]
    fn shift_arrows_extend_from_the_anchor() {
        let mut state = edit("hello");
        state.anchor = Some(1);
        state.caret = 3;
        state.step(true, true);
        assert_eq!((state.caret, state.anchor), (4, Some(1)));
        state.step(false, true);
        state.step(false, true);
        state.step(false, true);
        assert_eq!((state.caret, state.anchor), (1, Some(1)));
        assert_eq!(state.selection(), None);
    }

    #[test]
    fn plain_arrows_stop_at_the_ends() {
        let mut state = edit("ab");
        state.step(true, false);
        assert_eq!(state.caret, 2);
        state.move_to(0, false);
        state.step(false, false);
        assert_eq!(state.caret, 0);
    }

    #[test]
    fn word_jumps_move_and_extend() {
        let mut state = edit("one two three");
        state.move_word(false, false);
        assert_eq!(state.caret, 8);
        state.move_word(false, true);
        assert_eq!((state.caret, state.anchor), (4, Some(8)));
        state.move_word(true, false);
        assert_eq!((state.caret, state.anchor), (8, None));
        state.move_word(true, false);
        assert_eq!(state.caret, 13);
    }

    #[test]
    fn ctrl_backspace_deletes_the_previous_word_as_one_undo() {
        let mut state = edit("one two three");
        assert!(state.delete_word(false));
        assert_eq!((state.text.as_str(), state.caret), ("one two ", 8));
        assert!(state.delete_word(false));
        assert_eq!((state.text.as_str(), state.caret), ("one ", 4));
        state.undo();
        assert_eq!(state.text, "one two ");
        state.move_to(0, false);
        assert!(!state.delete_word(false));
    }

    #[test]
    fn ctrl_delete_removes_the_word_and_the_spaces_after_it() {
        let mut state = edit("one two three");
        state.move_to(4, false);
        assert!(state.delete_word(true));
        assert_eq!((state.text.as_str(), state.caret), ("one three", 4));
        state.move_to(9, false);
        assert!(!state.delete_word(true));
    }

    #[test]
    fn word_delete_removes_a_selection_first() {
        let mut state = edit("one two");
        state.anchor = Some(0);
        state.caret = 3;
        assert!(state.delete_word(false));
        assert_eq!(
            (state.text.as_str(), state.caret, state.anchor),
            (" two", 0, None)
        );
    }

    #[test]
    fn word_delete_handles_multibyte_characters() {
        let mut state = edit("héllo wörld");
        assert!(state.delete_word(false));
        assert_eq!(state.text, "héllo ");
        state.move_to(0, false);
        assert!(state.delete_word(true));
        assert_eq!(state.text, "");
    }

    #[test]
    fn cut_returns_the_selected_characters_and_removes_them() {
        let mut state = edit("a🙂bc");
        state.anchor = Some(1);
        state.caret = 3;
        assert_eq!(state.selected_text().as_deref(), Some("🙂b"));
        assert!(state.delete_selected());
        assert_eq!((state.text.as_str(), state.caret), ("ac", 1));
        assert_eq!(state.selected_text(), None);
        assert!(!state.delete_selected());
    }

    // ---- editing --------------------------------------------------------------------

    #[test]
    fn the_frame_margin_scales_with_the_dpi_and_never_vanishes() {
        assert_eq!(text_box_margin(96), 4);
        assert_eq!(text_box_margin(192), 8);
        assert_eq!(text_box_margin(10), 1);
    }

    #[test]
    fn typing_inserts_at_the_caret_and_undo_redo_walk_the_edits() {
        let mut state = edit("ac");
        state.move_to(1, false);
        state.insert_text("b");
        assert_eq!((state.text.as_str(), state.caret), ("abc", 2));
        state.undo();
        assert_eq!((state.text.as_str(), state.caret), ("ac", 1));
        state.redo();
        assert_eq!((state.text.as_str(), state.caret), ("abc", 2));
        // Nothing left to redo or undo past the ends.
        state.redo();
        assert_eq!(state.text, "abc");
        state.undo();
        state.undo();
        assert_eq!(state.text, "ac");
        // A new edit forgets the undone ones.
        state.insert_text("x");
        state.redo();
        assert_eq!(state.text, "axc");
    }

    /// Types `text` with `pause` before every character, starting at `now`.
    fn type_text(state: &mut TextEditState, now: &mut Instant, pause: Duration, text: &str) {
        for ch in text.chars() {
            *now += pause;
            state.type_char(ch, *now);
        }
    }

    const QUICK: Duration = Duration::from_millis(80);

    /// The texts that one undo after the other leaves.
    fn undone(state: &mut TextEditState) -> Vec<String> {
        std::iter::from_fn(|| {
            (!state.undo.is_empty()).then(|| {
                state.undo();
                state.text.clone()
            })
        })
        .collect()
    }

    #[test]
    fn every_edit_back_to_the_first_can_be_undone() {
        let mut state = edit("");
        for _ in 0..200 {
            state.insert_text("ab");
        }
        for _ in 0..200 {
            state.undo();
        }
        assert_eq!(state.text, "");
        for _ in 0..200 {
            state.redo();
        }
        assert_eq!(state.text, "ab".repeat(200));
        assert_eq!(state.caret, 400);
    }

    #[test]
    fn a_long_typed_text_is_undone_word_by_word_to_its_beginning() {
        let mut state = edit("");
        let words: Vec<String> = (0..60).map(|n| format!("word{n} ")).collect();
        let mut now = Instant::now();
        type_text(&mut state, &mut now, QUICK, &words.concat());
        assert_eq!(state.text, words.concat());
        for typed in (0..60).rev() {
            state.undo();
            assert_eq!(state.text, words[..typed].concat());
            assert_eq!(state.caret, state.text.chars().count());
        }
        assert!(state.undo.is_empty());
        state.redo();
        assert_eq!(state.text, "word0 ");
        assert_eq!(state.caret, 6);
    }

    #[test]
    fn a_pause_ends_an_undo_step_in_the_middle_of_a_word() {
        let mut state = edit("");
        let mut now = Instant::now();
        type_text(&mut state, &mut now, QUICK, "scr");
        now += TYPING_PAUSE;
        type_text(&mut state, &mut now, QUICK, "een");
        assert_eq!(undone(&mut state), ["scr", ""]);

        // A steady slow typist gets one step per word too.
        let slow = TYPING_PAUSE - Duration::from_millis(1);
        type_text(&mut state, &mut now, slow, "a bc");
        assert_eq!(undone(&mut state), ["a ", ""]);
    }

    #[test]
    fn typing_somewhere_else_or_after_another_edit_is_a_step_of_its_own() {
        let mut now = Instant::now();
        let mut state = edit("");
        type_text(&mut state, &mut now, QUICK, "ab");
        state.move_to(0, false);
        type_text(&mut state, &mut now, QUICK, "c");
        assert_eq!(undone(&mut state), ["ab", ""]);

        type_text(&mut state, &mut now, QUICK, "ab");
        state.insert_text("\n");
        type_text(&mut state, &mut now, QUICK, "cd");
        assert!(state.backspace());
        type_text(&mut state, &mut now, QUICK, "e");
        assert_eq!(undone(&mut state), ["ab\nc", "ab\ncd", "ab\n", "ab", ""]);

        // Typing goes on after an undo as a new step, and there is nothing to redo.
        type_text(&mut state, &mut now, QUICK, "ab");
        state.undo();
        state.redo();
        type_text(&mut state, &mut now, QUICK, "c");
        state.undo();
        assert_eq!(state.text, "ab");
        type_text(&mut state, &mut now, QUICK, "d");
        state.redo();
        assert_eq!(state.text, "abd");
    }

    #[test]
    fn typing_over_a_selection_brings_the_selected_text_back() {
        let mut now = Instant::now();
        let mut state = edit("one two");
        type_text(&mut state, &mut now, QUICK, "s");
        state.anchor = Some(0);
        state.caret = 3;
        type_text(&mut state, &mut now, QUICK, "six");
        assert_eq!(state.text, "six twos");
        state.undo();
        assert_eq!(state.text, "one twos");
        assert_eq!(state.selection(), Some(0..3));
    }

    #[test]
    fn typing_into_a_full_box_leaves_no_undo_step() {
        let mut state = edit(&"a".repeat(16_384));
        state.insert_char('b');
        assert_eq!(state.text.len(), 16_384);
        assert!(state.undo.is_empty());
    }

    #[test]
    fn the_look_of_a_box_leaves_out_a_hidden_caret() {
        let mut state = edit("ab");
        let shown = state.look();
        state.caret_visible = false;
        assert!(state.look() != shown);
        let hidden = state.look();
        state.caret = 0;
        assert!(state.look() == hidden, "it is not drawn anywhere");
        state.anchor = Some(1);
        assert!(state.look() != hidden, "the highlight is");
    }

    #[test]
    fn inserting_replaces_the_selection_and_ignores_empty_text() {
        let mut state = edit("hello");
        state.insert_text("");
        assert_eq!(state.text, "hello");
        assert!(state.undo.is_empty());
        state.anchor = Some(1);
        state.caret = 4;
        state.insert_text("ipp");
        assert_eq!(
            (state.text.as_str(), state.caret, state.anchor),
            ("hippo", 4, None)
        );
    }

    #[test]
    fn text_longer_than_the_limit_is_cut_at_a_character_boundary() {
        let mut state = edit(&"a".repeat(16_383));
        state.insert_text("é");
        assert_eq!(
            state.text.len(),
            16_383,
            "a two-byte character does not fit in one byte"
        );
        state.insert_text("bcd");
        assert_eq!(state.text.len(), 16_384);
        assert!(state.text.ends_with('b'));
        state.insert_text("more");
        assert_eq!(state.text.len(), 16_384);
    }

    #[test]
    fn a_tab_becomes_four_spaces_and_other_characters_are_inserted_as_they_are() {
        let mut state = edit("");
        state.insert_char('\t');
        state.insert_char('é');
        assert_eq!(state.text, "    é");
        assert_eq!(state.caret, 5);
    }

    #[test]
    fn pasted_line_breaks_stay_as_one_lf_each_and_tabs_become_spaces() {
        let mut state = edit("");
        state.insert_text("a\r\nb\rc\nd\r\n\r\ne\tf");
        assert_eq!(state.text, "a\nb\nc\nd\n\ne    f");
        assert_eq!(state.caret, state.text.chars().count());
        // One paste is one undoable edit.
        state.undo();
        assert_eq!(state.text, "");
    }

    #[test]
    fn pasting_lines_replaces_the_selection_and_text_without_breaks_is_untouched() {
        let mut state = edit("one two");
        state.anchor = Some(3);
        state.caret = 4;
        state.insert_text("\r\n");
        assert_eq!((state.text.as_str(), state.caret), ("one\ntwo", 4));
        state.insert_text("plain");
        assert_eq!(state.text, "one\nplaintwo");
    }

    #[test]
    fn the_size_limit_counts_the_line_breaks_as_stored() {
        let mut state = edit(&"a".repeat(16_382));
        // CRLF twice is two stored bytes, which fit exactly.
        state.insert_text("\r\n\r\n");
        assert_eq!(state.text.len(), 16_384);
        assert!(state.text.ends_with("a\n\n"));
        state.insert_text("\r\n");
        assert_eq!(state.text.len(), 16_384);
    }

    #[test]
    fn a_line_break_is_a_character_like_any_other() {
        let mut state = edit("ab\ncd");
        state.move_to(3, false);
        assert!(state.backspace());
        assert_eq!((state.text.as_str(), state.caret), ("abcd", 2));
        state.undo();
        assert_eq!((state.text.as_str(), state.caret), ("ab\ncd", 3));
        state.move_to(2, false);
        assert!(state.delete());
        assert_eq!(state.text, "abcd");
        state.undo();
        assert_eq!(state.caret, 2);
        state.step(true, false);
        assert_eq!(state.caret, 3, "one step crosses the break");
        state.step(false, false);
        assert_eq!(state.caret, 2, "and one step back");
        state.select_all();
        assert_eq!(state.selected_text().as_deref(), Some("ab\ncd"));
    }

    #[test]
    fn backspace_removes_the_selection_or_the_character_before_the_caret() {
        let mut state = edit("héllo");
        assert!(state.backspace());
        assert_eq!((state.text.as_str(), state.caret), ("héll", 4));
        state.anchor = Some(1);
        state.caret = 3;
        assert!(state.backspace());
        assert_eq!(
            (state.text.as_str(), state.caret, state.anchor),
            ("hl", 1, None)
        );
        state.move_to(0, false);
        assert!(!state.backspace());
        assert_eq!(state.text, "hl");
    }

    #[test]
    fn delete_removes_the_selection_or_the_character_after_the_caret() {
        let mut state = edit("héllo");
        assert!(!state.delete());
        state.move_to(1, false);
        assert!(state.delete());
        assert_eq!((state.text.as_str(), state.caret), ("hllo", 1));
        state.anchor = Some(0);
        assert!(state.delete());
        assert_eq!(
            (state.text.as_str(), state.caret, state.anchor),
            ("llo", 0, None)
        );
    }

    #[test]
    fn the_caret_moves_one_character_and_stops_at_the_ends() {
        let mut state = edit("ab");
        assert!(!state.move_right());
        assert!(state.move_left());
        assert_eq!(state.caret, 1);
        assert!(state.move_left());
        assert!(!state.move_left());
        assert!(state.move_right());
        assert_eq!(state.caret, 1);
    }

    #[test]
    fn select_all_covers_the_whole_text() {
        let mut state = edit("héllo");
        state.select_all();
        assert_eq!(state.selection(), Some(0..5));
        assert_eq!(state.selected_text().as_deref(), Some("héllo"));
    }

    // ---- lines ----------------------------------------------------------------------

    /// The boundary of `line` whose distance from `x` is smallest, found by trying them all;
    /// halfway between two boundaries the right one wins, as it does for a click.
    fn nearest_column(line: &str, x: i32) -> usize {
        (0..=line.chars().count())
            .rev()
            .min_by_key(|&columns| (columns_width(line, columns, 22) - x).abs())
            .expect("a line has boundaries")
    }

    fn selection_rects(state: &TextEditState) -> Vec<Rect> {
        let mut rects = Vec::new();
        state.for_each_selection_line(|rect, _| rects.push(rect));
        rects
    }

    #[test]
    fn a_selection_over_many_lines_measures_every_line_like_a_single_measurement() {
        // Far more lines than the measurement cache holds.
        let text = (0..60)
            .map(|index| format!("l{index} Wié"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut state = TextEditState::new((7, 9), text.clone(), [0, 0, 0, 255], 22, None);
        state.select_all();
        let line = state.line_height();
        let width = |text: &str| crate::drawing::measure_text(text, 22).0;
        let mut seen = Vec::new();
        state.for_each_selection_line(|rect, text| seen.push((rect, text.to_string())));
        assert_eq!(seen.len(), 60);
        for (row, (rect, shown)) in seen.iter().enumerate() {
            assert_eq!(shown, text.split('\n').nth(row).unwrap());
            let top = 9 + row as i32 * line;
            let right = 7 + width(shown) + if row < 59 { 22 / 4 } else { 0 };
            assert_eq!(*rect, Rect::new(7, top, right, top + line), "row {row}");
        }
    }

    #[test]
    fn clicking_picks_the_boundary_at_the_measured_width_of_the_prefix() {
        let state = TextEditState::new(
            (10, 20),
            "ab\nWiéW\nx".to_string(),
            [0, 0, 0, 255],
            22,
            None,
        );
        let line = state.line_height();
        let width = |text: &str| crate::drawing::measure_text(text, 22).0;
        // Offsets: "ab" 0..2, "WiéW" 3..7, "x" 8..9.
        for (columns, prefix) in [(0, ""), (1, "W"), (2, "Wi"), (3, "Wié"), (4, "WiéW")] {
            let x = 10 + width(prefix);
            assert_eq!(
                state.caret_at((x, 20 + line + 3)),
                3 + columns,
                "{prefix:?}"
            );
        }
        assert_eq!(state.caret_at((-50, 20 + line)), 3);
        assert_eq!(state.caret_at((900, 20 + line)), 7);
        assert_eq!(state.caret_at((900, 20 + 9 * line)), 9, "below the text");
    }

    #[test]
    fn up_and_down_keep_the_horizontal_position_from_line_to_line() {
        // Offsets: "WWWWWW" 0..6, "ii" 7..9, "WWWWWW" 10..16.
        let mut state = edit("WWWWWW\nii\nWWWWWW");
        state.move_to(4, false);
        let x = state.caret_offset().0;
        // The narrow line has no column that far right: the caret lands at its end.
        state.move_line(true, false);
        assert_eq!(state.caret, 9);
        // From there the wide line below is entered at the column nearest to "ii"'s width.
        let narrow = crate::drawing::measure_text("ii", 22).0;
        assert!(narrow < x);
        state.move_line(true, false);
        assert_eq!(state.caret, 10 + nearest_column("WWWWWW", narrow));
        // Back up, line by line, each time to the column nearest where the caret was.
        state.move_to(13, false);
        let x = state.caret_offset().0;
        state.move_line(false, false);
        assert_eq!(state.caret, 7 + nearest_column("ii", x));
        let x = state.caret_offset().0;
        state.move_line(false, false);
        assert_eq!(state.caret, nearest_column("WWWWWW", x));
    }

    #[test]
    fn up_and_down_between_equal_lines_keep_the_column() {
        let mut state = edit("abcd\nabcd\nabcd");
        state.move_to(7, false);
        state.move_line(true, false);
        assert_eq!(state.caret, 12);
        state.move_line(false, false);
        state.move_line(false, false);
        assert_eq!(state.caret, 2);
        // Offsets: "ab" 0..2, "" 3, "cd" 4..6.
        let mut empty = edit("ab\n\ncd");
        empty.move_to(1, false);
        empty.move_line(true, false);
        assert_eq!(empty.caret, 3, "an empty line has one place for the caret");
        empty.move_line(true, false);
        assert_eq!(
            empty.caret, 4,
            "from column 0 the next line is entered at its start"
        );
    }

    #[test]
    fn up_stays_on_the_first_line_and_down_on_the_last() {
        let mut state = edit("abc\ndef");
        state.move_to(2, false);
        state.move_line(false, false);
        assert_eq!(state.caret, 2);
        state.move_to(6, false);
        state.move_line(true, false);
        assert_eq!(state.caret, 6);
        // A selection still collapses, or grows when extended.
        state.anchor = Some(1);
        state.move_line(true, false);
        assert_eq!((state.caret, state.anchor), (6, None));
        state.move_line(true, true);
        assert_eq!((state.caret, state.anchor), (6, Some(6)));
        assert_eq!(state.selection(), None);
    }

    #[test]
    fn shift_up_and_down_extend_the_selection_across_lines() {
        let mut state = edit("abcd\nabcd\nabcd");
        state.move_to(7, false);
        state.move_line(true, true);
        assert_eq!((state.caret, state.anchor), (12, Some(7)));
        state.move_line(false, true);
        state.move_line(false, true);
        assert_eq!((state.caret, state.anchor), (2, Some(7)));
        assert_eq!(state.selection(), Some(2..7));
        assert!(state.caret_visible);
        // Without Shift the selection is dropped and the caret moves from where it was.
        state.move_line(true, false);
        assert_eq!((state.caret, state.anchor), (7, None));
    }

    #[test]
    fn home_and_end_stay_on_the_line_of_the_caret() {
        // Offsets: "one" 0..3, "two words" 4..13, "" 14, "four" 15..19.
        let mut state = edit("one\ntwo words\n\nfour");
        for (caret, home, end) in [(7, 4, 13), (4, 4, 13), (13, 4, 13), (3, 0, 3), (14, 14, 14)] {
            state.move_to(caret, false);
            state.move_line_edge(false, false);
            assert_eq!(state.caret, home, "Home from {caret}");
            state.move_to(caret, false);
            state.move_line_edge(true, false);
            assert_eq!(state.caret, end, "End from {caret}");
        }
        state.move_to(6, false);
        state.move_line_edge(true, true);
        assert_eq!((state.caret, state.anchor), (13, Some(6)));
        state.move_line_edge(false, true);
        assert_eq!((state.caret, state.anchor), (4, Some(6)));
    }

    #[test]
    fn a_selection_inside_one_line_is_one_rectangle_on_that_line() {
        let mut state = TextEditState::new(
            (30, 40),
            "hello\nworld".to_string(),
            [0, 0, 0, 255],
            22,
            None,
        );
        assert!(selection_rects(&state).is_empty(), "nothing is selected");
        let line = state.line_height();
        // "orl" of "world", which starts at offset 6.
        state.anchor = Some(7);
        state.caret = 10;
        let width = |text: &str| crate::drawing::measure_text(text, 22).0;
        assert_eq!(
            selection_rects(&state),
            [Rect::new(
                30 + width("w"),
                40 + line,
                30 + width("worl"),
                40 + 2 * line
            )]
        );
    }

    #[test]
    fn a_selection_over_several_lines_is_a_rectangle_per_line_widened_by_each_break() {
        // Offsets: "hello" 0..5, "xy" 6..8, "abcdef" 9..15.
        let mut state = TextEditState::new(
            (30, 40),
            "hello\nxy\nabcdef".to_string(),
            [0, 0, 0, 255],
            22,
            None,
        );
        let line = state.line_height();
        let width = |text: &str| crate::drawing::measure_text(text, 22).0;
        let break_width = 22 / 4;
        state.anchor = Some(2);
        state.caret = 12;
        assert_eq!(
            selection_rects(&state),
            [
                Rect::new(
                    30 + width("he"),
                    40,
                    30 + width("hello") + break_width,
                    40 + line
                ),
                Rect::new(30, 40 + line, 30 + width("xy") + break_width, 40 + 2 * line),
                Rect::new(30, 40 + 2 * line, 30 + width("abc"), 40 + 3 * line),
            ]
        );
        // A selection made backwards covers the same lines.
        state.anchor = Some(12);
        state.caret = 2;
        assert_eq!(selection_rects(&state).len(), 3);
    }

    #[test]
    fn selected_empty_lines_still_get_a_highlight() {
        // Offsets: "a" 0..1, "" 2, "b" 3..4. Offsets 1 and 2 are the two line breaks.
        let mut state = edit("a\n\nb");
        state.anchor = Some(1);
        state.caret = 3;
        let line = state.line_height();
        let rects = selection_rects(&state);
        let first = crate::drawing::measure_text("a", 22).0;
        assert_eq!(
            rects,
            [
                Rect::new(first, 0, first + 5, line),
                Rect::new(0, line, 5, 2 * line)
            ]
        );
    }

    // ---- geometry -------------------------------------------------------------------

    #[test]
    fn the_caret_offset_is_the_width_of_the_text_before_it_on_its_line() {
        let mut state = edit("héllo");
        state.move_to(2, false);
        assert_eq!(
            state.caret_offset(),
            (crate::drawing::measure_text("hé", 22).0, 0)
        );
        state.move_to(0, false);
        assert_eq!(state.caret_offset(), (0, 0));
    }

    #[test]
    fn the_caret_offset_drops_one_line_height_per_line() {
        let mut state = edit("one\ntwo words\n\nfour");
        let line = state.line_height();
        // Offsets: "one" 0..3, "two words" 4..13, "" 14, "four" 15..19.
        for (caret, row, text_before) in [
            (0, 0, ""),
            (3, 0, "one"),
            (4, 1, ""),
            (7, 1, "two"),
            (13, 1, "two words"),
            (14, 2, ""),
            (15, 3, ""),
            (19, 3, "four"),
        ] {
            state.move_to(caret, false);
            let width = if text_before.is_empty() {
                0
            } else {
                crate::drawing::measure_text(text_before, 22).0
            };
            assert_eq!(state.caret_offset(), (width, row * line), "caret {caret}");
        }
        state.caret = 1000;
        assert_eq!(
            state.caret_offset().1,
            3 * line,
            "a caret past the end sits on the last line"
        );
    }

    #[test]
    fn the_box_is_the_text_extent_and_at_least_one_em_wide() {
        let mut state = TextEditState::new((30, 40), "hello".to_string(), [0, 0, 0, 255], 22, None);
        let (width, height) = crate::drawing::measure_text("hello", 22);
        assert_eq!(
            state.bounds(),
            Rect::new(30, 40, 30 + width.max(22), 40 + height)
        );
        state.text.clear();
        let (_, empty_height) = crate::drawing::measure_text("", 22);
        assert_eq!(state.bounds(), Rect::new(30, 40, 52, 40 + empty_height));
    }

    #[test]
    fn the_box_of_several_lines_is_as_wide_as_the_widest_and_as_tall_as_all() {
        let content = "ab\na much wider line\nc\n";
        let state = TextEditState::new((30, 40), content.to_string(), [0, 0, 0, 255], 22, None);
        let (width, height) = crate::drawing::measure_text(content, 22);
        assert_eq!(
            width,
            crate::drawing::measure_text("a much wider line", 22).0
        );
        assert_eq!(
            height,
            4 * state.line_height(),
            "the trailing break opens a fourth line"
        );
        assert_eq!(state.bounds(), Rect::new(30, 40, 30 + width, 40 + height));
    }

    #[test]
    fn the_background_box_grows_the_edit_box_on_every_side() {
        let plain = TextEditState::new((30, 40), "hello".to_string(), [0, 0, 0, 255], 22, None);
        assert!(!plain.background);
        let boxed = plain.clone().with_background(true);
        assert!(boxed.background);
        let bounds = plain.bounds();
        // A quarter of the 22 px font, rounded down.
        assert_eq!(boxed.bounds(), bounds.inflate(5, 5));
        // The pointer counts as inside up to the margin of the grown box.
        assert!(boxed.contains((bounds.left - 5 - 4, bounds.top), 96));
        assert!(!boxed.contains((bounds.left - 5 - 5, bounds.top), 96));
        assert!(!plain.contains((bounds.left - 5, bounds.top), 96));
    }

    #[test]
    fn the_box_includes_the_margin_its_frame_is_drawn_in() {
        let state = TextEditState::new((30, 40), "hello".to_string(), [0, 0, 0, 255], 22, None);
        let bounds = state.bounds();
        assert!(state.contains((30, 40), 96));
        assert!(state.contains((bounds.left - 4, bounds.top - 4), 96));
        assert!(!state.contains((bounds.left - 5, bounds.top), 96));
        assert!(state.contains((bounds.left - 8, bounds.top), 192));
        assert!(!state.contains((bounds.right + 20, bounds.top), 96));
    }

    #[test]
    fn a_click_picks_the_nearest_character_boundary() {
        let state = TextEditState::new((30, 40), "héllo".to_string(), [0, 0, 0, 255], 22, None);
        let boundary = 30 + crate::drawing::measure_text("hé", 22).0;
        assert_eq!(state.caret_at((boundary, 45)), 2);
        assert_eq!(state.caret_at((0, 45)), 0);
        assert_eq!(state.caret_at((10_000, 45)), 5);
    }

    #[test]
    fn a_click_picks_the_line_at_its_height_and_the_column_in_it() {
        let state = TextEditState::new(
            (30, 40),
            "first\nsecond one\n\nlast".to_string(),
            [0, 0, 0, 255],
            22,
            None,
        );
        let line = state.line_height();
        let row_y = |row: i32| 40 + row * line + line / 2;
        let at = |text: &str| 30 + crate::drawing::measure_text(text, 22).0;
        // Offsets: "first" 0..5, "second one" 6..16, "" 17, "last" 18..22.
        assert_eq!(state.caret_at((at("fir"), row_y(0))), 3);
        assert_eq!(state.caret_at((at("second"), row_y(1))), 6 + 6);
        assert_eq!(state.caret_at((0, row_y(1))), 6);
        assert_eq!(state.caret_at((10_000, row_y(1))), 16);
        assert_eq!(state.caret_at((at("la"), row_y(3))), 18 + 2);
        assert_eq!(
            state.caret_at((500, row_y(2))),
            17,
            "an empty line has one boundary"
        );
        // The last pixel row of a line still belongs to it, the next one to the next line.
        assert_eq!(state.caret_at((0, 40 + line - 1)), 0);
        assert_eq!(state.caret_at((0, 40 + line)), 6);
        // Above the text is the first line, below it the last.
        assert_eq!(state.caret_at((at("fi"), 0)), 2);
        assert_eq!(state.caret_at((at("la"), 10_000)), 20);
    }

    // ---- characters from the keyboard -------------------------------------------------

    #[test]
    fn utf16_units_are_assembled_into_characters() {
        let mut state = edit("");
        state.insert_utf16('a' as u32);
        // A surrogate pair is one character.
        state.insert_utf16(0xd83d);
        state.insert_utf16(0xde42);
        assert_eq!(state.text, "a🙂");
        // A low surrogate on its own is dropped, as is a high one that is not completed.
        state.insert_utf16(0xde42);
        state.insert_utf16(0xd83d);
        state.insert_utf16('b' as u32);
        assert_eq!(state.text, "a🙂b");
        // Control characters are dropped, a tab becomes spaces.
        state.insert_utf16(0x08);
        state.insert_utf16(0x0d);
        state.insert_utf16('\t' as u32);
        assert_eq!(state.text, "a🙂b    ");
    }

    // ---- IME -------------------------------------------------------------------------

    #[test]
    fn the_ime_window_opens_at_the_caret() {
        use crate::overlay::test_support::TestWindow;
        let window = TestWindow::new();
        let mut state =
            TextEditState::new((120, 70), "héllo".to_string(), [0, 0, 0, 255], 22, None);
        state.move_to(2, false);
        state.place_ime_window(window.0);
        let mut form = ime::CompositionForm {
            style: 0,
            current_pos: POINT::default(),
            area: RECT::default(),
        };
        unsafe {
            let context = ime::ImmGetContext(window.0);
            assert!(!context.is_null(), "the window has an input context");
            assert_ne!(ime::ImmGetCompositionWindow(context, &mut form), 0);
            ime::ImmReleaseContext(window.0, context);
        }
        assert_eq!(form.style, ime::CFS_POINT);
        assert_eq!(
            (form.current_pos.x, form.current_pos.y),
            (120 + state.caret_offset().0, 70)
        );
    }

    #[test]
    fn the_ime_window_follows_the_caret_onto_later_lines() {
        use crate::overlay::test_support::TestWindow;
        let window = TestWindow::new();
        let mut state = TextEditState::new(
            (120, 70),
            "first\nsecond".to_string(),
            [0, 0, 0, 255],
            22,
            None,
        );
        state.move_to(9, false);
        state.place_ime_window(window.0);
        let mut form = ime::CompositionForm {
            style: 0,
            current_pos: POINT::default(),
            area: RECT::default(),
        };
        unsafe {
            let context = ime::ImmGetContext(window.0);
            assert!(!context.is_null(), "the window has an input context");
            assert_ne!(ime::ImmGetCompositionWindow(context, &mut form), 0);
            ime::ImmReleaseContext(window.0, context);
        }
        let (x, y) = state.caret_offset();
        let before_caret = crate::drawing::measure_text("sec", 22).0;
        assert_eq!((x, y), (before_caret, state.line_height()));
        assert_eq!((form.current_pos.x, form.current_pos.y), (120 + x, 70 + y));
    }

    #[test]
    fn the_ime_of_a_window_can_be_turned_off_and_on_again() {
        use crate::overlay::test_support::TestWindow;
        let window = TestWindow::new();
        let context = || unsafe {
            let context = ime::ImmGetContext(window.0);
            ime::ImmReleaseContext(window.0, context);
            context
        };
        let original = context();
        assert!(!original.is_null(), "the window has an input context");
        enable_ime(window.0, false);
        assert!(context().is_null());
        assert_eq!(take_composition(window.0), "");
        enable_ime(window.0, true);
        assert_eq!(context(), original);
        assert_eq!(take_composition(window.0), "", "nothing is composed");
    }

    #[test]
    fn a_composition_is_read_in_full_and_an_error_reads_as_no_text() {
        let units: Vec<u16> = "日本🙂".encode_utf16().collect();
        let bytes = units.len() as i32 * 2;
        let text = composition_text(|buffer| {
            let fits = buffer.len().min(units.len());
            buffer[..fits].copy_from_slice(&units[..fits]);
            bytes
        });
        assert_eq!(text, "日本🙂");
        assert_eq!(composition_text(|_| -2), "");
        // The text went away between asking for its size and reading it.
        let mut sizes = [4, 0].into_iter();
        assert_eq!(composition_text(|_| sizes.next().unwrap()), "");
    }

    #[test]
    fn a_window_without_an_input_context_is_left_alone() {
        let state = edit("abc");
        let context = unsafe { ime::ImmGetContext(HWND::default()) };
        assert!(context.is_null(), "no window, so no input context to place");
        state.place_ime_window(HWND::default());
    }
}
