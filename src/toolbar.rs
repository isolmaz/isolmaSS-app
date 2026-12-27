use crate::annotation::{AnnotationKind, AnnotationObject, ToolKind, bgra_to_colorref};
use crate::capture::Rect;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{HDC, PATCOPY, PatBlt};

mod menu;
pub use menu::show_command_menu;
#[cfg(test)]
mod render_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Undo,
    Redo,
    Save,
    /// Listed in the command menu and bound to Ctrl+Shift+S only.
    SaveAs,
    Copy,
    Upload,
    /// Uploads with a password and an expiry of its own; listed in the command menu only.
    UploadOptions,
    /// Listed in the command menu and bound to Ctrl+T only; the toolbar has no button for it.
    Pin,
    /// Copies the text of the selection.
    CopyText,
    /// Covers the e-mail addresses and phone numbers of the selection; listed in the command
    /// menu and bound to Ctrl+Shift+R only.
    RedactSensitive,
    /// Selects the whole monitor; listed in the command menu and bound to Ctrl+A only.
    SelectMonitor,
    /// Opens the command menu, as F10 does.
    AllCommands,
    Settings,
    Cancel,
}

/// The tools that are always on the rail, top to bottom.
const MAIN_TOOLS: [ToolKind; 6] = [
    ToolKind::Select,
    ToolKind::Rectangle,
    ToolKind::Arrow,
    ToolKind::Pen,
    ToolKind::Text,
    ToolKind::Blur,
];

/// The tools behind the "more tools" chevron, top to bottom. They open in a second column, each
/// on the row of the main tool it is related to. A collapsed rail leaves them out.
pub const MORE_TOOLS: [ToolKind; 6] = [
    ToolKind::ColorPicker,
    ToolKind::Ellipse,
    ToolKind::Line,
    ToolKind::Highlight,
    ToolKind::Step,
    ToolKind::Redact,
];

/// The commands at the end of the action bar, left to right. The ones up to Upload deliver the
/// selection; a wider gap sets the rest apart.
const ACTION_BAR: [ToolbarAction; 7] = [
    ToolbarAction::Copy,
    ToolbarAction::CopyText,
    ToolbarAction::Save,
    ToolbarAction::Upload,
    ToolbarAction::AllCommands,
    ToolbarAction::Settings,
    ToolbarAction::Cancel,
];

