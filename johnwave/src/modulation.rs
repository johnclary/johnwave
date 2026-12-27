//! Modulation routing: which source moves which destination, and by how much.
//!
//! A *source* is something that changes over time on its own (the two LFOs, the Mod
//! Env, the note's velocity, LFO 1's random sample & hold). A *destination* is a sound setting it can move (Morph,
//! Cutoff, ...). A *route* connects one source to one destination with an amount.
//!
//! Each voice works out its source values every sample, runs them through the routes,
//! and gets back one offset per destination (`ModOffsets`). The voice then adds those
//! offsets to the knob values. The routes come from the mod matrix: a few slots, each
//! picking a source, a destination and an amount (`ModSlotParams`). Any new source or
//! destination works with every existing one.
//!
//! Every destination has its own unit, which is what a route's amount means:
//! - Morph, Osc 2 Morph: morph units (1.0 = the whole sine → square range)
//! - Skew, Osc 2 Skew: skew units (0.1 = 10% of the cycle, 0.9 = the whole 5–95% range)
//! - Osc Mix: mix units (1.0 = the whole osc 1 → osc 2 range)
//! - Cutoff: octaves (+1 doubles the cutoff, −1 halves it)
//! - Resonance: resonance units (1.0 = the whole 0–100% range)
//! - Drive (filter drive): drive units (1.0 = the whole 0–100% range)
//! - Cutoff 2, Res 2, Drive 2 (Filter 2): the same units as Filter 1's
//! - Pitch (both oscillators), Osc 2 Pitch (osc 2 only): semitones
//! - Fine (both oscillators), Fine 2 (osc 2 only): cents
//! - Amp Attack, Amp Decay, Amp Release: octaves (+1 doubles the time, −1 halves it)
//! - Amp Sustain: level units (1.0 = the whole 0–100% range)
//! - Porta (glide time): octaves (+1 doubles the time, −1 halves it)
//! - Detune (unison spread): cents
//! - Bits (crusher bit depth): bits
//! - Steps (crusher stairs per cycle): octaves (+1 doubles the steps, −1 halves them)
//! - Mix (crusher blend): mix units (1.0 = the whole 0–100% range)
//! - Noise (noise level): level units (1.0 = the whole 0–100% range)
//! - Color (noise tilt): color units (2.0 = the whole dark → bright range)
//!
//! As with every knob, a positive amount turns it clockwise. For Bits and Steps that
//! means cleaner, so a negative amount is what adds crush.
//!
//! The parts every plugin shares (the route list, the mod arc's maths, passing values to
//! the window) are in `shared::modulation`. This file is the synth's own lists.

use nice_plug::prelude::*;
use shared::modulation::{Dest, LiveValues, MatrixSlot, SlotChoice, SlotDestChoice, Source};
use std::sync::Arc;

pub use shared::modulation::{enum_id, mod_offset, mod_span};

/// Things that can modulate. Values are −1..=1 (bipolar) or 0..=1 (unipolar).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ModSource {
    /// −1..=1, LFO 1's wave.
    Lfo,
    /// −1..=1, LFO 2's wave.
    Lfo2,
    /// 0..=1
    ModEnv,
    /// 0..=1, how hard the key was hit.
    Velocity,
    /// −1..=1, LFO 1's sample & hold output: a new random level each LFO 1 cycle.
    Random,
}

impl ModSource {
    /// Every source, in the order the window lists them.
    pub const ALL: [ModSource; 5] =
        [ModSource::Lfo, ModSource::Lfo2, ModSource::ModEnv, ModSource::Velocity, ModSource::Random];
}

impl Source for ModSource {
    fn range(self) -> (f32, f32) {
        match self {
            ModSource::Lfo | ModSource::Lfo2 | ModSource::Random => (-1.0, 1.0),
            ModSource::ModEnv | ModSource::Velocity => (0.0, 1.0),
        }
    }
}

