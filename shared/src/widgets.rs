//! The UI kit's building blocks, shared by every plugin window: panels with a title
//! on their outline, switches, toggles, steppers, tabs and knob rows. They look the same
//! in the synth and the effects because they're the same code.
//!
//! Like the knob, these only read and set parameters. In mod mode (see
//! `knob::armed`) the switches and toggles fade and stop taking clicks, so the knobs you
//! can paint stand out.

use crate::modulation::{is_routed, MatrixSlot, SlotChoice};
use crate::theme::*;
use nice_plug::prelude::{BoolParam, Enum, EnumParam, Param, ParamSetter};
use std::sync::atomic::{AtomicU8, Ordering};

/// True while a mod source is armed.
pub fn in_mod_mode(ui: &egui::Ui) -> bool {
    crate::knob::armed(ui).is_some()
}

/// The knobs' size, for rows that line things up with the knobs' circles.
pub const KNOB_SIZE: f32 = 44.0;

/// Space between knobs in a row.
pub const KNOB_GAP: f32 = 14.0;

/// How round a panel's corners are, in points.
pub const PANEL_RADIUS: f32 = 6.0;

/// Space inside a panel's outline, around its contents (left/right, and bottom).
pub const PANEL_PADDING_X: f32 = 10.0;

pub const PANEL_PADDING_BOTTOM: f32 = 8.0;

/// Extra space below the title, before the contents start.
pub const PANEL_TITLE_GAP: f32 = 4.0;

/// How far the outline stops short of the title on each side.
pub const PANEL_TITLE_PADDING: f32 = 6.0;

/// The title's text size.
pub const PANEL_TITLE_SIZE: f32 = 12.5;

/// How thick the outline is, in points.
pub const PANEL_STROKE: f32 = 2.0;

/// Straight pieces per rounded corner. Enough to look round at this size.
pub const CORNER_STEPS: usize = 6;

/// Space above each panel (between panels in a column, and below the header).
pub const PANEL_GAP: f32 = 10.0;

/// A cluster of controls inside a gray rounded outline, with `title` in capitals sitting
/// on the top edge, centred. The line breaks around the title so it never crosses it.
pub fn panel<R>(ui: &mut egui::Ui, title: &str, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    panel_with(ui, title, PANEL_PADDING_X, PANEL_PADDING_BOTTOM, PANEL_TITLE_GAP, contents)
}

/// A panel's title, laid out ready to draw.
pub fn panel_title(ui: &egui::Ui, title: &str) -> std::sync::Arc<egui::Galley> {
    let font = egui::FontId::proportional(PANEL_TITLE_SIZE);
    ui.painter().layout_no_wrap(title.to_uppercase(), font, PANEL_GRAY)
}

/// A `panel` with its own spacing inside the outline: `sides`, `bottom`, and `title_gap`
/// extra below the title.
pub fn panel_with<R>(
    ui: &mut egui::Ui,
    title: &str,
    sides: f32,
    bottom: f32,
    title_gap: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let gray = PANEL_GRAY;
    let galley = panel_title(ui, title);
    let title_size = galley.size();

    // Space from whatever's above, plus room for the half of the title that sticks up
    // above the outline.
    ui.add_space(PANEL_GAP + title_size.y / 2.0);
    // Save a spot in the paint order for the outline now, so it draws under the
    // contents. Its shape is filled in once we know how big the contents are.
    let outline = ui.painter().add(egui::Shape::Noop);

    let margin = egui::Margin {
        left: sides as i8,
        right: sides as i8,
        top: (title_size.y / 2.0 + title_gap) as i8,
        bottom: bottom as i8,
    };
    let inner = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        // As wide as its column, so a column's panels line up on both sides. And never
        // narrower than the title plus its gap and the corners. That's the outline's
        // width, and this is the width inside the side padding, so take the padding off.
        let title_width = title_size.x + 2.0 * (PANEL_TITLE_PADDING + PANEL_RADIUS) - 2.0 * sides;
        ui.set_min_width(ui.available_width().max(title_width));
        contents(ui)
    });

    let rect = inner.response.rect;
    let gap = title_size.x / 2.0 + PANEL_TITLE_PADDING;
    let points = outline_with_gap(rect, PANEL_RADIUS, rect.center().x - gap, rect.center().x + gap);
    ui.painter().set(outline, egui::Shape::line(points, egui::Stroke::new(PANEL_STROKE, gray)));
    let title_pos = egui::pos2(rect.center().x, rect.top()) - title_size / 2.0;
    ui.painter().galley(title_pos, galley, gray);

    inner.inner
}

