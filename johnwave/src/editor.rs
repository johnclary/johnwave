//! The plugin window: a deliberately minimal egui UI.
//!
//! egui is "immediate mode": every frame, `ui()` describes the whole window from scratch
//! ("a title, then these rows of knobs"). egui works out the layout and handles the mouse. There's
//! no widget tree to keep in sync. The window only reads and sets parameters. No sound
//! logic lives here.

use crate::ab::{self, Patch};
use crate::filter::{CurveSettings, FilterSlope, FilterType};
use crate::knob::Knob;
use crate::modulation::{mod_offset, mod_span, LiveSources, ModDest, ModSlotParams, ModSource, Routes, SlotDest, SlotSource};
use shared::matrix_target::MatrixTarget;
use shared::modulation::is_routed;
use shared::widgets::{armed_slot, knob_wave, mod_chips, MOD_MODE_FADE};
use crate::screen::{OutputCapture, ScreenWave, SharedScreen};
use crate::spectrum::{Spectrum, FFT_SIZE};
use crate::trail::{Depth, Phosphor, Trail};
use crate::{SynthParams, VoiceMode};
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::dpi::LogicalSize;
use nice_plug::prelude::{Param, ParamSetter};
use nice_plug_egui::{EguiEditorState, Frame, NiceEguiApp, RepaintNotifier};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;

/// Window size in points. On a Retina screen egui draws at twice this many pixels.
/// The width is just what the columns need, so the right side ends at the edge.
pub const WIDTH: f64 = (2.0 * MARGIN_X + LEFT_COLUMN_WIDTH + MIDDLE_COLUMN_WIDTH + RIGHT_WIDTH + 2.0 * COLUMN_GAP) as f64;
/// Just tall enough for the tallest column (the left one, ending with the filter), with
/// the same 12-point margin at the bottom as at the top. Measured in the window: if the
/// panels grow, this needs measuring again.
pub const HEIGHT: f64 = 481.0;

/// How far the Skew knob turns, in its own units: a route's amount over this is the
/// share of the knob's sweep.
const SKEW_SPAN: f32 = crate::osc::MAX_SKEW - crate::osc::MIN_SKEW;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(LogicalSize::new(WIDTH, HEIGHT), 1.0)
}

// The palette (base colours, accent and mod colours) lives in `shared::theme`, so other
// plugins built on the same UI kit match. Re-exported here so `crate::editor::TEXT` etc. still work.
pub use shared::theme::*;
use crate::widgets::*;
use crate::freq_view::{SpectrumStyle, FREQ_HIGH, FREQ_LOW};
use crate::neon::*;

pub struct JohnwaveEditor {
    /// The same parameters the audio thread reads. `Arc` means both sides share one copy.
    params: Arc<SynthParams>,
    /// How the window talks to the host (to change parameters, with undo and automation).
    /// It only exists while the window is open, so it starts as `None`.
    gui_context: Option<GuiContext>,
    /// What the newest voice's oscillators are playing right now (Shapes including LFO
    /// and Mod Env, Osc 2's tuning and mix, and how loud it is), set by the audio thread.
    /// The oscillator screen draws this, so it swells and fades with the amp envelope.
    display: Arc<SharedScreen>,
    /// The last moment of real output, set by the audio thread, for the OUT line.
    capture: Arc<OutputCapture>,
    /// The newest voice's mod source values, set by the audio thread, for the live tick.
    live_sources: Arc<LiveSources>,
    /// Asks the host for another frame: the window checks it 64 times a second. egui's
    /// own `ctx.request_repaint()` calls are routed through it too (see `shared::repaint`),
    /// since on their own they got lost in the plugin window.
    repaint: RepaintNotifier,
    /// The faint copies of recent shapes drawn behind the screen's wave.
    trail: Trail,
    /// The OUT line's afterglow.
    phosphor: Phosphor,
    /// The FREQ view's live spectrum of the output.
    spectrum: Spectrum,
    /// The WAVE view's DEPTH rows, rolling in from the horizon.
    depth: Depth,
}

impl JohnwaveEditor {
    pub fn new(
        params: Arc<SynthParams>,
        display: Arc<SharedScreen>,
        capture: Arc<OutputCapture>,
        live_sources: Arc<LiveSources>,
        repaint: RepaintNotifier,
    ) -> Self {
        Self {
            params,
            gui_context: None,
            display,
            capture,
            live_sources,
            repaint,
            trail: Trail::default(),
            phosphor: Phosphor::default(),
            spectrum: Spectrum::default(),
            depth: Depth::default(),
        }
    }
}

impl NiceEguiApp for JohnwaveEditor {
    /// Called each time the window opens.
    fn build(
        &mut self,
        egui_ctx: egui::Context,
        nice_gui_ctx: GuiContext,
        frame: &mut Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        crate::theme::apply_palette(&egui_ctx, frame);
        // Without this, egui's requests for another frame get lost and parts of the
        // window wait for the mouse to move before they update.
        shared::repaint::route_repaints(&egui_ctx, frame, self.repaint.clone());
        // egui's clock starts again from 0 in each new window, but the screen's memory
        // is kept from the last one, stamped with the old clock's times. Those look like
        // they're in the future, so the trail, glow, spectrum and DEPTH rows would stay
        // frozen on them. Start them fresh.
        self.trail = Trail::default();
        self.phosphor = Phosphor::default();
        self.spectrum = Spectrum::default();
        self.depth = Depth::default();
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
        // A `ParamSetter` turns clicks and drags into parameter changes the DAW can see
        // and record as automation.
        let setter = gui_context.param_setter();

        // Remember what the screen shows this frame, for its trail. While the trail is
        // still fading, ask for another frame so it keeps fading even if nothing else
        // changes.
        let now = ui.input(|i| i.time);
        self.trail.update(now, self.display.load());
        // The OUT line's glow in WAVE, or the spectrum in FREQ, only while it's showing
        // a note.
        let playing = self.display.load().is_some();
        let freq = self.params.screen_view.load(Ordering::Relaxed) == SCREEN_VIEW_FREQ;
        let out = !freq && playing && self.params.screen_out.load(Ordering::Relaxed);
        self.phosphor.update(now, out.then(|| self.capture.cycles(SCREEN_CYCLES, OUT_POINTS)).flatten());
        let spectrum = freq && playing && self.params.screen_spectrum.load(Ordering::Relaxed);
        let latest = spectrum.then(|| self.capture.latest(FFT_SIZE)).flatten();
        self.spectrum.update(now, latest.as_deref(), self.display.sample_rate(), FREQ_LOW, FREQ_HIGH);
        // The DEPTH rows, only while WAVE shows them. They take the OUT line as it's
        // drawn, glow and all.
        if !freq && self.params.screen_depth.load(Ordering::Relaxed) {
            self.depth.update(now, self.display.load(), self.phosphor.line());
        } else {
            self.depth.clear();
        }
        if self.trail.is_fading() || self.depth.is_active() {
            self.repaint.request_repaint();
        }

        // Padding around the edges of the window.
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(MARGIN_X as i8, 12))
            .show(ui, |ui| self.contents(ui, &setter));
    }
}

