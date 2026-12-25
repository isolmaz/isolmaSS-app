//! Draws the editor into its back buffer. A frame is first described, as the backdrop, the
//! annotations and the layers over them, and compared with the one that the buffer shows; only
//! the area that differs is drawn again.
//!
//! Every annotation and every layer is clipped to an area of its own, and an area to draw grows
//! until it holds all of each that it touches. So a blur always averages the same pixels and a
//! soft edge always blends with them, and a partly drawn frame equals one drawn as a whole.
use super::magnifier::Magnifier;
use super::text::{TextLook, text_box_margin};
use super::*;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// What lies under the annotations, and what the look of everything depends on.
#[derive(PartialEq)]
struct Backdrop {
    /// The region, or the window that a click would select.
    region: Option<Rect>,
    /// Whether the region is chosen: it has grips, annotations and the toolbar.
    finished: bool,
    dpi: u32,
    tokens: crate::theme::Tokens,
    language: crate::i18n::Language,
}

impl Backdrop {
    /// Whether an unchanged annotation or layer looks the same over both.
    fn same_style(&self, other: &Self) -> bool {
        self.dpi == other.dpi && self.tokens == other.tokens && self.language == other.language
    }

    /// The area of the frame around the region and of its grips.
    fn frame_area(&self) -> Rect {
        let grip = (4 * self.dpi / 96).max(4) as i32;
        self.region.map_or(Rect::default(), |region| {
            region.selection_frame(self.dpi).inflate(grip, grip)
        })
    }
}

/// Something the editor draws over the annotations, with all that its picture depends on.
#[derive(PartialEq)]
enum Look {
    /// The shape being drawn, as the annotation it becomes.
    Shape(AnnotationObject),
    /// The dashed box and the grips of the selected annotation.
    Grips(AnnotationObject),
    TextBox(TextLook),
    /// The toolbar and the digits typed for the line width.
    Toolbar(Toolbar, Option<String>),
    /// The size readout, and whether the pointer is on it.
    Readout((i32, i32), bool),
    /// The text of the notice and its card.
    Notice(String, Rect),
    Magnifier(Magnifier),
}

#[derive(PartialEq)]
struct Layer {
    /// Holds every pixel that the layer changes.
    area: Rect,
    look: Look,
}

/// A frame, as the back buffer shows it.
pub(super) struct Painted {
    backdrop: Backdrop,
    objects: Vec<AnnotationObject>,
    /// The annotation that is left out because its text is being edited.
    hidden: Option<usize>,
    layers: Vec<Layer>,
}

/// Whether `text` has marks that go above or below its letters. They pile up without a limit.
fn has_piling_marks(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '\u{300}'..='\u{36f}'
                | '\u{1ab0}'..='\u{1aff}'
                | '\u{1dc0}'..='\u{1dff}'
                | '\u{20d0}'..='\u{20ff}'
                | '\u{fe20}'..='\u{fe2f}'
        )
    })
}

/// The area that `object` is drawn in: all that it covers inside `region`.
fn object_area(object: &AnnotationObject, region: Rect) -> Rect {
    let reach = match &object.kind {
        AnnotationKind::Blur { .. } | AnnotationKind::Redact { .. } => 0,
        AnnotationKind::Text { text, .. } if has_piling_marks(text) => return region,
        // Letters of a substitute font are higher than the lines.
        AnnotationKind::Text { font_size, .. } => *font_size,
        _ => 2,
    };
    object.bounds().inflate(reach, reach).intersection(&region)
}

/// The area that a text box with its frame, highlight and caret is drawn in.
fn text_box_area(edit: &TextEditState, region: Rect, dpi: u32) -> Rect {
    let reach = edit.font_size.max(text_box_margin(dpi) + 2);
    let area = edit.bounds().inflate(reach, reach);
    if has_piling_marks(&edit.text) {
        area.union(&region)
    } else {
        area
    }
}

/// `area` enlarged until it holds all of each of `parts` that it touches.
fn grown(mut area: Rect, parts: &[Rect]) -> Rect {
    loop {
        let larger = parts
            .iter()
            .filter(|part| part.intersects(&area))
            .fold(area, |all, part| all.union(part));
        if larger == area {
            return area;
        }
        area = larger;
    }
}

