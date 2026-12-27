//! A/B: blending the whole sound between two versions of a patch.
//!
//! A `Patch` is every setting that takes part, as plain numbers. A is read from the knobs.
//! In the code this feature is always called `ab`, because `morph` already means the Shape
//! knob (see `SynthParams::morph`).

use crate::filter::{FilterSlope, FilterType};
use crate::lfo::SyncDivision;
use crate::modulation::{Routes, SlotDest, SlotSource, MATRIX_SLOTS};
use crate::{LfoParams, SynthParams};

/// Every setting A/B blends, in the same units as its knob. Voice Mode, Bend Range and
/// Porta Legato aren't here: they always follow the knobs.
///
/// `Copy` means it's just numbers, with nothing allocated, so the audio thread can pass it
/// around freely.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub morph: f32,
    pub skew: f32,
    pub coarse: i32,
    pub fine: f32,

    /// How switched on Osc 2 is: 0 = off, 1 = on, in between while it fades. The other
    /// `_amount`s, Ring and PAR work the same way.
    pub osc2_amount: f32,
    pub osc2_morph: f32,
    pub osc2_skew: f32,
    pub osc2_coarse: i32,
    pub osc2_fine: f32,
    pub osc2_sync: bool,
    pub osc2_ring: f32,
    pub osc_mix: f32,

    pub noise: f32,
    pub noise_color: f32,

    pub unison_on: bool,
    pub unison_voices: i32,
    pub unison_detune: f32,
    pub unison_width: f32,

    pub lfos: [LfoPatch; 2],

    pub filter_type: FilterType,
    pub filter_slope: FilterSlope,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_drive: f32,

    pub filter2_amount: f32,
    pub filter_parallel: f32,
    pub filter2_type: FilterType,
    pub filter2_slope: FilterSlope,
    pub cutoff2: f32,
    pub resonance2: f32,
    pub filter2_drive: f32,

    pub crush_amount: f32,
    pub crush_bits: f32,
    pub crush_steps: f32,
    pub crush_mix: f32,

    /// The envelopes' times are in ms, like their knobs.
    pub mod_env_attack: f32,
    pub mod_env_decay: f32,
    pub mod_env_sustain: f32,
    pub mod_env_release: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,

    pub gain: f32,
    pub pan: f32,
    /// In ms.
    pub porta: f32,

    pub slots: [SlotPatch; MATRIX_SLOTS],
}

/// One LFO's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoPatch {
    pub rate: f32,
    pub shape: f32,
    pub retrigger: bool,
    pub sync: bool,
    pub division: SyncDivision,
    pub fade: f32,
}

/// One mod matrix slot. The amount is −1..=1, like its knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotPatch {
    pub source: SlotSource,
    pub dest: SlotDest,
    pub amount: f32,
}

