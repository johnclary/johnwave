//! johnverb's window: the title and readout box in the header, then a Reverb panel and a
//! Filters panel, which ends with a FREQ curve of the filters' combined response. Built from the shared UI kit (`shared::knob`, `shared::widgets`,
//! `shared::readout`, `shared::theme`), so it looks like the synth. Like the synth's
//! window, it only reads and sets parameters.

use crate::filters::FilterPlace;
use crate::{FilterParams, JohnverbParams};
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::{AtomicF32, ParamSetter};
use nice_plug_egui::{EguiEditorState, Frame, NiceEguiApp, RepaintNotifier};
use shared::filter::{combined_response, CurveSettings, FilterSlope, FilterType};
use shared::knob::Knob;
use shared::theme;
use shared::widgets::{glow_title, knob_row, panel, switch, tabs, toggle_button, Tab, KNOB_GAP, KNOB_SIZE, PANEL_PADDING_X};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Space around the window's edges, left and right.
const MARGIN_X: f32 = 12.0;
/// Space above the header and below the last panel.
const MARGIN_Y: f32 = 12.0;
/// How many knobs the widest row has (the Reverb panel's).
const KNOBS: f32 = 5.0;
/// The panels' width: the widest knob row, plus the panels' padding.
const PANEL_WIDTH: f32 = KNOBS * KNOB_SIZE + (KNOBS - 1.0) * KNOB_GAP + 2.0 * PANEL_PADDING_X;
/// The readout box's height. It fills the header to the right of the title.
const READOUT_HEIGHT: f32 = 30.0;

/// The FREQ curve's box: as wide as the panel's contents, this tall, and this far below
/// the switches.
const CURVE_HEIGHT: f32 = 72.0;
const CURVE_GAP: f32 = 8.0;
/// Space between the curve box's frame and the curve.
const CURVE_PADDING: f32 = 4.0;

/// Window size in points. Wide enough for the panels; tall enough for the header and
/// both panels. 330 fitted everything above the curve (checked in Ableton); the curve's
/// box and gap go on top, plus egui's usual spacing between rows.
const WIDTH: f64 = (PANEL_WIDTH + 2.0 * MARGIN_X) as f64;
const HEIGHT: f64 = 330.0 + (CURVE_GAP + CURVE_HEIGHT + 3.0) as f64;

/// Which filter the Filters panel shows (`JohnverbParams::filter_tab`).
pub const FILTER_TAB_1: u8 = 0;
pub const FILTER_TAB_2: u8 = 1;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(LogicalSize::new(WIDTH, HEIGHT), 1.0)
}

pub struct JohnverbEditor {
    params: Arc<JohnverbParams>,
    /// The host's sample rate, set by the audio side, for the FREQ curve.
    sample_rate: Arc<AtomicF32>,
    /// How the window talks to the host. Only there while the window is open.
    gui_context: Option<GuiContext>,
    /// Asks the window for another frame. egui's own requests go through it too.
    repaint: RepaintNotifier,
}

impl JohnverbEditor {
    pub fn new(params: Arc<JohnverbParams>, sample_rate: Arc<AtomicF32>, repaint: RepaintNotifier) -> Self {
        Self { params, sample_rate, gui_context: None, repaint }
    }

    fn contents(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        ui.set_width(PANEL_WIDTH);

        // Header: the title on the left, the readout box filling the rest. Only reserve
        // the readout's space here; it's drawn at the very end, after every control has
        // said whether the mouse is on it.
        let mut readout_rect = egui::Rect::NOTHING;
        ui.horizontal(|ui| {
            glow_title(ui, "johnverb");
            ui.add_space(12.0);
            let size = egui::vec2(ui.available_width(), READOUT_HEIGHT);
            readout_rect = ui.allocate_exact_size(size, egui::Sense::hover()).0;
        });

        panel(ui, "Reverb", |ui| {
            knob_row(ui, |ui| {
                ui.add(Knob::new(&p.predelay, setter, "Pre"));
                ui.add(Knob::new(&p.size, setter, "Size"));
                ui.add(Knob::new(&p.decay, setter, "Decay"));
                ui.add(Knob::new(&p.damping, setter, "Damp"));
                ui.add(Knob::new(&p.mix, setter, "Mix"));
            });
        });

        panel(ui, "Filters", |ui| self.filters_panel(ui, setter));

        shared::readout::draw(ui, readout_rect);
    }