/// Space above a `titled_divider`.
const DIVIDER_SPACE: f32 = 4.0;

/// A line across a `panel` with `title` in a gap in its middle, like the panel's own
/// title in its outline, splitting the panel into sections. `extra` adds controls
/// after the title, in the same gap (like the section's tabs). The line runs out
/// through the panel's side padding to meet the outline, in its colour and thickness.
/// Call it straight inside a `panel`'s contents.
pub fn titled_divider(ui: &mut egui::Ui, title: &str, extra: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(DIVIDER_SPACE);
    let panel = ui.max_rect();
    // Centring the title needs its width (with the controls) before it's drawn, so this
    // uses last frame's, and asks for another frame if it changed. (Only the very first
    // frame starts off-centre.)
    let id = ui.scope_id().with(("titled_divider", title));
    let last_width: Option<f32> = ui.ctx().data(|d| d.get_temp(id));
    let left = panel.center().x - last_width.unwrap_or(0.0) / 2.0;
    let height = ui.spacing().interact_size.y;
    let space = egui::Rect::from_min_max(
        egui::pos2(left, ui.cursor().top()),
        egui::pos2(panel.right(), ui.cursor().top() + height),
    );
    let builder = egui::UiBuilder::new().max_rect(space).layout(egui::Layout::left_to_right(egui::Align::Center));
    let row = ui
        .scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(egui::RichText::new(title.to_uppercase()).size(PANEL_TITLE_SIZE - 1.0).color(PANEL_GRAY));
            extra(ui);
        })
        .response
        .rect;
    if last_width.is_none_or(|w| (w - row.width()).abs() > 0.5) {
        ui.ctx().data_mut(|d| d.insert_temp(id, row.width()));
        ui.ctx().request_repaint();
    }

    // The outline runs along the middle of its line, half its width in from the
    // panel's edge (see `outline_with_gap`). The line stops short of the title as the
    // outline does.
    let reach = PANEL_PADDING_X - PANEL_STROKE / 2.0;
    let stroke = egui::Stroke::new(PANEL_STROKE, PANEL_GRAY);
    let y = row.center().y;
    ui.painter().hline((panel.left() - reach)..=(row.left() - PANEL_TITLE_PADDING), y, stroke);
    ui.painter().hline((row.right() + PANEL_TITLE_PADDING)..=(panel.right() + reach), y, stroke);
}

/// The points of a rounded rectangle's outline, going clockwise from `gap_right` on the
/// top edge all the way round to `gap_left`, so the top edge has a gap between them.
pub fn outline_with_gap(rect: egui::Rect, radius: f32, gap_left: f32, gap_right: f32) -> Vec<egui::Pos2> {
    // Half the line's width in, so the whole line sits inside the panel.
    let rect = rect.shrink(PANEL_STROKE / 2.0);
    let (left, right, top, bottom) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    // Each corner: its centre and the angle its quarter-circle starts at (screen y
    // points down, so -90° is straight up).
    let corners = [
        (egui::pos2(right - radius, top + radius), -90.0_f32),
        (egui::pos2(right - radius, bottom - radius), 0.0),
        (egui::pos2(left + radius, bottom - radius), 90.0),
        (egui::pos2(left + radius, top + radius), 180.0),
    ];
    let mut points = vec![egui::pos2(gap_right, top)];
    for (centre, start) in corners {
        for step in 0..=CORNER_STEPS {
            let angle = (start + 90.0 * step as f32 / CORNER_STEPS as f32).to_radians();
            points.push(centre + radius * egui::vec2(angle.cos(), angle.sin()));
        }
    }
    points.push(egui::pos2(gap_left, top));
    points
}

