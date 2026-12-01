//! johncoder: a filter-bank vocoder, built on the same UI kit and DSP as the johnwave
//! synth (the `shared` crate).
//!
//! A vocoder takes two signals. The modulator (usually a voice) is split into bands and
//! each band's level is followed; those levels then shape the same bands of the carrier
//! (usually a synth), so the synth "speaks". johncoder makes no sound of its own: both
//! signals come from the DAW, one on the track's own input and one on the sidechain. The
//! Inputs switch says which is which.
//!
//! The vocoding itself is in `bank.rs`. Sibilance adds the modulator's own top end
//! (its "s", "t" and "f" sounds) straight to the output: those are noise, which a synth
//! carrier usually has too little of, so without it words can turn mushy.

use nice_plug::prelude::*;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, RepaintNotifier};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod bank;
mod editor;
use bank::{wants_flip, Bank, BankSettings, MAX_BANDS};
use editor::JohncoderEditor;
use shared::fade::SwitchFade;
use shared::filter::{Filter, FilterSlope, FilterType};

/// Where Sibilance's high-pass cuts: below this is vowels, above it the hiss of consonants.
const SIBILANCE_HZ: f32 = 5_000.0;

pub struct Johncoder {
    params: Arc<JohncoderParams>,
    sample_rate: f32,
    /// The Inputs switch as a crossfade: 1 = the main input is the carrier, 0 = the
    /// sidechain is. Flipping it crossfades the two signals instead of clicking.
    main_is_carrier: SwitchFade,
    /// The vocoder. Rebuilt in `activate()` for the host's sample rate.
    bank: Bank,
    /// How many bands the bank is running. Lags the Bands control while `duck` fades
    /// the vocoder out to change it.
    bands: usize,
    /// Whether the bank is flipping alternate bands (see `bank::wants_flip`). Follows
    /// Width, and like `bands` lags it while `duck` fades the vocoder out to change it.
    flip: bool,
    /// The vocoded sound's level while changing the band count or flipping: it fades
    /// out, the change is made, and it fades back in. Every band's centre moves when the
    /// count does, and half the bands turn upside down on a flip, so cutting straight
    /// over would click.
    duck: SwitchFade,
    /// Keeps only the modulator's top end, for Sibilance.
    sibilance_filter: Filter,
    /// Each band's level, for the window's meters.
    meters: Arc<Meters>,
    /// The window's size, and whether it's open. Shared with nice-plug-egui.
    editor_state: Arc<EguiEditorState>,
    /// Asks the window for another frame. The window also routes egui's own repaint
    /// requests through it (see `shared::repaint`).
    repaint: RepaintNotifier,
}

/// The bands' levels, passed from the audio side to the window. Atomics, so one side can
/// write while the other reads without either waiting.
pub struct Meters {
    levels: [AtomicF32; MAX_BANDS],
    /// How many of `levels` are in use.
    bands: AtomicUsize,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            // `from_fn` builds the array one element at a time, from the index.
            levels: std::array::from_fn(|_| AtomicF32::new(0.0)),
            bands: AtomicUsize::new(0),
        }
    }
}

impl Meters {
    fn store(&self, levels: &[f32]) {
        for (meter, &level) in self.levels.iter().zip(levels) {
            meter.store(level, Ordering::Relaxed);
        }
        self.bands.store(levels.len(), Ordering::Relaxed);
    }

    /// The bands' latest levels. Allocates, so only for the window.
    pub fn levels(&self) -> Vec<f32> {
        let bands = self.bands.load(Ordering::Relaxed).min(MAX_BANDS);
        self.levels[..bands].iter().map(|l| l.load(Ordering::Relaxed)).collect()
    }
}

/// How many bands the vocoder splits the sound into. Fewer sounds more robotic and
/// vintage; more makes the words clearer.
#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum Bands {
    #[id = "8"]
    #[name = "8"]
    B8,
    #[id = "12"]
    #[name = "12"]
    B12,
    #[id = "16"]
    #[name = "16"]
    B16,
    #[id = "24"]
    #[name = "24"]
    B24,
    #[id = "32"]
    #[name = "32"]
    B32,
}

impl Bands {
    pub fn count(self) -> usize {
        match self {
            Bands::B8 => 8,
            Bands::B12 => 12,
            Bands::B16 => 16,
            Bands::B24 => 24,
            Bands::B32 => 32,
        }
    }
}

/// Which input is the carrier. The other one is the modulator.
#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum Inputs {
    /// Put johncoder on the synth track and send the voice to the sidechain. The usual
    /// way for plugin vocoders.
    #[id = "main_carrier"]
    #[name = "Carrier on main, modulator on sidechain"]
    MainCarrier,
    /// Put johncoder on the voice track and send the synth to the sidechain, the way
    /// Ableton's own Vocoder works.
    #[id = "side_carrier"]
    #[name = "Modulator on main, carrier on sidechain"]
    SideCarrier,
}