impl JohnwaveEditor {
    fn contents(&self, ui: &mut egui::Ui, setter: &ParamSetter) {
        let p = &self.params;
        // The mod matrix as routes, so the knobs can show how far they're being pushed.
        let routes = crate::matrix_routes(
            p.mod_slots
                .iter()
                .map(|slot| (slot.source.value(), slot.dest.value(), slot.amount.value())),
        );

        // Header: the title, Poly/Mono and Legato on the left, Morph over the middle
        // column, and the readout box over the right side.
        let mut readout_rect = egui::Rect::NOTHING;
        // As tall as the readout from the start, so everything is centred on one line.
        let header = egui::vec2(ui.available_width(), READOUT_HEIGHT);
        ui.allocate_ui_with_layout(header, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            glow_title(ui, "johnwave");
            ui.add_space(12.0);
            switch(
                ui,
                &p.voice_mode,
                &setter,
                &[(VoiceMode::Poly, "POLY"), (VoiceMode::Mono, "MONO")],
            );
            // LEGATO only matters while Porta is on, so it greys out at Off.
            let porta_on = p.porta.value() > 0.0;
            ui.add_enabled_ui(porta_on, |ui| toggle_button(ui, "LEGATO", &p.porta_legato, &setter));
            // Only reserve the readout's space here. It's drawn at the very end, after
            // every control has said whether the mouse is on it.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                readout_rect = ui
                    .allocate_exact_size(egui::vec2(READOUT_WIDTH, READOUT_HEIGHT), egui::Sense::hover())
                    .0;
            });
            let middle = egui::Rect::from_min_size(
                readout_rect.left_top() - egui::vec2(COLUMN_GAP + MIDDLE_COLUMN_WIDTH, 0.0),
                egui::vec2(MIDDLE_COLUMN_WIDTH, READOUT_HEIGHT),
            );
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            morph_controls(&mut ui.new_child(egui::UiBuilder::new().max_rect(middle).layout(layout)), p, setter);
        });

        // Which chip is armed. The chips are in the middle column, so the left column's
        // knobs are already drawn by the time a chip click lands. The end of this
        // function asks for one more frame when that happens, so they catch up.
        let armed = armed_source(ui).map(|source| Armed {
            source,
            value: self.live_sources.get(source),
        });
        // While the live tick is moving, keep drawing frames (about 64 a second). When
        // the notes stop, the tick goes and so do the extra frames.
        if armed.is_some_and(|a| a.value.is_some()) {
            self.repaint.request_repaint();
        }

        // The Modulation panel spreads out so its bottom lines up with the Filters panel's.
        // How low each reaches is only known once it's drawn, so this uses last frame's
        // (the Filters bottom, and where Modulation's would be without the extra space),
        // and asks for another frame if they've moved.
        let bottoms_id = egui::Id::unique("column_bottoms");
        let last_bottoms: [f32; 3] = ui.ctx().data(|d| d.get_temp(bottoms_id)).unwrap_or_default();
        // The right column does the same by making the screen taller, which pushes
        // Unison and Crush down as they are.
        let scope_extra = (last_bottoms[0] - last_bottoms[2]).max(0.0);
        // The spare room goes between its sections rather than all at the bottom: half
        // above Mod Envelope, half around the line above the LFO. The first two are whole
        // points, and the last one takes whatever's left, so they add up to all of it.
        let spare = (last_bottoms[0] - last_bottoms[1]).max(0.0);
        let mod_env_gap = (spare / 2.0).floor();
        let above_line = (spare / 4.0).floor();
        let below_line = spare - mod_env_gap - above_line;
        let mut bottoms = [0.0_f32; 3];

        // Three columns side by side, each a stack of panels.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;

            // Left column: the sound's source, then the filter.
            column(ui, LEFT_COLUMN_WIDTH, |ui| {
                panel(ui, "Global", |ui| {
                    knob_row(ui, |ui| {
                        ui.add(Knob::new(&p.gain, &setter, "Gain"));
                        ui.add(Knob::new(&p.pan, &setter, "Pan").bipolar());
                        ui.add(Knob::new(&p.bend_range, &setter, "Bend"));
                        // Porta routes are in octaves: each one doubles (or halves) the
                        // glide time. At Off they do nothing, so no arc shows.
                        ui.add(Knob::new(&p.porta, &setter, "Porta").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Porta,
                            |offset| p.porta.preview_normalized(p.porta.modulated_plain_value() * offset.exp2()),
                        )));
                        // Mix does nothing while Osc 2 is off.
                        ui.add(Knob::new(&p.osc_mix, &setter, "Mix").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::OscMix,
                            |offset| p.osc_mix.modulated_normalized_value() + offset,
                        )).off(!p.osc2_on.value()));
                    });
                });

                panel(ui, "Oscillators", |ui| {
                    sub_label(ui, "Osc 1");
                    knob_row(ui, |ui| {
                        let (morph, skew) = (p.morph.value(), p.skew.value());
                        knob_wave(ui, false, |phase| crate::osc::shape(phase, 0.0, morph, skew));
                        ui.add(Knob::new(&p.morph, &setter, "Shape").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Morph,
                            |offset| p.morph.modulated_normalized_value() + offset,
                        )));
                        // Skew routes are in the knob's own units, and it spans
                        // MAX_SKEW − MIN_SKEW (0.9).
                        ui.add(Knob::new(&p.skew, &setter, "Skew").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Skew,
                            |offset| p.skew.modulated_normalized_value() + offset / SKEW_SPAN,
                        )));
                        // Pitch routes show here. Its range is 48 semitones (−24..+24), so
                        // one semitone is 1/48 of the way round.
                        ui.add(Knob::new(&p.coarse, &setter, "Coarse").bipolar().mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Pitch,
                            |offset| p.coarse.modulated_normalized_value() + offset / 48.0,
                        )));
                        // Fine routes are in cents. Its range is 200 cents (−100..+100).
                        ui.add(Knob::new(&p.fine, &setter, "Fine").bipolar().mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Fine,
                            |offset| p.fine.modulated_normalized_value() + offset / 200.0,
                        )));
                    });
                    // Osc 2's ON switch sits by its label, with SYNC and RING beside it.
                    // Its knobs and the other two chips grey out while it's off.
                    let osc2_on = p.osc2_on.value();
                    sub_label_with(ui, "Osc 2", |ui| {
                        toggle_button(ui, "ON", &p.osc2_on, &setter);
                        ui.add_enabled_ui(osc2_on, |ui| {
                            toggle_button(ui, "SYNC", &p.osc2_sync, &setter);
                            toggle_button(ui, "RING", &p.osc2_ring, &setter);
                        });
                    });
                    knob_row(ui, |ui| {
                        let (morph2, skew2) = (p.osc2_morph.value(), p.osc2_skew.value());
                        knob_wave(ui, !osc2_on, |phase| crate::osc::shape(phase, 0.0, morph2, skew2));
                        ui.add(Knob::new(&p.osc2_morph, &setter, "Shape").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Osc2Morph,
                            |offset| p.osc2_morph.modulated_normalized_value() + offset,
                        )).off(!osc2_on));
                        ui.add(Knob::new(&p.osc2_skew, &setter, "Skew").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Osc2Skew,
                            |offset| p.osc2_skew.modulated_normalized_value() + offset / SKEW_SPAN,
                        )).off(!osc2_on));
                        // Pitch 2 routes show here. The range is 72 semitones (−36..+36).
                        ui.add(
                            Knob::new(&p.osc2_coarse, &setter, "Coarse").bipolar().mod_target(mod_target(armed, &p.mod_slots,
                                &routes,
                                ModDest::Osc2Pitch,
                                |offset| p.osc2_coarse.modulated_normalized_value() + offset / 72.0,
                            )).off(!osc2_on),
                        );
                        // Fine 2 routes are in cents. Its range is 200 cents (−100..+100).
                        ui.add(Knob::new(&p.osc2_fine, &setter, "Fine").bipolar().mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::Osc2Fine,
                            |offset| p.osc2_fine.modulated_normalized_value() + offset / 200.0,
                        )).off(!osc2_on));
                    });
                });

                panel(ui, "Filters", |ui| {
                    // Filter 1 and Filter 2 share the panel: the tabs pick whose controls show.
                    let tab2 = p.filter_tab.load(Ordering::Relaxed) == FILTER_TAB_2;
                    let filter2_on = p.filter2_on.value();
                    // Which tabs have routes (only the armed source's, in mod mode), for
                    // the tabs' mod dots.
                    let only = armed.map(|a| a.source);
                    let routed = |dests: [ModDest; 3]| dests.iter().any(|&d| mod_span(&routes, d, only).is_some());
                    let marks = [
                        routed([ModDest::Cutoff, ModDest::Resonance, ModDest::Drive]),
                        routed([ModDest::Cutoff2, ModDest::Resonance2, ModDest::Drive2]),
                    ];
                    // Each tab's knobs and settings. Filter 2's grey out while it's off.
                    let (cutoff, resonance, drive, kind, slope) = if tab2 {
                        (&p.cutoff2, &p.resonance2, &p.filter2_drive, &p.filter2_type, &p.filter2_slope)
                    } else {
                        (&p.cutoff, &p.resonance, &p.filter_drive, &p.filter_type, &p.filter_slope)
                    };
                    let dests = if tab2 {
                        [ModDest::Cutoff2, ModDest::Resonance2, ModDest::Drive2]
                    } else {
                        [ModDest::Cutoff, ModDest::Resonance, ModDest::Drive]
                    };
                    let off = tab2 && !filter2_on;
                    knob_row(ui, |ui| {
                        // Cutoff routes are in octaves: each one doubles (or halves) the Hz.
                        ui.add(Knob::new(cutoff, &setter, "Cutoff").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            dests[0],
                            |offset| {
                                let hz = cutoff.modulated_plain_value() * offset.exp2();
                                cutoff.preview_normalized(hz)
                            },
                        )).off(off));
                        ui.add(Knob::new(resonance, &setter, "Res").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            dests[1],
                            |offset| resonance.modulated_normalized_value() + offset,
                        )).off(off));
                        ui.add(Knob::new(drive, &setter, "Drive").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            dests[2],
                            |offset| drive.modulated_normalized_value() + offset,
                        )).off(off));
                        // The tabs end the row, up at the top of the knobs, with Filter 2's
                        // ON switch under them.
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), KNOB_WAVE_SIZE),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.horizontal(|ui| filter_tabs(ui, &p.filter_tab, marks, filter2_on));
                                if tab2 {
                                    toggle_button(ui, "ON", &p.filter2_on, &setter);
                                }
                            },
                        );
                    });
                    // The type and slope sit under the knobs, then (on FILT 2) PAR: off runs
                    // Filter 1 into Filter 2, on runs them side by side.
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!off, |ui| {
                            switch(
                                ui,
                                kind,
                                &setter,
                                &[
                                    (FilterType::LowPass, "LP"),
                                    (FilterType::HighPass, "HP"),
                                    (FilterType::BandPass, "BP"),
                                    (FilterType::Notch, "NOTCH"),
                                ],
                            );
                            switch(ui, slope, &setter, &[(FilterSlope::Db12, "12"), (FilterSlope::Db24, "24")]);
                            if tab2 {
                                toggle_button(ui, "PAR", &p.filter_parallel, &setter);
                            }
                        });
                    });
                });
                bottoms[0] = ui.min_rect().bottom();
            });

            // Middle column: the amp envelope, then everything that moves things.
            column(ui, MIDDLE_COLUMN_WIDTH, |ui| {
                panel(ui, "Amp Envelope", |ui| {
                    knob_row(ui, |ui| {
                        // Time routes are in octaves, like Cutoff: each one doubles (or
                        // halves) the time.
                        for (param, label, dest) in [
                            (&p.attack, "A", ModDest::AmpAttack),
                            (&p.decay, "D", ModDest::AmpDecay),
                        ] {
                            ui.add(Knob::new(param, &setter, label).mod_target(mod_target(armed, &p.mod_slots,
                                &routes,
                                dest,
                                |offset| param.preview_normalized(param.modulated_plain_value() * offset.exp2()),
                            )));
                        }
                        ui.add(Knob::new(&p.sustain, &setter, "S").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::AmpSustain,
                            |offset| p.sustain.modulated_normalized_value() + offset,
                        )));
                        ui.add(Knob::new(&p.release, &setter, "R").mod_target(mod_target(armed, &p.mod_slots,
                            &routes,
                            ModDest::AmpRelease,
                            |offset| p.release.preview_normalized(p.release.modulated_plain_value() * offset.exp2()),
                        )));
                    });
                });

                // The chips arm a source for mod mode. Three of them are the Mod Env and
                // LFOs just below, so they share one panel.
                panel(ui, "Modulation", |ui| {
                    sub_label(ui, "Source Select");
                    mod_chips(ui, &p.mod_slots, &MOD_CHIPS);

                    ui.add_space(mod_env_gap);
                    titled_divider(ui, "Mod Envelope", |_| {});
                    knob_row(ui, |ui| {
                        ui.add(Knob::new(&p.mod_env_attack, &setter, "A"));
                        ui.add(Knob::new(&p.mod_env_decay, &setter, "D"));
                        ui.add(Knob::new(&p.mod_env_sustain, &setter, "S"));
                        ui.add(Knob::new(&p.mod_env_release, &setter, "R"));
                    });

                    // LFO 1 and LFO 2 share this section: the tabs above the knobs pick
                    // whose controls show. A hidden tab's dot means that LFO is routed
                    // somewhere.
                    ui.add_space(4.0 + above_line);
                    titled_divider(ui, "LFO", |_| {});
                    let marks = [is_routed(&p.mod_slots, SlotSource::Lfo), is_routed(&p.mod_slots, SlotSource::Lfo2)];
                    ui.horizontal(|ui| lfo_tabs(ui, &p.lfo_tab, marks));
                    // The tabs sit up near the line, with the spare room under them, so
                    // they read as part of the title rather than the knobs.
                    ui.add_space(4.0 + below_line);
                    let lfo = if p.lfo_tab.load(Ordering::Relaxed) == LFO_TAB_2 { &p.lfo2 } else { &p.lfo };

                    // Only one of Rate / Sync Rate is in charge, so grey out the other.
                    let synced = lfo.sync.value();
                    let lfo_shape = lfo.shape.value();
                    knob_row(ui, |ui| {
                        knob_wave(ui, false, |phase| crate::lfo::wave(phase, lfo_shape, KNOB_WAVE_EDGE));
                        ui.add(Knob::new(&lfo.shape, &setter, "Shape"));
                        ui.add_enabled(!synced, Knob::new(&lfo.rate, &setter, "Rate"));
                        // Right of centre fades the LFO in on each note, left fades it out.
                        ui.add(Knob::new(&lfo.fade, &setter, "Fade").bipolar());
                    });
                    ui.add_space(6.0);
                    // The sync rate sits right after Sync, since that's what it belongs to.
                    ui.horizontal(|ui| {
                        toggle_button(ui, "RETRIG", &lfo.retrigger, &setter);
                        toggle_button(ui, "SYNC", &lfo.sync, &setter);
                        ui.add_enabled_ui(synced, |ui| stepper(ui, &lfo.division, &setter));
                    });
                });
                // Without the spare room spread inside it.
                bottoms[1] = ui.min_rect().bottom() - mod_env_gap - above_line - below_line;
            });

            // The right side: the Scope across the top, then two columns under it (Unison
            // and Crush, then Noise).
            column(ui, RIGHT_WIDTH, |ui| {
                // The screen sits in a panel of its own, with a tight bezel, like a
                // monitor in its housing, and the WAVE | FREQ switch under it.
                let title_height = panel_title(ui, "Scope").size().y;
                let height = SCOPE_HEIGHT - title_height - SCOPE_BEZEL + scope_extra;
                panel_with(ui, "Scope", SCOPE_BEZEL, SCOPE_BEZEL, 0.0, |ui| {
                    let lines = ScreenLines {
                        phosphor: &self.phosphor,
                        trail: &self.trail,
                        spectrum: &self.spectrum,
                        depth: &self.depth,
                    };
                    osc_display(ui, p, self.display.load(), lines, self.display.sample_rate(), height);
                    ui.add_space(SCOPE_BEZEL);
                    view_switch(ui, &p.screen_view, &[(SCREEN_VIEW_WAVE, "WAVE"), (SCREEN_VIEW_FREQ, "FREQ")]);
                });

                let mut lowest = 0.0_f32;
                // How tall a row of knobs is (measured on Unison's), so the Noise
                // knobs can be spaced out evenly beside Unison and Crush.
                let mut knob_height = 0.0_f32;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                    column(ui, THIRD_COLUMN_WIDTH, |ui| {
                        panel(ui, "Unison", |ui| {
                            // The knobs grey out while Unison is switched off.
                            let unison_on = p.unison_on.value();
                            let row_top = ui.cursor().top();
                            knob_row(ui, |ui| {
                                ui.add_enabled(unison_on, Knob::new(&p.unison_voices, &setter, "Voices"));
                                // Detune and Width do nothing with a single voice.
                                let spread = unison_on && p.unison_voices.value() > 1;
                                // Detune routes are in cents, on a skewed knob.
                                ui.add(Knob::new(&p.unison_detune, &setter, "Detune").mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::UnisonDetune,
                                    |offset| {
                                        p.unison_detune
                                            .preview_normalized(p.unison_detune.modulated_plain_value() + offset)
                                    },
                                )).off(!spread));
                                ui.add_enabled(spread, Knob::new(&p.unison_width, &setter, "Width"));
                                row_toggle(ui, "ON", &p.unison_on, &setter);
                            });
                            knob_height = ui.min_rect().bottom() - row_top;
                        });

                        panel(ui, "Crush", |ui| {
                            // The knobs grey out while Crush is switched off.
                            let crush_on = p.crush_on.value();
                            knob_row(ui, |ui| {
                                // Bits is a straight line from 1 to 16, so one bit is 1/15 of the way.
                                ui.add(Knob::new(&p.crush_bits, &setter, "Bits").mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::CrushBits,
                                    |offset| p.crush_bits.modulated_normalized_value() + offset / 15.0,
                                )).off(!crush_on));
                                // Steps routes are in octaves, like Cutoff.
                                ui.add(Knob::new(&p.crush_steps, &setter, "Steps").mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::CrushSteps,
                                    |offset| {
                                        let steps = p.crush_steps.modulated_plain_value() * offset.exp2();
                                        p.crush_steps.preview_normalized(steps)
                                    },
                                )).off(!crush_on));
                                ui.add(Knob::new(&p.crush_mix, &setter, "Mix").mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::CrushMix,
                                    |offset| p.crush_mix.modulated_normalized_value() + offset,
                                )).off(!crush_on));
                                row_toggle(ui, "ON", &p.crush_on, &setter);
                            });
                        });
                        lowest = lowest.max(ui.min_rect().bottom());
                    });
                    column(ui, FOURTH_COLUMN_WIDTH, |ui| {
                        // Noise and Color stacked, the panel ending level with Crush
                        // (the third column's bottom, `lowest` so far), and the spare
                        // height shared out evenly above, between and below them.
                        panel(ui, "Noise", |ui| {
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let room = lowest - PANEL_PADDING_BOTTOM - ui.cursor().top();
                                let gap = ((room - 2.0 * knob_height) / 3.0).max(0.0);
                                ui.add_space(gap);
                                ui.add(Knob::new(&p.noise, &setter, "Noise").mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::Noise,
                                    |offset| p.noise.modulated_normalized_value() + offset,
                                )));
                                ui.add_space(gap);
                                // Color's range is 2 wide (−1..1), so one unit is half the way round.
                                ui.add(Knob::new(&p.noise_color, &setter, "Color").bipolar().mod_target(mod_target(armed, &p.mod_slots,
                                    &routes,
                                    ModDest::NoiseColor,
                                    |offset| p.noise_color.modulated_normalized_value() + offset / 2.0,
                                )));
                                ui.add_space(gap);
                            });
                        });
                        lowest = lowest.max(ui.min_rect().bottom());
                    });
                });
                // The lower of the two, without the screen's extra height.
                bottoms[2] = lowest - scope_extra;
            });
        });
        ui.ctx().data_mut(|d| d.insert_temp(bottoms_id, bottoms));
        if bottoms.iter().zip(last_bottoms).any(|(now, last)| (now - last).abs() > 0.5) {
            self.repaint.request_repaint();
        }

        crate::readout::draw(ui, readout_rect);

        // A chip click or Esc changed the armed source partway through this frame, so
        // the knobs drawn before the chips still show the old one. Ask for another frame
        // to redraw them; without this they'd wait for the mouse to move.
        if armed_source(ui) != armed.map(|a| a.source) {
            self.repaint.request_repaint();
        }
    }
}