/// Where two lists of annotations differ: from the first one that is not the same to the last,
/// in `old` and in `new`.
fn difference(old: &[AnnotationObject], new: &[AnnotationObject]) -> (Range<usize>, Range<usize>) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (start..old.len() - end, start..new.len() - end)
}

impl Painted {
    /// The area in which the capture with the annotations differs from this frame. `old` and
    /// `new` are the annotations that are not the same.
    fn changed_content(
        &self,
        backdrop: &Backdrop,
        objects: &[AnnotationObject],
        hidden: Option<usize>,
        old: &Range<usize>,
        new: &Range<usize>,
    ) -> Rect {
        let region = backdrop.region.unwrap_or_default();
        if self.backdrop.region != backdrop.region {
            // The region also cuts the annotations off.
            return region.union(&self.backdrop.region.unwrap_or_default());
        }
        let toggled = objects.iter().filter(|object| {
            let id = Some(object.id);
            self.hidden != hidden && (id == self.hidden || id == hidden)
        });
        let changed = self.objects[old.clone()]
            .iter()
            .chain(&objects[new.clone()])
            .chain(toggled)
            .fold(Rect::default(), |all, object| {
                all.union(&object_area(object, region))
            });
        if changed.is_empty() {
            return changed;
        }
        // Redactions are plain areas, which can be drawn in parts.
        let parts: Vec<Rect> = objects
            .iter()
            .filter(|object| !matches!(object.kind, AnnotationKind::Redact { .. }))
            .map(|object| object_area(object, region))
            .collect();
        grown(changed, &parts)
    }

    /// The area in which anything differs from this frame, given that of the content.
    fn damage(&self, backdrop: &Backdrop, layers: &[Layer], content: Rect) -> Rect {
        let frames = if self.backdrop == *backdrop {
            Rect::default()
        } else {
            self.backdrop.frame_area().union(&backdrop.frame_area())
        };
        let gone = self.layers.iter().filter(|layer| !layers.contains(layer));
        let come = layers.iter().filter(|layer| !self.layers.contains(layer));
        let changed = gone
            .chain(come)
            .fold(content.union(&frames), |all, layer| all.union(&layer.area));
        let parts: Vec<Rect> = layers.iter().map(|layer| layer.area).collect();
        grown(changed, &parts)
    }
}

