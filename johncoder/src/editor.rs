//! johncoder's window: the title and readout box in the header, then a Bands panel (the
//! band meters, the band count, and where the bands sit) and a Sound panel (how the
//! bands follow the voice, and the output). Built from the shared UI kit, so it looks
//! like the synth and johnverb. Like theirs, it only reads and sets parameters, apart
//! from the meters, which it reads from `Meters`.

use crate::bank::band_centre;
use crate::{Bands, Inputs, JohncoderParams, Meters};
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::ParamSetter;
use nice_plug_egui::{EguiEditorState, Frame, NiceEguiApp, RepaintNotifier};
use shared::freq_view::{across, freq_lines};
use shared::knob::Knob;
use shared::theme;
use shared::widgets::{glow_title, knob_row, panel, switch, KNOB_GAP, KNOB_SIZE, PANEL_PADDING_X};
use std::sync::Arc;

/// Space around the window's edges, left and right.
const MARGIN_X: f32 = 12.0;
/// Space above the header and below the last panel.
const MARGIN_Y: f32 = 12.0;
/// How many knobs the widest row has (the Sound panel's).
const KNOBS: f32 = 5.0;
/// The panels' width: the widest knob row, plus the panels' padding.
const PANEL_WIDTH: f32 = KNOBS * KNOB_SIZE + (KNOBS - 1.0) * KNOB_GAP + 2.0 * PANEL_PADDING_X;
/// The readout box's height. It fills the header to the right of the title.
const READOUT_HEIGHT: f32 = 30.0;

/// The meters' box: as wide as the panel's contents, and this tall.
const METERS_HEIGHT: f32 = 80.0;
/// Space between the meters box's frame and the bars.
const METERS_PADDING: f32 = 4.0;
/// The meters' range: a band at this level or above fills its bar, one at
/// `METERS_BOTTOM_DB` or below shows nothing.
const METERS_TOP_DB: f32 = -6.0;
const METERS_BOTTOM_DB: f32 = -60.0;
/// How much of the gap between two bands each bar fills.
const BAR_FILL: f32 = 0.6;
/// The bars' brightness: their body, and the brighter cap along their top.
const BAR_BODY: f32 = 0.45;
const BAR_CAP: f32 = 1.0;

/// Window size in points: wide enough for the panels, tall enough for the header, both
/// panels and the meters (checked in Ableton).
const WIDTH: f64 = (PANEL_WIDTH + 2.0 * MARGIN_X) as f64;
const HEIGHT: f64 = 412.0;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(LogicalSize::new(WIDTH, HEIGHT), 1.0)
}

pub struct JohncoderEditor {
    params: Arc<JohncoderParams>,
    /// Each band's level, set by the audio side.
    meters: Arc<Meters>,
    /// How the window talks to the host. Only there while the window is open.
    gui_context: Option<GuiContext>,
    /// Asks the window for another frame. egui's own requests go through it too.
    repaint: RepaintNotifier,
}

impl JohncoderEditor {
    pub fn new(params: Arc<JohncoderParams>, meters: Arc<Meters>, repaint: RepaintNotifier) -> Self {
        Self { params, meters, gui_context: None, repaint }
    }