/// Settings that can be modulated.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ModDest {
    Morph,
    Osc2Morph,
    Skew,
    Osc2Skew,
    Osc2Pitch,
    OscMix,
    UnisonDetune,
    Cutoff,
    Resonance,
    Drive,
    Cutoff2,
    Resonance2,
    Drive2,
    Pitch,
    Fine,
    Osc2Fine,
    AmpAttack,
    AmpDecay,
    AmpSustain,
    AmpRelease,
    Porta,
    CrushBits,
    CrushSteps,
    CrushMix,
    Noise,
    NoiseColor,
}

/// A part of the synth with its own on/off switch.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Section {
    Osc2,
    Unison,
    Filter2,
    Crush,
}

impl ModDest {
    /// The section this setting belongs to, or `None` if it's always in use.
    pub fn section(self) -> Option<Section> {
        match self {
            ModDest::Osc2Morph
            | ModDest::Osc2Skew
            | ModDest::Osc2Pitch
            | ModDest::Osc2Fine
            | ModDest::OscMix => Some(Section::Osc2),
            ModDest::UnisonDetune => Some(Section::Unison),
            ModDest::Cutoff2 | ModDest::Resonance2 | ModDest::Drive2 => Some(Section::Filter2),
            ModDest::CrushBits | ModDest::CrushSteps | ModDest::CrushMix => Some(Section::Crush),
            ModDest::Morph
            | ModDest::Skew
            | ModDest::Cutoff
            | ModDest::Resonance
            | ModDest::Drive
            | ModDest::Pitch
            | ModDest::Fine
            | ModDest::AmpAttack
            | ModDest::AmpDecay
            | ModDest::AmpSustain
            | ModDest::AmpRelease
            | ModDest::Porta
            | ModDest::Noise
            | ModDest::NoiseColor => None,
        }
    }
}

impl Dest for ModDest {
    fn max_amount(self) -> f32 {
        match self {
            ModDest::Morph => 1.0,
            ModDest::Osc2Morph => 1.0,
            // The whole knob range.
            ModDest::Skew | ModDest::Osc2Skew => crate::osc::MAX_SKEW - crate::osc::MIN_SKEW,
            // The same reach as the Osc 2 Coarse knob.
            ModDest::Osc2Pitch => 36.0,
            ModDest::OscMix => 1.0,
            ModDest::UnisonDetune => crate::unison::MAX_DETUNE_CT,
            ModDest::Cutoff => 6.0,
            ModDest::Resonance => 1.0,
            ModDest::Drive => 1.0,
            ModDest::Cutoff2 => 6.0,
            ModDest::Resonance2 => 1.0,
            ModDest::Drive2 => 1.0,
            ModDest::Pitch => 24.0,
            // The Fine knob's reach in each direction.
            ModDest::Fine | ModDest::Osc2Fine => 100.0,
            // 6 doublings: 5 ms can stretch to about a third of a second.
            ModDest::AmpAttack | ModDest::AmpDecay | ModDest::AmpRelease | ModDest::Porta => 6.0,
            ModDest::AmpSustain => 1.0,
            ModDest::CrushBits => crate::crush::MAX_BITS - crate::crush::MIN_BITS,
            // From the top (256) to the bottom (2) is 7 halvings.
            ModDest::CrushSteps => (crate::crush::MAX_STEPS / crate::crush::MIN_STEPS).log2(),
            ModDest::CrushMix => 1.0,
            ModDest::Noise => 1.0,
            // From fully dark to fully bright.
            ModDest::NoiseColor => 2.0,
        }
    }