fn is_more_tool(item: ToolbarItem) -> bool {
    matches!(item, ToolbarItem::Tool(tool) if MORE_TOOLS.contains(&tool))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarItem {
    Tool(ToolKind),
    MoreTools,
    Action(ToolbarAction),
    /// The active color as a single swatch; a click opens the color dialog.
    Color,
    /// Compact line-width button; a click opens the wheel below it.
    Thickness,
    /// One value row of the open line-width wheel.
    ThicknessOption(i32),
    /// Toggles the filled box behind text.
    TextBackground,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarButton {
    pub item: ToolbarItem,
    pub rect: Rect,
    pub is_enabled: bool,
    /// Mirrors the toolbar's active tool/color/thickness for menu check marks.
    pub is_checked: bool,
}

/// The label that names the button under the pointer.
struct Tooltip {
    text: &'static str,
    keys: Option<&'static str>,
    /// Width of `text`; the keys follow it.
    text_width: i32,
    bounds: Rect,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Toolbar {
    pub tool_bounds: Rect,
    pub action_bounds: Rect,
    /// The open line-width wheel, drawn under (or above) the thickness button.
    pub wheel_bounds: Option<Rect>,
    pub buttons: Vec<ToolbarButton>,
    pub hovered_item: Option<ToolbarItem>,
    /// The button held down by the primary mouse button. It is drawn pressed only while
    /// it is also hovered, so dragging off it shows the command will not run.
    pub pressed_item: Option<ToolbarItem>,
    pub active_color: [u8; 4],
    pub active_thickness: i32,
    pub dpi: u32,
    expanded: bool,
    /// Whether the second column opens to the right of the main one; the chevron points there.
    opens_right: bool,
    viewport: Rect,
    /// The captured region the panels float around; tooltips open away from it.
    selection: Rect,
    wheel_row: i32,
}

impl Toolbar {
    pub const TOOL_BUTTON: i32 = 32;
    pub const ACTION_HEIGHT: i32 = 42;
    /// Air between the panels and the edge of the work area.
    pub const OUTER_PAD: i32 = 8;
    /// Air between the selection and the panels when they sit outside it.
    pub const GAP: i32 = 8;
    /// Air between the selection edge and the panels when they sit inside it.
    pub const INNER_PAD: i32 = 10;
    /// Rows shown by the line-width wheel; the middle row is the active value.
    pub const WHEEL_ROWS: i32 = 5;
    pub const WHEEL_ROW: i32 = 26;

    /// Builds a floating tool rail and action strip. Each panel flips to the
    /// opposite edge when the selection reaches a monitor boundary. An expanded rail has the
    /// tools behind the chevron in a second column; a grid replaces the panels when they do
    /// not fit the work area.
    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        selection: &Rect,
        viewport: Rect,
        active_tool: ToolKind,
        active_color: [u8; 4],
        active_thickness: i32,
        expanded: bool,
        show_color: bool,
        show_thickness: bool,
        thickness_open: bool,
        can_undo: bool,
        can_redo: bool,
        dpi: u32,
        text_background: Option<bool>,
    ) -> Self {
        let scale = |value: i32| value * dpi as i32 / 96;
        let outer_pad = scale(Self::OUTER_PAD);
        let gap = scale(Self::GAP);
        let inner_pad = scale(Self::INNER_PAD);
        let pad = scale(6);
        let tool_button = scale(Self::TOOL_BUTTON);
        let group_gap = scale(6);
        let step = tool_button + scale(2);
        // The chevron, Undo and Redo follow the tools in the main column.
        let rows = MAIN_TOOLS.len() as i32 + 3;
        let tool_height = pad * 2 + rows * tool_button + (rows - 1) * scale(2) + 2 * group_gap;
        let tool_width = tool_button + pad * 2 + if expanded { step } else { 0 };

        let action_button = scale(32);
        let action_gap = scale(3);
        let thickness_width = scale(52);
        let section_gap = scale(8);
        let style_width = if show_color {
            action_button + section_gap
        } else {
            0
        } + if show_thickness {
            thickness_width + section_gap
        } else {
            0
        } + if text_background.is_some() {
            action_button + section_gap
        } else {
            0
        };
        let action_count = ACTION_BAR.len() as i32;
        let action_width = pad * 2
            + style_width
            + action_count * action_button
            + (action_count - 2) * action_gap
            + section_gap;
        let action_height = scale(Self::ACTION_HEIGHT);
        let safe = Rect::new(
            viewport.left + outer_pad,
            viewport.top + outer_pad,
            // Never invert the insets on a degenerate (impossible tiny) work area.
            (viewport.right - outer_pad).max(viewport.left + outer_pad),
            (viewport.bottom - outer_pad).max(viewport.top + outer_pad),
        );
        let contains = |outer: Rect, inner: Rect| {
            inner.left >= outer.left
                && inner.top >= outer.top
                && inner.right <= outer.right
                && inner.bottom <= outer.bottom
        };
        let make_l = |right: bool, below: bool, shared_x: i32, shared_y: i32| {
            let tool = match (right, below) {
                (true, true) => Rect::new(
                    shared_x - tool_width,
                    shared_y - tool_height,
                    shared_x,
                    shared_y,
                ),
                (false, true) => Rect::new(
                    shared_x,
                    shared_y - tool_height,
                    shared_x + tool_width,
                    shared_y,
                ),
                (true, false) => Rect::new(
                    shared_x - tool_width,
                    shared_y,
                    shared_x,
                    shared_y + tool_height,
                ),
                (false, false) => Rect::new(
                    shared_x,
                    shared_y,
                    shared_x + tool_width,
                    shared_y + tool_height,
                ),
            };
            let action = match (right, below) {
                (true, true) => Rect::new(
                    shared_x - action_width,
                    shared_y,
                    shared_x,
                    shared_y + action_height,
                ),
                (false, true) => Rect::new(
                    shared_x,
                    shared_y,
                    shared_x + action_width,
                    shared_y + action_height,
                ),
                (true, false) => Rect::new(
                    shared_x - action_width,
                    shared_y - action_height,
                    shared_x,
                    shared_y,
                ),
                (false, false) => Rect::new(
                    shared_x,
                    shared_y - action_height,
                    shared_x + action_width,
                    shared_y,
                ),
            };
            (tool, action)
        };

        // Every placement comes with whether its rail is held at its left edge, right after the
        // selection. The second column then opens to the right, and to the left where the right
        // edge is held, so the main column keeps its place.
        let outside = [
            (
                true,
                true,
                selection.right + gap + tool_width,
                selection.bottom + gap,
            ),
            (
                false,
                true,
                selection.left - gap - tool_width,
                selection.bottom + gap,
            ),
            (
                true,
                false,
                selection.right + gap + tool_width,
                selection.top - gap,
            ),
            (
                false,
                false,
                selection.left - gap - tool_width,
                selection.top - gap,
            ),
        ]
        .into_iter()
        .map(|(right, below, x, y)| (make_l(right, below, x, y), right))
        .find(|((tool, action), _)| contains(safe, *tool) && contains(safe, *action));

        // A selection as tall as the work area (a window snapped to half the screen)
        // leaves no room above or below it, but usually plenty beside it. The action bar
        // stays level with the selection's bottom edge and the rail sits directly above.
        let bar_top = selection.bottom.min(safe.bottom) - action_height;
        let beside = [(false, selection.right + gap), (true, selection.left - gap)]
            .into_iter()
            .map(|(right, x)| (make_l(right, true, x, bar_top), !right))
            .find(|((tool, action), _)| contains(safe, *tool) && contains(safe, *action));

        let inside = if selection.width() >= action_width + inner_pad * 2
            && selection.height() >= tool_height + action_height + inner_pad * 2
        {
            let shared_x = selection.right - inner_pad;
            let shared_y = selection.bottom - inner_pad - action_height;
            let candidate = make_l(true, true, shared_x, shared_y);
            (contains(safe, candidate.0) && contains(safe, candidate.1))
                .then_some((candidate, false))
        } else {
            None
        };

        // A selection as wide as the work area leaves no room for the rail beside it, but often
        // enough above or below: the whole L goes there, its bar next to the selection and its
        // right side as far right as the work area allows.
        let after_selection = selection.right + gap + tool_width;
        let flush_right =
            after_selection.clamp((safe.left + action_width).min(safe.right), safe.right);
        let held_left = flush_right == after_selection;
        let flush = [
            (true, selection.top - gap - action_height),
            (false, selection.bottom + gap + action_height),
        ]
        .into_iter()
        .map(|(rail_on_top, y)| (make_l(true, rail_on_top, flush_right, y), held_left))
        .find(|((tool, action), _)| contains(safe, *tool) && contains(safe, *action));

        let ((tool_bounds, action_bounds), opens_right) =
            outside.or(beside).or(flush).or(inside).unwrap_or_else(|| {
                // Nothing keeps the selection free. Keep the complete L bounded to the selected
                // monitor's work area rather than leaking onto another monitor.
                let corner = make_l(true, true, safe.right, safe.bottom - action_height);
                (corner, false)
            });

        let mut buttons = Vec::with_capacity(
            rows as usize
                + MORE_TOOLS.len()
                + usize::from(show_color)
                + usize::from(show_thickness)
                + ACTION_BAR.len(),
        );
        let column_x = |column: usize| {
            let offset = column as i32 * step;
            if opens_right {
                tool_bounds.left + pad + offset
            } else {
                tool_bounds.right - pad - tool_button - offset
            }
        };
        let rail_items = MAIN_TOOLS
            .map(ToolbarItem::Tool)
            .into_iter()
            .chain([ToolbarItem::MoreTools])
            .chain(MORE_TOOLS.map(ToolbarItem::Tool))
            .chain([ToolbarAction::Undo, ToolbarAction::Redo].map(ToolbarItem::Action));
        let mut y = [tool_bounds.top + pad; 2];
        for item in rail_items.filter(|item| expanded || !is_more_tool(*item)) {
            let is_enabled = match item {
                ToolbarItem::Action(ToolbarAction::Undo) => can_undo,
                ToolbarItem::Action(ToolbarAction::Redo) => can_redo,
                _ => true,
            };
            let is_checked = matches!(item, ToolbarItem::Tool(tool) if tool == active_tool)
                || matches!(item, ToolbarItem::MoreTools)
                    && (expanded || is_more_tool(ToolbarItem::Tool(active_tool)));
            let column = usize::from(is_more_tool(item));
            let (left, top) = (column_x(column), y[column]);
            buttons.push(ToolbarButton {
                item,
                rect: Rect::new(left, top, left + tool_button, top + tool_button),
                is_enabled,
                is_checked,
            });
            // The gap after the first row is in both columns, which keeps the rows level.
            let ends_group = matches!(
                item,
                ToolbarItem::Tool(ToolKind::Select | ToolKind::ColorPicker)
                    | ToolbarItem::MoreTools
            );
            y[column] += step + if ends_group { group_gap } else { 0 };
        }
        let item_y = action_bounds.top + (action_height - action_button) / 2;
        let mut x = action_bounds.left + pad;
        if show_color {
            buttons.push(ToolbarButton {
                item: ToolbarItem::Color,
                rect: Rect::new(x, item_y, x + action_button, item_y + action_button),
                is_enabled: true,
                is_checked: false,
            });
            x += action_button + section_gap;
        }
        if show_thickness {
            buttons.push(ToolbarButton {
                item: ToolbarItem::Thickness,
                rect: Rect::new(x, item_y, x + thickness_width, item_y + action_button),
                is_enabled: true,
                is_checked: thickness_open,
            });
            x += thickness_width + section_gap;
        }
        if let Some(on) = text_background {
            buttons.push(ToolbarButton {
                item: ToolbarItem::TextBackground,
                rect: Rect::new(x, item_y, x + action_button, item_y + action_button),
                is_enabled: true,
                is_checked: on,
            });
            x += action_button + section_gap;
        }
        for action in ACTION_BAR {
            buttons.push(ToolbarButton {
                item: ToolbarItem::Action(action),
                rect: Rect::new(x, item_y, x + action_button, item_y + action_button),
                is_enabled: true,
                is_checked: false,
            });
            x += action_button
                + if action == ToolbarAction::Upload {
                    section_gap
                } else {
                    action_gap
                };
        }
        let mut toolbar = Self {
            tool_bounds,
            action_bounds,
            wheel_bounds: None,
            buttons,
            hovered_item: None,
            pressed_item: None,
            active_color,
            active_thickness,
            dpi,
            expanded,
            opens_right,
            viewport,
            selection: *selection,
            wheel_row: scale(Self::WHEEL_ROW),
        };
        if tool_height + action_height > safe.height() || action_width > safe.width() {
            toolbar.arrange_grid(safe);
        }
        if thickness_open {
            toolbar.add_wheel(safe);
        }
        toolbar
    }

    /// A grid keeps every command reachable on short/high-DPI work areas.
    fn arrange_grid(&mut self, safe: Rect) {
        let count = (self.buttons.len() as i32).max(1);
        let mut cell = (32 * self.dpi as i32 / 96).max(8);
        loop {
            let cols = (safe.width() / cell).max(1);
            let rows = (count + cols - 1) / cols;
            if (rows * cell <= safe.height() && cols * cell <= safe.width()) || cell <= 8 {
                break;
            }
            cell -= 1;
        }
        let cols = (safe.width() / cell).max(1).min(count);
        let rows = (count + cols - 1) / cols;
        // Clamp into the safe area: an undersized work area must still yield
        // in-bounds rectangles instead of buttons above or beyond the viewport.
        let bounds = Rect::new(
            safe.left,
            (safe.bottom - rows * cell).max(safe.top),
            (safe.left + cols * cell).min(safe.right).max(safe.left),
            safe.bottom,
        );
        let clamp = |value: i32, low: i32, high: i32| value.clamp(low, high.max(low));
        for (index, button) in self.buttons.iter_mut().enumerate() {
            let x = bounds.left + index as i32 % cols * cell;
            let y = bounds.top + index as i32 / cols * cell;
            let left = clamp(x + 2, bounds.left, bounds.right);
            let right = clamp(x + cell - 2, left, bounds.right);
            let top = clamp(y + 2, bounds.top, bounds.bottom);
            let bottom = clamp(y + cell - 2, top, bounds.bottom);
            button.rect = Rect::new(left, top, right, bottom);
        }
        self.tool_bounds = bounds;
        self.action_bounds = bounds;
        // Here the tools behind the chevron follow it.
        self.opens_right = true;
        self.dpi = (cell * 96 / 32).max(24) as u32;
        self.wheel_row = (cell * Self::WHEEL_ROW / 32).max(12);
    }

    /// Opens the line-width wheel under the thickness button, or above it when the work
    /// area has no room below. A rail at the bar's left end can reach under that button;
    /// the wheel then takes the side that clears the rail, else moves right past it, and
    /// never covers a rail button. In a grid, where buttons are all around that button, it
    /// opens beyond the whole grid. Rows run from thin (top) to thick.
    fn add_wheel(&mut self, safe: Rect) {
        let Some(anchor) = self
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::Thickness)
            .map(|button| button.rect)
        else {
            return;
        };
        let row = self.wheel_row;
        let pad = (4 * self.dpi as i32 / 96).max(1);
        let height = Self::WHEEL_ROWS * row + pad * 2;
        let width = anchor.width().max(row * 2);
        let rail = (self.tool_bounds != self.action_bounds).then_some(self.tool_bounds);
        let beyond = if rail.is_some() {
            anchor
        } else {
            self.tool_bounds
        };
        let below = beyond.bottom + pad;
        let above = beyond.top - pad - height;
        let past_rail = rail.map_or(anchor.left, |rail| rail.right + pad);
        let bounds_at = |top: i32, left: i32| {
            let left = left.clamp(safe.left, (safe.right - width).max(safe.left));
            Rect::new(left, top, left + width, top + height)
        };
        let bounds = [
            (below, anchor.left),
            (above, anchor.left),
            (below, past_rail),
            (above, past_rail),
        ]
        .into_iter()
        .map(|(top, left)| bounds_at(top, left))
        .find(|bounds| {
            bounds.top >= safe.top
                && bounds.bottom <= safe.bottom
                && rail.is_none_or(|rail| !bounds.intersects(&rail))
        })
        .unwrap_or_else(|| {
            // Not enough room on either side: keep it in view, as high as it goes.
            bounds_at(
                above.clamp(safe.top, (safe.bottom - height).max(safe.top)),
                anchor.left,
            )
        });
        let center = Self::WHEEL_ROWS / 2;
        for index in 0..Self::WHEEL_ROWS {
            let value = self.active_thickness + index - center;
            if !(1..=64).contains(&value) {
                continue;
            }
            let y = bounds.top + pad + index * row;
            self.buttons.push(ToolbarButton {
                item: ToolbarItem::ThicknessOption(value),
                rect: Rect::new(bounds.left + pad, y, bounds.right - pad, y + row),
                is_enabled: true,
                is_checked: value == self.active_thickness,
            });
        }
        self.wheel_bounds = Some(bounds);
    }

    /// Height of one wheel row, used to turn a vertical drag into steps.
    pub fn wheel_row_height(&self) -> i32 {
        self.wheel_row.max(1)
    }

    /// Checks if a point is within the toolbar bounds.
    pub fn contains_point(&self, pt: (i32, i32)) -> bool {
        self.tool_bounds.contains(pt.0, pt.1)
            || self.action_bounds.contains(pt.0, pt.1)
            || self
                .wheel_bounds
                .is_some_and(|wheel| wheel.contains(pt.0, pt.1))
    }

    /// The buttons under `pt`, topmost first. The wheel is pushed last and drawn on top of
    /// whatever is under its panel, so on the panel only its rows count: its padding and
    /// empty rows hit nothing beneath.
    fn buttons_at(&self, pt: (i32, i32)) -> impl Iterator<Item = &ToolbarButton> {
        let on_wheel = self
            .wheel_bounds
            .is_some_and(|wheel| wheel.contains(pt.0, pt.1));
        self.buttons.iter().rev().filter(move |button| {
            button.rect.contains(pt.0, pt.1)
                && (!on_wheel || matches!(button.item, ToolbarItem::ThicknessOption(_)))
        })
    }

    /// Hit-tests for a button under cursor.
    pub fn hit_test(&self, pt: (i32, i32)) -> Option<ToolbarItem> {
        if !self.contains_point(pt) {
            return None;
        }
        self.buttons_at(pt)
            .find(|button| button.is_enabled)
            .map(|button| button.item)
    }

    /// Updates hover state based on mouse coordinates.
    pub fn update_hover(&mut self, pt: (i32, i32)) -> bool {
        let new_hover = self.buttons_at(pt).next().map(|button| button.item);
        if self.hovered_item != new_hover {
            self.hovered_item = new_hover;
            true
        } else {
            false
        }
    }

    /// Flat, high-contrast controls share the settings window's visual language.
    pub fn render(&self, hdc: HDC, thickness_input: Option<&str>) {
        use crate::drawing::{corner_diameter, elevation, icon, label, rounded};
        use crate::theme::{RADIUS_CONTROL, RADIUS_OVERLAY};
        let scale = |value: i32| (value * self.dpi as i32 / 96).max(1);
        // `rounded` takes the corner diameter; the radii are visible radii.
        let corner = |radius: i32| corner_diameter(radius, self.dpi);
        // Native Fluent chrome from the shared token set (light/dark aware).
        let tokens = crate::theme::tokens();
        let card = tokens.card;
        let stroke = tokens.stroke;
        let text = tokens.text;
        let muted = tokens.text_disabled;
        let accent = tokens.accent;
        let tint = tokens.accent_tint;
        for (index, panel) in [self.tool_bounds, self.action_bounds]
            .into_iter()
            .enumerate()
        {
            if index == 1 && self.tool_bounds == self.action_bounds {
                continue;
            }
            elevation(hdc, panel, scale(RADIUS_OVERLAY), self.dpi);
            rounded(hdc, panel, corner(RADIUS_OVERLAY), card, stroke);
        }
        let mut wheel_drawn = false;
        for button in &self.buttons {
            if !wheel_drawn
                && matches!(button.item, ToolbarItem::ThicknessOption(_))
                && let Some(wheel) = self.wheel_bounds
            {
                wheel_drawn = true;
                elevation(hdc, wheel, scale(RADIUS_OVERLAY), self.dpi);
                rounded(hdc, wheel, corner(RADIUS_OVERLAY), card, stroke);
            }
            let hovered = self.hovered_item == Some(button.item) && button.is_enabled;
            let pressed = hovered && self.pressed_item == Some(button.item);
            let selected = button.is_checked
                && matches!(
                    button.item,
                    ToolbarItem::Tool(_)
                        | ToolbarItem::MoreTools
                        | ToolbarItem::Thickness
                        | ToolbarItem::ThicknessOption(_)
                        | ToolbarItem::TextBackground
                );
            let primary = button.item == ToolbarItem::Action(ToolbarAction::Copy);
            // Hover and press stay neutral so they never read as a second selection;
            // a selected button keeps its tint and accent border while pressed.
            let fill = if primary && pressed {
                tokens.accent_pressed
            } else if primary && hovered {
                tokens.accent_hover
            } else if primary {
                accent
            } else if selected {
                tint
            } else if pressed {
                tokens.subtle_pressed
            } else if hovered {
                tokens.subtle_hover
            } else {
                card
            };
            let ink = if !button.is_enabled {
                muted
            } else if primary {
                tokens.accent_text
            } else if selected {
                tokens.accent_ink
            } else {
                text
            };
            rounded(
                hdc,
                button.rect,
                corner(RADIUS_CONTROL),
                fill,
                if selected { tokens.accent_ink } else { fill },
            );
            match button.item {
                ToolbarItem::Color => {
                    let swatch = button.rect.inflate(-scale(6), -scale(6));
                    rounded(
                        hdc,
                        swatch,
                        corner(RADIUS_CONTROL),
                        bgra_to_colorref(self.active_color),
                        stroke,
                    );
                }
                ToolbarItem::Thickness => {
                    // A dot sized like the stroke, then the value in px.
                    let diameter = scale(self.active_thickness.clamp(2, 14));
                    let dot_center = button.rect.left + scale(15);
                    let cy = (button.rect.top + button.rect.bottom) / 2;
                    rounded(
                        hdc,
                        Rect::new(
                            dot_center - diameter / 2,
                            cy - diameter / 2,
                            dot_center - diameter / 2 + diameter,
                            cy - diameter / 2 + diameter,
                        ),
                        diameter,
                        ink,
                        ink,
                    );
                    let value = match thickness_input {
                        Some(digits) if !digits.is_empty() => digits.to_owned(),
                        _ => self.active_thickness.to_string(),
                    };
                    label(
                        hdc,
                        Rect::new(
                            button.rect.left + scale(26),
                            button.rect.top,
                            button.rect.right - scale(4),
                            button.rect.bottom,
                        ),
                        &value,
                        scale(12),
                        ink,
                        true,
                    );
                }
                ToolbarItem::ThicknessOption(value) => {
                    let ink = if button.is_checked {
                        tokens.accent_ink
                    } else if (value - self.active_thickness).abs() > 1 {
                        muted
                    } else {
                        text
                    };
                    label(
                        hdc,
                        button.rect,
                        &value.to_string(),
                        scale(if button.is_checked { 13 } else { 11 }),
                        ink,
                        true,
                    );
                }
                ToolbarItem::TextBackground => {
                    // A letter in a box: the box is filled, and the letter takes the
                    // button's fill, while the background is on.
                    let side = scale(18);
                    let left = (button.rect.left + button.rect.right - side) / 2;
                    let top = (button.rect.top + button.rect.bottom - side) / 2;
                    let square = Rect::new(left, top, left + side, top + side);
                    let on = button.is_checked;
                    rounded(
                        hdc,
                        square,
                        corner(RADIUS_CONTROL),
                        if on { ink } else { fill },
                        ink,
                    );
                    label(
                        hdc,
                        square,
                        "A",
                        scale(12),
                        if on { fill } else { ink },
                        true,
                    );
                }
                ToolbarItem::Tool(tool) => {
                    draw_tool_icon(hdc, button.rect, tool, ink, card, self.dpi)
                }
                ToolbarItem::MoreTools => {
                    // It points to where the second column opens, and back while that is open.
                    let chevron = if self.expanded != self.opens_right {
                        0xe76c
                    } else {
                        0xe76b
                    };
                    icon(hdc, button.rect, chevron, scale(16), ink, true);
                }
                ToolbarItem::Action(action) => {
                    draw_action_icon(hdc, button.rect, action, ink, self.dpi)
                }
            }
        }
        if let Some(tip) = self.tooltip() {
            let size = scale(TOOLTIP_TEXT);
            elevation(hdc, tip.bounds, scale(RADIUS_OVERLAY), self.dpi);
            rounded(
                hdc,
                tip.bounds,
                corner(RADIUS_OVERLAY),
                tokens.card,
                tokens.stroke,
            );
            let inner = tip.bounds.inflate(-scale(TOOLTIP_PAD), 0);
            label(hdc, inner, tip.text, size, tokens.text, false);
            if let Some(keys) = tip.keys {
                let left = (inner.left + tip.text_width + scale(TOOLTIP_SPLIT)).min(inner.right);
                let rect = Rect::new(left, inner.top, inner.right, inner.bottom);
                label(hdc, rect, keys, size, tokens.text_secondary, false);
            }
        }
    }

    /// The tooltip of the button under the pointer.
    fn tooltip(&self) -> Option<Tooltip> {
        let item = self.hovered_item?;
        let button = self.buttons.iter().find(|button| button.item == item)?;
        let text = tooltip_text(item, self.expanded)?;
        let keys = shortcut(item);
        let scale = |value: i32| (value * self.dpi as i32 / 96).max(1);
        // `label` draws with a negative (character-height) size; measure the same way.
        let width_of = |text: &str| crate::drawing::measure_text(text, -scale(TOOLTIP_TEXT)).0;
        let text_width = width_of(text);
        let keys_width = keys.map_or(0, |keys| width_of(keys) + scale(TOOLTIP_SPLIT));
        let width = (text_width + keys_width + scale(TOOLTIP_PAD) * 2)
            .min((self.viewport.width() - scale(4) * 2).max(1));
        Some(Tooltip {
            text,
            keys,
            text_width,
            bounds: self.tooltip_bounds(button.rect, width, scale(30)),
        })
    }

    /// The area [`render`](Self::render) draws in, shadows and the tooltip included.
    pub fn painted_area(&self) -> Rect {
        let tooltip = self.tooltip().map(|tip| tip.bounds);
        [Some(self.tool_bounds), Some(self.action_bounds)]
            .into_iter()
            .chain([self.wheel_bounds, tooltip])
            .flatten()
            .fold(Rect::default(), |area, panel| {
                area.union(&crate::drawing::elevation_extent(panel, self.dpi))
            })
    }

    /// Where the tooltip for the button at `anchor` opens. Rail buttons get it beside the
    /// rail, vertically centred, so it never covers the next button in the column; the
    /// action bar's buttons get it above or below. Either way it opens on the side away
    /// from the selection when that fits, and is always kept inside the viewport.
    fn tooltip_bounds(&self, anchor: Rect, width: i32, height: i32) -> Rect {
        let margin = (4 * self.dpi as i32 / 96).max(1);
        let view = self.viewport;
        let (min_x, min_y) = (view.left + margin, view.top + margin);
        let max_x = (view.right - width - margin).max(min_x);
        let max_y = (view.bottom - height - margin).max(min_y);
        let fits_x = |x: i32| (min_x..=max_x).contains(&x);
        let fits_y = |y: i32| (min_y..=max_y).contains(&y);
        let selection = self.selection;
        let beside_rail = self.tool_bounds != self.action_bounds
            && self.tool_bounds.contains(anchor.left, anchor.top);
        if beside_rail {
            let rail = self.tool_bounds;
            let right = rail.right + margin;
            let left = rail.left - margin - width;
            let rail_is_right_of_selection =
                rail.left + rail.right >= selection.left + selection.right;
            let (first, second) = if rail_is_right_of_selection {
                (right, left)
            } else {
                (left, right)
            };
            let x = [first, second]
                .into_iter()
                .find(|x| fits_x(*x))
                .unwrap_or_else(|| first.clamp(min_x, max_x));
            let y = ((anchor.top + anchor.bottom - height) / 2).clamp(min_y, max_y);
            return Rect::new(x, y, x + width, y + height);
        }
        let below = anchor.bottom + margin;
        let above = anchor.top - height - margin;
        let bar = self.action_bounds;
        let bar_is_below_selection = bar.top + bar.bottom >= selection.top + selection.bottom;
        let (first, second) = if bar_is_below_selection {
            (below, above)
        } else {
            (above, below)
        };
        let y = [first, second]
            .into_iter()
            .find(|y| fits_y(*y))
            .unwrap_or_else(|| first.clamp(min_y, max_y));
        let x = anchor.left.clamp(min_x, max_x);
        Rect::new(x, y, x + width, y + height)
    }
}

/// Size of the tooltip text and the air on either side of it, in 96-DPI pixels.
const TOOLTIP_TEXT: i32 = 13;
const TOOLTIP_PAD: i32 = 10;
/// Air between the name of a button and its keys.
const TOOLTIP_SPLIT: i32 = 8;

/// The name of a button in its tooltip.
fn tooltip_text(item: ToolbarItem, expanded: bool) -> Option<&'static str> {
    Some(match item {
        ToolbarItem::Tool(ToolKind::Select) => crate::i18n::t("Select and move"),
        ToolbarItem::Tool(ToolKind::Rectangle) => crate::i18n::t("Frame"),
        ToolbarItem::Tool(ToolKind::Arrow) => crate::i18n::t("Arrow"),
        ToolbarItem::Tool(ToolKind::Ellipse) => crate::i18n::t("Ellipse"),
        ToolbarItem::Tool(ToolKind::Line) => crate::i18n::t("Line"),
        ToolbarItem::Tool(ToolKind::Pen) => crate::i18n::t("Pen"),
        ToolbarItem::Tool(ToolKind::Highlight) => crate::i18n::t("Highlighter"),
        ToolbarItem::Tool(ToolKind::Step) => crate::i18n::t("Numbered steps"),
        ToolbarItem::Tool(ToolKind::Text) => crate::i18n::t("Text"),
        ToolbarItem::Tool(ToolKind::Blur) => crate::i18n::t("Blur"),
        ToolbarItem::Tool(ToolKind::Redact) => crate::i18n::t("Redact"),
        ToolbarItem::Tool(ToolKind::ColorPicker) => crate::i18n::t("Pick color"),
        ToolbarItem::MoreTools if expanded => crate::i18n::t("Hide more tools"),
        ToolbarItem::MoreTools => crate::i18n::t("More tools"),
        ToolbarItem::Action(ToolbarAction::Undo) => crate::i18n::t("Undo"),
        ToolbarItem::Action(ToolbarAction::Redo) => crate::i18n::t("Redo"),
        ToolbarItem::Action(ToolbarAction::Save) => crate::i18n::t("Save"),
        ToolbarItem::Action(ToolbarAction::SaveAs) => crate::i18n::t("Save as…"),
        ToolbarItem::Action(ToolbarAction::Copy) => crate::i18n::t("Copy"),
        ToolbarItem::Action(ToolbarAction::Upload) => crate::i18n::t("Upload"),
        ToolbarItem::Action(ToolbarAction::UploadOptions) => {
            crate::i18n::t("Upload with password or expiry…")
        }
        ToolbarItem::Action(ToolbarAction::Pin) => crate::i18n::t("Pin to screen"),
        ToolbarItem::Action(ToolbarAction::CopyText) => crate::i18n::t("Copy text"),
        ToolbarItem::Action(ToolbarAction::RedactSensitive) => {
            crate::i18n::t("Redact emails and phone numbers")
        }
        ToolbarItem::Action(ToolbarAction::SelectMonitor) => {
            crate::i18n::t("Select the whole monitor")
        }
        ToolbarItem::Action(ToolbarAction::AllCommands) => crate::i18n::t("All commands"),
        ToolbarItem::Action(ToolbarAction::Settings) => crate::i18n::t("Settings"),
        ToolbarItem::Action(ToolbarAction::Cancel) => crate::i18n::t("Cancel"),
        ToolbarItem::Color => crate::i18n::t("Color"),
        ToolbarItem::Thickness => crate::i18n::t("Line width"),
        ToolbarItem::TextBackground => crate::i18n::t("Text background"),
        // The wheel rows already show their value.
        ToolbarItem::ThicknessOption(_) => return None,
    })
}