impl OverlayState {
    /// The pixels of the back buffer.
    ///
    /// # Safety
    /// The slice must be the only one, and must not be used once the state is gone.
    unsafe fn back_buffer<'a>(&self) -> &'a mut [u8] {
        assert!(
            !self.bits_ptr.is_null(),
            "Overlay pixel buffer is not initialized"
        );
        let len = self.capture.width as usize * self.capture.height as usize * 4;
        unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, len) }
    }

    /// Brings the back buffer up to date with the state, and adds what that changed to
    /// `unshown`.
    pub(super) fn composite_scene(&mut self) {
        // SAFETY: the only slice of the buffer in this method, which owns the state.
        let buffer = unsafe { self.back_buffer() };
        let finished = self.mode == OverlayMode::SelectionActive;
        if finished && self.committed_selection.is_none() {
            return;
        }
        self.place_chrome();
        let backdrop = Backdrop {
            region: self.hud_target(),
            finished,
            dpi: self.dpi,
            tokens: crate::theme::tokens(),
            language: crate::i18n::current(),
        };
        let layers = self.layers();
        let hidden = self.text_edit.as_ref().and_then(|edit| edit.editing_id);
        let region = backdrop.region.unwrap_or_default();
        let (width, height) = (self.capture.width, self.capture.height);
        let whole = Rect::new(0, 0, width, height);

        let mut base = std::mem::take(&mut self.base_cache);
        let painted = self
            .painted
            .take()
            .filter(|painted| painted.backdrop.same_style(&backdrop));
        let objects = if finished {
            self.objects.as_slice()
        } else {
            &[]
        };
        let (content, damage, kept) = match painted {
            Some(painted) => {
                let (old, new) = difference(&painted.objects, objects);
                let content = painted.changed_content(&backdrop, objects, hidden, &old, &new);
                let damage = painted.damage(&backdrop, &layers, content);
                let mut kept = painted.objects;
                drop(kept.splice(old, objects[new].iter().cloned()));
                (content, damage.intersection(&whole), kept)
            }
            None => {
                base.clear();
                (region, whole, objects.to_vec())
            }
        };

        if base.is_empty() && !objects.is_empty() {
            base.extend_from_slice(&self.capture.dimmed);
            self.capture.punch_out(&mut base, &region);
        }
        if base.is_empty() {
            self.restore_capture(buffer, damage, region);
        } else {
            if !content.is_empty() {
                self.compose(buffer, content, region, objects, hidden);
                CaptureBuffer::copy_rect(&mut base, width, height, &content, buffer);
            }
            // GDI must be done with the pixels before they are replaced.
            unsafe {
                let _ = GdiFlush();
            }
            CaptureBuffer::copy_rect(buffer, width, height, &damage, &base);
        }

        let touched = |layer: &&Layer| layer.area.intersects(&damage);
        if finished {
            for layer in layers.iter().filter(touched) {
                self.with_clip(layer.area.intersection(&region), || {
                    self.draw_unfinished(buffer, &layer.look, region);
                });
            }
            self.cover(buffer, damage.intersection(&region), objects);
        }
        self.draw_frame(buffer, &backdrop, &damage);
        for layer in layers.iter().filter(touched) {
            self.with_clip(layer.area, || self.draw_layer(buffer, &layer.look, region));
        }
        // The window copies the finished pixels next.
        unsafe {
            let _ = GdiFlush();
        }

        self.unshown = self.unshown.union(&damage);
        self.base_cache = base;
        self.painted = Some(Painted {
            backdrop,
            objects: kept,
            hidden,
            layers,
        });
    }

    /// Draws what an export contains into the back buffer: the capture with the annotations of
    /// the region, and nothing of the editor.
    pub(super) fn composite_export(&mut self) {
        // SAFETY: the only slice of the buffer in this method, which owns the state.
        let buffer = unsafe { self.back_buffer() };
        self.painted = None;
        let region = self.committed_selection.unwrap_or_default();
        let whole = Rect::new(0, 0, self.capture.width, self.capture.height);
        self.compose(buffer, whole, region, &self.objects, None);
        self.cover(buffer, region, &self.objects);
    }

    /// Restores `area` of the capture, dimmed outside `region`.
    fn restore_capture(&self, buffer: &mut [u8], area: Rect, region: Rect) {
        unsafe {
            let _ = GdiFlush();
        }
        self.capture.restore_dimmed(buffer, &area);
        self.capture.punch_out(buffer, &area.intersection(&region));
    }

    /// Draws `area` of the capture with the annotations over it, in the order they were added,
    /// so that an effect sees those below it. Redactions are left to [`cover`](Self::cover).
    fn compose(
        &self,
        buffer: &mut [u8],
        area: Rect,
        region: Rect,
        objects: &[AnnotationObject],
        hidden: Option<usize>,
    ) {
        self.restore_capture(buffer, area, region);
        for object in objects {
            let drawn = object_area(object, region);
            if Some(object.id) != hidden
                && drawn.intersects(&area)
                && !matches!(object.kind, AnnotationKind::Redact { .. })
            {
                self.with_clip(drawn, || self.draw_object(buffer, object, region));
            }
        }
        unsafe {
            let _ = GdiFlush();
        }
    }

    /// Fills the redactions in `area` of the region. They go over everything else in the image.
    fn cover(&self, buffer: &mut [u8], area: Rect, objects: &[AnnotationObject]) {
        unsafe {
            let _ = GdiFlush();
        }
        for object in objects {
            if matches!(object.kind, AnnotationKind::Redact { .. }) {
                self.render_effect(object, buffer, area);
            }
        }
    }

    /// Draws one annotation; the effects work on the pixels that are there.
    fn draw_object(&self, buffer: &mut [u8], object: &AnnotationObject, region: Rect) {
        if matches!(
            object.kind,
            AnnotationKind::Blur { .. }
                | AnnotationKind::Highlight { .. }
                | AnnotationKind::Redact { .. }
        ) {
            unsafe {
                let _ = GdiFlush();
            }
            self.render_effect(object, buffer, region);
        } else {
            object.render_gdi(self.mem_dc);
        }
    }

    /// What goes over the annotations, from the bottom up.
    fn layers(&self) -> Vec<Layer> {
        let mut layers = Vec::new();
        let mut add = |area, look| layers.push(Layer { area, look });
        let panel = |rect| crate::drawing::elevation_extent(rect, self.dpi);
        let region = self
            .committed_selection
            .filter(|_| self.mode == OverlayMode::SelectionActive);
        if let Some(region) = region {
            if let Some(shape) = self.preview(region) {
                add(object_area(&shape, region), Look::Shape(shape));
            }
            if let Some(object) = self.selected_object() {
                let area = object.selection_indicator_area(self.dpi);
                add(area, Look::Grips(object.clone()));
            }
            if let Some(edit) = &self.text_edit {
                let area = text_box_area(edit, region, self.dpi);
                add(area, Look::TextBox(edit.look()));
            }
        }
        if !self.shape_in_motion() {
            if let Some(toolbar) = self.toolbar.as_ref().filter(|_| region.is_some()) {
                let look = Look::Toolbar(toolbar.clone(), self.thickness_input.clone());
                add(toolbar.painted_area(), look);
            }
            if let (Some(target), Some(bounds)) = (self.hud_target(), self.hud_rect) {
                let size = (target.width(), target.height());
                add(panel(bounds), Look::Readout(size, self.readout_is_lit()));
            }
            if let (Some(text), Some(bounds)) = (self.notice_text(), self.notice_rect) {
                add(panel(bounds), Look::Notice(text.to_owned(), bounds));
            }
        }
        if let Some(magnifier) = self.magnifier() {
            add(magnifier.area(), Look::Magnifier(magnifier));
        }
        layers
    }

    /// Draws the part of a layer that belongs to the image, below the redactions: the shape
    /// being drawn and the text being typed.
    fn draw_unfinished(&self, buffer: &mut [u8], look: &Look, region: Rect) {
        match (look, &self.text_edit) {
            (Look::Shape(shape), _) => self.draw_object(buffer, shape, region),
            (Look::TextBox(_), Some(edit)) => crate::annotation::render_text(
                self.mem_dc,
                edit.pos,
                &edit.text,
                edit.color,
                edit.font_size,
                edit.background,
            ),
            _ => {}
        }
    }

    /// Draws the part of a layer that belongs to the editor.
    fn draw_layer(&self, buffer: &mut [u8], look: &Look, region: Rect) {
        match (look, &self.text_edit) {
            (Look::Grips(object), _) => {
                object.render_selection_indicator(self.mem_dc, self.dpi);
            }
            (Look::TextBox(_), Some(edit)) => self.render_text_chrome(buffer, region, edit),
            (Look::Toolbar(toolbar, digits), _) => toolbar.render(self.mem_dc, digits.as_deref()),
            (Look::Readout(..), _) => self.render_capture_hud(),
            (Look::Notice(text, bounds), _) => self.render_notice(text, *bounds),
            (Look::Magnifier(magnifier), _) => {
                magnifier.render(self.mem_dc, buffer, &self.capture);
            }
            _ => {}
        }
    }

    /// Draws the frame around the region inside `clip`, with grips once the region is chosen.
    fn draw_frame(&self, buffer: &mut [u8], backdrop: &Backdrop, clip: &Rect) {
        let (width, height) = (self.capture.width, self.capture.height);
        let color = crate::theme::BRAND_AMBER_BGRA;
        let region = backdrop.region.unwrap_or_default();
        if backdrop.finished {
            CaptureBuffer::draw_contrast_selection(
                buffer, width, height, &region, color, self.dpi, clip,
            );
        } else if !region.is_empty() {
            let frame = region.selection_frame(self.dpi);
            let thickness = Rect::selection_frame_thickness(self.dpi);
            CaptureBuffer::draw_border(buffer, width, height, &frame, color, thickness, clip);
        }
    }
}
