//! johnverb's window: the title and readout box in the header, then a Reverb panel, a
//! Filters panel (ending with a FREQ curve of the filters' combined response) and a
//! Modulation panel. Built from the shared UI kit (`shared::knob`, `shared::widgets`,
//! `shared::readout`, `shared::theme`), so it looks like the synth. Like the synth's
//! window, it only reads and sets parameters.
//!
//! Mod mode works as in the synth: click LFO or RAND to arm it, then drag any knob in
//! Reverb or Filters to route it there. Click the chip again, or press Esc, to leave.

use crate::filters::FilterPlace;
use crate::modulation::{ModDest, ModSlotParams, ModSource, Routes, SlotDest, SlotSource};
use crate::{FilterParams, JohnverbParams};
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::{AtomicF32, FloatParam, Param, ParamSetter};
use nice_plug_egui::{EguiEditorState, Frame, NiceEguiApp, RepaintNotifier};
use shared::filter::{combined_response, CurveSettings, FilterSlope, FilterType};
use shared::knob::Knob;
use shared::matrix_target::MatrixTarget;
use shared::modulation::{mod_offset, mod_span, LiveValues};
use shared::theme;
use shared::widgets::{
    armed_slot, glow_title, in_mod_mode, knob_row, knob_wave, mod_chips, panel, stepper, switch, tabs, toggle_button, Tab,
    KNOB_GAP, KNOB_SIZE, MOD_MODE_FADE, PANEL_PADDING_X,
};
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

/// The Modulation panel's height, gap above it included: a knob row and a row of
/// buttons under it.
const MOD_PANEL_HEIGHT: f32 = 120.0;

/// Window size in points. Wide enough for the panels; tall enough for the header and
/// the panels. 330 fitted everything above the curve (checked in Ableton); the curve's
/// box and gap go on top, plus egui's usual spacing between rows, then the Modulation
/// panel.
const WIDTH: f64 = (PANEL_WIDTH + 2.0 * MARGIN_X) as f64;
const HEIGHT: f64 = 330.0 + (CURVE_GAP + CURVE_HEIGHT + 3.0 + MOD_PANEL_HEIGHT) as f64;

/// The LFO's mini wave draws its square with a tiny ramp on each edge, like the real one.
const KNOB_WAVE_EDGE: f32 = 0.001;

/// The mod mode chips, in the order they show.
const MOD_CHIPS: [(SlotSource, &str); 2] = [(SlotSource::Lfo, "LFO"), (SlotSource::Random, "RAND")];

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
    /// Where the LFO's outputs are right now, set by the audio side, for the live tick.
    live_sources: Arc<LiveValues<{ ModSource::ALL.len() }>>,
    /// How the window talks to the host. Only there while the window is open.
    gui_context: Option<GuiContext>,
    /// Asks the window for another frame. egui's own requests go through it too.
    repaint: RepaintNotifier,
}

impl JohnverbEditor {
    pub fn new(
        params: Arc<JohnverbParams>,
        sample_rate: Arc<AtomicF32>,
        live_sources: Arc<LiveValues<{ ModSource::ALL.len() }>>,
        repaint: RepaintNotifier,
    ) -> Self {
        Self { params, sample_rate, live_sources, gui_context: None, repaint }
    }

    /// Which source is armed for mod mode, and where it is right now.
    fn armed(&self, ui: &egui::Ui) -> Option<Armed> {
        let source = armed_slot::<SlotSource>(ui).and_then(SlotSource::source)?;
        let index = ModSource::ALL.iter().position(|&s| s == source)?;
        Some(Armed { source, value: self.live_sources.get(index) })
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

        // The mod matrix as routes, for the knobs' mod arcs, and the armed source.
        let routes = crate::current_routes(p);
        let armed = self.armed(ui);
        // The LFO never stops, so while a source is armed the live tick always moves:
        // keep drawing frames.
        if armed.is_some_and(|a| a.value.is_some()) {
            self.repaint.request_repaint();
        }
        let m = Mod { armed, routes: &routes, slots: &p.mod_slots };

        panel(ui, "Reverb", |ui| {
            knob_row(ui, |ui| {
                ui.add(Knob::new(&p.predelay, setter, "Pre").mod_target(m.target(ModDest::Predelay, &p.predelay)));
                ui.add(Knob::new(&p.size, setter, "Size").mod_target(m.target(ModDest::Size, &p.size)));
                ui.add(Knob::new(&p.decay, setter, "Decay").mod_target(m.target(ModDest::Decay, &p.decay)));
                ui.add(Knob::new(&p.damping, setter, "Damp").mod_target(m.target(ModDest::Damping, &p.damping)));
                ui.add(Knob::new(&p.mix, setter, "Mix").mod_target(m.target(ModDest::Mix, &p.mix)));
            });
        });

        panel(ui, "Filters", |ui| self.filters_panel(ui, setter, &m));

        panel(ui, "Modulation", |ui| self.modulation_panel(ui, setter));

        // A chip click or Esc changed the armed source partway through this frame, so
        // the knobs above drew with the old one: one more frame to catch up.
        if armed_slot::<SlotSource>(ui).and_then(SlotSource::source) != armed.map(|a| a.source) {
            self.repaint.request_repaint();
        }

        shared::readout::draw(ui, readout_rect);
    }

