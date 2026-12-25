//! What the mouse does in the editor. The window procedure hands over the pointer position in
//! client pixels and whether Shift is held.
use super::*;

/// The shortest side of a region.
const MIN_REGION: i32 = 8;

/// The pointer position a mouse message carries.
pub(super) fn message_point(lparam: LPARAM) -> (i32, i32) {
    (
        i32::from(lparam.0 as i16),
        i32::from((lparam.0 >> 16) as i16),
    )
}

/// `region` with the edges that `zone` holds moved to `edge`, inside the capture and at least
/// [`MIN_REGION`] from the opposite edges.
fn resized_region(
    capture: &CaptureBuffer,
    region: Rect,
    zone: SelectionHitZone,
    edge: (i32, i32),
) -> Rect {
    use SelectionHitZone::{
        BottomEdge, BottomLeftCorner, BottomRightCorner, LeftEdge, RightEdge, TopEdge,
        TopLeftCorner, TopRightCorner,
    };
    let (width, height) = (capture.width, capture.height);
    let mut resized = region;
    if matches!(zone, TopLeftCorner | BottomLeftCorner | LeftEdge) {
        resized.left = edge.0.clamp(0, (region.right - MIN_REGION).max(0));
    }
    if matches!(zone, TopRightCorner | BottomRightCorner | RightEdge) {
        resized.right = edge.0.clamp((region.left + MIN_REGION).min(width), width);
    }
    if matches!(zone, TopLeftCorner | TopRightCorner | TopEdge) {
        resized.top = edge.1.clamp(0, (region.bottom - MIN_REGION).max(0));
    }
    if matches!(zone, BottomLeftCorner | BottomRightCorner | BottomEdge) {
        resized.bottom = edge.1.clamp((region.top + MIN_REGION).min(height), height);
    }
    resized
}

impl OverlayState {
    /// The pointer shape at `pt`.
    pub(super) fn cursor_at(&self, pt: (i32, i32)) -> PCWSTR {
        match &self.toolbar {
            Some(toolbar) if toolbar.hit_test(pt).is_some() => IDC_HAND,
            Some(toolbar) if toolbar.contains_point(pt) => IDC_ARROW,
            _ => self.editor_cursor(pt),
        }
    }

    // ---- moving -------------------------------------------------------------------------

    pub(super) fn mouse_move(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        let magnified = self.magnified_pixel();
        let previous = std::mem::replace(&mut self.pointer, pt);
        // The size readout shows that it can be dragged.
        if self.mode == OverlayMode::SelectionActive
            && self
                .hud_rect
                .is_some_and(|hud| hud.contains(previous.0, previous.1) != hud.contains(pt.0, pt.1))
        {
            self.redraw(hwnd);
        }
        // A press outside the selection only becomes a new region once it drags.
        if let Some(origin) = self.pending_reselect {
            if !exceeds_drag_threshold(origin, pt, drag_threshold(self.dpi)) {
                return;
            }
            self.begin_reselect(origin);
        }
        match self.mode {
            OverlayMode::Hovering => self.hover(hwnd, pt),
            OverlayMode::DraggingSelection => self.drag_new_region(hwnd, pt, shift),
            OverlayMode::SelectionActive => self.drag_in_session(hwnd, pt, shift),
        }
        if self.magnified_pixel() != magnified {
            self.redraw(hwnd);
        }
    }

    /// The window or monitor a click at `pt` selects; `None` with window snapping turned off.
    fn snap_at(&self, pt: (i32, i32)) -> Option<Rect> {
        if !self.settings.enable_window_snap {
            return None;
        }
        let capture = &self.capture;
        let at = (pt.0 + capture.x, pt.1 + capture.y);
        let area = snap_area(&self.visible_windows, &capture.monitors, at)?;
        let area = Rect::new(
            area.left - capture.x,
            area.top - capture.y,
            area.right - capture.x,
            area.bottom - capture.y,
        );
        Some(area.clamp(capture.width, capture.height))
    }

    /// Highlights what a click selects.
    fn hover(&mut self, hwnd: HWND, pt: (i32, i32)) {
        let snap = self.snap_at(pt);
        if self.hover_snap_rect != snap {
            self.hover_snap_rect = snap;
            self.redraw(hwnd);
        }
    }