/// The keyboard shortcut shown after a toolbar tooltip. Key names are not translated.
/// Every entry is handled by the editor's key handling in `overlay.rs`.
fn shortcut(item: ToolbarItem) -> Option<&'static str> {
    Some(match item {
        ToolbarItem::Tool(ToolKind::Select) => "V",
        ToolbarItem::Tool(ToolKind::Rectangle) => "R",
        ToolbarItem::Tool(ToolKind::Arrow) => "A",
        ToolbarItem::Tool(ToolKind::Ellipse) => "E",
        ToolbarItem::Tool(ToolKind::Line) => "L",
        ToolbarItem::Tool(ToolKind::Pen) => "P",
        ToolbarItem::Tool(ToolKind::Highlight) => "H",
        ToolbarItem::Tool(ToolKind::Text) => "T",
        ToolbarItem::Tool(ToolKind::Step) => "N",
        ToolbarItem::Tool(ToolKind::Blur) => "B",
        ToolbarItem::Tool(ToolKind::Redact) => "M",
        ToolbarItem::Tool(ToolKind::ColorPicker) => "I",
        ToolbarItem::Action(ToolbarAction::Undo) => "Ctrl+Z",
        ToolbarItem::Action(ToolbarAction::Redo) => "Ctrl+Y",
        ToolbarItem::Action(ToolbarAction::Save) => "Ctrl+S",
        ToolbarItem::Action(ToolbarAction::SaveAs) => "Ctrl+Shift+S",
        ToolbarItem::Action(ToolbarAction::Copy) => "Ctrl+C",
        ToolbarItem::Action(ToolbarAction::Upload) => "Ctrl+U",
        ToolbarItem::Action(ToolbarAction::Pin) => "Ctrl+T",
        ToolbarItem::Action(ToolbarAction::CopyText) => "Ctrl+Shift+C",
        ToolbarItem::Action(ToolbarAction::RedactSensitive) => "Ctrl+Shift+R",
        ToolbarItem::Action(ToolbarAction::SelectMonitor) => "Ctrl+A",
        ToolbarItem::Action(ToolbarAction::AllCommands) => "F10",
        ToolbarItem::Action(ToolbarAction::Settings) => "Ctrl+,",
        ToolbarItem::Action(ToolbarAction::Cancel) => "Esc",
        ToolbarItem::TextBackground => "Ctrl+B",
        ToolbarItem::Action(ToolbarAction::UploadOptions)
        | ToolbarItem::MoreTools
        | ToolbarItem::Color
        | ToolbarItem::Thickness
        | ToolbarItem::ThicknessOption(_) => return None,
    })
}