/// An on/off button at the end of a row of knobs, level with the knobs' circles.
pub fn row_toggle(ui: &mut egui::Ui, label: &str, param: &BoolParam, setter: &ParamSetter) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), KNOB_SIZE),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| toggle_button(ui, label, param, setter),
    );
}

/// A small muted label naming a part of a panel, like "LFO" inside Modulation.
pub fn sub_label(ui: &mut egui::Ui, text: &str) {
    sub_label_with(ui, text, |_| {});
}

/// A `sub_label` with controls after it on the same line, like Osc 2's ON switch.
/// The controls are centred on the label's line but take no room of their own: a chip
/// is a little taller than the label and spills into the space around it, so the panel
/// is as tall as with a plain `sub_label`.
pub fn sub_label_with(ui: &mut egui::Ui, text: &str, extra: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(6.0);
    let label = ui
        .label(
            egui::RichText::new(text.to_uppercase())
                .size(PANEL_TITLE_SIZE - 1.0)
                .color(PANEL_GRAY),
        )
        .rect;
    let height = ui.spacing().interact_size.y;
    let space = egui::Rect::from_min_max(
        egui::pos2(label.right() + 6.0, label.center().y - height / 2.0),
        egui::pos2(ui.max_rect().right(), label.center().y + height / 2.0),
    );
    let builder = egui::UiBuilder::new().max_rect(space).layout(egui::Layout::left_to_right(egui::Align::Center));
    extra(&mut ui.new_child(builder));
    ui.add_space(2.0);
}

/// Knobs side by side.
pub fn knob_row(ui: &mut egui::Ui, knobs: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = KNOB_GAP;
        knobs(ui);
    });
}

/// Change a parameter the way the DAW expects: begin, set, end. The begin/end pair is
/// what makes it one undo step and records it as automation.
pub fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// An on/off button for a `BoolParam`. It looks pressed while on. Hovering or clicking it
/// shows its name and state ("Osc 2 Sync, On") in the readout box.
pub fn toggle_button(ui: &mut egui::Ui, label: &str, param: &BoolParam, setter: &ParamSetter) {
    let on = param.value();
    let clicked = ui
        .add_enabled_ui(!in_mod_mode(ui), |ui| {
            accent_selection(ui);
            let response = ui.selectable_label(on, label);
            if !on {
                chip_outline(ui, &response, None);
            }
            crate::readout::report(ui, param, &response);
            response.clicked()
        })
        .inner;
    if clicked {
        set(setter, param, !on);
    }
}

/// A button that does something once, like SWAP, rather than switching on and off. It
/// looks like an unselected chip. Hovering shows `name` and `hint` in the readout box.
/// Returns whether it was clicked.
pub fn action_button(ui: &mut egui::Ui, label: &str, name: &str, hint: &str) -> bool {
    ui.add_enabled_ui(!in_mod_mode(ui), |ui| {
        let response = ui.selectable_label(false, label);
        chip_outline(ui, &response, None);
        crate::readout::report_text(ui, name, hint.to_string(), &response);
        response.clicked()
    })
    .inner
}

/// How tall a slider is, for the mouse, and its handle's radius.
const SLIDER_HEIGHT: f32 = 20.0;
const SLIDER_HANDLE: f32 = 5.5;
/// How thick its line is.
const SLIDER_LINE: f32 = 3.0;
/// The glow under the filled part, like a knob's: (extra thickness, strength 0..1).
const SLIDER_GLOW: [(f32, f32); 2] = [(6.0, 0.10), (3.0, 0.25)];

