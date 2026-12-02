//! johnverb's modulation: its sources, its destinations, and its mod matrix slots. The
//! routing itself (the route list, the mod arc's maths) is `shared::modulation`, the
//! same as the synth's.
//!
//! Two sources, both from the one LFO: its wave, and its sample & hold (a new random
//! level each cycle). Every continuous knob is a destination. Each destination has its
//! own unit, which is what a route's amount means:
//! - Pre: ms
//! - Size, Decay, Damp, F1/F2 Cutoff: octaves (+1 doubles it, −1 halves it)
//! - Mix, F1/F2 Res, F1/F2 Drive: units of the knob's whole 0–100% range
//!
//! The modulated value is always kept inside the knob's own range.

use nice_plug::prelude::*;
use shared::modulation::{Dest, MatrixSlot, SlotChoice, SlotDestChoice, Source};
use std::sync::Arc;

/// Things that can modulate. Both are −1..=1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ModSource {
    /// The LFO's wave.
    Lfo,
    /// The LFO's sample & hold: a new random level each LFO cycle.
    Random,
}

impl ModSource {
    /// Every source, in the order the window lists them. Also their order in
    /// `LiveValues`.
    pub const ALL: [ModSource; 2] = [ModSource::Lfo, ModSource::Random];
}

impl Source for ModSource {
    fn range(self) -> (f32, f32) {
        (-1.0, 1.0)
    }
}

/// Settings that can be modulated.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ModDest {
    Predelay,
    Size,
    Decay,
    Damping,
    Mix,
    /// Filter `0` or `1`'s knobs.
    Cutoff(usize),
    Resonance(usize),
    Drive(usize),
}

impl Dest for ModDest {
    fn max_amount(self) -> f32 {
        match self {
            // Half the knob's reach: enough for tape-like wobble or a full sweep.
            ModDest::Predelay => 250.0,
            // 3 doublings: 100% can swing between 12.5% and the top.
            ModDest::Size => 3.0,
            ModDest::Decay => 4.0,
            ModDest::Damping => 5.0,
            ModDest::Cutoff(_) => 6.0,
            ModDest::Mix | ModDest::Resonance(_) | ModDest::Drive(_) => 1.0,
        }
    }

    fn format_amount(self, amount: f32) -> String {
        let value = amount * self.max_amount();
        match self {
            ModDest::Predelay => format!("{value:+.0} ms"),
            ModDest::Size | ModDest::Decay | ModDest::Damping | ModDest::Cutoff(_) => format!("{value:+.1} oct"),
            ModDest::Mix | ModDest::Resonance(_) | ModDest::Drive(_) => format!("{:+.0}%", value * 100.0),
        }
    }
}

/// A matrix slot's source choice: a source, or Off. The `#[id]`s are what projects
/// store, so they must never change.
#[derive(Enum, Clone, Copy, PartialEq, Debug)]
pub enum SlotSource {
    #[id = "off"]
    Off,
    #[id = "lfo"]
    #[name = "LFO"]
    Lfo,
    #[id = "random"]
    Random,
}

impl SlotSource {
    /// The matrix choice for `source`.
    pub fn of(source: ModSource) -> SlotSource {
        match source {
            ModSource::Lfo => SlotSource::Lfo,
            ModSource::Random => SlotSource::Random,
        }
    }

    /// The source, or `None` for Off.
    pub fn source(self) -> Option<ModSource> {
        match self {
            SlotSource::Off => None,
            SlotSource::Lfo => Some(ModSource::Lfo),
            SlotSource::Random => Some(ModSource::Random),
        }
    }
}

/// A matrix slot's destination choice: a destination, or Off. Same rule as
/// `SlotSource`: never change an `#[id]`.
#[derive(Enum, Clone, Copy, PartialEq, Debug)]
pub enum SlotDest {
    #[id = "off"]
    Off,
    #[id = "predelay"]
    Pre,
    #[id = "size"]
    Size,
    #[id = "decay"]
    Decay,
    #[id = "damping"]
    #[name = "Damp"]
    Damping,
    #[id = "mix"]
    Mix,
    #[id = "f1_cutoff"]
    #[name = "F1 Cutoff"]
    Cutoff1,
    #[id = "f1_res"]
    #[name = "F1 Res"]
    Resonance1,
    #[id = "f1_drive"]
    #[name = "F1 Drive"]
    Drive1,
    #[id = "f2_cutoff"]
    #[name = "F2 Cutoff"]
    Cutoff2,
    #[id = "f2_res"]
    #[name = "F2 Res"]
    Resonance2,
    #[id = "f2_drive"]
    #[name = "F2 Drive"]
    Drive2,
}

impl SlotDest {
    /// The matrix choice for `dest`. The reverse of `dest()`.
    pub fn of(dest: ModDest) -> SlotDest {
        match dest {
            ModDest::Predelay => SlotDest::Pre,
            ModDest::Size => SlotDest::Size,
            ModDest::Decay => SlotDest::Decay,
            ModDest::Damping => SlotDest::Damping,
            ModDest::Mix => SlotDest::Mix,
            ModDest::Cutoff(0) => SlotDest::Cutoff1,
            ModDest::Resonance(0) => SlotDest::Resonance1,
            ModDest::Drive(0) => SlotDest::Drive1,
            ModDest::Cutoff(_) => SlotDest::Cutoff2,
            ModDest::Resonance(_) => SlotDest::Resonance2,
            ModDest::Drive(_) => SlotDest::Drive2,
        }
    }