/// What makes a knob the mod destination `dest`: how far the routes push it, as knob
/// positions 0..1, plus the slots mod mode edits. With a source `armed`, only its routes
/// count, and `live` is where it's pushing the knob right now (the live tick).
/// `to_position` turns an offset (in the destination's unit) into the knob position its
/// value would land on.
fn mod_target<'a>(
    armed: Option<Armed>,
    slots: &'a [ModSlotParams],
    routes: &Routes,
    dest: ModDest,
    to_position: impl Fn(f32) -> f32,
) -> MatrixTarget<'a, ModSlotParams> {
    let position = |offset| to_position(offset).clamp(0.0, 1.0);
    let span = mod_span(routes, dest, armed.map(|a| a.source))
        .map(|(lo, hi)| (position(lo), position(hi)));
    let live = armed
        .and_then(|a| mod_offset(routes, dest, a.source, a.value?))
        .map(position);
    MatrixTarget { dest: SlotDest::of(dest), armed: armed.map(|a| SlotSource::of(a.source)), span, live, slots }
}

/// The source armed for mod mode, and where it is right now (`None` while nothing is
/// playing). `Clone, Copy` lets it be passed to every knob without fuss.
#[derive(Clone, Copy)]
struct Armed {
    source: ModSource,
    value: Option<f32>,
}