    fn format_amount(self, amount: f32) -> String {
        let value = amount * self.max_amount();
        match self {
            ModDest::Morph
            | ModDest::Osc2Morph
            | ModDest::Skew
            | ModDest::Osc2Skew
            | ModDest::OscMix
            | ModDest::Resonance
            | ModDest::Drive
            | ModDest::Resonance2
            | ModDest::Drive2
            | ModDest::CrushMix
            | ModDest::Noise
            | ModDest::NoiseColor
            | ModDest::AmpSustain => {
                format!("{:+.0}%", value * 100.0)
            }
            ModDest::Cutoff
            | ModDest::Cutoff2
            | ModDest::CrushSteps
            | ModDest::AmpAttack
            | ModDest::AmpDecay
            | ModDest::AmpRelease
            | ModDest::Porta => format!("{value:+.1} oct"),
            ModDest::Pitch | ModDest::Osc2Pitch => format!("{value:+.1} st"),
            ModDest::CrushBits => format!("{value:+.1} bits"),
            ModDest::UnisonDetune | ModDest::Fine | ModDest::Osc2Fine => format!("{value:+.0} ct"),
        }
    }
}

/// A matrix slot's source choice: one of the sources, or Off (blank).
///
/// `Enum` lets it be a parameter. The `#[id]`s are what saved patches store, so they
/// must never change. The variants can be renamed or reordered freely.
#[derive(Enum, Clone, Copy, PartialEq, Debug)]
pub enum SlotSource {
    #[id = "off"]
    Off,
    #[id = "lfo"]
    #[name = "LFO 1"]
    Lfo,
    #[id = "lfo2"]
    #[name = "LFO 2"]
    Lfo2,
    #[id = "menv"]
    #[name = "Mod Env"]
    ModEnv,
    #[id = "vel"]
    Velocity,
    #[id = "random"]
    Random,
}

impl SlotSource {
    /// The matrix choice for `source`.
    pub fn of(source: ModSource) -> SlotSource {
        match source {
            ModSource::Lfo => SlotSource::Lfo,
            ModSource::Lfo2 => SlotSource::Lfo2,
            ModSource::ModEnv => SlotSource::ModEnv,
            ModSource::Velocity => SlotSource::Velocity,
            ModSource::Random => SlotSource::Random,
        }
    }

    /// The source, or `None` for Off.
    pub fn source(self) -> Option<ModSource> {
        match self {
            SlotSource::Off => None,
            SlotSource::Lfo => Some(ModSource::Lfo),
            SlotSource::Lfo2 => Some(ModSource::Lfo2),
            SlotSource::ModEnv => Some(ModSource::ModEnv),
            SlotSource::Velocity => Some(ModSource::Velocity),
            SlotSource::Random => Some(ModSource::Random),
        }
    }
}

/// A matrix slot's destination choice: one of the destinations, or Off (blank).
/// Same rules as `SlotSource`: never change an `#[id]`.
#[derive(Enum, Clone, Copy, PartialEq, Debug)]
pub enum SlotDest {
    #[id = "off"]
    Off,
    #[id = "shape"]
    Shape,
    #[id = "shape2"]
    #[name = "Shape 2"]
    Shape2,
    #[id = "skew"]
    Skew,
    #[id = "skew2"]
    #[name = "Skew 2"]
    Skew2,
    #[id = "osc_mix"]
    #[name = "Osc Mix"]
    OscMix,
    #[id = "cutoff"]
    Cutoff,
    #[id = "res"]
    #[name = "Res"]
    Resonance,
    #[id = "pitch"]
    Pitch,
    #[id = "pitch2"]
    #[name = "Pitch 2"]
    Pitch2,
    #[id = "detune"]
    Detune,
    #[id = "crush_bits"]
    #[name = "Bits"]
    CrushBits,
    #[id = "crush_steps"]
    #[name = "Steps"]
    CrushSteps,
    #[id = "crush_mix"]
    #[name = "Crush Mix"]
    CrushMix,
    #[id = "drive"]
    Drive,
    #[id = "cutoff2"]
    #[name = "Cutoff 2"]
    Cutoff2,
    #[id = "res2"]
    #[name = "Res 2"]
    Resonance2,
    #[id = "drive2"]
    #[name = "Drive 2"]
    Drive2,
    #[id = "fine"]
    Fine,
    #[id = "fine2"]
    #[name = "Fine 2"]
    Fine2,
    #[id = "amp_att"]
    #[name = "Amp Attack"]
    AmpAttack,
    #[id = "amp_dec"]
    #[name = "Amp Decay"]
    AmpDecay,
    #[id = "amp_sus"]
    #[name = "Amp Sustain"]
    AmpSustain,
    #[id = "amp_rel"]
    #[name = "Amp Release"]
    AmpRelease,
    #[id = "porta"]
    Porta,
    #[id = "noise"]
    Noise,
    #[id = "noise_color"]
    #[name = "Noise Color"]
    NoiseColor,
}