#[derive(Params)]
pub struct JohncoderParams {
    /// Which input is the carrier and which the modulator.
    #[id = "inputs"]
    pub inputs: EnumParam<Inputs>,
    #[id = "bands"]
    pub bands: EnumParam<Bands>,
    /// The lowest band's centre, in Hz.
    #[id = "low"]
    pub low: FloatParam,
    /// The highest band's centre, in Hz.
    #[id = "high"]
    pub high: FloatParam,
    /// How wide the bands are compared with the gaps between them: 100% and they just
    /// meet, less is thinner and more resonant, more is smoother and blurrier.
    #[id = "width"]
    pub width: FloatParam,
    /// How fast a band opens when the modulator gets louder in it, in ms.
    #[id = "attack"]
    pub attack: FloatParam,
    /// How fast a band closes when the modulator gets quieter in it, in ms.
    #[id = "release"]
    pub release: FloatParam,
    /// Moves the carrier's bands up or down against the modulator's, in semitones: up
    /// makes the voice smaller, down makes it bigger. The notes stay the same.
    #[id = "formant"]
    pub formant: FloatParam,
    /// How much the high bands are turned up against the low ones, so the bands that
    /// carry words aren't buried under the low-mids.
    #[id = "clarity"]
    pub clarity: FloatParam,
    /// How much of the modulator's top end (above 5 kHz) is added straight to the
    /// output, to keep consonants crisp.
    #[id = "sibilance"]
    pub sibilance: FloatParam,
    /// How much of the vocoded sound you hear: 0% is only the dry carrier, 100% only the
    /// vocoder.
    #[id = "mix"]
    pub mix: FloatParam,
    /// Level after everything else.
    #[id = "output"]
    pub output: FloatParam,
}

impl Default for Johncoder {
    fn default() -> Self {
        Self {
            params: Arc::new(JohncoderParams::default()),
            sample_rate: DEFAULT_SAMPLE_RATE,
            main_is_carrier: SwitchFade::default(),
            bank: Bank::new(DEFAULT_SAMPLE_RATE),
            bands: Bands::B16.count(),
            flip: true,
            duck: SwitchFade::default(),
            sibilance_filter: Filter::default(),
            meters: Arc::new(Meters::default()),
            editor_state: editor::default_state(),
            repaint: RepaintNotifier::new(),
        }
    }
}