/// The source armed for mod mode, or `None` when it's off.
fn armed_source(ui: &egui::Ui) -> Option<ModSource> {
    armed_slot::<SlotSource>(ui).and_then(SlotSource::source)
}

/// The mod mode chips: `LFO 1 LFO 2 ENV VEL RAND` (see `shared::widgets::mod_chips`).
const MOD_CHIPS: [(SlotSource, &str); 5] = [
    (SlotSource::Lfo, "LFO 1"),
    (SlotSource::Lfo2, "LFO 2"),
    (SlotSource::ModEnv, "ENV"),
    (SlotSource::Velocity, "VEL"),
    (SlotSource::Random, "RAND"),
];

/// The header's `A ──●── B  STORE B  SWAP`, laid out from the right so the slider gets
/// whatever room is left. Morph and SWAP grey out while B is empty.
fn morph_controls(ui: &mut egui::Ui, p: &SynthParams, setter: &ParamSetter) {
    let b = ab::stored_b(p);
    ui.add_enabled_ui(b.is_some(), |ui| {
        if action_button(ui, "SWAP", "Swap", "Swap the knobs and B") {
            ab::swap(p, setter);
        }
    });
    // Storing over a B can't be undone, so the readout says when there's one to lose.
    let hint = match b {
        None => "Copy the knobs to B",
        Some(b) if b == Patch::from_values(p) => "B matches the knobs",
        Some(_) => "Replace B",
    };
    if action_button(ui, "STORE B", "Store B", hint) {
        ab::store_b(p);
        // Morph and SWAP were drawn before this and may need to light up.
        ui.ctx().request_repaint();
    }
    ui.add_enabled_ui(b.is_some(), |ui| {
        let end = |ui: &mut egui::Ui, text: &str| {
            ui.label(egui::RichText::new(text).size(PANEL_TITLE_SIZE - 1.0).color(MUTED_TEXT)).rect.width()
        };
        let label_width = end(ui, "B");
        let width = ui.available_width() - label_width - 2.0 * ui.spacing().item_spacing.x;
        slider(ui, &p.ab_morph, setter, width);
        end(ui, "A");
    });
}