impl SlotDest {
    /// The matrix choice for `dest`. The reverse of `dest()`.
    pub fn of(dest: ModDest) -> SlotDest {
        match dest {
            ModDest::Morph => SlotDest::Shape,
            ModDest::Osc2Morph => SlotDest::Shape2,
            ModDest::Skew => SlotDest::Skew,
            ModDest::Osc2Skew => SlotDest::Skew2,
            ModDest::Osc2Pitch => SlotDest::Pitch2,
            ModDest::OscMix => SlotDest::OscMix,
            ModDest::UnisonDetune => SlotDest::Detune,
            ModDest::Cutoff => SlotDest::Cutoff,
            ModDest::Resonance => SlotDest::Resonance,
            ModDest::Drive => SlotDest::Drive,
            ModDest::Cutoff2 => SlotDest::Cutoff2,
            ModDest::Resonance2 => SlotDest::Resonance2,
            ModDest::Drive2 => SlotDest::Drive2,
            ModDest::Pitch => SlotDest::Pitch,
            ModDest::Fine => SlotDest::Fine,
            ModDest::Osc2Fine => SlotDest::Fine2,
            ModDest::AmpAttack => SlotDest::AmpAttack,
            ModDest::AmpDecay => SlotDest::AmpDecay,
            ModDest::AmpSustain => SlotDest::AmpSustain,
            ModDest::AmpRelease => SlotDest::AmpRelease,
            ModDest::Porta => SlotDest::Porta,
            ModDest::CrushBits => SlotDest::CrushBits,
            ModDest::CrushSteps => SlotDest::CrushSteps,
            ModDest::CrushMix => SlotDest::CrushMix,
            ModDest::Noise => SlotDest::Noise,
            ModDest::NoiseColor => SlotDest::NoiseColor,
        }
    }

    /// The destination, or `None` for Off.
    pub fn dest(self) -> Option<ModDest> {
        match self {
            SlotDest::Off => None,
            SlotDest::Shape => Some(ModDest::Morph),
            SlotDest::Shape2 => Some(ModDest::Osc2Morph),
            SlotDest::Skew => Some(ModDest::Skew),
            SlotDest::Skew2 => Some(ModDest::Osc2Skew),
            SlotDest::OscMix => Some(ModDest::OscMix),
            SlotDest::Cutoff => Some(ModDest::Cutoff),
            SlotDest::Resonance => Some(ModDest::Resonance),
            SlotDest::Pitch => Some(ModDest::Pitch),
            SlotDest::Pitch2 => Some(ModDest::Osc2Pitch),
            SlotDest::Detune => Some(ModDest::UnisonDetune),
            SlotDest::CrushBits => Some(ModDest::CrushBits),
            SlotDest::CrushSteps => Some(ModDest::CrushSteps),
            SlotDest::CrushMix => Some(ModDest::CrushMix),
            SlotDest::Drive => Some(ModDest::Drive),
            SlotDest::Cutoff2 => Some(ModDest::Cutoff2),
            SlotDest::Resonance2 => Some(ModDest::Resonance2),
            SlotDest::Drive2 => Some(ModDest::Drive2),
            SlotDest::Fine => Some(ModDest::Fine),
            SlotDest::Fine2 => Some(ModDest::Osc2Fine),
            SlotDest::AmpAttack => Some(ModDest::AmpAttack),
            SlotDest::AmpDecay => Some(ModDest::AmpDecay),
            SlotDest::AmpSustain => Some(ModDest::AmpSustain),
            SlotDest::AmpRelease => Some(ModDest::AmpRelease),
            SlotDest::Porta => Some(ModDest::Porta),
            SlotDest::Noise => Some(ModDest::Noise),
            SlotDest::NoiseColor => Some(ModDest::NoiseColor),
        }
    }
}