/// A sideways slider, `width` points long, for where a knob is too tall. The mouse works
/// as it does on a knob (Shift for fine control, double-click to reset, scroll to nudge),
/// except that you drag it sideways and the handle stays under the mouse.
pub fn slider<P: Param>(ui: &mut egui::Ui, param: &P, setter: &ParamSetter, width: f32) {
    ui.add_enabled_ui(!in_mod_mode(ui), |ui| {
        let size = egui::vec2(width, SLIDER_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let mut response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        // The handle's middle goes from one end of this line to the other.
        let line = rect.shrink2(egui::vec2(SLIDER_HANDLE, 0.0));
        if ui.is_enabled() {
            let moved = response.drag_delta().x;
            crate::knob::value_input(ui, &mut response, param, setter, moved, line.width());
        }

        let color = if !ui.is_enabled() {
            accent().gamma_multiply(ARC_OFF)
        } else if response.hovered() || response.dragged() {
            accent()
        } else {
            accent().gamma_multiply(ARC_RESTING)
        };
        let painter = ui.painter();
        let y = line.center().y;
        let handle = egui::pos2(line.left() + line.width() * param.modulated_normalized_value(), y);
        painter.hline(line.x_range(), y, egui::Stroke::new(SLIDER_LINE, KNOB_TRACK));
        if handle.x > line.left() {
            let filled = line.left()..=handle.x;
            for (extra, strength) in SLIDER_GLOW {
                painter.hline(filled.clone(), y, egui::Stroke::new(SLIDER_LINE + extra, color.gamma_multiply(strength)));
            }
            painter.hline(filled, y, egui::Stroke::new(SLIDER_LINE, color));
        }
        // Black first, so the line doesn't show through a dimmed handle.
        painter.circle_filled(handle, SLIDER_HANDLE, BACKGROUND);
        painter.circle_filled(handle, SLIDER_HANDLE, color);

        crate::readout::report(ui, param, &response);
    });
}

/// A faint outline around an unselected chip, so it reads as a button and not a floating
/// label. egui only draws a selectable's frame while it's hovered or selected, so this
/// paints one on top. `color: None` uses the gray of the `switch` frame.
pub fn chip_outline(ui: &egui::Ui, response: &egui::Response, color: Option<egui::Color32>) {
    let color = color.unwrap_or(FAINT);
    let radius = ui.visuals().widgets.inactive.corner_radius;
    ui.painter().rect_stroke(response.rect, radius, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
}

/// Make "selected" buttons in this `ui` a dim accent fill with bright accent text, to match
/// the knob arcs. Call it inside `ui.scope` so the change stays with those buttons.
pub fn accent_selection(ui: &mut egui::Ui) {
    let accent = accent();
    let selection = &mut ui.visuals_mut().selection;
    selection.bg_fill = accent.gamma_multiply(SELECTED_FILL);
    selection.stroke.color = accent;
}

/// A switch with one button per choice, like `POLY | MONO`, with the current one lit
/// up. Every choice is always visible, so you can see what else there is. Hovering
/// shows the full name ("Mono (legato)") in the readout box.
pub fn switch<T: Enum + PartialEq + Copy + 'static>(
    ui: &mut egui::Ui,
    param: &EnumParam<T>,
    setter: &ParamSetter,
    choices: &[(T, &str)],
) {
    let current = param.value();
    ui.add_enabled_ui(!in_mod_mode(ui), |ui| {
        // A thin outline around both halves, so they read as one switch. Flush with the
        // buttons and as round as the chips, so the lit one fills right up to it.
        let radius = ui.visuals().widgets.inactive.corner_radius;
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, FAINT))
            .corner_radius(radius)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    accent_selection(ui);
                    for &(choice, label) in choices {
                        let response = ui.selectable_label(current == choice, label);
                        if response.clicked() && current != choice {
                            set(setter, param, choice);
                        }
                        crate::readout::report(ui, param, &response);
                    }
                });
            });
    });
}