    fn contents(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        ui.set_width(PANEL_WIDTH);

        // Header: the title on the left, the readout box filling the rest. Only reserve
        // the readout's space here; it's drawn at the very end, after every control has
        // said whether the mouse is on it.
        let mut readout_rect = egui::Rect::NOTHING;
        ui.horizontal(|ui| {
            glow_title(ui, "johncoder");
            ui.add_space(12.0);
            let size = egui::vec2(ui.available_width(), READOUT_HEIGHT);
            readout_rect = ui.allocate_exact_size(size, egui::Sense::hover()).0;
        });

        panel(ui, "Bands", |ui| {
            self.meters(ui);
            ui.add_space(6.0);
            switch(
                ui,
                &p.bands,
                setter,
                &[(Bands::B8, "8"), (Bands::B12, "12"), (Bands::B16, "16"), (Bands::B24, "24"), (Bands::B32, "32")],
            );
            ui.add_space(6.0);
            knob_row(ui, |ui| {
                ui.add(Knob::new(&p.low, setter, "Low"));
                ui.add(Knob::new(&p.high, setter, "High"));
                ui.add(Knob::new(&p.width, setter, "Width"));
                ui.add(Knob::new(&p.formant, setter, "Formant"));
            });
        });

        panel(ui, "Sound", |ui| {
            knob_row(ui, |ui| {
                ui.add(Knob::new(&p.attack, setter, "Attack"));
                ui.add(Knob::new(&p.release, setter, "Release"));
                ui.add(Knob::new(&p.sibilance, setter, "Sib"));
                ui.add(Knob::new(&p.mix, setter, "Mix"));
                ui.add(Knob::new(&p.output, setter, "Out"));
            });
            // Which input is the carrier (the sound that gets shaped).
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("CARRIER").color(theme::MUTED_TEXT));
                switch(ui, &p.inputs, setter, &[(Inputs::MainCarrier, "MAIN"), (Inputs::SideCarrier, "SIDE")]);
            });
        });

        shared::readout::draw(ui, readout_rect);
    }

    /// One bar per band, each at its band's place on the same 20 Hz – 20 kHz scale as
    /// the FREQ views, showing how loud the modulator is there right now. Moving Low and
    /// High moves the bars, so it also shows where the bands sit.
    fn meters(&self, ui: &mut egui::Ui) {
        let p = &self.params;
        let size = egui::vec2(ui.available_width(), METERS_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        theme::screen_frame(&painter, rect, theme::FAINT);
        let view = rect.shrink(METERS_PADDING);
        freq_lines(&painter, view);

        let levels = self.meters.levels();
        let bands = levels.len();
        if bands < 2 {
            return;
        }
        let (low, high) = (p.low.value(), p.high.value());
        let x_of = |hz: f32| view.left() + across(hz) * view.width();
        // Neighbouring bands' gap on screen: the same for every band, since they're evenly
        // spaced in pitch and the view is too.
        let gap = x_of(band_centre(low, high, bands, 1)) - x_of(band_centre(low, high, bands, 0));
        let half_bar = (gap * BAR_FILL / 2.0).max(1.0);
        let accent = theme::accent();
        for (i, &level) in levels.iter().enumerate() {
            let db = 20.0 * level.max(1e-6).log10();
            let height = ((db - METERS_BOTTOM_DB) / (METERS_TOP_DB - METERS_BOTTOM_DB)).clamp(0.0, 1.0);
            if height <= 0.0 {
                continue;
            }
            let x = x_of(band_centre(low, high, bands, i));
            let top = view.bottom() - height * view.height();
            let bar = egui::Rect::from_min_max(egui::pos2(x - half_bar, top), egui::pos2(x + half_bar, view.bottom()));
            painter.rect_filled(bar, 1.0, accent.gamma_multiply(BAR_BODY));
            let cap = egui::Rect::from_min_max(bar.min, egui::pos2(bar.max.x, (top + 2.0).min(view.bottom())));
            painter.rect_filled(cap, 0.0, accent.gamma_multiply(BAR_CAP));
        }
    }
}

impl NiceEguiApp for JohncoderEditor {
    /// Called each time the window opens.
    fn build(
        &mut self,
        egui_ctx: egui::Context,
        nice_gui_ctx: GuiContext,
        frame: &mut Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        theme::apply_palette(&egui_ctx, frame);
        // Without this, egui's requests for another frame get lost and parts of the
        // window wait for the mouse to move before they update.
        shared::repaint::route_repaints(&egui_ctx, frame, self.repaint.clone());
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
            .inner_margin(egui::Margin::symmetric(MARGIN_X as i8, MARGIN_Y as i8))
            .show(ui, |ui| self.contents(ui, &setter));
    }
}
