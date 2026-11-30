//! johnverb: a stereo reverb effect, built on the same UI kit and DSP as the johnwave
//! synth (the `shared` crate).
//!
//! Stereo in, stereo out, no MIDI. The reverb itself is a Dattorro plate (`plate.rs`),
//! built from `shared::delay`. Five knobs: Pre-delay, Size, Decay, Damping and Mix. Two
//! filters on the reverb only (`filters.rs`) sit before or after the plate.

use nice_plug::prelude::*;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, RepaintNotifier};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

mod editor;
mod filters;
mod plate;
use editor::JohnverbEditor;
use filters::{FilterChain, FilterPlace, FilterSettings};
use plate::{Plate, PlateSettings, MAX_PREDELAY_MS, MAX_SIZE, MIN_SIZE};
use shared::fade::SwitchFade;
use shared::filter::{FilterSlope, FilterType};

pub struct Johnverb {
    params: Arc<JohnverbParams>,
    /// The reverb. Rebuilt in `activate()` for the host's sample rate, since its delay
    /// lines are sized in samples.
    plate: Plate,
    sample_rate: f32,
    /// The sample rate again, for the window: the FREQ curve depends on it. An atomic, so
    /// the audio side can set it while the window reads it.
    shared_sample_rate: Arc<AtomicF32>,
    /// The two filters, used before or after the plate.
    filters: FilterChain,
    /// The filters' ON switches, as fades.
    filter1_fade: SwitchFade,
    filter2_fade: SwitchFade,
    /// Where the filters were last block, to notice Pre/Post flipping.
    place: FilterPlace,
    /// The window's size, and whether it's open. Shared with nice-plug-egui.
    editor_state: Arc<EguiEditorState>,
    /// Asks the window for another frame. The window also routes egui's own repaint
    /// requests through it (see `shared::repaint`).
    repaint: RepaintNotifier,
}

#[derive(Params)]
pub struct JohnverbParams {
    /// How long before the reverb starts, in ms. A little pre-delay keeps the dry sound
    /// clear of the reverb's wash.
    #[id = "predelay"]
    pub predelay: FloatParam,
    /// How big the plate is: every delay inside it stretched together. Bigger is roomier
    /// and sparser, smaller is tighter and denser. 100% is Dattorro's plate.
    #[id = "size"]
    pub size: FloatParam,
    /// How long the tail takes to fall by 60 dB, in seconds, at any Size.
    #[id = "decay"]
    pub decay: FloatParam,
    /// The cutoff of the lowpass inside the tank, in Hz: lower makes the tail darker, as
    /// highs die away faster than lows in a real room.
    #[id = "damping"]
    pub damping: FloatParam,
    /// How much of the reverb you hear: 0% is only the dry signal, 100% only the wet.
    #[id = "mix"]
    pub mix: FloatParam,

    /// Where the filters sit: before the plate or after it.
    #[id = "filter_place"]
    pub filter_place: EnumParam<FilterPlace>,
    /// The two filters, Filter 1 into Filter 2. Off by default.
    #[nested(id_prefix = "f1", group = "Filter 1")]
    pub filter1: FilterParams,
    #[nested(id_prefix = "f2", group = "Filter 2")]
    pub filter2: FilterParams,

    // Window state, saved with the project but not a parameter: not automatable or undoable.
    /// Which filter the Filters panel shows: `editor::FILTER_TAB_1` or `FILTER_TAB_2`.
    #[persist = "filter_tab"]
    pub filter_tab: Arc<AtomicU8>,
}

/// One filter's controls, like the synth's.
#[derive(Params)]
pub struct FilterParams {
    #[id = "on"]
    pub on: BoolParam,
    /// Low-pass, high-pass, band-pass or notch.
    #[id = "type"]
    pub kind: EnumParam<FilterType>,
    /// 12 dB/octave (one stage) or 24 dB/octave (two, steeper).
    #[id = "slope"]
    pub slope: EnumParam<FilterSlope>,
    /// Cutoff in Hz.
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    /// Peak at the cutoff: 0 = none, 1 = strong ringing.
    #[id = "res"]
    pub resonance: FloatParam,
    /// How hard the sound is pushed into the filter: 0 = clean, 1 = thick and gritty.
    #[id = "drive"]
    pub drive: FloatParam,
}