/// The readout box is a flat strip in the header, over the right side. The longest mod
/// mode text just fits: "VELOCITY > NOISE COLOR" with "Click again to remove".
const READOUT_WIDTH: f32 = RIGHT_WIDTH;
const READOUT_HEIGHT: f32 = 30.0;

/// What the oscillators are playing right now, in a wide "screen" under the readout. It
/// uses the same `osc::shape` function the sound comes from, so it shows the real shapes
/// and their real level (the square looks smaller because it's scaled to sound as loud as
/// the others). `wave` is `None` when nothing is playing. Chips along the top switch
/// each line on and off.
fn osc_display(
    ui: &mut egui::Ui,
    p: &SynthParams,
    wave: Option<ScreenWave>,
    lines: ScreenLines,
    sample_rate: f32,
    height: f32,
) {
    let size = egui::vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut painter = ui.painter_at(rect);
    // Faded in mod mode, like everything else that isn't a mod target.
    if in_mod_mode(ui) {
        painter.multiply_opacity(MOD_MODE_FADE);
    }

    screen_frame(&painter, rect, FAINT);

    // The chips across the top, inside the frame, and the view in the space below.
    let inner = rect.shrink(SCREEN_PADDING);
    let (chip_row, view) = inner.split_top_bottom_at_y(inner.top() + SCREEN_CHIP_ROW);
    screen_chips(ui, chip_row, p);
    if p.screen_view.load(Ordering::Relaxed) == SCREEN_VIEW_FREQ {
        freq_view(&painter, view, p, wave, lines.spectrum, sample_rate);
    } else {
        wave_view(ui, &painter, view, p, wave, lines);
    }
}