    /// The mod chips and the LFO's controls. The LFO's wave, then Shape and Rate, with
    /// the chips after them (where the Filters panel has its tabs); Sync and its note
    /// value underneath.
    fn modulation_panel(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        let lfo = &p.lfo;
        // Only one of Rate / Sync Rate is in charge, so grey out the other.
        let synced = lfo.sync.value();
        let shape = lfo.shape.value();
        knob_row(ui, |ui| {
            knob_wave(ui, false, |phase| shared::lfo::wave(phase, shape, KNOB_WAVE_EDGE));
            ui.add(Knob::new(&lfo.shape, setter, "Shape"));
            ui.add_enabled(!synced, Knob::new(&lfo.rate, setter, "Rate"));
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), KNOB_SIZE),
                egui::Layout::top_down(egui::Align::Min),
                |ui| mod_chips(ui, &p.mod_slots, &MOD_CHIPS),
            );
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            toggle_button(ui, "SYNC", &lfo.sync, setter);
            ui.add_enabled_ui(synced, |ui| stepper(ui, &lfo.division, setter));
        });
    }

    /// F1 and F2 share the panel: the tabs pick whose controls show. Each filter has its
    /// own ON; while it's off its controls grey out (but can still be set up). PRE/POST
    /// is for both, so it's always there.
    fn filters_panel(&self, ui: &mut egui::Ui, setter: &ParamSetter, m: &Mod) {
        let p = &self.params;
        let tab2 = p.filter_tab.load(Ordering::Relaxed) == FILTER_TAB_2;
        let i = usize::from(tab2);
        let f: &FilterParams = if tab2 { &p.filter2 } else { &p.filter1 };
        let off = !f.on.value();
        // Which filters have routes (only the armed source's, in mod mode), for the
        // tabs' mod dots.
        let marks = [0, 1].map(|i| m.routed([ModDest::Cutoff(i), ModDest::Resonance(i), ModDest::Drive(i)]));

        knob_row(ui, |ui| {
            ui.add(Knob::new(&f.cutoff, setter, "Cutoff").mod_target(m.target(ModDest::Cutoff(i), &f.cutoff)).off(off));
            ui.add(Knob::new(&f.resonance, setter, "Res").mod_target(m.target(ModDest::Resonance(i), &f.resonance)).off(off));
            ui.add(Knob::new(&f.drive, setter, "Drive").mod_target(m.target(ModDest::Drive(i), &f.drive)).off(off));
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
                                Tab { value: FILTER_TAB_1, label: "F1", name: "Filter 1", off: !p.filter1.on.value(), marked: marks[0] },
                                Tab { value: FILTER_TAB_2, label: "F2", name: "Filter 2", off: !p.filter2.on.value(), marked: marks[1] },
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
        let mut painter = ui.painter_at(rect);
        // Faded in mod mode, like everything else that isn't a mod target.
        if in_mod_mode(ui) {
            painter.multiply_opacity(MOD_MODE_FADE);
        }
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

/// The source armed for mod mode, and where it is right now (`None` until the audio
/// side has run).
#[derive(Clone, Copy)]
struct Armed {
    source: ModSource,
    value: Option<f32>,
}

/// What every mod target knob needs this frame: the armed source, the routes, and the
/// slots mod mode edits.
struct Mod<'a> {
    armed: Option<Armed>,
    routes: &'a Routes,
    slots: &'a [ModSlotParams],
}

impl<'a> Mod<'a> {
    /// What makes the knob for `param` the mod destination `dest`: how far the routes
    /// push it, as knob positions 0..1, plus the slots mod mode edits. With a source
    /// armed, only its routes count, and `live` is where it's pushing the knob right now.
    fn target(&self, dest: ModDest, param: &FloatParam) -> MatrixTarget<'a, ModSlotParams> {
        // An offset in the destination's unit, as the knob position its value lands on.
        let position = |offset: f32| {
            let value = param.modulated_plain_value();
            let n = match dest {
                // In octaves: each one doubles (or halves) the value.
                ModDest::Size | ModDest::Decay | ModDest::Damping | ModDest::Cutoff(_) => {
                    param.preview_normalized(value * offset.exp2())
                }
                // In ms, on a skewed knob.
                ModDest::Predelay => param.preview_normalized(value + offset),
                // In units of the knob's whole (straight) range.
                ModDest::Mix | ModDest::Resonance(_) | ModDest::Drive(_) => param.modulated_normalized_value() + offset,
            };
            n.clamp(0.0, 1.0)
        };
        let only = self.armed.map(|a| a.source);
        let span = mod_span(self.routes, dest, only).map(|(lo, hi)| (position(lo), position(hi)));
        let live = self.armed.and_then(|a| mod_offset(self.routes, dest, a.source, a.value?)).map(position);
        MatrixTarget {
            dest: SlotDest::of(dest),
            armed: self.armed.map(|a| SlotSource::of(a.source)),
            span,
            live,
            slots: self.slots,
        }
    }

    /// Whether any of `dests` has routes (only the armed source's, in mod mode).
    fn routed(&self, dests: [ModDest; 3]) -> bool {
        let only = self.armed.map(|a| a.source);
        dests.iter().any(|&d| mod_span(self.routes, d, only).is_some())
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
