//! johnverb: a stereo reverb effect, built on the same UI kit and DSP as the johnwave
//! synth (the `shared` crate).
//!
//! Stereo in, stereo out, no MIDI. The reverb itself is a Dattorro plate (`plate.rs`),
//! built from `shared::delay`. Five knobs: Pre-delay, Size, Decay, Damping and Mix.

use nice_plug::prelude::*;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, RepaintNotifier};
use std::num::NonZeroU32;
use std::sync::Arc;

mod editor;
mod plate;
use editor::JohnverbEditor;
use plate::{Plate, PlateSettings, MAX_PREDELAY_MS, MAX_SIZE, MIN_SIZE};

pub struct Johnverb {
    params: Arc<JohnverbParams>,
    /// The reverb. Rebuilt in `activate()` for the host's sample rate, since its delay
    /// lines are sized in samples.
    plate: Plate,
    sample_rate: f32,
    /// The window's size, and whether it's open. Shared with nice-plug-egui.
    editor_state: Arc<EguiEditorState>,
    /// Lets the audio side ask the window to redraw. Unused so far, but `create_egui_editor`
    /// wants one.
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
}

impl Default for Johnverb {
    fn default() -> Self {
        Self {
            params: Arc::new(JohnverbParams::default()),
            // Replaced in `activate()` once the real sample rate is known.
            plate: Plate::new(DEFAULT_SAMPLE_RATE),
            sample_rate: DEFAULT_SAMPLE_RATE,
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
            JohnverbEditor::new(self.params.clone()),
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
        self.plate = Plate::new(self.sample_rate);
        true
    }

    /// Playback restarted: empty the tail so the old one doesn't play on.
    fn reset(&mut self) {
        self.plate.clear();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let p = &self.params;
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
            // `get_mut` gives `None` for a channel that isn't there, so a missing one
            // reads as silence and isn't written.
            let dry_l = channel_samples.get_mut(0).map_or(0.0, |s| *s);
            let dry_r = channel_samples.get_mut(1).map_or(0.0, |s| *s);
            let (wet_l, wet_r) = self.plate.process(dry_l, dry_r, settings);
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