impl Default for JohncoderParams {
    fn default() -> Self {
        Self {
            inputs: EnumParam::new("Inputs", Inputs::MainCarrier),
            bands: EnumParam::new("Bands", Bands::B16),
            low: hz_param("Low", 100.0, 40.0, 1_000.0),
            high: hz_param("High", 8_000.0, 2_000.0, 16_000.0),
            // Skewed so 100% is at the knob's centre.
            width: FloatParam::new(
                "Width",
                1.0,
                FloatRange::Skewed { min: 0.25, max: 4.0, factor: 0.5f32.ln() / (0.75f32 / 3.75).ln() },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            attack: ms_param("Attack", 5.0, 0.5, 200.0),
            release: ms_param("Release", 60.0, 5.0, 2_000.0),
            formant: FloatParam::new("Formant", 0.0, FloatRange::Linear { min: -12.0, max: 12.0 })
                .with_smoother(SmoothingStyle::Linear(50.0))
                .with_unit(" st")
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            clarity: FloatParam::new("Clarity", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            sibilance: FloatParam::new("Sibilance", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            mix: FloatParam::new("Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            // Stored as a gain factor, shown in dB.
            output: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-24.0),
                    max: util::db_to_gain(24.0),
                    factor: FloatRange::gain_skew_factor(-24.0, 24.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        }
    }
}

/// A frequency knob, smoothed and spread evenly in pitch.
fn hz_param(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-1.5) })
        .with_smoother(SmoothingStyle::Logarithmic(50.0))
        .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A time knob in ms, with more of its turn given to the short times.
fn ms_param(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_smoother(SmoothingStyle::Logarithmic(50.0))
        .with_unit(" ms")
        .with_value_to_string(formatters::v2s_f32_rounded(1))
}

impl Plugin for Johncoder {
    const NAME: &'static str = "johncoder";
    const VENDOR: &'static str = "john";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // Stereo in and out like johnverb, plus one stereo sidechain input for the second
    // signal. `new_nonzero_u32` builds the channel count at compile time.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        aux_input_ports: &[new_nonzero_u32(2)],
        names: PortNames {
            aux_inputs: &["Sidechain"],
            ..PortNames::const_default()
        },
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::None;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type Editor = EguiEditor<JohncoderEditor>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        nice_plug_egui::create_egui_editor(
            self.editor_state.clone(),
            self.repaint.clone(),
            EguiNiceSettings::new().with_tile("johncoder"),
            JohncoderEditor::new(self.params.clone(), self.meters.clone(), self.repaint.clone()),
        )
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        self.bank = Bank::new(self.sample_rate);
        true
    }

    fn reset(&mut self) {
        self.main_is_carrier
            .reset(self.params.inputs.value() == Inputs::MainCarrier);
        self.bank.reset();
        self.bands = self.params.bands.value().count();
        // Start in the right mode for where Width sits, with nothing to fade through.
        self.flip = wants_flip(self.params.width.value(), true);
        self.duck.reset(true);
        self.sibilance_filter.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let p = &self.params;
        self.main_is_carrier
            .update(p.inputs.value() == Inputs::MainCarrier, self.sample_rate);
        let wanted_bands = p.bands.value().count();

        // The sidechain, if the host gave us one. `first()` gives `None` for an empty
        // list, and a missing sidechain (or a missing channel in it) reads as silence.
        let side = aux.inputs.first().map(|b| b.as_slice_immutable());

        for (i, mut frame) in buffer.iter_samples().enumerate() {
            let fade = self.main_is_carrier.next();
            let mix = p.mix.smoothed.next();
            let output = p.output.smoothed.next();

            // Bands changed, or Width crossed the flip point: fade the vocoder out, and
            // once it's silent, make the change and fade back in. A new count also starts
            // with empty filters.
            let width = p.width.smoothed.next();
            let wanted_flip = wants_flip(width, self.flip);
            self.duck
                .update(wanted_bands == self.bands && wanted_flip == self.flip, self.sample_rate);
            let duck = self.duck.next();
            if duck <= 0.0 {
                if wanted_bands != self.bands {
                    self.bands = wanted_bands;
                    self.bank.reset();
                }
                self.flip = wanted_flip;
            }

            let settings = BankSettings {
                bands: self.bands,
                low_hz: p.low.smoothed.next(),
                high_hz: p.high.smoothed.next(),
                width,
                attack_ms: p.attack.smoothed.next(),
                release_ms: p.release.smoothed.next(),
                formant_st: p.formant.smoothed.next(),
                flip: self.flip,
                clarity: p.clarity.smoothed.next(),
            };

            // Both inputs, left and right. A missing channel reads as silence.
            let mut main = [0.0; 2];
            let mut sidechain = [0.0; 2];
            for ch in 0..2 {
                main[ch] = frame.get_mut(ch).map_or(0.0, |s| *s);
                sidechain[ch] = side
                    .and_then(|s| s.get(ch))
                    .and_then(|c| c.get(i))
                    .copied()
                    .unwrap_or(0.0);
            }
            // `fade` is 1 when the main input is the carrier, so the modulator is then the
            // sidechain. Both crossfade together when Inputs flips, so neither jumps. The
            // modulator is summed to mono: only its band levels are used.
            let pick = |a: f32, b: f32| a * fade + b * (1.0 - fade);
            let carrier = [pick(main[0], sidechain[0]), pick(main[1], sidechain[1])];
            let modulator = pick(sidechain[0] + sidechain[1], main[0] + main[1]) * 0.5;

            let vocoded = self.bank.process(modulator, carrier, settings);
            // Sibilance doesn't depend on the bands, so it isn't ducked with them. Run
            // the filter even at 0% so it's already settled when the knob comes up.
            let hiss = self.sibilance_filter.process(
                modulator,
                FilterType::HighPass,
                FilterSlope::Db24,
                SIBILANCE_HZ,
                0.0,
                0.0,
                self.sample_rate,
            ) * p.sibilance.smoothed.next();
            let wet = vocoded.map(|v| v * duck + hiss);
            for ch in 0..2 {
                if let Some(s) = frame.get_mut(ch) {
                    *s = (carrier[ch] * (1.0 - mix) + wet[ch] * mix) * output;
                }
            }
        }
        // The meters move all the time, so while the window is open, hand it the latest
        // levels and ask for a redraw every block.
        if self.editor_state.is_open() {
            self.meters.store(self.bank.levels());
            self.repaint.request_repaint();
        }
        // Once the inputs go quiet, the bands keep closing for about the release time.
        // Five times it is where they're practically silent.
        let tail_s = 5.0 * p.release.value() / 1000.0;
        ProcessStatus::Tail((tail_s * self.sample_rate) as u32)
    }
}

/// The sample rate to start at, before the host says what it really is.
const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

impl ClapPlugin for Johncoder {
    const CLAP_ID: &'static str = "dev.john.johncoder";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("A filter-bank vocoder");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::AudioEffect, ClapFeature::Filter, ClapFeature::Stereo];
}

impl Vst3Plugin for Johncoder {
    const VST3_CLASS_ID: [u8; 16] = *b"JohncoderVocodr1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Filter];
}

nice_export_clap!(Johncoder);
nice_export_vst3!(Johncoder);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_100_percent_is_at_the_knobs_centre() {
        let params = JohncoderParams::default();
        let centre = params.width.preview_normalized(1.0);
        assert!((centre - 0.5).abs() < 1e-3, "100% is at {centre}");
    }
}