/// Draw tool-specific geometry at a shared stroke weight; no misleading font glyph aliases.
fn draw_tool_icon(
    hdc: HDC,
    rect: Rect,
    tool: ToolKind,
    ink: COLORREF,
    surface: COLORREF,
    dpi: u32,
) {
    use crate::drawing::{icon, label, rounded};
    let unit = |value: i32| (value * dpi as i32 / 96).max(1);
    // Codepoints shared by Segoe Fluent Icons (Windows 11) and Segoe MDL2 (Windows 10).
    let glyph = match tool {
        // A numbered badge is geometry plus a numeral, not a glyph.
        ToolKind::Step => {
            let cx = (rect.left + rect.right) / 2;
            let cy = (rect.top + rect.bottom) / 2;
            rounded(
                hdc,
                Rect::new(cx - unit(9), cy - unit(9), cx + unit(9), cy + unit(9)),
                unit(18),
                ink,
                ink,
            );
            label(hdc, rect, "1", unit(11), surface, true);
            return;
        }
        // An outline is a sample of the tool's own stroke, drawn by the annotation renderer.
        ToolKind::Ellipse | ToolKind::Line => {
            let (cx, cy) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
            let color = [(ink.0 >> 16) as u8, (ink.0 >> 8) as u8, ink.0 as u8, 255];
            let thickness = unit(1);
            let kind = if tool == ToolKind::Ellipse {
                AnnotationKind::Ellipse {
                    rect: Rect::new(cx - unit(7), cy - unit(5), cx + unit(7), cy + unit(5)),
                    color,
                    thickness,
                }
            } else {
                AnnotationKind::Line {
                    start: (cx - unit(6), cy + unit(6)),
                    end: (cx + unit(6), cy - unit(6)),
                    color,
                    thickness,
                }
            };
            AnnotationObject::new(0, kind).render_gdi(hdc);
            return;
        }
        ToolKind::Select => 0xe8b0,
        ToolKind::Rectangle => 0xe739,
        ToolKind::Arrow => 0xe8ad,
        ToolKind::Pen => 0xe70f,
        ToolKind::Highlight => 0xe7e6,
        ToolKind::Text => 0xe8d2,
        ToolKind::Blur => 0xe727,
        ToolKind::Redact => 0xe73b,
        ToolKind::ColorPicker => 0xef3c,
    };
    icon(hdc, rect, glyph, unit(16), ink, true);
}