    fn drag_new_region(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        // Jitter within the click threshold keeps the window highlight.
        if let Some(start) = self.drag_start
            && (self.committed_selection.is_some()
                || exceeds_drag_threshold(start, pt, drag_threshold(self.dpi)))
        {
            self.committed_selection = Some(dragged_region(&self.capture, start, pt, shift));
            self.redraw(hwnd);
        }
    }

    /// Continues the gesture that a press in the finished selection started; without one the
    /// pointer only hovers the toolbar.
    fn drag_in_session(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        if self.thickness_drag.is_some() {
            self.drag_thickness(hwnd, pt);
        } else if let Some(drag) = self.dragging_selection.take() {
            self.drag_region(hwnd, drag, pt);
        } else if self.dragging_object.is_some() {
            if self.drag_object(pt).is_some() {
                self.redraw(hwnd);
            }
        } else if self.drawing_shape.is_some() {
            self.drag_shape(hwnd, pt, shift);
        } else if self.text_dragging {
            self.drag_text(hwnd, pt);
        } else if self.toolbar.as_mut().is_some_and(|tb| tb.update_hover(pt)) {
            self.redraw(hwnd);
        }
    }

    /// Scrolls the line-width wheel: dragging it up brings the thicker rows to the middle.
    fn drag_thickness(&mut self, hwnd: HWND, pt: (i32, i32)) {
        if let Some(drag) = &mut self.thickness_drag {
            let rise = drag.start_y - pt.1;
            let row = self
                .toolbar
                .as_ref()
                .map_or(1, |toolbar| toolbar.wheel_row_height());
            drag.moved |= rise.abs() > row / 4;
            let value = (drag.start_value + rise / row).clamp(1, 64);
            if drag.moved && value != self.active_thickness {
                if let Some(digits) = &mut self.thickness_input {
                    digits.clear();
                }
                self.change_thickness(value, false);
                self.redraw(hwnd);
            }
        }
    }

    /// Moves or resizes the finished region and goes on with `drag`.
    fn drag_region(&mut self, hwnd: HWND, drag: DragSelectionState, pt: (i32, i32)) {
        if let Some(region) = self.committed_selection {
            match drag.action {
                DragSelectionAction::Move => {
                    let (dx, dy) = (pt.0 - drag.last_pos.0, pt.1 - drag.last_pos.1);
                    self.move_region(region, dx, dy, &drag.covered);
                }
                DragSelectionAction::Resize(zone) => {
                    let edge = grabbed_edge(&self.capture, pt, drag.grab);
                    self.committed_selection =
                        Some(resized_region(&self.capture, region, zone, edge));
                }
            }
        }
        self.dragging_selection = Some(DragSelectionState {
            last_pos: pt,
            ..drag
        });
        self.redraw(hwnd);
    }

    /// Continues the shape being drawn; it stays inside the exported region.
    fn drag_shape(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        let region = self.committed_selection.unwrap_or_default();
        if let Some(shape) = &mut self.drawing_shape {
            match shape {
                InProgressDrawing::Rectangle { start, current }
                | InProgressDrawing::Ellipse { start, current }
                | InProgressDrawing::Blur { start, current, .. } => {
                    let pt = drag_reach(&self.capture, *start, pt);
                    *current = frame_drag_end(*start, pt, shift, region);
                }
                InProgressDrawing::Arrow { start, current }
                | InProgressDrawing::Line { start, current } => {
                    *current = segment_drag_end(*start, pt, shift, region);
                }
                InProgressDrawing::Pen { points } => {
                    let pt = clamp_point(pt, pixel_bounds(region));
                    if points.len() < 32_768
                        && points
                            .last()
                            .is_none_or(|last| (last.0 - pt.0).abs() + (last.1 - pt.1).abs() >= 2)
                    {
                        points.push(pt);
                    }
                }
            }
            self.redraw(hwnd);
        }
    }