/// `‹ value ›` buttons that step through an enum's options in order. Stops at the
/// first and last option instead of wrapping around.
pub fn stepper<T: Enum + PartialEq + 'static>(
    ui: &mut egui::Ui,
    param: &EnumParam<T>,
    setter: &ParamSetter,
) {
    let current = param.value().to_index();
    let last = T::variants().len() - 1;
    ui.add_enabled_ui(!in_mod_mode(ui), |ui| ui.horizontal(|ui| {
        if ui
            .add_enabled(current > 0, egui::Button::new("‹"))
            .clicked()
        {
            set(setter, param, T::from_index(current - 1));
        }
        // A fixed-width name, so the › button doesn't jump around as the text changes.
        ui.add_sized([80.0, 18.0], egui::Label::new(T::variants()[current]));
        if ui
            .add_enabled(current < last, egui::Button::new("›"))
            .clicked()
        {
            set(setter, param, T::from_index(current + 1));
        }
    }));
}

/// One tab in a `tabs` row.
pub struct Tab<'a> {
    /// The value `tabs` stores while this tab is showing.
    pub value: u8,
    /// The chip's text, like "F1".
    pub label: &'a str,
    /// The full name for the readout, like "Filter 1".
    pub name: &'a str,
    /// The thing this tab shows is switched off: its label dims while it isn't showing,
    /// and the readout says "Off".
    pub off: bool,
    /// It has mod routes: while it isn't showing it gets a mod dot, so nothing routed is
    /// out of sight.
    pub marked: bool,
}

/// How far a tab's mod dot sits in from the chip's top-right corner, and its size.
const TAB_DOT_INSET: f32 = 3.0;
const TAB_DOT_RADIUS: f32 = 1.75;
/// The tabs' text size: small, like the scope's view chips.
pub const TAB_TEXT_SIZE: f32 = 10.0;

/// A row of small tabs (like a panel's `F1  F2`) choosing which controls it shows. The
/// choice is window state in `setting`, not a parameter: it isn't automated or undone.
/// Tabs stay live in mod mode, so the controls behind every tab can be made targets.
pub fn tabs(ui: &mut egui::Ui, setting: &AtomicU8, tabs: &[Tab]) {
    tab_row(ui, setting, tabs, true);
}

/// `tabs`, but each the size of a toggle chip (like ON), for tabs that sit in
/// a row of their own rather than squeezed in beside other controls.
pub fn chip_tabs(ui: &mut egui::Ui, setting: &AtomicU8, tabs: &[Tab]) {
    tab_row(ui, setting, tabs, false);
}

/// `tabs` (`small`) or `chip_tabs`.
fn tab_row(ui: &mut egui::Ui, setting: &AtomicU8, tabs: &[Tab], small: bool) {
    let current = setting.load(Ordering::Relaxed);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if small {
            ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
        }
        accent_selection(ui);
        for tab in tabs {
            let on = current == tab.value;
            let mut text = egui::RichText::new(tab.label);
            if small {
                text = text.size(TAB_TEXT_SIZE);
            }
            if tab.off && !on {
                text = text.color(MUTED_TEXT);
            }
            let response = ui.add(egui::Button::selectable(on, text));
            if !on {
                chip_outline(ui, &response, None);
                if tab.marked {
                    let dot = response.rect.right_top() + egui::vec2(-TAB_DOT_INSET, TAB_DOT_INSET);
                    ui.painter().circle_filled(dot, TAB_DOT_RADIUS, MOD_COLOR);
                }
            }
            if response.clicked() {
                setting.store(tab.value, Ordering::Relaxed);
            }
            let state = if tab.off { "Off" } else { "Show its controls" };
            crate::readout::report_text(ui, tab.name, state.to_string(), &response);
        }
    });
}

/// The window title in the accent colour with a soft glow, like the knob arcs and waves.
pub fn glow_title(ui: &mut egui::Ui, text: &str) {
    let font = egui::TextStyle::Heading.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), accent());
    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    let painter = ui.painter();

    // The glow: faint copies of the text nudged out in a ring around it, a wide faint
    // ring and a closer, stronger one. Where they overlap, near the letters, it's
    // brightest.
    for (radius, strength) in TITLE_GLOW {
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::TAU / 8.0;
            let offset = radius * egui::vec2(angle.cos(), angle.sin());
            painter.text(
                rect.min + offset,
                egui::Align2::LEFT_TOP,
                text,
                font.clone(),
                accent().gamma_multiply(strength),
            );
        }
    }
    // The sharp text on top.
    painter.galley(rect.min, galley, accent());
}