/// What the window remembers between frames for the screen's live lines.
#[derive(Clone, Copy)]
struct ScreenLines<'a> {
    phosphor: &'a Phosphor,
    trail: &'a Trail,
    spectrum: &'a Spectrum,
    depth: &'a Depth,
}

/// The WAVE view: two cycles of Osc 1 across, with each line the chips switch on.
fn wave_view(
    ui: &egui::Ui,
    painter: &egui::Painter,
    view: egui::Rect,
    p: &SynthParams,
    wave: Option<ScreenWave>,
    lines: ScreenLines,
) {
    let ScreenLines { phosphor, trail, depth, .. } = lines;
    let show = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
    let show_osc = show(&p.screen_mix);
    let show_out = show(&p.screen_out);
    let show_depth = show(&p.screen_depth);
    let now = ui.input(|i| i.time);

    // With DEPTH on, the live wave moves down to the front and the last moment of
    // waves stretches back behind it to the horizon.
    let waves = if show_depth { depth_rect(view, 0.0) } else { view };
    if show_depth {
        let horizon = view.top() + view.height() * DEPTH_HORIZON;
        painter.line_segment(
            [egui::pos2(view.left(), horizon), egui::pos2(view.right(), horizon)],
            egui::Stroke::new(1.0, GRID),
        );
        // Furthest back first, so nearer rows draw over them. Each one fades and thins
        // as it goes back (squared, so the far ones are just a hint).
        for (row, z) in depth.rows(now) {
            let rect = depth_rect(view, z);
            let w = row.wave;
            let near = 1.0 - z;
            let color = neon_color(w.morph).gamma_multiply(DEPTH_STRENGTH * near * near);
            let thickness = 0.75 + 0.75 * near;
            // OSC and OUT each trail when they're on, in their own colours.
            if show_osc {
                screen_line(painter, rect, |x| w.mix(x), color, thickness);
            }
            if let (true, Some(out)) = (show_out, &row.out) {
                let last = (out.len() - 1) as f32;
                let curve = |x: f32| out[(x * last).round() as usize].clamp(-1.0, 1.0);
                let out_color = OUT_COLOR.gamma_multiply(DEPTH_STRENGTH * near * near);
                neon_line(painter, rect, curve, out_color, thickness);
            }
        }
    }

    // A faint centre line at 0.
    painter.line_segment(
        [waves.left_center(), waves.right_center()],
        egui::Stroke::new(1.0, GRID),
    );

    // The trail first, so the main wave draws on top. Each ghost is just the mix, in
    // its own colour, and gets fainter as it ages (squared, so it fades quickly at
    // first, then lingers). DEPTH already shows the past, so it leaves the trail out.
    if show_osc && !show_depth {
        for (ghost, fade) in trail.ghosts(now) {
            let w = ghost.wave;
            let color = neon_color(w.morph).gamma_multiply(TRAIL_STRENGTH * fade * fade);
            screen_line(painter, waves, |x| w.mix(x), color, 1.0);
        }
    }

    // Nothing playing: leave just the centre line (and any trail still fading), so it
    // doesn't show a sound that isn't there.
    let Some(w) = wave else {
        return;
    };
    // In Osc 1's colour, drifting with its Shape.
    let color = neon_color(w.morph);
    // OSC: the two oscillators added up, before Crush and the filter, as a bold line.
    // Scaled by the level, so it swells on attack and shrinks away on release.
    if show_osc {
        screen_line(painter, waves, |x| w.mix(x), color, 2.0);
    }
    // Last and on top, the real output: what the voices actually played, after Crush,
    // the filter, unison and any other notes, lined up with Osc 1's cycles. Without any
    // of those it lands right on the OSC line. A thin soft white with a light glow, like
    // a real scope trace next to the drawn neon waves.
    if show_out {
        if let Some(out) = phosphor.line() {
            let last = (out.len() - 1) as f32;
            let curve = |x: f32| out[(x * last).round() as usize].clamp(-1.0, 1.0);
            neon_line_glow(painter, waves, curve, OUT_COLOR, 1.5, OUT_GLOW);
        }
    }
}