    /// The destination, or `None` for Off.
    pub fn dest(self) -> Option<ModDest> {
        match self {
            SlotDest::Off => None,
            SlotDest::Pre => Some(ModDest::Predelay),
            SlotDest::Size => Some(ModDest::Size),
            SlotDest::Decay => Some(ModDest::Decay),
            SlotDest::Damping => Some(ModDest::Damping),
            SlotDest::Mix => Some(ModDest::Mix),
            SlotDest::Cutoff1 => Some(ModDest::Cutoff(0)),
            SlotDest::Resonance1 => Some(ModDest::Resonance(0)),
            SlotDest::Drive1 => Some(ModDest::Drive(0)),
            SlotDest::Cutoff2 => Some(ModDest::Cutoff(1)),
            SlotDest::Resonance2 => Some(ModDest::Resonance(1)),
            SlotDest::Drive2 => Some(ModDest::Drive(1)),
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

/// How many slots the mod matrix has. Two sources × eleven knobs is 22 possible routes,
/// but a handful at once is plenty for a reverb.
pub const MATRIX_SLOTS: usize = 8;

/// The matrix as a list of routes, with room for one per slot.
pub type Routes = shared::modulation::Routes<ModSource, ModDest, MATRIX_SLOTS>;

/// Turn the matrix slots (source, destination, amount −1..=1) into routes.
pub fn matrix_routes(slots: impl Iterator<Item = (SlotSource, SlotDest, f32)>) -> Routes {
    shared::modulation::matrix_routes(slots.map(|(source, dest, amount)| (source.source(), dest.dest(), amount)))
}

/// One mod matrix slot: source → destination, by `amount`. In an array in
/// `JohnverbParams`, nice-plug adds the slot number to each id: `mod_src_1`, ...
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
            amount: FloatParam::new(format!("Mod {number} Amount"), 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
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

/// The sources' values this sample.
#[derive(Clone, Copy, Default, Debug)]
pub struct ModSources {
    pub lfo: f32,
    pub random: f32,
}

impl ModSources {
    pub fn get(&self, source: ModSource) -> f32 {
        match source {
            ModSource::Lfo => self.lfo,
            ModSource::Random => self.random,
        }
    }

    /// In `ModSource::ALL`'s order, for `LiveValues`.
    pub fn all(&self) -> [f32; ModSource::ALL.len()] {
        ModSource::ALL.map(|s| self.get(s))
    }
}

/// How far one filter's knobs are pushed this sample.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct FilterOffsets {
    pub cutoff_oct: f32,
    pub resonance: f32,
    pub drive: f32,
}

/// How far each destination is pushed this sample, in its unit.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ModOffsets {
    pub predelay_ms: f32,
    pub size_oct: f32,
    pub decay_oct: f32,
    pub damping_oct: f32,
    pub mix: f32,
    pub filters: [FilterOffsets; 2],
}

/// Run every route: each one adds `source value × amount` to its destination. Several
/// routes to the same destination add up.
pub fn apply(routes: &Routes, sources: &ModSources) -> ModOffsets {
    let mut off = ModOffsets::default();
    for route in routes.iter() {
        let value = sources.get(route.source) * route.amount;
        match route.dest {
            ModDest::Predelay => off.predelay_ms += value,
            ModDest::Size => off.size_oct += value,
            ModDest::Decay => off.decay_oct += value,
            ModDest::Damping => off.damping_oct += value,
            ModDest::Mix => off.mix += value,
            ModDest::Cutoff(i) => off.filters[i.min(1)].cutoff_oct += value,
            ModDest::Resonance(i) => off.filters[i.min(1)].resonance += value,
            ModDest::Drive(i) => off.filters[i.min(1)].drive += value,
        }
    }
    off
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_choices_map_both_ways() {
        for i in 1..SlotDest::variants().len() {
            let choice = SlotDest::from_index(i);
            assert_eq!(SlotDest::of(choice.dest().unwrap()), choice);
        }
        for source in ModSource::ALL {
            assert_eq!(SlotSource::of(source).source(), Some(source));
        }
    }

    #[test]
    fn slots_become_routes_in_each_destinations_unit() {
        let routes = matrix_routes(
            [
                (SlotSource::Lfo, SlotDest::Size, 0.5),
                (SlotSource::Random, SlotDest::Cutoff2, -0.5),
                (SlotSource::Off, SlotDest::Mix, 1.0),
                (SlotSource::Lfo, SlotDest::Pre, 0.1),
            ]
            .into_iter(),
        );
        let off = apply(&routes, &ModSources { lfo: 1.0, random: 0.5 });
        assert_eq!(off.size_oct, 1.5);
        assert_eq!(off.filters[1].cutoff_oct, -1.5);
        assert_eq!(off.filters[0], FilterOffsets::default());
        assert_eq!(off.mix, 0.0);
        assert!((off.predelay_ms - 25.0).abs() < 1e-4);
    }

    #[test]
    fn amounts_read_in_the_destinations_unit() {
        assert_eq!(SlotDest::Size.format_amount(0.5), "+1.5 oct");
        assert_eq!(SlotDest::Pre.format_amount(-0.2), "-50 ms");
        assert_eq!(SlotDest::Resonance1.format_amount(0.25), "+25%");
        assert_eq!(SlotDest::Off.format_amount(0.25), "+25%");
    }
}