impl SlotChoice for SlotSource {
    const OFF: Self = SlotSource::Off;
}

impl SlotChoice for SlotDest {
    const OFF: Self = SlotDest::Off;
}

impl SlotDestChoice for SlotDest {
    /// In the destination's unit, or a plain percentage while the destination is blank.
    fn format_amount(self, amount: f32) -> String {
        match self.dest() {
            Some(dest) => dest.format_amount(amount),
            None => format!("{:+.0}%", amount * 100.0),
        }
    }
}

/// How many slots the mod matrix has.
pub const MATRIX_SLOTS: usize = 16;

/// One mod matrix slot: source → destination, by `amount`.
///
/// When these sit in an array in `SynthParams`, nice-plug adds the slot number to each id,
/// so slot 1 saves as `mod_src_1`, `mod_dst_1` and `mod_amt_1`.
#[derive(Params)]
pub struct ModSlotParams {
    #[id = "mod_src"]
    pub source: EnumParam<SlotSource>,
    #[id = "mod_dst"]
    pub dest: EnumParam<SlotDest>,
    /// −1..=1, a fraction of the destination's `max_amount`. Negative flips it.
    #[id = "mod_amt"]
    pub amount: FloatParam,
}

impl ModSlotParams {
    /// Slot `number` (counting from 1), named so the DAW can tell the slots apart.
    pub fn new(number: usize) -> Self {
        Self {
            source: EnumParam::new(format!("Mod {number} Source"), SlotSource::Off),
            dest: EnumParam::new(format!("Mod {number} Dest"), SlotDest::Off),
            amount: FloatParam::new(
                format!("Mod {number} Amount"),
                0.0,
                FloatRange::Linear { min: -1.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_unit("%")
            .with_value_to_string(Arc::new(|v| format!("{:+.0}", v * 100.0)))
            .with_string_to_value(formatters::s2v_f32_percentage()),
        }
    }
}

impl MatrixSlot for ModSlotParams {
    type Source = SlotSource;
    type Dest = SlotDest;
    fn source(&self) -> &EnumParam<SlotSource> {
        &self.source
    }
    fn dest(&self) -> &EnumParam<SlotDest> {
        &self.dest
    }
    fn amount(&self) -> &FloatParam {
        &self.amount
    }
}

/// Room for one route per matrix slot, twice over: partway between A and B, both patches'
/// routes are in use (see `ab::blend`).
pub const MAX_ROUTES: usize = MATRIX_SLOTS * 2;

/// The matrix as a list of routes.
pub type Routes = shared::modulation::Routes<ModSource, ModDest, MAX_ROUTES>;

/// One voice's source values for the current sample.
#[derive(Clone, Copy, Default, Debug)]
pub struct ModSources {
    pub lfo: f32,
    pub lfo2: f32,
    pub mod_env: f32,
    pub velocity: f32,
    pub random: f32,
}

impl ModSources {
    pub fn get(&self, source: ModSource) -> f32 {
        match source {
            ModSource::Lfo => self.lfo,
            ModSource::Lfo2 => self.lfo2,
            ModSource::ModEnv => self.mod_env,
            ModSource::Velocity => self.velocity,
            ModSource::Random => self.random,
        }
    }
}

/// How far each destination is pushed this sample, in that destination's unit.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ModOffsets {
    pub morph: f32,
    pub osc2_morph: f32,
    pub skew: f32,
    pub osc2_skew: f32,
    pub osc2_pitch_st: f32,
    pub osc_mix: f32,
    pub unison_detune_ct: f32,
    pub cutoff_oct: f32,
    pub resonance: f32,
    pub drive: f32,
    pub cutoff2_oct: f32,
    pub resonance2: f32,
    pub drive2: f32,
    pub pitch_st: f32,
    pub fine_ct: f32,
    pub osc2_fine_ct: f32,
    pub amp_attack_oct: f32,
    pub amp_decay_oct: f32,
    pub amp_sustain: f32,
    pub amp_release_oct: f32,
    pub porta_oct: f32,
    pub crush_bits: f32,
    pub crush_steps_oct: f32,
    pub crush_mix: f32,
    pub noise: f32,
    pub noise_color: f32,
}

impl ModOffsets {
    fn add(&mut self, dest: ModDest, value: f32) {
        match dest {
            ModDest::Morph => self.morph += value,
            ModDest::Osc2Morph => self.osc2_morph += value,
            ModDest::Skew => self.skew += value,
            ModDest::Osc2Skew => self.osc2_skew += value,
            ModDest::Osc2Pitch => self.osc2_pitch_st += value,
            ModDest::OscMix => self.osc_mix += value,
            ModDest::UnisonDetune => self.unison_detune_ct += value,
            ModDest::Cutoff => self.cutoff_oct += value,
            ModDest::Resonance => self.resonance += value,
            ModDest::Drive => self.drive += value,
            ModDest::Cutoff2 => self.cutoff2_oct += value,
            ModDest::Resonance2 => self.resonance2 += value,
            ModDest::Drive2 => self.drive2 += value,
            ModDest::Pitch => self.pitch_st += value,
            ModDest::Fine => self.fine_ct += value,
            ModDest::Osc2Fine => self.osc2_fine_ct += value,
            ModDest::AmpAttack => self.amp_attack_oct += value,
            ModDest::AmpDecay => self.amp_decay_oct += value,
            ModDest::AmpSustain => self.amp_sustain += value,
            ModDest::AmpRelease => self.amp_release_oct += value,
            ModDest::Porta => self.porta_oct += value,
            ModDest::CrushBits => self.crush_bits += value,
            ModDest::CrushSteps => self.crush_steps_oct += value,
            ModDest::CrushMix => self.crush_mix += value,
            ModDest::Noise => self.noise += value,
            ModDest::NoiseColor => self.noise_color += value,
        }
    }
}

/// Run every route: each one adds `source value × amount` to its destination.
/// Several routes to the same destination add up.
pub fn apply(routes: &Routes, sources: &ModSources) -> ModOffsets {
    let mut offsets = ModOffsets::default();
    for route in routes.iter() {
        offsets.add(route.dest, sources.get(route.source) * route.amount);
    }
    offsets
}

/// The newest voice's source values, passed from the audio thread to the window for
/// the live tick. NaN (shown as `None`) while nothing is playing.
#[derive(Default)]
pub struct LiveSources(LiveValues<{ ModSource::ALL.len() }>);

impl LiveSources {
    /// Where `source` sits in the list: its place in `ModSource::ALL`.
    fn index(source: ModSource) -> usize {
        ModSource::ALL.iter().position(|&s| s == source).unwrap_or(0)
    }

