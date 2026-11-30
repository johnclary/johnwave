//! johncoder: a filter-bank vocoder, built on the same UI kit and DSP as the johnwave
//! synth (the `shared` crate).
//!
//! A vocoder takes two signals. The modulator (usually a voice) is split into bands and
//! each band's level is followed; those levels then shape the same bands of the carrier
//! (usually a synth), so the synth "speaks". johncoder makes no sound of its own: both
//! signals come from the DAW, one on the track's own input and one on the sidechain. The
//! Inputs switch says which is which.
//!
//! Step 1 (this version): the plumbing only. The carrier passes straight through, so you
//! can check the sidechain routing in the DAW before any vocoding happens.

use nice_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::Arc;

use shared::fade::SwitchFade;

pub struct Johncoder {
    params: Arc<JohncoderParams>,
    sample_rate: f32,
    /// The Inputs switch as a crossfade: 1 = the main input is the carrier, 0 = the
    /// sidechain is. Flipping it crossfades the two signals instead of clicking.
    main_is_carrier: SwitchFade,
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
        }
    }
}

impl Default for JohncoderParams {
    fn default() -> Self {
        Self {
            inputs: EnumParam::new("Inputs", Inputs::MainCarrier),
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

    // No window yet: the DAW shows its own plain controls for the parameters.
    type Editor = ();
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        true
    }

    fn reset(&mut self) {
        self.main_is_carrier
            .reset(self.params.inputs.value() == Inputs::MainCarrier);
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

        // The sidechain, if the host gave us one. `first()` gives `None` for an empty
        // list, and a missing sidechain (or a missing channel in it) reads as silence.
        let side = aux.inputs.first().map(|b| b.as_slice_immutable());

        for (i, mut frame) in buffer.iter_samples().enumerate() {
            let fade = self.main_is_carrier.next();
            let mix = p.mix.smoothed.next();
            let output = p.output.smoothed.next();
            for ch in 0..2 {
                let side_s = side
                    .and_then(|s| s.get(ch))
                    .and_then(|c| c.get(i))
                    .copied()
                    .unwrap_or(0.0);
                if let Some(main_s) = frame.get_mut(ch) {
                    let carrier = *main_s * fade + side_s * (1.0 - fade);
                    // No vocoder yet, so the "wet" signal is the carrier itself. Mix and
                    // Output are wired up now so their behaviour is settled early.
                    let wet = carrier;
                    *main_s = (carrier * (1.0 - mix) + wet * mix) * output;
                }
            }
        }
        ProcessStatus::Normal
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