/// Draws the icon of a command. Copy text has geometry of its own: the letter glyph is the Text
/// tool's.
fn draw_action_icon(hdc: HDC, rect: Rect, action: ToolbarAction, ink: COLORREF, dpi: u32) {
    let glyph = match action {
        ToolbarAction::CopyText => {
            draw_copy_text_icon(hdc, rect, ink, dpi);
            return;
        }
        ToolbarAction::Undo => 0xe7a7,
        ToolbarAction::Redo => 0xe7a6,
        ToolbarAction::Save => 0xe74e,
        ToolbarAction::SaveAs => 0xe792,
        ToolbarAction::Copy => 0xe8c8,
        ToolbarAction::Upload => 0xe753,
        ToolbarAction::UploadOptions => 0xe72e,
        ToolbarAction::Pin => 0xe718,
        ToolbarAction::RedactSensitive => 0xe73b,
        ToolbarAction::SelectMonitor => 0xe7f4,
        ToolbarAction::AllCommands => 0xe712,
        ToolbarAction::Settings => 0xe713,
        ToolbarAction::Cancel => 0xe711,
    };
    let size = (16 * dpi as i32 / 96).max(1);
    crate::drawing::icon(hdc, rect, glyph, size, ink, true);
}

/// The strokes of the Copy text icon, a letter in a viewfinder: the first and the last pixel of
/// each as (left, top, right, bottom), in 96-DPI pixels from the middle of the button.
const COPY_TEXT_STROKES: [(i32, i32, i32, i32); 10] = [
    (-7, -7, -4, -7),
    (-7, -7, -7, -4),
    (4, -7, 7, -7),
    (7, -7, 7, -4),
    (-7, 7, -4, 7),
    (-7, 4, -7, 7),
    (4, 7, 7, 7),
    (7, 4, 7, 7),
    (-3, -3, 3, -3),
    (0, -3, 0, 3),
];

fn draw_copy_text_icon(hdc: HDC, rect: Rect, ink: COLORREF, dpi: u32) {
    let at = |value: i32| value * dpi as i32 / 96;
    let stroke = at(1).max(1);
    let x = (rect.left + rect.right - stroke) / 2;
    let y = (rect.top + rect.bottom - stroke) / 2;
    crate::drawing::with_brush(hdc, ink, || {
        for (left, top, right, bottom) in COPY_TEXT_STROKES {
            let (width, height) = (at(right) - at(left) + stroke, at(bottom) - at(top) + stroke);
            unsafe {
                let _ = PatBlt(hdc, x + at(left), y + at(top), width, height, PATCOPY);
            }
        }
    });
}

/// Owns a popup menu handle and destroys it on drop.
struct MenuGuard(windows::Win32::UI::WindowsAndMessaging::HMENU);

impl Drop for MenuGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyMenu(self.0);
        }
    }
}

/// The toolbar's commands as a native popup menu, with the item behind each command id.
struct CommandMenu {
    menu: MenuGuard,
    /// Command id `n` selects `items[n - 1]`.
    items: Vec<ToolbarItem>,
}

impl CommandMenu {
    /// The item behind the command id `TrackPopupMenuEx` returned; `None` when the menu
    /// was dismissed (id 0) or the id names no item.
    fn item(&self, command: i32) -> Option<ToolbarItem> {
        let index = usize::try_from(command).ok()?.checked_sub(1)?;
        self.items.get(index).copied()
    }
}