    /// Extends the selection in the text box to `pt`.
    fn drag_text(&mut self, hwnd: HWND, pt: (i32, i32)) {
        if let Some(edit) = &mut self.text_edit {
            let at = edit.caret_at(pt);
            if at != edit.caret {
                edit.move_to(at, true);
                start_caret_timer(hwnd);
                self.redraw(hwnd);
            }
        }
    }

    // ---- pressing -----------------------------------------------------------------------

    pub(super) fn mouse_down(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        crate::hotkey::windows_panel_closed();
        hold_mouse(hwnd);
        self.last_down_mode = Some(self.mode);
        self.pending_reselect = None;
        match self.mode {
            OverlayMode::Hovering => {
                self.drag_start = Some(pt);
                self.mode = OverlayMode::DraggingSelection;
            }
            OverlayMode::DraggingSelection => {}
            OverlayMode::SelectionActive => {
                if !self.press_toolbar(hwnd, pt) {
                    self.press_in_session(hwnd, pt, shift);
                }
            }
        }
    }

    /// A press on the toolbar; false when `pt` is not on it. A button is only held down here
    /// and acts when it is released over itself.
    fn press_toolbar(&mut self, hwnd: HWND, pt: (i32, i32)) -> bool {
        let Some(toolbar) = &mut self.toolbar else {
            return false;
        };
        // A press that never got its release must not fire on the next one.
        toolbar.pressed_item = None;
        let item = toolbar.hit_test(pt);
        // Panel padding, gaps and disabled buttons swallow the click.
        let on_toolbar = item.is_some() || toolbar.contains_point(pt);
        match item {
            Some(row @ ToolbarItem::ThicknessOption(_)) => {
                self.activate_toolbar_item(hwnd, row, pt);
            }
            Some(_) => {
                toolbar.pressed_item = item;
                self.redraw(hwnd);
            }
            None => {}
        }
        on_toolbar
    }

    /// A press beside the toolbar while there is a finished selection.
    fn press_in_session(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        if self.thickness_input.take().is_some() {
            set_overlay_text_editing(false);
            self.redraw(hwnd);
        }
        // The picker takes the whole capture, not only the selection, and leaves the
        // selection and annotations alone.
        if self.active_tool == ToolKind::ColorPicker {
            self.pick_color(hwnd, pt);
            return;
        }
        let dpi = self.dpi;
        if let Some(edit) = self
            .text_edit
            .as_mut()
            .filter(|edit| edit.contains(pt, dpi))
        {
            // The press places the caret, Shift extends the selection, and dragging selects;
            // the text stays open.
            let at = edit.caret_at(pt);
            edit.move_to(at, shift);
            self.text_dragging = true;
            start_caret_timer(hwnd);
            self.redraw(hwnd);
            return;
        }
        self.commit_text(hwnd);
        if let Some(region) = self.committed_selection {
            self.press_region(hwnd, region, pt);
        }
    }

    fn press_region(&mut self, hwnd: HWND, region: Rect, pt: (i32, i32)) {
        let zone = hit_selection(&region, pt, self.dpi);
        let on_edge = !matches!(
            zone,
            SelectionHitZone::BorderEdge | SelectionHitZone::Interior | SelectionHitZone::None
        );
        if on_edge {
            self.grab_region(hwnd, region, DragSelectionAction::Resize(zone), pt);
        } else if self.hud_rect.is_some_and(|hud| hud.contains(pt.0, pt.1)) {
            self.grab_region(hwnd, region, DragSelectionAction::Move, pt);
        } else if self.active_tool != ToolKind::Select {
            if region.contains(pt.0, pt.1) {
                self.press_tool(hwnd, region, pt);
            }
        } else if !self.grab_object_handle(pt) {
            match zone {
                SelectionHitZone::BorderEdge => {
                    self.grab_region(hwnd, region, DragSelectionAction::Move, pt);
                }
                SelectionHitZone::Interior => self.grab_object(hwnd, pt),
                _ => {
                    if self.selected_id.take().is_some() {
                        self.redraw(hwnd);
                    } else {
                        // The session is only replaced once the pointer drags.
                        self.pending_reselect = Some(pt);
                    }
                }
            }
        }
    }