/// The title's glow rings: (how far out, in points; strength 0..1).
const TITLE_GLOW: [(f32, f32); 2] = [(3.0, 0.05), (1.5, 0.12)];

/// How visible things that aren't mod targets (screens, curves) stay in mod mode (0..1).
pub const MOD_MODE_FADE: f32 = 0.3;

/// The source armed for mod mode, as the plugin's slot choice, or `None` when mod mode is
/// off. The knobs keep it as a plain number (the choice's index), so they don't need to
/// know any plugin's sources.
pub fn armed_slot<S: SlotChoice>(ui: &egui::Ui) -> Option<S> {
    crate::knob::armed(ui).filter(|&i| i < S::variants().len()).map(S::from_index)
}

/// Arm a source for mod mode, or `None` to leave it.
pub fn set_armed_slot<S: SlotChoice>(ui: &egui::Ui, source: Option<S>) {
    crate::knob::set_armed(ui, source.map(|s| s.to_index()));
}

/// The mod mode chips, like `LFO ENV VEL RAND`: one per `(source, label)`. Click one to
/// arm it, and every knob shows just what that source does; drag a knob to set its
/// amount. Click it again, or press Esc, to leave mod mode.
///
/// A chip has three looks: plain (like the other buttons) when the source goes nowhere,
/// dimmed in the mod colour when it's routed to at least one knob, and lit while it's armed.
pub fn mod_chips<T: MatrixSlot>(ui: &mut egui::Ui, slots: &[T], chips: &[(T::Source, &str)]) {
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        set_armed_slot::<T::Source>(ui, None);
    }
    let armed = armed_slot::<T::Source>(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for &(source, label) in chips {
            let color = MOD_COLOR;
            let on = armed == Some(source);
            let routed = is_routed(slots, source);
            let response = ui
                .scope(|ui| {
                    let selection = &mut ui.visuals_mut().selection;
                    selection.bg_fill = color.gamma_multiply(MOD_SELECTED_FILL);
                    selection.stroke.color = color;
                    let dim = color.gamma_multiply(MOD_ROUTED);
                    let mut text = egui::RichText::new(label);
                    if on {
                        text = text.color(color);
                    } else if routed {
                        text = text.color(dim);
                    }
                    let response = ui.selectable_label(on, text);
                    if !on {
                        chip_outline(ui, &response, routed.then_some(dim));
                    }
                    response
                })
                .inner
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                set_armed_slot(ui, if on { None } else { Some(source) });
            }
            let hint = if on { "Drag a target knob".to_string() } else { "Select modulation source".to_string() };
            crate::readout::report_text(ui, &format!("{} mod", source.name()), hint, &response);
        }
    });
}

/// The mini waves beside Shape knobs are squares as wide as a knob's circle.
pub const KNOB_WAVE_SIZE: f32 = 44.0;
/// Space between a mini wave's frame and its line.
const KNOB_WAVE_PADDING: f32 = 5.0;

/// One cycle of a wave (phase 0..1 in, −1..1 out), in a knob-sized square, for beside a
/// Shape knob. Always the same accent colour as the knob arcs: it shows what the knob is
/// set to, not what's playing. It's framed like a tiny screen, centre line and all.
/// `off` dims it like an off knob, for when its section is switched off.
pub fn knob_wave(ui: &mut egui::Ui, off: bool, wave: impl Fn(f32) -> f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(KNOB_WAVE_SIZE), egui::Sense::hover());
    let mut painter = ui.painter_at(rect);
    if off {
        painter.multiply_opacity(ARC_OFF);
    }
    screen_frame(&painter, rect, FAINT);
    let inner = rect.shrink(KNOB_WAVE_PADDING);
    painter.line_segment([inner.left_center(), inner.right_center()], egui::Stroke::new(1.0, GRID));
    crate::neon::neon_line(&painter, inner, |x| wave(x.fract()), accent(), 2.0);
}