/// Where a DEPTH row `z` back (0 = front, 1 = horizon) is drawn in the WAVE view.
/// Further back is shorter and higher, shrinking quickly at first then more slowly, the
/// way things do going away from you. It also stretches out sideways as it goes, like
/// the wake behind a boat spreading out and flattening. The screen cuts off what spills
/// past its sides.
fn depth_rect(view: egui::Rect, z: f32) -> egui::Rect {
    // 1 at the front, 0 at the horizon, with perspective.
    let k = DEPTH_PERSPECTIVE;
    let near = (1.0 / (1.0 + k * z) - 1.0 / (1.0 + k)) / (1.0 - 1.0 / (1.0 + k));
    let scale = DEPTH_FAR_SCALE + (1.0 - DEPTH_FAR_SCALE) * near;
    let front_height = view.height() * DEPTH_FRONT;
    let front_y = view.bottom() - front_height / 2.0;
    let horizon_y = view.top() + view.height() * DEPTH_HORIZON;
    let center = egui::pos2(view.center().x, horizon_y + (front_y - horizon_y) * near);
    let width = view.width() * (1.0 + DEPTH_STRETCH * z);
    egui::Rect::from_center_size(center, egui::vec2(width, front_height * scale))
}

/// How much of the WAVE view's height the front wave takes with DEPTH on, at the bottom. 
const DEPTH_FRONT: f32 = 0.9;
/// Where the horizon is, down from the top of the WAVE view.
const DEPTH_HORIZON: f32 = 0.1;
/// How big a row is when it reaches the horizon, compared with the front one.
const DEPTH_FAR_SCALE: f32 = 0.2;
/// How much wider a row is by the time it reaches the horizon: 1.5 means 2.5 times as
/// wide as the front one, so its waves are 2.5 times as long.
const DEPTH_STRETCH: f32 = -0.1;
/// How strong the perspective is: higher bunches the far rows up closer together.
const DEPTH_PERSPECTIVE: f32 = 0.5;
/// How bright the nearest DEPTH row is, compared with the live wave.
const DEPTH_STRENGTH: f32 = 0.9;

/// The FREQ view: low notes on the left, high on the right (20 Hz to 20 kHz, each
/// octave the same width, the way pitch is heard), loudness up the side in decibels.
/// It shows the filter's curve: what it lets through at each frequency (both filters
/// together while Filter 2 is on). While a note plays the curve follows that note's
/// cutoffs and resonances, mod routes and all;
/// otherwise it shows the knobs. Behind it, the live spectrum of the real output.
fn freq_view(
    painter: &egui::Painter,
    rect: egui::Rect,
    p: &SynthParams,
    wave: Option<ScreenWave>,
    spectrum: &Spectrum,
    sample_rate: f32,
) {
    crate::freq_view::grid(painter, rect);

    // The spectrum, behind the curve: a soft filled hill in OUT's colour.
    if let Some(levels) = spectrum.levels().filter(|_| p.screen_spectrum.load(Ordering::Relaxed)) {
        let style = SpectrumStyle { color: OUT_COLOR, fill: SPECTRUM_FILL, edge: SPECTRUM_EDGE, glow: OUT_GLOW };
        crate::freq_view::spectrum(painter, rect, levels, style);
    }

    if p.screen_filter.load(Ordering::Relaxed) {
        // Both filters together while Filter 2 is on, and partway to B's while Morph is up.
        let patch = ab::blended(p);
        let (cutoff, resonance, cutoff2, resonance2) = match wave {
            Some(w) => (w.cutoff_hz, w.resonance, w.cutoff2_hz, w.resonance2),
            None => (patch.cutoff, patch.resonance, patch.cutoff2, patch.resonance2),
        };
        let filter1 = CurveSettings {
            kind: patch.filter_type,
            slope: patch.filter_slope,
            cutoff_hz: cutoff,
            resonance,
        };
        let filter2 = CurveSettings {
            kind: patch.filter2_type,
            slope: patch.filter2_slope,
            cutoff_hz: cutoff2,
            resonance: resonance2,
        };
        let (amount, parallel) = (patch.filter2_amount, patch.filter_parallel);
        let gain = |hz| crate::filter::blended_response(filter1, filter2, amount, parallel, hz, sample_rate);
        crate::freq_view::filter_curve(painter, rect, gain, accent());
    }
}

/// How bright the spectrum's fill and its top edge are, so the filter curve stands out.
const SPECTRUM_FILL: f32 = 0.15;
const SPECTRUM_EDGE: f32 = 0.6;

/// How many points the OUT line is made of. About one per screen point across.
const OUT_POINTS: usize = RIGHT_WIDTH as usize;
/// The OUT line's colour, also used for the FREQ view's spectrum. Set to the mod colour
/// for now; it used to be a soft, cool white: `from_rgb(0xE6, 0xEE, 0xF2)`.
const OUT_COLOR: egui::Color32 = MOD_COLOR;
/// How strong the OUT line's glow is, compared with the neon lines'.
const OUT_GLOW: f32 = 0.5;

/// Which view the screen shows (`SynthParams::screen_view`).
pub const SCREEN_VIEW_WAVE: u8 = 0;
pub const SCREEN_VIEW_FREQ: u8 = 1;

/// The chips along the top of the screen. In WAVE, `OSC  OUT` switch each line on and
/// off, and `DEPTH` the perspective trail. In FREQ, `FILTER  OUT` do the same for the filter's curve
/// and the output's spectrum.
/// They're window settings, not sound, so they're saved with the patch but aren't
/// parameters.
fn screen_chips(ui: &mut egui::Ui, row: egui::Rect, p: &SynthParams) {
    let mut chips = ui.new_child(egui::UiBuilder::new().max_rect(row));
    // Like the other buttons, they fade and stop taking clicks in mod mode.
    chips.add_enabled_ui(!in_mod_mode(ui), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
            accent_selection(ui);
            let view = p.screen_view.load(Ordering::Relaxed);
            if view == SCREEN_VIEW_FREQ {
                screen_chip(ui, "FILTER", &p.screen_filter, true);
                screen_chip(ui, "OUT", &p.screen_spectrum, true);
            } else {
                screen_chip(ui, "OSC", &p.screen_mix, true);
                screen_chip(ui, "OUT", &p.screen_out, true);
                screen_chip(ui, "DEPTH", &p.screen_depth, true);
            }
        });
    });
}