    /// F1 and F2 share the panel: the tabs pick whose controls show. Each filter has its
    /// own ON; while it's off its controls grey out (but can still be set up). PRE/POST
    /// is for both, so it's always there.
    fn filters_panel(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        let tab2 = p.filter_tab.load(Ordering::Relaxed) == FILTER_TAB_2;
        let f: &FilterParams = if tab2 { &p.filter2 } else { &p.filter1 };
        let off = !f.on.value();

        knob_row(ui, |ui| {
            ui.add(Knob::new(&f.cutoff, setter, "Cutoff").off(off));
            ui.add(Knob::new(&f.resonance, setter, "Res").off(off));
            ui.add(Knob::new(&f.drive, setter, "Drive").off(off));
            // The tabs end the row, up at the top of the knobs, with this filter's ON
            // switch under them.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), KNOB_SIZE),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        tabs(
                            ui,
                            &p.filter_tab,
                            &[
                                Tab { value: FILTER_TAB_1, label: "F1", name: "Filter 1", off: !p.filter1.on.value(), marked: false },
                                Tab { value: FILTER_TAB_2, label: "F2", name: "Filter 2", off: !p.filter2.on.value(), marked: false },
                            ],
                        )
                    });
                    toggle_button(ui, "ON", &f.on, setter);
                },
            );
        });

        // The type and slope sit under the knobs.
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!off, |ui| {
                switch(
                    ui,
                    &f.kind,
                    setter,
                    &[
                        (FilterType::LowPass, "LP"),
                        (FilterType::HighPass, "HP"),
                        (FilterType::BandPass, "BP"),
                        (FilterType::Notch, "NOTCH"),
                    ],
                );
                switch(ui, &f.slope, setter, &[(FilterSlope::Db12, "12"), (FilterSlope::Db24, "24")]);
            });
        });

        // Where both filters sit. Greyed out while neither is on, since it changes nothing.
        ui.add_space(6.0);
        let any_on = p.filter1.on.value() || p.filter2.on.value();
        ui.add_enabled_ui(any_on, |ui| {
            switch(ui, &p.filter_place, setter, &[(FilterPlace::Pre, "PRE"), (FilterPlace::Post, "POST")]);
        });

        ui.add_space(CURVE_GAP);
        self.freq_curve(ui);
    }

    /// The FREQ curve: both filters' combined response, whichever are on (a flat, dim
    /// line at 0 dB while neither is). It shows the knobs' settings; drive isn't part of
    /// it, since drive adds saturation rather than changing which frequencies get through.
    fn freq_curve(&self, ui: &mut egui::Ui) {
        let p = &self.params;
        let size = egui::vec2(ui.available_width(), CURVE_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        theme::screen_frame(&painter, rect, theme::FAINT);
        let view = rect.shrink(CURVE_PADDING);
        shared::freq_view::grid(&painter, view);

        let curve = |f: &FilterParams| {
            f.on.value().then(|| CurveSettings {
                kind: f.kind.value(),
                slope: f.slope.value(),
                cutoff_hz: f.cutoff.value(),
                resonance: f.resonance.value(),
            })
        };
        let (f1, f2) = (curve(&p.filter1), curve(&p.filter2));
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);
        // The filters run in series, so the response is Filter 1's times Filter 2's.
        let gain = |hz| match (f1, f2) {
            (Some(a), b) => combined_response(a, b.map(|b| (b, false)), hz, sample_rate),
            (None, Some(b)) => combined_response(b, None, hz, sample_rate),
            (None, None) => 1.0,
        };
        let color = if f1.is_some() || f2.is_some() {
            theme::accent()
        } else {
            theme::accent().gamma_multiply(theme::ARC_OFF)
        };
        shared::freq_view::filter_curve(&painter, view, gain, color);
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