    fn grab_region(
        &mut self,
        hwnd: HWND,
        region: Rect,
        action: DragSelectionAction,
        pt: (i32, i32),
    ) {
        let drag = DragSelectionState::new(region, action, pt, &self.objects);
        self.dragging_selection = Some(drag);
        self.selected_id = None;
        self.redraw(hwnd);
    }

    /// Starts resizing the selected object if `pt` is on one of its handles.
    fn grab_object_handle(&mut self, pt: (i32, i32)) -> bool {
        self.dragging_object = self
            .selected_id
            .and_then(|id| self.objects.iter().find(|object| object.id == id))
            .and_then(|object| {
                let radius = object_grip_radius(self.dpi);
                let handle = object.hit_resize_handle(pt, radius, self.dpi)?;
                Some(DragObjectState {
                    id: object.id,
                    action: DragObjectAction::Resize(handle, object.resize_grab(handle, pt)),
                    last_pos: pt,
                    moved: false,
                    original_kind: object.kind.clone(),
                })
            });
        self.dragging_object.is_some()
    }

    /// Selects the object under `pt` and starts moving it; without one nothing is selected.
    fn grab_object(&mut self, hwnd: HWND, pt: (i32, i32)) {
        // A selected object's whole bounding interior is draggable; unselected line work
        // still requires a precise first hit.
        self.dragging_object = self
            .selected_id
            .and_then(|id| self.objects.iter().find(|object| object.id == id))
            .filter(|object| object.geometry_bounds().inflate(4, 4).contains(pt.0, pt.1))
            .or_else(|| self.topmost_object_at(pt))
            .map(|object| DragObjectState {
                id: object.id,
                action: DragObjectAction::Move,
                last_pos: pt,
                moved: false,
                original_kind: object.kind.clone(),
            });
        self.selected_id = self.dragging_object.as_ref().map(|drag| drag.id);
        self.redraw(hwnd);
    }

    /// Starts drawing with the active tool at `pt`, a point inside the selection.
    fn press_tool(&mut self, hwnd: HWND, region: Rect, pt: (i32, i32)) {
        self.selected_id = None;
        let (start, current) = (pt, pt);
        self.drawing_shape = match self.active_tool {
            ToolKind::Step => {
                self.add_step(hwnd, region, pt);
                None
            }
            ToolKind::Text => {
                self.press_text(hwnd, pt);
                None
            }
            ToolKind::Rectangle => Some(InProgressDrawing::Rectangle { start, current }),
            ToolKind::Ellipse => Some(InProgressDrawing::Ellipse { start, current }),
            ToolKind::Arrow => Some(InProgressDrawing::Arrow { start, current }),
            ToolKind::Line => Some(InProgressDrawing::Line { start, current }),
            ToolKind::Pen | ToolKind::Highlight => {
                Some(InProgressDrawing::Pen { points: vec![pt] })
            }
            // Blur and Redact; Select and the colour picker do not draw.
            tool => Some(InProgressDrawing::Blur {
                redact: tool == ToolKind::Redact,
                start,
                current,
            }),
        };
    }

