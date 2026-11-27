//! johnverb's window: the title, the readout box, and a row of knobs. Built from the
//! shared UI kit (`shared::knob`, `shared::readout`, `shared::theme`), so it looks like
//! the synth.
//! Like the synth's window, it only reads and sets parameters.

use crate::JohnverbParams;
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::ParamSetter;
use nice_plug_egui::{EguiEditorState, Frame, NiceEguiApp};
use shared::knob::Knob;
use shared::theme;
use std::sync::Arc;

/// Space around the window's edges.
const MARGIN: f32 = 12.0;
/// Space between knobs in a row (the synth's spacing).
const KNOB_GAP: f32 = 14.0;
/// How many knobs are in the row.
const KNOBS: f32 = 5.0;
/// Width of the knob row: the 44-point knobs and the gaps between them.
const ROW_WIDTH: f32 = KNOBS * 44.0 + (KNOBS - 1.0) * KNOB_GAP;
/// The readout box spans the knob row, so long values like "Damping 12.5 kHz" fit.
const READOUT_SIZE: egui::Vec2 = egui::vec2(ROW_WIDTH, 30.0);
/// Space between the rows (title, readout, knobs).
const ROW_GAP: f32 = 10.0;
/// Size of the title text.
const TITLE_SIZE: f32 = 18.0;

/// Window size in points: the readout's width plus the margins, and tall enough for the
/// three rows. Measured by eye: if rows are added, this needs growing.
const WIDTH: f64 = (READOUT_SIZE.x + 2.0 * MARGIN) as f64;
const HEIGHT: f64 = 170.0;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(LogicalSize::new(WIDTH, HEIGHT), 1.0)
}

pub struct JohnverbEditor {
    params: Arc<JohnverbParams>,
    /// How the window talks to the host. Only there while the window is open.
    gui_context: Option<GuiContext>,
}

impl JohnverbEditor {
    pub fn new(params: Arc<JohnverbParams>) -> Self {
        Self { params, gui_context: None }
    }

    fn contents(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        ui.label(egui::RichText::new("johnverb").size(TITLE_SIZE).color(theme::accent()));
        ui.add_space(ROW_GAP);
        // Only reserve the readout's space here. It's drawn at the very end, after every
        // control has said whether the mouse is on it.
        let readout_rect = ui.allocate_exact_size(READOUT_SIZE, egui::Sense::hover()).0;
        ui.add_space(ROW_GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = KNOB_GAP;
            ui.add(Knob::new(&p.predelay, setter, "Pre"));
            ui.add(Knob::new(&p.size, setter, "Size"));
            ui.add(Knob::new(&p.decay, setter, "Decay"));
            ui.add(Knob::new(&p.damping, setter, "Damp"));
            ui.add(Knob::new(&p.mix, setter, "Mix"));
        });
        shared::readout::draw(ui, readout_rect);
    }
}

impl NiceEguiApp for JohnverbEditor {
    /// Called each time the window opens.
    fn build(
        &mut self,
        egui_ctx: egui::Context,
        nice_gui_ctx: GuiContext,
        frame: &mut Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        theme::apply_palette(&egui_ctx, frame);
        self.gui_context = Some(nice_gui_ctx);
        Ok(())
    }

    fn editor_closed(&mut self) {
        self.gui_context = None;
    }

    /// Called every frame: describe the whole window.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut Frame) {
        let Some(gui_context) = &self.gui_context else {
            return;
        };
        let setter = gui_context.param_setter();
        egui::Frame::new()
            .inner_margin(egui::Margin::same(MARGIN as i8))
            .show(ui, |ui| self.contents(ui, &setter));
    }
}