/// A switch as an amount: 0 = off, 1 = on.
fn amount(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

impl Patch {
    /// The settings as the knobs stand, with no smoothing or fades. For playing, the sound
    /// engine reads them with `Johnwave::read_patch` instead.
    pub fn from_values(p: &SynthParams) -> Self {
        Self {
            morph: p.morph.value(),
            skew: p.skew.value(),
            coarse: p.coarse.value(),
            fine: p.fine.value(),
            osc2_amount: amount(p.osc2_on.value()),
            osc2_morph: p.osc2_morph.value(),
            osc2_skew: p.osc2_skew.value(),
            osc2_coarse: p.osc2_coarse.value(),
            osc2_fine: p.osc2_fine.value(),
            osc2_sync: p.osc2_sync.value(),
            osc2_ring: amount(p.osc2_ring.value()),
            osc_mix: p.osc_mix.value(),
            noise: p.noise.value(),
            noise_color: p.noise_color.value(),
            unison_on: p.unison_on.value(),
            unison_voices: p.unison_voices.value(),
            unison_detune: p.unison_detune.value(),
            unison_width: p.unison_width.value(),
            lfos: p.lfos().map(|lfo| LfoPatch::read(lfo, lfo.shape.value())),
            filter_type: p.filter_type.value(),
            filter_slope: p.filter_slope.value(),
            cutoff: p.cutoff.value(),
            resonance: p.resonance.value(),
            filter_drive: p.filter_drive.value(),
            filter2_amount: amount(p.filter2_on.value()),
            filter_parallel: amount(p.filter_parallel.value()),
            filter2_type: p.filter2_type.value(),
            filter2_slope: p.filter2_slope.value(),
            cutoff2: p.cutoff2.value(),
            resonance2: p.resonance2.value(),
            filter2_drive: p.filter2_drive.value(),
            crush_amount: amount(p.crush_on.value()),
            crush_bits: p.crush_bits.value(),
            crush_steps: p.crush_steps.value(),
            crush_mix: p.crush_mix.value(),
            mod_env_attack: p.mod_env_attack.value(),
            mod_env_decay: p.mod_env_decay.value(),
            mod_env_sustain: p.mod_env_sustain.value(),
            mod_env_release: p.mod_env_release.value(),
            attack: p.attack.value(),
            decay: p.decay.value(),
            sustain: p.sustain.value(),
            release: p.release.value(),
            gain: p.gain.value(),
            pan: p.pan.value(),
            porta: p.porta.value(),
            slots: std::array::from_fn(|i| {
                let slot = &p.mod_slots[i];
                SlotPatch { source: slot.source.value(), dest: slot.dest.value(), amount: slot.amount.value() }
            }),
        }
    }

    /// How many copies each voice plays. Unison off means one, the plain sound.
    pub fn unison_copies(&self) -> usize {
        if self.unison_on { self.unison_voices as usize } else { 1 }
    }

    /// The mod matrix slots, as routes.
    pub fn routes(&self) -> Routes {
        crate::matrix_routes(self.slots.iter().map(|s| (s.source, s.dest, s.amount)))
    }
}

impl LfoPatch {
    /// An LFO's settings. Only Shape is smoothed, so it's passed in: the caller picks the
    /// smoothed value or the knob's.
    pub fn read(p: &LfoParams, shape: f32) -> Self {
        Self {
            rate: p.rate.value(),
            shape,
            retrigger: p.retrigger.value(),
            sync: p.sync.value(),
            division: p.division.value(),
            fade: p.fade.value(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::synth;
    use nice_plug::prelude::*;

    /// A synth with every knob somewhere different, moved there the way a DAW would. With
    /// `jump` off, the smoothers are left on their way there from the default patch.
    fn scattered(jump: bool) -> crate::Johnwave {
        let mut synth = synth(&[], 48_000.0);
        for (i, (_, knob, _)) in synth.params.param_map().into_iter().enumerate() {
            // Steps of an irrational number land all over 0..1 without repeating.
            let position = (0.31 + i as f32 * 0.618_034).fract();
            // Safe because `synth` owns the parameters and is still here.
            unsafe {
                knob._internal_set_normalized_value(position);
                knob._internal_update_smoother(48_000.0, jump);
            }
        }
        if jump {
            synth.reset();
        }
        synth
    }

    #[test]
    fn both_ways_of_reading_a_patch_agree() {
        // Once nothing is moving, the engine's smoothed read gives the knobs' values. This
        // would catch a setting read from the wrong knob in one of the two.
        let mut synth = scattered(true);
        let values = Patch::from_values(&synth.params);
        assert_ne!(values, Patch::from_values(&SynthParams::default()));
        assert_eq!(synth.read_patch(), values);
    }

    #[test]
    fn every_smoother_advances_once_per_sample() {
        const SAMPLES: usize = 100;
        let mut synth = scattered(false);
        let twin = scattered(false);
        for _ in 0..SAMPLES {
            synth.read_params([1.0; 2]);
        }
        let mut moving = 0;
        for ((id, knob, _), (_, expected, _)) in synth.params.param_map().into_iter().zip(twin.params.param_map()) {
            let (ParamPtr::FloatParam(knob), ParamPtr::FloatParam(expected)) = (knob, expected) else {
                continue;
            };
            // Safe because both synths are still here.
            let (knob, expected) = unsafe { (&(*knob).smoothed, &(*expected).smoothed) };
            if expected.steps_left() <= 1 {
                continue; // a knob with no smoothing: it gets there in one step
            }
            (0..SAMPLES).for_each(|_| _ = expected.next());
            assert_eq!(knob.previous_value(), expected.previous_value(), "{id}");
            moving += 1;
        }
        // 16 mod amounts, and everything else that's smoothed.
        assert!(moving >= 36, "only {moving} were moving");
    }

    #[test]
    fn gain_and_pan_come_through() {
        let mut synth = scattered(true);
        let (_, output) = synth.read_params([1.0; 2]);
        assert_eq!((output.gain, output.pan), (synth.params.gain.value(), synth.params.pan.value()));
    }
}
