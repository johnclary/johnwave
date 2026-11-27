//! johnverb: a stereo reverb effect, built on the same UI kit and DSP as the johnwave
//! synth (the `shared` crate).
//!
//! For now it's only the skeleton: stereo in, stereo out, no MIDI, and a Mix knob. There
//! is no reverb yet, so the "wet" signal is just the dry one and the sound passes through
//! unchanged. The Dattorro plate comes next and slots in where `wet` is worked out.

use nice_plug::prelude::*;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, RepaintNotifier};
use std::num::NonZeroU32;
use std::sync::Arc;

mod editor;
use editor::JohnverbEditor;

pub struct Johnverb {
    params: Arc<JohnverbParams>,
    /// The window's size, and whether it's open. Shared with nice-plug-egui.
    editor_state: Arc<EguiEditorState>,
    /// Lets the audio side ask the window to redraw. Unused so far, but `create_egui_editor`
    /// wants one.
    repaint: RepaintNotifier,
}

#[derive(Params)]
pub struct JohnverbParams {
    /// How much of the reverb you hear: 0% is only the dry signal, 100% only the wet.
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for Johnverb {
    fn default() -> Self {
        Self {
            params: Arc::new(JohnverbParams::default()),
            editor_state: editor::default_state(),
            repaint: RepaintNotifier::new(),
        }
    }
}

impl Default for JohnverbParams {
    fn default() -> Self {
        Self {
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

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // An effect works in place: each sample in the buffer arrives as the input and is
        // overwritten with the output.
        for channel_samples in buffer.iter_samples() {
            let mix = self.params.mix.smoothed.next();
            for sample in channel_samples {
                let dry = *sample;
                // No reverb yet: the wet signal is the dry one.
                let wet = dry;
                *sample = dry * (1.0 - mix) + wet * mix;
            }
        }
        ProcessStatus::Normal
    }
}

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