    /// Called by the audio thread: the newest voice's values, or `None` when silent.
    pub fn store(&self, sources: Option<ModSources>) {
        self.0.store(sources.map(|s| ModSource::ALL.map(|source| s.get(source))));
    }

    /// Called by the window: where `source` is right now, or `None` when silent.
    pub fn get(&self, source: ModSource) -> Option<f32> {
        self.0.get(Self::index(source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCES: ModSources = ModSources {
        lfo: -0.5,
        lfo2: 0.6,
        mod_env: 0.8,
        velocity: 1.0,
        random: 0.3,
    };

    #[test]
    fn slot_choices_map_both_ways() {
        // Every choice but Off (index 0) round-trips.
        for i in 1..SlotDest::variants().len() {
            let choice = SlotDest::from_index(i);
            assert_eq!(SlotDest::of(choice.dest().unwrap()), choice);
        }
        for source in ModSource::ALL {
            assert_eq!(SlotSource::of(source).source(), Some(source));
        }
    }

    #[test]
    fn no_routes_means_no_change() {
        assert_eq!(apply(&Routes::EMPTY, &SOURCES), ModOffsets::default());
    }

    #[test]
    fn a_route_scales_its_source() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Cutoff, 2.0);
        let off = apply(&routes, &SOURCES);
        assert_eq!(off.cutoff_oct, -1.0); // −0.5 × 2 octaves
        assert_eq!(off.morph, 0.0);
    }

    #[test]
    fn routes_to_the_same_destination_add_up() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Morph, 0.4); // −0.2
        routes.add(ModSource::ModEnv, ModDest::Morph, 0.5); // +0.4
        let off = apply(&routes, &SOURCES);
        assert!((off.morph - 0.2).abs() < 1e-6);
    }