/// Builds the command menu for keyboard and screen-reader access (F10 / Apps key): a grayed
/// heading starts each group, disabled buttons are grayed and checked ones carry a check
/// mark. `None` when there are no buttons.
fn build_command_menu(buttons: &[ToolbarButton]) -> windows::core::Result<Option<CommandMenu>> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, MF_CHECKED, MF_GRAYED, MF_STRING,
    };
    use windows::core::PCWSTR;
    if buttons.is_empty() {
        return Ok(None);
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }
    fn group(item: ToolbarItem) -> &'static str {
        match item {
            _ if is_more_tool(item) => crate::i18n::t("More tools"),
            ToolbarItem::Tool(_) | ToolbarItem::MoreTools => crate::i18n::t("Tools"),
            ToolbarItem::Action(ToolbarAction::Undo | ToolbarAction::Redo) => {
                crate::i18n::t("History")
            }
            ToolbarItem::Color => crate::i18n::t("Color"),
            ToolbarItem::TextBackground => crate::i18n::t("Text"),
            ToolbarItem::Thickness | ToolbarItem::ThicknessOption(_) => {
                crate::i18n::t("Line width")
            }
            ToolbarItem::Action(_) => crate::i18n::t("Commands"),
        }
    }
    fn label(item: ToolbarItem) -> String {
        match item {
            ToolbarItem::Tool(ToolKind::Select) => crate::i18n::t("Select/move").to_owned(),
            ToolbarItem::Tool(ToolKind::Rectangle) => crate::i18n::t("Frame").to_owned(),
            ToolbarItem::Tool(ToolKind::Arrow) => crate::i18n::t("Arrow").to_owned(),
            ToolbarItem::Tool(ToolKind::Ellipse) => crate::i18n::t("Ellipse").to_owned(),
            ToolbarItem::Tool(ToolKind::Line) => crate::i18n::t("Line").to_owned(),
            ToolbarItem::Tool(ToolKind::Pen) => crate::i18n::t("Pen").to_owned(),
            ToolbarItem::Tool(ToolKind::Highlight) => crate::i18n::t("Highlighter").to_owned(),
            ToolbarItem::Tool(ToolKind::Step) => crate::i18n::t("Numbered step").to_owned(),
            ToolbarItem::Tool(ToolKind::Text) => crate::i18n::t("Text").to_owned(),
            ToolbarItem::Tool(ToolKind::Blur) => {
                crate::i18n::t("Blur (not secure redaction)").to_owned()
            }
            ToolbarItem::Tool(ToolKind::Redact) => crate::i18n::t("Redact (opaque)").to_owned(),
            ToolbarItem::Tool(ToolKind::ColorPicker) => crate::i18n::t("Pick color").to_owned(),
            ToolbarItem::MoreTools => crate::i18n::t("Show or hide extra tools").to_owned(),
            ToolbarItem::Action(ToolbarAction::Undo) => crate::i18n::t("Undo").to_owned(),
            ToolbarItem::Action(ToolbarAction::Redo) => crate::i18n::t("Redo").to_owned(),
            ToolbarItem::Action(ToolbarAction::Save) => {
                crate::i18n::t("Save screenshot").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::SaveAs) => crate::i18n::t("Save as…").to_owned(),
            ToolbarItem::Action(ToolbarAction::Copy) => {
                crate::i18n::t("Copy to clipboard").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::Upload) => {
                crate::i18n::t("Upload and copy link").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::UploadOptions) => {
                crate::i18n::t("Upload with password or expiry…").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::Pin) => crate::i18n::t("Pin to screen").to_owned(),
            ToolbarItem::Action(ToolbarAction::CopyText) => crate::i18n::t("Copy text").to_owned(),
            ToolbarItem::Action(ToolbarAction::RedactSensitive) => {
                crate::i18n::t("Redact emails and phone numbers").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::SelectMonitor) => {
                crate::i18n::t("Select the whole monitor").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::AllCommands) => {
                crate::i18n::t("All commands").to_owned()
            }
            ToolbarItem::Action(ToolbarAction::Settings) => crate::i18n::t("Settings").to_owned(),
            ToolbarItem::Action(ToolbarAction::Cancel) => crate::i18n::t("Cancel").to_owned(),
            ToolbarItem::Color => crate::i18n::t("Choose color…").to_owned(),
            ToolbarItem::Thickness => crate::i18n::t("Line width…").to_owned(),
            ToolbarItem::TextBackground => crate::i18n::t("Text background").to_owned(),
            ToolbarItem::ThicknessOption(value) => format!("{value} px"),
        }
    }

    let menu = MenuGuard(unsafe { CreatePopupMenu()? });
    let mut mapping: Vec<ToolbarItem> = Vec::with_capacity(buttons.len());
    let mut heading: Option<&'static str> = None;
    for button in buttons {
        let group = group(button.item);
        if heading != Some(group) {
            heading = Some(group);
            let text = wide(group);
            unsafe {
                AppendMenuW(menu.0, MF_STRING | MF_GRAYED, 0, PCWSTR(text.as_ptr()))?;
            }
        }
        let text = wide(&label(button.item));
        let mut flags = MF_STRING;
        if !button.is_enabled {
            flags |= MF_GRAYED;
        }
        if button.is_checked {
            flags |= MF_CHECKED;
        }
        unsafe {
            AppendMenuW(menu.0, flags, mapping.len() + 1, PCWSTR(text.as_ptr()))?;
        }
        mapping.push(button.item);
    }
    Ok(Some(CommandMenu {
        menu,
        items: mapping,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PRESET_COLORS;

    fn layout_with_wheel(selection: Rect, viewport: Rect, thickness_open: bool) -> Toolbar {
        Toolbar::layout(
            &selection,
            viewport,
            ToolKind::Rectangle,
            PRESET_COLORS[0],
            3,
            false,
            true,
            true,
            thickness_open,
            true,
            true,
            96,
            None,
        )
    }

    fn layout(selection: Rect, viewport: Rect) -> Toolbar {
        layout_with_wheel(selection, viewport, false)
    }

    #[test]
    fn style_controls_are_one_swatch_and_one_compact_button() {
        let toolbar = layout(Rect::new(200, 100, 800, 600), Rect::new(0, 0, 1920, 1040));
        let count = |wanted: fn(ToolbarItem) -> bool| {
            toolbar
                .buttons
                .iter()
                .filter(|button| wanted(button.item))
                .count()
        };
        assert_eq!(count(|item| item == ToolbarItem::Color), 1);
        assert_eq!(count(|item| item == ToolbarItem::Thickness), 1);
        assert_eq!(
            count(|item| matches!(item, ToolbarItem::ThicknessOption(_))),
            0
        );
        assert!(toolbar.wheel_bounds.is_none());
        assert!(
            toolbar.action_bounds.width() <= 360,
            "{:?}",
            toolbar.action_bounds
        );
    }

    #[test]
    fn open_wheel_sits_below_the_thickness_button_and_centers_the_value() {
        let toolbar = layout_with_wheel(
            Rect::new(200, 100, 800, 600),
            Rect::new(0, 0, 1920, 1040),
            true,
        );
        let anchor = toolbar
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::Thickness)
            .unwrap()
            .rect;
        let wheel = toolbar.wheel_bounds.expect("wheel open");
        assert!(wheel.top >= anchor.bottom, "{wheel:?} {anchor:?}");
        let values: Vec<i32> = toolbar
            .buttons
            .iter()
            .filter_map(|button| match button.item {
                ToolbarItem::ThicknessOption(value) => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(values, vec![1, 2, 3, 4, 5]);
        let center = toolbar
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::ThicknessOption(3))
            .unwrap();
        assert!(center.is_checked);
        let mid = (
            (center.rect.left + center.rect.right) / 2,
            (center.rect.top + center.rect.bottom) / 2,
        );
        assert_eq!(toolbar.hit_test(mid), Some(ToolbarItem::ThicknessOption(3)));
    }

    #[test]
    fn the_wheel_stays_inside_a_work_area_that_ends_below_the_selection() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let toolbar = layout_with_wheel(Rect::new(200, 100, 800, 1000), viewport, true);
        let wheel = toolbar.wheel_bounds.expect("wheel open");
        assert_in_viewport(wheel, viewport);
    }

    fn assert_in_viewport(rect: Rect, viewport: Rect) {
        assert!(
            rect.left >= viewport.left && rect.top >= viewport.top,
            "{rect:?}"
        );
        assert!(
            rect.right <= viewport.right && rect.bottom <= viewport.bottom,
            "{rect:?}"
        );
    }

    fn assert_exact_l_corner(toolbar: &Toolbar) {
        let tool_corners = [
            (toolbar.tool_bounds.left, toolbar.tool_bounds.top),
            (toolbar.tool_bounds.right, toolbar.tool_bounds.top),
            (toolbar.tool_bounds.left, toolbar.tool_bounds.bottom),
            (toolbar.tool_bounds.right, toolbar.tool_bounds.bottom),
        ];
        let action_corners = [
            (toolbar.action_bounds.left, toolbar.action_bounds.top),
            (toolbar.action_bounds.right, toolbar.action_bounds.top),
            (toolbar.action_bounds.left, toolbar.action_bounds.bottom),
            (toolbar.action_bounds.right, toolbar.action_bounds.bottom),
        ];
        let shared = tool_corners
            .into_iter()
            .filter(|corner| action_corners.contains(corner))
            .count();
        assert_eq!(
            shared, 1,
            "tool={:?}, action={:?}",
            toolbar.tool_bounds, toolbar.action_bounds
        );
    }

    #[test]
    fn normal_region_uses_padded_outside_bottom_right_l() {
        let selection = Rect::new(200, 100, 800, 600);
        let viewport = Rect::new(0, 0, 1920, 1040);
        let toolbar = layout(selection, viewport);
        assert_eq!(toolbar.tool_bounds.left, selection.right + Toolbar::GAP);
        assert_eq!(toolbar.action_bounds.top, selection.bottom + Toolbar::GAP);
        assert_exact_l_corner(&toolbar);
        assert_in_viewport(toolbar.tool_bounds, viewport);
        assert_in_viewport(toolbar.action_bounds, viewport);
    }

    #[test]
    fn half_screen_full_height_selection_gets_the_l_beside_it() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let selection = Rect::new(0, 0, 960, 1040);
        let toolbar = layout(selection, viewport);
        for panel in [toolbar.tool_bounds, toolbar.action_bounds] {
            assert!(panel.left >= selection.right + Toolbar::GAP, "{panel:?}");
            assert_in_viewport(panel, viewport);
        }
        assert_eq!(
            toolbar.action_bounds.bottom,
            viewport.bottom - Toolbar::OUTER_PAD
        );
        assert_eq!(toolbar.tool_bounds.bottom, toolbar.action_bounds.top);
        assert_exact_l_corner(&toolbar);
    }

    #[test]
    fn full_height_selection_on_the_right_gets_the_l_to_its_left() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let selection = Rect::new(960, 0, 1920, 1040);
        let toolbar = layout(selection, viewport);
        for panel in [toolbar.tool_bounds, toolbar.action_bounds] {
            assert!(panel.right <= selection.left - Toolbar::GAP, "{panel:?}");
            assert_in_viewport(panel, viewport);
        }
        assert_exact_l_corner(&toolbar);
    }

    #[test]
    fn selection_on_second_monitor_never_uses_neighbor() {
        let viewport = Rect::new(1920, 0, 3840, 1040);
        let toolbar = layout(Rect::new(1940, 120, 2520, 680), viewport);
        assert!(toolbar.tool_bounds.left >= viewport.left + 8);
        assert!(toolbar.action_bounds.left >= viewport.left + 8);
        assert_in_viewport(toolbar.tool_bounds, viewport);
        assert_in_viewport(toolbar.action_bounds, viewport);
        assert_exact_l_corner(&toolbar);
    }

    #[test]
    fn full_monitor_selection_uses_padded_inside_bottom_right_l() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let toolbar = layout(viewport, viewport);
        assert_eq!(
            toolbar.tool_bounds.right,
            viewport.right - Toolbar::INNER_PAD
        );
        assert_eq!(
            toolbar.action_bounds.right,
            viewport.right - Toolbar::INNER_PAD
        );
        assert_eq!(
            toolbar.action_bounds.bottom,
            viewport.bottom - Toolbar::INNER_PAD
        );
        assert_exact_l_corner(&toolbar);
        assert_in_viewport(toolbar.tool_bounds, viewport);
        assert_in_viewport(toolbar.action_bounds, viewport);
    }

    #[test]
    fn a_selection_across_the_bottom_gets_the_l_above_it() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        // The second one is tall enough for the L inside, which would cover a part of it.
        for top in [790, 640] {
            let selection = Rect::new(0, top, 1920, 1040);
            let toolbar = layout(selection, viewport);
            assert_eq!(
                toolbar.action_bounds.bottom,
                selection.top - Toolbar::GAP,
                "the bar is next to the selection"
            );
            for panel in [toolbar.tool_bounds, toolbar.action_bounds] {
                assert!(!panel.intersects(&selection), "{panel:?}");
                assert_eq!(panel.right, viewport.right - Toolbar::OUTER_PAD);
                assert_in_viewport(panel, viewport);
            }
            assert_exact_l_corner(&toolbar);
        }
    }

    #[test]
    fn a_selection_across_the_top_gets_the_l_below_it() {
        let viewport = Rect::new(1920, 0, 3840, 1040);
        let selection = Rect::new(1920, 0, 3840, 200);
        let toolbar = layout(selection, viewport);
        assert_eq!(
            toolbar.action_bounds.top,
            selection.bottom + Toolbar::GAP,
            "the bar is next to the selection"
        );
        for panel in [toolbar.tool_bounds, toolbar.action_bounds] {
            assert!(!panel.intersects(&selection), "{panel:?}");
            assert_eq!(panel.right, viewport.right - Toolbar::OUTER_PAD);
            assert_in_viewport(panel, viewport);
        }
        assert_exact_l_corner(&toolbar);
    }

    #[test]
    fn with_room_on_both_sides_the_l_prefers_the_place_above() {
        let viewport = Rect::new(0, 0, 1920, 1200);
        let selection = Rect::new(0, 480, 1920, 720);
        let toolbar = layout(selection, viewport);
        assert!(toolbar.action_bounds.bottom <= selection.top);
        assert!(toolbar.tool_bounds.bottom <= selection.top);
    }

    #[test]
    fn a_small_selection_in_the_top_corner_gets_the_l_right_below_it() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        for selection in [Rect::new(0, 0, 60, 40), Rect::new(1860, 0, 1920, 40)] {
            let toolbar = layout(selection, viewport);
            assert_eq!(
                toolbar.action_bounds.top,
                selection.bottom + Toolbar::GAP,
                "{selection:?}"
            );
            assert!(
                toolbar.action_bounds.left <= selection.right + Toolbar::GAP + 60
                    && toolbar.action_bounds.right >= selection.left,
                "{:?} is near {selection:?}",
                toolbar.action_bounds
            );
            assert_in_viewport(toolbar.tool_bounds, viewport);
            assert_in_viewport(toolbar.action_bounds, viewport);
            assert_exact_l_corner(&toolbar);
        }
    }

    #[test]
    fn a_selection_that_leaves_no_room_anywhere_gets_the_l_in_the_corner() {
        let viewport = Rect::new(0, 0, 1920, 600);
        // Too low for the L inside, too high for it above or below.
        let toolbar = layout(Rect::new(0, 200, 1920, 440), viewport);
        assert_eq!(
            toolbar.action_bounds.bottom,
            viewport.bottom - Toolbar::OUTER_PAD
        );
        assert_eq!(
            toolbar.action_bounds.right,
            viewport.right - Toolbar::OUTER_PAD
        );
        assert_exact_l_corner(&toolbar);
    }

    #[test]
    fn the_action_bar_has_a_button_for_every_command() {
        let toolbar = layout(Rect::new(200, 100, 800, 600), Rect::new(0, 0, 1920, 1040));
        let button = toolbar
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::Action(ToolbarAction::AllCommands))
            .expect("the button is always shown");
        assert!(button.is_enabled);
        assert!(
            button.rect.left >= toolbar.action_bounds.left
                && button.rect.right <= toolbar.action_bounds.right,
            "{:?}",
            button.rect
        );
        assert_eq!(shortcut(button.item), Some("F10"));
    }

    #[test]
    fn copy_text_has_a_button_beside_copy() {
        let toolbar = layout(Rect::new(200, 100, 800, 600), Rect::new(0, 0, 1920, 1040));
        let button = |action: ToolbarAction| {
            let item = ToolbarItem::Action(action);
            let button = toolbar.buttons.iter().find(|button| button.item == item);
            button.expect("the button is always shown")
        };
        let copy = button(ToolbarAction::Copy).rect;
        let copy_text = button(ToolbarAction::CopyText);
        let rect = copy_text.rect;
        assert_eq!((rect.left, rect.top), (copy.right + 3, copy.top));
        assert_eq!((rect.width(), rect.height()), (copy.width(), copy.height()));
        assert!(copy_text.is_enabled && !copy_text.is_checked);
        assert_eq!(
            toolbar.hit_test(((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2)),
            Some(ToolbarItem::Action(ToolbarAction::CopyText))
        );
        assert_eq!(shortcut(copy_text.item), Some("Ctrl+Shift+C"));
    }

    #[test]
    fn tiny_selection_fallback_is_complete_and_monitor_bounded() {
        let viewport = Rect::new(1920, 40, 3200, 900);
        let toolbar = layout(Rect::new(2500, 400, 2510, 410), viewport);
        assert_in_viewport(toolbar.tool_bounds, viewport);
        assert_in_viewport(toolbar.action_bounds, viewport);
        assert_exact_l_corner(&toolbar);
        assert!(toolbar.buttons.iter().all(|button| {
            button.rect.left >= toolbar.tool_bounds.left.min(toolbar.action_bounds.left)
                && button.rect.right <= toolbar.tool_bounds.right.max(toolbar.action_bounds.right)
        }));
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    }

    fn rail_buttons(toolbar: &Toolbar) -> Vec<&ToolbarButton> {
        toolbar
            .buttons
            .iter()
            .filter(|button| {
                toolbar
                    .tool_bounds
                    .contains(button.rect.left, button.rect.top)
            })
            .collect()
    }

    #[test]
    fn rail_tooltips_open_beside_the_rail_away_from_the_selection() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        // Rail right of the selection with room on its right, then the same rail with no
        // room there, then a rail left of its selection.
        let cases = [
            (Rect::new(200, 100, 800, 600), true),
            (Rect::new(1200, 100, 1800, 600), false),
            (Rect::new(1500, 100, 1920, 600), false),
        ];
        for (selection, tooltip_right_of_rail) in cases {
            let toolbar = layout(selection, viewport);
            let rail = rail_buttons(&toolbar);
            assert!(rail.len() > 5);
            for button in rail {
                let tip = toolbar.tooltip_bounds(button.rect, 150, 30);
                assert_in_viewport(tip, viewport);
                assert!(
                    toolbar
                        .buttons
                        .iter()
                        .all(|other| !overlaps(tip, other.rect)),
                    "{tip:?} covers a button"
                );
                if tooltip_right_of_rail {
                    assert!(tip.left >= toolbar.tool_bounds.right, "{tip:?}");
                } else {
                    assert!(tip.right <= toolbar.tool_bounds.left, "{tip:?}");
                }
                let centre = (button.rect.top + button.rect.bottom) / 2;
                assert!(((tip.top + tip.bottom) / 2 - centre).abs() <= 1, "{tip:?}");
            }
        }
    }

    #[test]
    fn action_bar_tooltips_go_below_the_bar_and_flip_above_without_room() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let save = |toolbar: &Toolbar| {
            toolbar
                .buttons
                .iter()
                .find(|button| button.item == ToolbarItem::Action(ToolbarAction::Save))
                .unwrap()
                .rect
        };
        let toolbar = layout(Rect::new(200, 100, 800, 600), viewport);
        let tip = toolbar.tooltip_bounds(save(&toolbar), 150, 30);
        assert!(tip.top >= save(&toolbar).bottom, "{tip:?}");
        assert_in_viewport(tip, viewport);

        let toolbar = layout(viewport, viewport);
        let tip = toolbar.tooltip_bounds(save(&toolbar), 150, 30);
        assert!(tip.bottom <= save(&toolbar).top, "{tip:?}");
        assert_in_viewport(tip, viewport);
    }

    #[test]
    fn every_tool_behind_the_chevron_sits_level_with_its_relative() {
        let selection = Rect::new(200, 100, 800, 600);
        let viewport = Rect::new(0, 0, 1920, 1040);
        let build = |active: ToolKind, expanded: bool| {
            Toolbar::layout(
                &selection,
                viewport,
                active,
                PRESET_COLORS[0],
                3,
                expanded,
                true,
                true,
                false,
                true,
                true,
                96,
                None,
            )
        };
        let button = |toolbar: &Toolbar, tool: ToolKind| {
            toolbar
                .buttons
                .iter()
                .find(|button| button.item == ToolbarItem::Tool(tool))
                .cloned()
        };
        let collapsed = build(ToolKind::Rectangle, false);
        let expanded = build(ToolKind::Rectangle, true);
        for tool in MORE_TOOLS {
            assert!(button(&collapsed, tool).is_none(), "{tool:?}");
            let shown = button(&expanded, tool).expect("shown when expanded");
            assert_eq!(
                expanded.hit_test((
                    (shown.rect.left + shown.rect.right) / 2,
                    (shown.rect.top + shown.rect.bottom) / 2
                )),
                Some(ToolbarItem::Tool(tool))
            );
        }
        // The second column is a button and its 2 px gap wide.
        assert_eq!(
            expanded.tool_bounds.width(),
            collapsed.tool_bounds.width() + 34
        );
        let relatives = [
            (ToolKind::Select, ToolKind::ColorPicker),
            (ToolKind::Rectangle, ToolKind::Ellipse),
            (ToolKind::Arrow, ToolKind::Line),
            (ToolKind::Pen, ToolKind::Highlight),
            (ToolKind::Text, ToolKind::Step),
            (ToolKind::Blur, ToolKind::Redact),
        ];
        assert_eq!(relatives.map(|(main, _)| main), MAIN_TOOLS);
        assert_eq!(relatives.map(|(_, more)| more), MORE_TOOLS);
        for (main, more) in relatives {
            assert!(button(&collapsed, main).is_some(), "{main:?}");
            let top_of = |tool: ToolKind| button(&expanded, tool).unwrap().rect.top;
            assert_eq!(top_of(main), top_of(more), "{main:?} and {more:?}");
        }

        // An active hidden shape lights the chevron; once shown it is checked itself.
        let lit = |toolbar: &Toolbar| {
            toolbar
                .buttons
                .iter()
                .find(|button| button.item == ToolbarItem::MoreTools)
                .unwrap()
                .is_checked
        };
        assert!(lit(&build(ToolKind::Line, false)));
        assert!(!lit(&collapsed));
        assert!(
            button(&build(ToolKind::Ellipse, true), ToolKind::Ellipse)
                .unwrap()
                .is_checked
        );
        assert!(!button(&expanded, ToolKind::Ellipse).unwrap().is_checked);
    }

    #[test]
    fn tool_shortcuts_match_the_editor_key_bindings() {
        for tool in [
            ToolKind::Select,
            ToolKind::Rectangle,
            ToolKind::Arrow,
            ToolKind::Ellipse,
            ToolKind::Line,
            ToolKind::Pen,
            ToolKind::Highlight,
            ToolKind::Text,
            ToolKind::Step,
            ToolKind::Blur,
            ToolKind::Redact,
            ToolKind::ColorPicker,
        ] {
            let key = shortcut(ToolbarItem::Tool(tool)).expect("every tool has a key");
            assert_eq!(key.len(), 1, "{tool:?}");
            assert_eq!(
                crate::overlay::tool_for_key(u32::from(key.as_bytes()[0])),
                Some(tool),
                "{tool:?}"
            );
        }
        assert_eq!(shortcut(ToolbarItem::Color), None);
        assert_eq!(shortcut(ToolbarItem::MoreTools), None);
    }

    #[test]
    fn the_colour_picker_sits_behind_the_chevron_and_leaves_the_main_row_alone() {
        let viewport = Rect::new(0, 0, 1920, 1040);
        let selection = Rect::new(200, 100, 800, 600);
        let build = |expanded: bool, tool: ToolKind| {
            Toolbar::layout(
                &selection,
                viewport,
                tool,
                PRESET_COLORS[0],
                3,
                expanded,
                true,
                true,
                false,
                true,
                true,
                96,
                None,
            )
        };
        let picker = ToolbarItem::Tool(ToolKind::ColorPicker);
        let collapsed = build(false, ToolKind::Rectangle);
        let expanded = build(true, ToolKind::Rectangle);
        assert!(!collapsed.buttons.iter().any(|button| button.item == picker));
        let shown = expanded
            .buttons
            .iter()
            .find(|button| button.item == picker)
            .expect("the expanded rail lists the picker");
        assert!(shown.is_enabled && !shown.is_checked);

        // Every overflow tool, the picker included, adds a rail button and none an action
        // bar button.
        assert_eq!(
            expanded.buttons.len(),
            collapsed.buttons.len() + MORE_TOOLS.len()
        );
        assert_eq!(
            expanded.tool_bounds.height(),
            collapsed.tool_bounds.height()
        );
        assert_eq!(
            expanded.tool_bounds.width() - collapsed.tool_bounds.width(),
            Toolbar::TOOL_BUTTON + 2
        );
        assert_eq!(
            expanded.action_bounds.width(),
            collapsed.action_bounds.width()
        );
        for button in &expanded.buttons {
            if matches!(
                button.item,
                ToolbarItem::Tool(_)
                    | ToolbarItem::MoreTools
                    | ToolbarItem::Action(ToolbarAction::Undo | ToolbarAction::Redo)
            ) {
                assert!(
                    button.rect.top >= expanded.tool_bounds.top
                        && button.rect.bottom <= expanded.tool_bounds.bottom,
                    "{:?} leaves the rail",
                    button.item
                );
            }
        }

        // An active picker is hidden behind the chevron, which then shows as lit.
        let hidden = build(false, ToolKind::ColorPicker);
        assert!(!hidden.buttons.iter().any(|button| button.item == picker));
        let more = hidden
            .buttons
            .iter()
            .find(|button| button.item == ToolbarItem::MoreTools)
            .unwrap();
        assert!(more.is_checked);
        let active = build(true, ToolKind::ColorPicker);
        assert!(
            active
                .buttons
                .iter()
                .any(|button| button.item == picker && button.is_checked)
        );
    }

    #[test]
    fn high_dpi_short_monitor_keeps_every_command_clickable() {
        for (width, height, dpi) in [
            (1366, 728, 144),
            (1920, 1040, 192),
            (640, 440, 192),
            (320, 240, 96),
        ] {
            let viewport = Rect::new(-width, 0, 0, height);
            let toolbar = Toolbar::layout(
                &Rect::new(-40, 10, -32, 18),
                viewport,
                ToolKind::Text,
                PRESET_COLORS[0],
                2,
                false,
                true,
                true,
                true,
                true,
                true,
                dpi,
                None,
            );
            assert_in_viewport(toolbar.tool_bounds, viewport);
            assert_in_viewport(toolbar.action_bounds, viewport);
            for button in &toolbar.buttons {
                assert_in_viewport(button.rect, viewport);
                assert_eq!(
                    toolbar.hit_test((
                        (button.rect.left + button.rect.right) / 2,
                        (button.rect.top + button.rect.bottom) / 2
                    )),
                    Some(button.item)
                );
            }
        }
    }
}