/// The `WAVE  FREQ` chips under the screen: which view it shows. The screen's own
/// setting, not a parameter. They look like the screen's other chips, with the current
/// one lit.
fn view_switch(ui: &mut egui::Ui, setting: &AtomicU8, choices: &[(u8, &str)]) {
    let current = setting.load(Ordering::Relaxed);
    ui.add_enabled_ui(!in_mod_mode(ui), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
            accent_selection(ui);
            for &(choice, label) in choices {
                let text = egui::RichText::new(label).size(SCREEN_CHIP_TEXT);
                let response = ui.add(egui::Button::selectable(current == choice, text));
                if current != choice {
                    chip_outline(ui, &response, None);
                }
                if response.clicked() {
                    setting.store(choice, Ordering::Relaxed);
                }
            }
        });
    });
}

/// Which tab the Filter panel shows (`SynthParams::filter_tab`).
pub const FILTER_TAB_1: u8 = 0;
pub const FILTER_TAB_2: u8 = 1;

/// Which LFO the Modulation panel shows (`SynthParams::lfo_tab`).
pub const LFO_TAB_1: u8 = 0;
pub const LFO_TAB_2: u8 = 1;

/// The Filter panel's `FILT 1  FILT 2` tabs, chip-sized like the LFO's (see
/// `shared::widgets::chip_tabs`). `marks` says which tabs have routes. FILT 2's label
/// dims while Filter 2 is off.
fn filter_tabs(ui: &mut egui::Ui, setting: &AtomicU8, marks: [bool; 2], filter2_on: bool) {
    crate::widgets::chip_tabs(
        ui,
        setting,
        &[
            Tab { value: FILTER_TAB_1, label: "FILT 1", name: "Filter 1", off: false, marked: marks[0] },
            Tab { value: FILTER_TAB_2, label: "FILT 2", name: "Filter 2", off: !filter2_on, marked: marks[1] },
        ],
    );
}

/// The LFO section's `LFO 1  LFO 2` tabs, chip-sized. `marks` says which LFOs are
/// routed.
fn lfo_tabs(ui: &mut egui::Ui, setting: &AtomicU8, marks: [bool; 2]) {
    crate::widgets::chip_tabs(
        ui,
        setting,
        &[
            Tab { value: LFO_TAB_1, label: "LFO 1", name: "LFO 1", off: false, marked: marks[0] },
            Tab { value: LFO_TAB_2, label: "LFO 2", name: "LFO 2", off: false, marked: marks[1] },
        ],
    );
}

fn screen_chip(ui: &mut egui::Ui, label: &str, flag: &AtomicBool, enabled: bool) {
    let on = flag.load(Ordering::Relaxed);
    let text = egui::RichText::new(label).size(SCREEN_CHIP_TEXT);
    let response = ui.add_enabled(enabled, egui::Button::selectable(on, text));
    if !on {
        chip_outline(ui, &response, None);
    }
    if response.clicked() {
        flag.store(!on, Ordering::Relaxed);
    }
}

/// How tall the strip of chips at the top of the screen is, and their text size.
const SCREEN_CHIP_ROW: f32 = 20.0;
const SCREEN_CHIP_TEXT: f32 = 10.0;

/// One line on the oscillator screen. `wave` takes how many cycles of Osc 1 from the
/// left edge and gives -1..1.
fn screen_line(
    painter: &egui::Painter,
    rect: egui::Rect,
    wave: impl Fn(f32) -> f32,
    color: egui::Color32,
    thickness: f32,
) {
    neon_line(painter, rect, |x| wave(x * SCREEN_CYCLES), color, thickness);
}

/// How bright the newest ghost in the trail is, compared with the main wave.
const TRAIL_STRENGTH: f32 = 0.5;

/// How many cycles the wide screen shows.
const SCREEN_CYCLES: f32 = 2.0;

/// Space between a screen's border and what's drawn inside it.
const SCREEN_PADDING: f32 = 8.0;

/// The LFO's mini wave draws its square with a tiny ramp on each edge, like the real one.
const KNOB_WAVE_EDGE: f32 = 0.001;

/// How far the screen's colour drifts round the wheel as Shape goes from sine to square.
/// Keep it small so it still reads as the accent. Negative drifts the other way.
const HUE_DRIFT: f32 = 0.04;
/// Saturation at sine and at square. Less saturated looks paler and icier.
const SATURATION: (f32, f32) = (0.6, 0.9);

/// The screen wave's colour: the accent at sine, drifting gently round the wheel (and
/// paler) as Shape goes to square.
pub fn neon_color(morph: f32) -> egui::Color32 {
    let t = morph.clamp(0.0, 1.0);
    let hue = ACCENT_HUE + HUE_DRIFT * t;
    let saturation = SATURATION.0 + (SATURATION.1 - SATURATION.0) * t;
    // Full brightness is what keeps it reading as neon.
    egui::ecolor::Hsva::new(hue, saturation, 1.0, 1.0).into()
}

/// Space around the window's edges, left and right.
const MARGIN_X: f32 = 16.0;

/// The columns' widths, and the space between them. The right side is two columns
/// (Unison and Crush, then Noise) under the Scope, which spans both. The Noise column
/// is one knob wide, plus the panel's padding.
const LEFT_COLUMN_WIDTH: f32 = 310.0;
const MIDDLE_COLUMN_WIDTH: f32 = 290.0;
const THIRD_COLUMN_WIDTH: f32 = 240.0;
const FOURTH_COLUMN_WIDTH: f32 = KNOB_SIZE + 2.0 * PANEL_PADDING_X;
const COLUMN_GAP: f32 = 16.0;
/// The right side, as wide as the Scope.
const RIGHT_WIDTH: f32 = THIRD_COLUMN_WIDTH + COLUMN_GAP + FOURTH_COLUMN_WIDTH;

/// How tall the Scope panel is down to the bottom of its screen, outline included. The
/// row of view chips under the screen adds to this.
const SCOPE_HEIGHT: f32 = 170.0 + PANEL_TITLE_SIZE / 2.0;
/// The gap between the Scope's outline and its screen, at the sides and bottom.
const SCOPE_BEZEL: f32 = 5.0;

/// One column: a fixed-width stack of panels, top to bottom.
fn column(ui: &mut egui::Ui, width: f32, contents: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.set_width(width);
        // Back to normal spacing inside (the row of columns widened it).
        ui.spacing_mut().item_spacing.x = 8.0;
        contents(ui);
    });
}