    /// Adds the next numbered step around `pt`, wholly inside the selection when it fits.
    fn add_step(&mut self, hwnd: HWND, region: Rect, pt: (i32, i32)) {
        let number = self
            .objects
            .iter()
            .filter_map(|object| match object.kind {
                AnnotationKind::Step { number, .. } => Some(number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let radius = (14 * self.dpi as i32 / 96).max(14);
        let centre = |at: i32, low: i32, high: i32| {
            if high - low > 2 * radius {
                at.clamp(low + radius, high - radius - 1)
            } else {
                (low + high) / 2
            }
        };
        self.add_object(AnnotationKind::Step {
            pos: (
                centre(pt.0, region.left, region.right),
                centre(pt.1, region.top, region.bottom),
            ),
            number,
            color: self.active_color,
            radius,
        });
        self.redraw(hwnd);
    }

    /// Opens the text under `pt` for editing, or an empty box there.
    fn press_text(&mut self, hwnd: HWND, pt: (i32, i32)) {
        if self.begin_text_reedit(hwnd, pt, true) {
            self.text_dragging = true;
            return;
        }
        let font_size = DEFAULT_FONT_SIZE * self.dpi as i32 / 96;
        let edit = TextEditState::new(pt, String::new(), self.active_color, font_size, None);
        self.text_edit = Some(edit.with_background(self.settings.text_background));
        start_text_input(hwnd);
        self.redraw(hwnd);
    }

    /// Adds a new annotation as one undoable step.
    fn add_object(&mut self, kind: AnnotationKind) {
        let object = AnnotationObject::new(self.next_id, kind);
        self.next_id += 1;
        self.history.record(EditCommand::Add(object.clone()));
        self.objects.push(object);
    }

    // ---- releasing ----------------------------------------------------------------------

    pub(super) fn mouse_up(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        release_mouse();
        self.pending_reselect = None;
        self.text_dragging = false;
        if let Some(toolbar) = &mut self.toolbar
            && let Some(item) = toolbar.pressed_item.take()
        {
            if toolbar.hit_test(pt) == Some(item) {
                self.activate_toolbar_item(hwnd, item, pt);
            } else {
                self.redraw(hwnd);
            }
            return;
        }
        if let Some(drag) = self.thickness_drag.take() {
            self.release_thickness(hwnd, drag);
            return;
        }
        match self.mode {
            OverlayMode::Hovering => {}
            OverlayMode::DraggingSelection => self.release_new_region(hwnd, pt, shift),
            OverlayMode::SelectionActive => self.release_in_session(hwnd, shift),
        }
    }

    /// A plain click on the line-width wheel picks the row and closes it; dragging has already
    /// set the width.
    fn release_thickness(&mut self, hwnd: HWND, drag: ThicknessDrag) {
        if !drag.moved {
            self.change_thickness(drag.picked, false);
            if self.thickness_input.take().is_some() {
                set_overlay_text_editing(false);
            }
        }
        if let Some((id, before)) = self.thickness_drag_original.take()
            && let Some(object) = self.objects.iter().find(|object| object.id == id)
            && before != object.kind
        {
            self.history.record(EditCommand::Modify {
                id,
                old_kind: before,
                new_kind: object.kind.clone(),
            });
        }
        self.persist_editor_preferences();
        self.redraw(hwnd);
    }

    /// Selects the dragged region or, after a click, what the pointer is on. Nothing there and
    /// a region that is too small lead back to choosing one.
    fn release_new_region(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        self.finish_reselect();
        if let Some(start) = self.drag_start.take() {
            let region = if exceeds_drag_threshold(start, pt, drag_threshold(self.dpi)) {
                dragged_region(&self.capture, start, pt, shift)
            } else {
                self.snap_at(pt).unwrap_or_default()
            };
            self.commit_selection(hwnd, region);
        }
    }

    /// Ends the gesture in the finished selection; history gets one step for it.
    fn release_in_session(&mut self, hwnd: HWND, shift: bool) {
        if let Some(drag) = self.dragging_selection.take() {
            let before = drag.original_selection;
            if let Some(after) = self.committed_selection.filter(|after| *after != before) {
                let shift = if drag.action == DragSelectionAction::Move {
                    (after.left - before.left, after.top - before.top)
                } else {
                    (0, 0)
                };
                self.history.record(EditCommand::Selection {
                    before,
                    after,
                    shift,
                    covered: drag.covered,
                });
            }
        } else if let Some(drag) = self.dragging_object.take() {
            if let Some(object) = self.objects.iter().find(|object| object.id == drag.id)
                && object.kind != drag.original_kind
            {
                self.history.record(EditCommand::Modify {
                    id: drag.id,
                    old_kind: drag.original_kind,
                    new_kind: object.kind.clone(),
                });
            }
            self.selected_id = Some(drag.id);
        } else if let Some(shape) = self.drawing_shape.take() {
            if let Some(kind) = self.drawn_kind(shape, shift) {
                self.selected_id = None;
                self.add_object(kind);
            }
        } else {
            return;
        }
        self.redraw(hwnd);
    }

    /// The annotation a finished drawing gesture leaves, inside the region that is exported;
    /// `None` for one that is too small to be meant.
    fn drawn_kind(&self, shape: InProgressDrawing, shift: bool) -> Option<AnnotationKind> {
        let region = self.committed_selection.unwrap_or_default();
        let (color, thickness) = (self.active_color, self.active_thickness);
        let frame = |start, current| dragged_frame(start, current, shift, region);
        let segment = |start, current| dragged_segment(start, current, shift, region);
        match shape {
            InProgressDrawing::Rectangle { start, current } => {
                frame(start, current).map(|rect| AnnotationKind::Rectangle {
                    rect,
                    color,
                    thickness,
                })
            }
            InProgressDrawing::Ellipse { start, current } => {
                frame(start, current).map(|rect| AnnotationKind::Ellipse {
                    rect,
                    color,
                    thickness,
                })
            }
            InProgressDrawing::Arrow { start, current } => {
                segment(start, current).map(|(start, end)| AnnotationKind::Arrow {
                    start,
                    end,
                    color,
                    thickness,
                })
            }
            InProgressDrawing::Line { start, current } => {
                segment(start, current).map(|(start, end)| AnnotationKind::Line {
                    start,
                    end,
                    color,
                    thickness,
                })
            }
            InProgressDrawing::Pen { points } => {
                let first = points.first().copied().unwrap_or_default();
                let bounds = points
                    .iter()
                    .fold(Rect::normalized(first, first), |all, at| {
                        Rect::new(
                            all.left.min(at.0),
                            all.top.min(at.1),
                            all.right.max(at.0),
                            all.bottom.max(at.1),
                        )
                    });
                // A stroke that goes nowhere is a click.
                if bounds.width() < 3 && bounds.height() < 3 {
                    None
                } else if self.active_tool == ToolKind::Highlight {
                    Some(AnnotationKind::Highlight {
                        points,
                        color,
                        thickness,
                    })
                } else {
                    Some(AnnotationKind::Pen {
                        points,
                        color,
                        thickness,
                    })
                }
            }
            InProgressDrawing::Blur {
                start,
                current,
                redact,
            } => frame(start, current).map(|rect| {
                if redact {
                    AnnotationKind::Redact { rect }
                } else {
                    AnnotationKind::Blur {
                        rect,
                        block_size: DEFAULT_BLUR_BLOCK,
                    }
                }
            }),
        }
    }

    // ---- double clicks and the wheel ----------------------------------------------------

    /// Double-clicking a finished text with Select/move reopens it, the caret after the last
    /// character. A text box already open takes the click as a caret placement.
    pub(super) fn double_click(&mut self, hwnd: HWND, pt: (i32, i32), shift: bool) {
        let over_toolbar = self
            .toolbar
            .as_ref()
            .is_some_and(|toolbar| toolbar.contains_point(pt));
        if self.mode == OverlayMode::SelectionActive
            && self.active_tool == ToolKind::Select
            && self.text_edit.is_none()
            && !over_toolbar
            && self.begin_text_reedit(hwnd, pt, false)
        {
            return;
        }
        // A fast second press is an ordinary press, unless the first one belonged to another
        // mode (double-clicking a hovered window to snap it).
        if self.last_down_mode == Some(self.mode) {
            self.mouse_down(hwnd, pt, shift);
        }
    }

    /// Turning the mouse wheel over the line width changes it; false anywhere else. `delta` is
    /// 120 for each notch.
    pub(super) fn mouse_wheel(&mut self, hwnd: HWND, pt: (i32, i32), delta: i32) -> bool {
        let item = self.toolbar.as_ref().and_then(|tb| tb.hit_test(pt));
        if self.mode != OverlayMode::SelectionActive
            || !matches!(
                item,
                Some(ToolbarItem::Thickness | ToolbarItem::ThicknessOption(_))
            )
        {
            self.thickness_wheel_remainder = 0;
            return false;
        }
        self.thickness_wheel_remainder += delta;
        let steps = self.thickness_wheel_remainder / 120;
        self.thickness_wheel_remainder %= 120;
        if steps != 0 {
            if let Some(digits) = &mut self.thickness_input {
                digits.clear();
            }
            // Like a list: scrolling down brings the thicker rows up.
            let value = (self.active_thickness - steps).clamp(1, 64);
            if value != self.active_thickness {
                self.change_thickness(value, true);
                self.redraw(hwnd);
            }
        }
        true
    }
}