impl FilterParams {
    /// Filter `number`'s controls (names like "F1 Cutoff", so the DAW can tell the two
    /// apart), starting as `kind` at `cutoff_hz` for when it's switched on. The ranges
    /// match the synth's filter, so the knobs feel the same in both.
    fn new(number: usize, kind: FilterType, cutoff_hz: f32) -> Self {
        let name = |what: &str| format!("F{number} {what}");
        Self {
            on: BoolParam::new(name("On"), false),
            kind: EnumParam::new(name("Type"), kind),
            slope: EnumParam::new(name("Slope"), FilterSlope::Db12),
            cutoff: FloatParam::new(
                name("Cutoff"),
                cutoff_hz,
                FloatRange::Skewed { min: 20.0, max: 20_000.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance: FloatParam::new(name("Resonance"), 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            drive: FloatParam::new(name("Drive"), 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
        }
    }

    /// This sample's settings, `amount` being how far it's switched on.
    fn next(&self, amount: f32) -> FilterSettings {
        FilterSettings {
            amount,
            kind: self.kind.value(),
            slope: self.slope.value(),
            cutoff_hz: self.cutoff.smoothed.next(),
            resonance: self.resonance.smoothed.next(),
            drive: self.drive.smoothed.next(),
        }
    }
}

impl Default for Johnverb {
    fn default() -> Self {
        Self {
            params: Arc::new(JohnverbParams::default()),
            // Replaced in `activate()` once the real sample rate is known.
            plate: Plate::new(DEFAULT_SAMPLE_RATE),
            sample_rate: DEFAULT_SAMPLE_RATE,
            shared_sample_rate: Arc::new(AtomicF32::new(DEFAULT_SAMPLE_RATE)),
            filters: FilterChain::default(),
            filter1_fade: SwitchFade::default(),
            filter2_fade: SwitchFade::default(),
            place: FilterPlace::Post,
            editor_state: editor::default_state(),
            repaint: RepaintNotifier::new(),
        }
    }
}

impl Default for JohnverbParams {
    fn default() -> Self {
        Self {
            predelay: FloatParam::new(
                "Pre-delay",
                10.0,
                FloatRange::Skewed { min: 0.0, max: MAX_PREDELAY_MS, factor: FloatRange::skew_factor(-1.0) },
            )
            .with_smoother(SmoothingStyle::Linear(50.0))
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            // Skewed so 100% sits at the knob's centre, with the small sizes spread over
            // the left half and the big ones over the right (see `size_skew`). A slow
            // smoother: changing Size stretches the delays, which bends the tail's pitch,
            // so it glides.
            size: FloatParam::new(
                "Size",
                1.0,
                FloatRange::Skewed { min: MIN_SIZE, max: MAX_SIZE, factor: size_skew() },
            )
                .with_smoother(SmoothingStyle::Linear(1000.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            decay: FloatParam::new(
                "Decay",
                2.5,
                FloatRange::Skewed { min: 0.2, max: 20.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(50.0))
            .with_unit(" s")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            damping: FloatParam::new(
                "Damping",
                8_000.0,
                FloatRange::Skewed { min: 500.0, max: 20_000.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(50.0))
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            mix: FloatParam::new("Mix", 0.3, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            // After the plate by default: cutoff sweeps act at once on the tail.
            filter_place: EnumParam::new("Filter Place", FilterPlace::Post),
            // The usual reverb starting point once they're switched on: a low cut to keep
            // the tail from going muddy, and a high cut to keep it from fizzing.
            filter1: FilterParams::new(1, FilterType::HighPass, 150.0),
            filter2: FilterParams::new(2, FilterType::LowPass, 8_000.0),
            filter_tab: Arc::new(AtomicU8::new(editor::FILTER_TAB_1)),
        }
    }
}

impl Plugin for Johnverb {
    const NAME: &'static str = "johnverb";
    const VENDOR: &'static str = "john";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // An effect: stereo in, stereo out. (The synth has no input, only output.)
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::None;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type Editor = EguiEditor<JohnverbEditor>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        nice_plug_egui::create_egui_editor(
            self.editor_state.clone(),
            self.repaint.clone(),
            EguiNiceSettings::new().with_tile("johnverb"),
            JohnverbEditor::new(
                self.params.clone(),
                self.shared_sample_rate.clone(),
                self.repaint.clone(),
            ),
        )
    }

    /// Called before playback with the host's sample rate: the place to allocate, since
    /// the audio thread mustn't.
    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        self.shared_sample_rate.store(self.sample_rate, Ordering::Relaxed);
        self.plate = Plate::new(self.sample_rate);
        true
    }

    /// Playback restarted: empty the tail so the old one doesn't play on.
    fn reset(&mut self) {
        self.plate.clear();
        self.filters.reset();
        // Start at the switches' positions, with no fade.
        self.filter1_fade.reset(self.params.filter1.on.value());
        self.filter2_fade.reset(self.params.filter2.on.value());
        self.place = self.params.filter_place.value();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let p = &self.params;
        self.filter1_fade.update(p.filter1.on.value(), self.sample_rate);
        self.filter2_fade.update(p.filter2.on.value(), self.sample_rate);
        // Pre/Post flipped: the filters' memory belongs to the signal they were on.
        let place = p.filter_place.value();
        if place != self.place {
            self.filters.reset();
            self.place = place;
        }
        let sample_rate = self.sample_rate;

        // An effect works in place: each sample in the buffer arrives as the input and is
        // overwritten with the output. The layout is always stereo, so two channels.
        for mut channel_samples in buffer.iter_samples() {
            let settings = PlateSettings {
                predelay_ms: p.predelay.smoothed.next(),
                decay_s: p.decay.smoothed.next(),
                damping_hz: p.damping.smoothed.next(),
                size: p.size.smoothed.next(),
            };
            let mix = p.mix.smoothed.next();
            let f1 = p.filter1.next(self.filter1_fade.next());
            let f2 = p.filter2.next(self.filter2_fade.next());
            // `get_mut` gives `None` for a channel that isn't there, so a missing one
            // reads as silence and isn't written.
            let dry_l = channel_samples.get_mut(0).map_or(0.0, |s| *s);
            let dry_r = channel_samples.get_mut(1).map_or(0.0, |s| *s);
            let (wet_l, wet_r) = match place {
                // The plate takes a mono input anyway, so Pre filters that once.
                FilterPlace::Pre => {
                    let mono = (dry_l + dry_r) * 0.5;
                    let mono = self.filters.process(0, mono, f1, f2, sample_rate);
                    self.plate.process(mono, mono, settings)
                }
                FilterPlace::Post => {
                    let (l, r) = self.plate.process(dry_l, dry_r, settings);
                    (
                        self.filters.process(0, l, f1, f2, sample_rate),
                        self.filters.process(1, r, f1, f2, sample_rate),
                    )
                }
            };
            if let Some(s) = channel_samples.get_mut(0) {
                *s = dry_l * (1.0 - mix) + wet_l * mix;
            }
            if let Some(s) = channel_samples.get_mut(1) {
                *s = dry_r * (1.0 - mix) + wet_r * mix;
            }
        }
        // Tell the host the reverb keeps sounding after the input stops: the pre-delay
        // plus the decay time, so it doesn't cut the tail off (or put the plugin to sleep)
        // as soon as the audio goes quiet.
        let tail_s = p.predelay.value() / 1000.0 + p.decay.value();
        ProcessStatus::Tail((tail_s * self.sample_rate) as u32)
    }
}

/// The skew that puts Size 100% at the knob's centre, whatever `MIN_SIZE` and `MAX_SIZE`
/// are. A skewed range turns a knob position `n` (0..1) into
/// `min + n^(1/factor) · (max - min)`, so for 100% to land on `n = 0.5`,
/// `factor = ln(0.5) / ln((1 - min) / (max - min))`.
fn size_skew() -> f32 {
    let at_centre = (1.0 - MIN_SIZE) / (MAX_SIZE - MIN_SIZE);
    0.5f32.ln() / at_centre.ln()
}

/// The sample rate the plate starts at, before the host says what it really is.
const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

impl ClapPlugin for Johnverb {
    const CLAP_ID: &'static str = "dev.john.johnverb";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("A stereo plate reverb");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::AudioEffect, ClapFeature::Reverb, ClapFeature::Stereo];
}

impl Vst3Plugin for Johnverb {
    const VST3_CLASS_ID: [u8; 16] = *b"JohnverbEffect01";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Reverb];
}

nice_export_clap!(Johnverb);
nice_export_vst3!(Johnverb);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_100_percent_is_at_the_knobs_centre() {
        let params = JohnverbParams::default();
        let centre = params.size.preview_normalized(1.0);
        assert!((centre - 0.5).abs() < 1e-3, "100% is at {centre}");
    }
}