    #[test]
    fn one_source_can_drive_several_destinations() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Pitch, 12.0);
        routes.add(ModSource::Velocity, ModDest::Resonance, -0.25);
        let off = apply(&routes, &SOURCES);
        assert_eq!(off.pitch_st, 12.0);
        assert_eq!(off.resonance, -0.25);
    }

    #[test]
    fn span_of_an_unrouted_destination_is_none() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Cutoff, 2.0);
        assert_eq!(mod_span(&routes, ModDest::Morph, Some(ModSource::Lfo)), None);
        // Routed there, but from a different source.
        assert_eq!(mod_span(&routes, ModDest::Cutoff, Some(ModSource::ModEnv)), None);
    }

    #[test]
    fn span_follows_the_sources_range_and_sign() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Cutoff, 2.0); // bipolar: both ways
        routes.add(ModSource::ModEnv, ModDest::Pitch, -12.0); // unipolar, flipped
        assert_eq!(mod_span(&routes, ModDest::Cutoff, Some(ModSource::Lfo)), Some((-2.0, 2.0)));
        assert_eq!(mod_span(&routes, ModDest::Pitch, Some(ModSource::ModEnv)), Some((-12.0, 0.0)));
    }

    #[test]
    fn spans_of_routes_to_the_same_destination_add_up() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Morph, 0.25); // −0.25..+0.25
        routes.add(ModSource::Lfo, ModDest::Morph, -0.5); // −0.5..+0.5
        routes.add(ModSource::Velocity, ModDest::Morph, 0.5); // a different source
        assert_eq!(mod_span(&routes, ModDest::Morph, Some(ModSource::Lfo)), Some((-0.75, 0.75)));
        assert_eq!(mod_span(&routes, ModDest::Morph, Some(ModSource::Velocity)), Some((0.0, 0.5)));
        // All sources together.
        assert_eq!(mod_span(&routes, ModDest::Morph, None), Some((-0.75, 1.25)));
    }

    #[test]
    fn amounts_read_in_the_destinations_unit() {
        assert_eq!(ModDest::Cutoff.format_amount(0.5), "+3.0 oct");
        assert_eq!(ModDest::Morph.format_amount(-0.35), "-35%");
        assert_eq!(ModDest::Pitch.format_amount(0.5), "+12.0 st");
        assert_eq!(ModDest::Osc2Pitch.format_amount(-1.0), "-36.0 st");
        assert_eq!(ModDest::OscMix.format_amount(0.25), "+25%");
        assert_eq!(ModDest::UnisonDetune.format_amount(0.5), "+50 ct");
        assert_eq!(ModDest::Fine.format_amount(-0.25), "-25 ct");
        assert_eq!(ModDest::Osc2Fine.format_amount(-0.25), "-25 ct");
    }

    #[test]
    fn filter2_destinations_have_their_own_offsets() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Cutoff2, 2.0);
        routes.add(ModSource::Velocity, ModDest::Resonance2, 0.5);
        routes.add(ModSource::Velocity, ModDest::Drive2, -0.25);
        let off = apply(&routes, &SOURCES);
        assert_eq!((off.cutoff2_oct, off.resonance2, off.drive2), (2.0, 0.5, -0.25));
        // Filter 1's are untouched.
        assert_eq!((off.cutoff_oct, off.resonance, off.drive), (0.0, 0.0, 0.0));
        assert_eq!(ModDest::Cutoff2.format_amount(0.5), "+3.0 oct");
        assert_eq!(ModDest::Resonance2.format_amount(-0.5), "-50%");
    }

    #[test]
    fn fine_has_its_own_offset_in_cents() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::ModEnv, ModDest::Fine, 50.0);
        let off = apply(&routes, &SOURCES);
        assert_eq!(off.fine_ct, 40.0); // 0.8 × 50 ct
        assert_eq!(off.pitch_st, 0.0);
    }

    #[test]
    fn amp_envelope_destinations_have_their_own_offsets() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::AmpAttack, -2.0);
        routes.add(ModSource::Velocity, ModDest::AmpDecay, 1.0);
        routes.add(ModSource::Velocity, ModDest::AmpSustain, 0.5);
        routes.add(ModSource::Velocity, ModDest::AmpRelease, 3.0);
        let off = apply(&routes, &SOURCES);
        assert_eq!(
            (off.amp_attack_oct, off.amp_decay_oct, off.amp_sustain, off.amp_release_oct),
            (-2.0, 1.0, 0.5, 3.0)
        );
        assert_eq!(ModDest::AmpAttack.format_amount(0.5), "+3.0 oct");
        assert_eq!(ModDest::AmpSustain.format_amount(-0.3), "-30%");
        assert_eq!(ModDest::Porta.format_amount(-0.25), "-1.5 oct");
    }

    #[test]
    fn every_slot_destination_round_trips() {
        for i in 0..SlotDest::variants().len() {
            let slot = SlotDest::from_index(i);
            if let Some(dest) = slot.dest() {
                assert_eq!(SlotDest::of(dest), slot);
            }
        }
    }

    #[test]
    fn zero_amounts_are_skipped_and_a_full_list_ignores_extras() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Morph, 0.0);
        assert_eq!(routes.iter().count(), 0);
        for _ in 0..(MAX_ROUTES + 3) {
            routes.add(ModSource::Velocity, ModDest::Pitch, 1.0);
        }
        assert_eq!(routes.iter().count(), MAX_ROUTES);
    }

    #[test]
    fn offset_sums_only_the_chosen_sources_routes() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Morph, 0.4);
        routes.add(ModSource::Lfo, ModDest::Morph, 0.1);
        routes.add(ModSource::ModEnv, ModDest::Morph, 0.5);
        let offset = mod_offset(&routes, ModDest::Morph, ModSource::Lfo, -0.5).unwrap();
        assert!((offset + 0.25).abs() < 1e-6);
        assert_eq!(mod_offset(&routes, ModDest::Cutoff, ModSource::Lfo, 1.0), None);
        assert_eq!(mod_offset(&routes, ModDest::Morph, ModSource::Random, 1.0), None);
    }

    #[test]
    fn live_sources_are_none_while_silent() {
        let live = LiveSources::default();
        assert_eq!(live.get(ModSource::Lfo), None);
        live.store(Some(SOURCES));
        assert_eq!(live.get(ModSource::ModEnv), Some(0.8));
        assert_eq!(live.get(ModSource::Random), Some(0.3));
        live.store(None);
        assert_eq!(live.get(ModSource::Velocity), None);
    }
}
