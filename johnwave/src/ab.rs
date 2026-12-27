//! A/B: blending the whole sound between two versions of a patch.
//!
//! A `Patch` is every setting that takes part, as plain numbers. A is read from the knobs.
//! In the code this feature is always called `ab`, because `morph` already means the Shape
//! knob (see `SynthParams::morph`).

use crate::filter::{FilterSlope, FilterType};
use crate::lfo::SyncDivision;
use crate::modulation::{Routes, Section, SlotDest, SlotSource, MATRIX_SLOTS};
use crate::unison::MAX_VOICES;
use crate::{LfoParams, SynthParams};
use nice_plug::prelude::{Enum, FloatParam, Param, ParamSetter};
use serde::{Deserialize, Deserializer, Serialize};
use shared::widgets;

/// Every setting A/B blends, in the same units as its knob. Voice Mode, Bend Range and
/// Porta Legato aren't here: they always follow the knobs.
///
/// `Copy` means it's just numbers, with nothing allocated, so the audio thread can pass it
/// around freely.
///
/// B is saved in projects as this struct, written out as text by `serde`. The field names
/// are part of what's saved, so they must never change. `serde(default)` fills in anything
/// a saved B is missing from the default patch, so new settings can be added.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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

    #[serde(with = "saved_choice")]
    pub filter_type: FilterType,
    #[serde(with = "saved_choice")]
    pub filter_slope: FilterSlope,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_drive: f32,

    pub filter2_amount: f32,
    pub filter_parallel: f32,
    #[serde(serialize_with = "saved_choice::serialize", deserialize_with = "load_filter2_type")]
    pub filter2_type: FilterType,
    #[serde(with = "saved_choice")]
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

    #[serde(deserialize_with = "load_slots")]
    pub slots: [SlotPatch; MATRIX_SLOTS],
}

/// One LFO's settings. Saved as part of `Patch`, so the same rules apply.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LfoPatch {
    pub rate: f32,
    pub shape: f32,
    pub retrigger: bool,
    pub sync: bool,
    #[serde(with = "saved_choice")]
    pub division: SyncDivision,
    pub fade: f32,
}

/// One mod matrix slot. The amount is −1..=1, like its knob. Saved as part of `Patch` too.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotPatch {
    #[serde(with = "saved_choice")]
    pub source: SlotSource,
    #[serde(with = "saved_choice")]
    pub dest: SlotDest,
    pub amount: f32,
}

/// The patch as it sounds now: the knobs, blended with B if Morph is up. For the window.
pub fn blended(p: &SynthParams) -> Patch {
    let a = Patch::from_values(p);
    match stored_b(p) {
        Some(b) => blend(p, &a, &b, p.ab_morph.value(), &mut BlendMemo::default()).0,
        None => a,
    }
}

/// A copy of B, or `None` while it's empty. For the window: the audio thread has its own
/// way that never waits (see `Johnwave::update_patch_b`).
pub fn stored_b(p: &SynthParams) -> Option<Patch> {
    *p.patch_b.read().expect(LOCK)
}

/// Store B: copy the knobs, as they stand, into B.
pub fn store_b(p: &SynthParams) {
    set_b(p, Patch::from_values(p));
}

/// Swap A and B, so B can be edited with the knobs. Does nothing while B is empty. Morph
/// stays where it is.
pub fn swap(p: &SynthParams, setter: &ParamSetter) {
    // Read both before changing anything: the DAW may take a moment to pass the new knob
    // values back, so the knobs can't be trusted once we've started turning them.
    let a = Patch::from_values(p);
    let Some(b) = stored_b(p) else {
        return;
    };
    b.turn_knobs(p, setter);
    set_b(p, a);
}

fn set_b(p: &SynthParams, patch: Patch) {
    // The lock is let go at the end of this line. The audio thread never waits for it.
    *p.patch_b.write().expect(LOCK) = Some(patch);
}

/// A lock only breaks if a thread crashes while holding it. Nothing here can.
const LOCK: &str = "B's lock is never held while anything can fail";

/// Turn one knob to `value`, unless it's there already.
fn turn<P: Param>(setter: &ParamSetter, knob: &P, value: P::Plain) {
    if knob.unmodulated_plain_value() != value {
        widgets::set(setter, knob, value);
    }
}

/// The reverse of `amount`.
fn switch(amount: f32) -> bool {
    amount >= 0.5
}

impl Default for Patch {
    /// The patch a new johnwave starts with.
    fn default() -> Self {
        Self::from_values(&SynthParams::default())
    }
}

impl Default for LfoPatch {
    fn default() -> Self {
        Patch::default().lfos[0]
    }
}

impl Default for SlotPatch {
    fn default() -> Self {
        Self { source: SlotSource::Off, dest: SlotDest::Off, amount: 0.0 }
    }
}

/// Saves a choice from a list as its `#[id]`, like the knobs do, so the lists can be
/// reordered without changing what a saved B means.
mod saved_choice {
    use super::*;
    use crate::modulation::enum_id;
    use serde::Serializer;

    /// What to use for an id we don't know, such as one from a newer version.
    pub trait Fallback: Enum + Copy {
        const FALLBACK: Self;
    }
    impl Fallback for FilterType {
        const FALLBACK: Self = FilterType::LowPass;
    }
    impl Fallback for FilterSlope {
        const FALLBACK: Self = FilterSlope::Db12;
    }
    impl Fallback for SyncDivision {
        const FALLBACK: Self = SyncDivision::Quarter;
    }
    impl Fallback for SlotSource {
        const FALLBACK: Self = SlotSource::Off;
    }
    impl Fallback for SlotDest {
        const FALLBACK: Self = SlotDest::Off;
    }

    pub fn serialize<T: Enum + Copy, S: Serializer>(choice: &T, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(enum_id(*choice))
    }

    pub fn deserialize<'de, T: Fallback, D: Deserializer<'de>>(from: D) -> Result<T, D::Error> {
        load_or(from, T::FALLBACK)
    }

    /// The choice with the saved id, or `fallback` if there isn't one.
    pub fn load_or<'de, T: Enum, D: Deserializer<'de>>(from: D, fallback: T) -> Result<T, D::Error> {
        let id = String::deserialize(from)?;
        let index = T::ids().and_then(|ids| ids.iter().position(|&known| known == id));
        Ok(index.map_or(fallback, T::from_index))
    }
}

/// Filter 2 starts as a high-pass, unlike Filter 1.
fn load_filter2_type<'de, D: Deserializer<'de>>(from: D) -> Result<FilterType, D::Error> {
    saved_choice::load_or(from, FilterType::HighPass)
}

/// The mod slots. The matrix may grow one day, so a list of another length is fine: missing
/// slots are Off and extra ones are dropped.
fn load_slots<'de, D: Deserializer<'de>>(from: D) -> Result<[SlotPatch; MATRIX_SLOTS], D::Error> {
    let saved = Vec::<SlotPatch>::deserialize(from)?;
    Ok(std::array::from_fn(|i| saved.get(i).copied().unwrap_or_default()))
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

    /// Turn the knobs to this patch: the reverse of `from_values`. Knobs that are already
    /// there are left alone, so the DAW only hears about real changes.
    fn turn_knobs(self, p: &SynthParams, setter: &ParamSetter) {
        // Listing every field, with no `..`, means a setting added to `Patch` later won't
        // compile until it's handled here too.
        let Patch {
            morph, skew, coarse, fine, osc2_amount, osc2_morph, osc2_skew, osc2_coarse, osc2_fine,
            osc2_sync, osc2_ring, osc_mix, noise, noise_color, unison_on, unison_voices,
            unison_detune, unison_width, lfos, filter_type, filter_slope, cutoff, resonance,
            filter_drive, filter2_amount, filter_parallel, filter2_type, filter2_slope, cutoff2,
            resonance2, filter2_drive, crush_amount, crush_bits, crush_steps, crush_mix,
            mod_env_attack, mod_env_decay, mod_env_sustain, mod_env_release, attack, decay, sustain,
            release, gain, pan, porta, slots,
        } = self;
        turn(setter, &p.morph, morph);
        turn(setter, &p.skew, skew);
        turn(setter, &p.coarse, coarse);
        turn(setter, &p.fine, fine);
        turn(setter, &p.osc2_on, switch(osc2_amount));
        turn(setter, &p.osc2_morph, osc2_morph);
        turn(setter, &p.osc2_skew, osc2_skew);
        turn(setter, &p.osc2_coarse, osc2_coarse);
        turn(setter, &p.osc2_fine, osc2_fine);
        turn(setter, &p.osc2_sync, osc2_sync);
        turn(setter, &p.osc2_ring, switch(osc2_ring));
        turn(setter, &p.osc_mix, osc_mix);
        turn(setter, &p.noise, noise);
        turn(setter, &p.noise_color, noise_color);
        turn(setter, &p.unison_on, unison_on);
        turn(setter, &p.unison_voices, unison_voices);
        turn(setter, &p.unison_detune, unison_detune);
        turn(setter, &p.unison_width, unison_width);
        for (knobs, lfo) in p.lfos().into_iter().zip(lfos) {
            let LfoPatch { rate, shape, retrigger, sync, division, fade } = lfo;
            turn(setter, &knobs.rate, rate);
            turn(setter, &knobs.shape, shape);
            turn(setter, &knobs.retrigger, retrigger);
            turn(setter, &knobs.sync, sync);
            turn(setter, &knobs.division, division);
            turn(setter, &knobs.fade, fade);
        }
        turn(setter, &p.filter_type, filter_type);
        turn(setter, &p.filter_slope, filter_slope);
        turn(setter, &p.cutoff, cutoff);
        turn(setter, &p.resonance, resonance);
        turn(setter, &p.filter_drive, filter_drive);
        turn(setter, &p.filter2_on, switch(filter2_amount));
        turn(setter, &p.filter_parallel, switch(filter_parallel));
        turn(setter, &p.filter2_type, filter2_type);
        turn(setter, &p.filter2_slope, filter2_slope);
        turn(setter, &p.cutoff2, cutoff2);
        turn(setter, &p.resonance2, resonance2);
        turn(setter, &p.filter2_drive, filter2_drive);
        turn(setter, &p.crush_on, switch(crush_amount));
        turn(setter, &p.crush_bits, crush_bits);
        turn(setter, &p.crush_steps, crush_steps);
        turn(setter, &p.crush_mix, crush_mix);
        turn(setter, &p.mod_env_attack, mod_env_attack);
        turn(setter, &p.mod_env_decay, mod_env_decay);
        turn(setter, &p.mod_env_sustain, mod_env_sustain);
        turn(setter, &p.mod_env_release, mod_env_release);
        turn(setter, &p.attack, attack);
        turn(setter, &p.decay, decay);
        turn(setter, &p.sustain, sustain);
        turn(setter, &p.release, release);
        turn(setter, &p.gain, gain);
        turn(setter, &p.pan, pan);
        turn(setter, &p.porta, porta);
        for (knobs, slot) in p.mod_slots.iter().zip(slots) {
            let SlotPatch { source, dest, amount } = slot;
            turn(setter, &knobs.source, source);
            turn(setter, &knobs.dest, dest);
            turn(setter, &knobs.amount, amount);
        }
    }

    /// How many copies each voice plays. Unison off means one, the plain sound. The clamp is
    /// for a saved B with a number the knob can't reach.
    pub fn unison_copies(&self) -> usize {
        if self.unison_on { self.unison_voices.clamp(1, MAX_VOICES as i32) as usize } else { 1 }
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

/// One setting, `t` of the way from `a` to `b` (0..=1). It moves the way turning the knob
/// would, so halfway between two cutoffs is halfway round the knob, not halfway in Hz.
fn blend_knob(knob: &FloatParam, a: f32, b: f32, t: f32) -> f32 {
    KnobMemo::default().blend(knob, a, b, t)
}

/// Does the work of `blend_knob`, and remembers it. Knobs with a curve (cutoffs, times)
/// need slow maths, but most of the time neither they nor Morph are moving, so the last
/// answer is still right. While only Morph moves, two thirds of the work is still saved.
#[derive(Clone, Copy)]
struct KnobMemo {
    a: f32,
    b: f32,
    /// Where `a` and `b` are on the knob, 0..=1.
    positions: (f32, f32),
    t: f32,
    blended: f32,
}

impl Default for KnobMemo {
    fn default() -> Self {
        // NaN isn't equal to anything, even itself, so the first use always works it out.
        Self { a: f32::NAN, b: f32::NAN, positions: (0.0, 0.0), t: f32::NAN, blended: 0.0 }
    }
}

impl KnobMemo {
    fn blend(&mut self, knob: &FloatParam, a: f32, b: f32, t: f32) -> f32 {
        // The ends come out exact, and settings that match need no work.
        if t == 0.0 || a == b {
            return a;
        }
        if t == 1.0 {
            return b;
        }
        let same_ends = a == self.a && b == self.b;
        if !same_ends {
            (self.a, self.b) = (a, b);
            self.positions = (knob.preview_normalized(a), knob.preview_normalized(b));
        }
        if !same_ends || t != self.t {
            self.t = t;
            self.blended = knob.preview_plain(blend_amount(self.positions.0, self.positions.1, t));
        }
        self.blended
    }
}

/// A `KnobMemo` for every knob with a curve that `blend` works out each sample. The other
/// knobs are quick enough without.
#[derive(Clone, Copy, Default)]
pub struct BlendMemo {
    unison_detune: KnobMemo,
    lfo_fades: [KnobMemo; 2],
    cutoff: KnobMemo,
    cutoff2: KnobMemo,
    crush_steps: KnobMemo,
    mod_env_attack: KnobMemo,
    mod_env_decay: KnobMemo,
    mod_env_release: KnobMemo,
    attack: KnobMemo,
    decay: KnobMemo,
    release: KnobMemo,
    gain: KnobMemo,
}

/// The same for a plain 0..=1 amount.
fn blend_amount(a: f32, b: f32, t: f32) -> f32 {
    // Without this, rounding could leave something that's on in both at 99.99999%.
    if a == b {
        return a;
    }
    (1.0 - t) * a + t * b
}

/// For settings with nothing in between: `a` for the first half, `b` from the midpoint on.
fn flip<T>(a: T, b: T, t: f32) -> T {
    if t >= 0.5 { b } else { a }
}

/// How far a section's own settings are from A to B, given how switched on it is in each.
/// If only one patch uses the section, they stay at that patch's values the whole way, so
/// it fades in or out without its settings sweeping.
fn section_t(amount_a: f32, amount_b: f32, m: f32) -> f32 {
    let (a, b) = ((1.0 - m) * amount_a, m * amount_b);
    if a + b > 0.0 { b / (a + b) } else { m }
}

/// `section_t` for every section.
#[derive(Clone, Copy)]
struct SectionTs {
    osc2: f32,
    unison: f32,
    filter2: f32,
    crush: f32,
}

impl SectionTs {
    fn new(a: &Patch, b: &Patch, m: f32) -> Self {
        Self {
            osc2: section_t(a.osc2_amount, b.osc2_amount, m),
            unison: section_t(amount(a.unison_on), amount(b.unison_on), m),
            filter2: section_t(a.filter2_amount, b.filter2_amount, m),
            crush: section_t(a.crush_amount, b.crush_amount, m),
        }
    }

    fn get(&self, section: Section) -> f32 {
        match section {
            Section::Osc2 => self.osc2,
            Section::Unison => self.unison,
            Section::Filter2 => self.filter2,
            Section::Crush => self.crush,
        }
    }
}

/// The patch `m` of the way from `a` to `b` (0 = all A, 1 = all B), and its mod routes.
/// `p` is only used for the knobs' ranges, not their values.
///
/// This runs every sample, so it leaves some things as they are in A:
/// - LFO speeds, needed once per block: see `blend_lfo`.
/// - Porta, needed when a note starts: see `blend_porta`.
/// - The mod slots, because two sets can't be squeezed into one. Use the routes instead.
///
/// `memo` only saves time. The answer is the same whatever's in it.
pub fn blend(p: &SynthParams, a: &Patch, b: &Patch, m: f32, memo: &mut BlendMemo) -> (Patch, Routes) {
    if m == 0.0 {
        return (*a, a.routes());
    }
    let ts = SectionTs::new(a, b, m);
    let SectionTs { osc2, unison, filter2, crush } = ts;
    // The patch that each group of hard switches comes from.
    let main = flip(a, b, m);
    let osc2_main = flip(a, b, osc2);
    let filter2_main = flip(a, b, filter2);
    let patch = Patch {
        morph: blend_knob(&p.morph, a.morph, b.morph, m),
        skew: blend_knob(&p.skew, a.skew, b.skew, m),
        coarse: main.coarse,
        fine: blend_knob(&p.fine, a.fine, b.fine, m),
        osc2_amount: blend_amount(a.osc2_amount, b.osc2_amount, m),
        osc2_morph: blend_knob(&p.osc2_morph, a.osc2_morph, b.osc2_morph, osc2),
        osc2_skew: blend_knob(&p.osc2_skew, a.osc2_skew, b.osc2_skew, osc2),
        osc2_coarse: osc2_main.osc2_coarse,
        osc2_fine: blend_knob(&p.osc2_fine, a.osc2_fine, b.osc2_fine, osc2),
        osc2_sync: osc2_main.osc2_sync,
        osc2_ring: blend_amount(a.osc2_ring, b.osc2_ring, osc2),
        osc_mix: blend_knob(&p.osc_mix, a.osc_mix, b.osc_mix, osc2),
        noise: blend_knob(&p.noise, a.noise, b.noise, m),
        noise_color: blend_knob(&p.noise_color, a.noise_color, b.noise_color, m),
        unison_on: main.unison_on,
        unison_voices: main.unison_voices,
        unison_detune: memo.unison_detune.blend(&p.unison_detune, a.unison_detune, b.unison_detune, unison),
        unison_width: blend_knob(&p.unison_width, a.unison_width, b.unison_width, unison),
        lfos: std::array::from_fn(|i| {
            blend_lfo_except_rate(p.lfos()[i], &a.lfos[i], &b.lfos[i], m, &mut memo.lfo_fades[i])
        }),
        filter_type: main.filter_type,
        filter_slope: main.filter_slope,
        cutoff: memo.cutoff.blend(&p.cutoff, a.cutoff, b.cutoff, m),
        resonance: blend_knob(&p.resonance, a.resonance, b.resonance, m),
        filter_drive: blend_knob(&p.filter_drive, a.filter_drive, b.filter_drive, m),
        filter2_amount: blend_amount(a.filter2_amount, b.filter2_amount, m),
        filter_parallel: blend_amount(a.filter_parallel, b.filter_parallel, filter2),
        filter2_type: filter2_main.filter2_type,
        filter2_slope: filter2_main.filter2_slope,
        cutoff2: memo.cutoff2.blend(&p.cutoff2, a.cutoff2, b.cutoff2, filter2),
        resonance2: blend_knob(&p.resonance2, a.resonance2, b.resonance2, filter2),
        filter2_drive: blend_knob(&p.filter2_drive, a.filter2_drive, b.filter2_drive, filter2),
        crush_amount: blend_amount(a.crush_amount, b.crush_amount, m),
        crush_bits: blend_knob(&p.crush_bits, a.crush_bits, b.crush_bits, crush),
        crush_steps: memo.crush_steps.blend(&p.crush_steps, a.crush_steps, b.crush_steps, crush),
        crush_mix: blend_knob(&p.crush_mix, a.crush_mix, b.crush_mix, crush),
        mod_env_attack: memo.mod_env_attack.blend(&p.mod_env_attack, a.mod_env_attack, b.mod_env_attack, m),
        mod_env_decay: memo.mod_env_decay.blend(&p.mod_env_decay, a.mod_env_decay, b.mod_env_decay, m),
        mod_env_sustain: blend_knob(&p.mod_env_sustain, a.mod_env_sustain, b.mod_env_sustain, m),
        mod_env_release: memo.mod_env_release.blend(&p.mod_env_release, a.mod_env_release, b.mod_env_release, m),
        attack: memo.attack.blend(&p.attack, a.attack, b.attack, m),
        decay: memo.decay.blend(&p.decay, a.decay, b.decay, m),
        sustain: blend_knob(&p.sustain, a.sustain, b.sustain, m),
        release: memo.release.blend(&p.release, a.release, b.release, m),
        gain: memo.gain.blend(&p.gain, a.gain, b.gain, m),
        pan: blend_knob(&p.pan, a.pan, b.pan, m),
        porta: a.porta,
        slots: a.slots,
    };
    (patch, blend_routes(a, b, m, &ts))
}

/// Both patches' mod routes at once: A's fade out as B's fade in. A route they share adds
/// up to a plain blend of its two amounts. Routes into a section follow that section's own
/// settings, so one left over in the patch that doesn't use the section has no effect.
fn blend_routes(a: &Patch, b: &Patch, m: f32, ts: &SectionTs) -> Routes {
    let t = |slot: &SlotPatch| slot.dest.dest().and_then(|dest| dest.section()).map_or(m, |section| ts.get(section));
    let from_a = a.slots.iter().map(|s| (s.source, s.dest, s.amount * (1.0 - t(s))));
    let from_b = b.slots.iter().map(|s| (s.source, s.dest, s.amount * t(s)));
    crate::matrix_routes(from_a.chain(from_b))
}

/// One LFO's settings, speed included, `m` of the way from `a` to `b`. If only one of them
/// uses the Rate knob (the other is synced to the song), the rate stays at that one's.
pub fn blend_lfo(p: &LfoParams, a: &LfoPatch, b: &LfoPatch, m: f32) -> LfoPatch {
    let t = section_t(amount(!a.sync), amount(!b.sync), m);
    let rest = blend_lfo_except_rate(p, a, b, m, &mut KnobMemo::default());
    LfoPatch { rate: blend_knob(&p.rate, a.rate, b.rate, t), ..rest }
}

/// The same, with the rate left at A's.
fn blend_lfo_except_rate(p: &LfoParams, a: &LfoPatch, b: &LfoPatch, m: f32, fade: &mut KnobMemo) -> LfoPatch {
    let main = flip(a, b, m);
    LfoPatch {
        rate: a.rate,
        shape: blend_knob(&p.shape, a.shape, b.shape, m),
        retrigger: main.retrigger,
        sync: main.sync,
        division: main.division,
        fade: fade.blend(&p.fade, a.fade, b.fade, m),
    }
}

/// The Porta time in ms, `m` of the way from `a` to `b`.
pub fn blend_porta(p: &SynthParams, a: f32, b: f32, m: f32) -> f32 {
    blend_knob(&p.porta, a, b, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::synth;
    use crate::modulation::{self, ModDest, ModSources, MAX_ROUTES};
    use crate::voice::Porta;
    use nice_plug::prelude::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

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
        // With B empty, then with one stored.
        for b in [None, Some(a_and_b().1)] {
            smoothers_advance_once_per_sample(b);
        }
    }

    fn smoothers_advance_once_per_sample(b: Option<Patch>) {
        const SAMPLES: usize = 100;
        let mut synth = scattered(false);
        synth.patch_b = b;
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
        assert!(moving >= 37, "only {moving} were moving");
    }

    #[test]
    fn gain_and_pan_come_through() {
        let mut synth = scattered(true);
        let (_, output) = synth.read_params([1.0; 2]);
        assert_eq!((output.gain, output.pan), (synth.params.gain.value(), synth.params.pan.value()));
    }

    /// Morph positions from end to end.
    const POSITIONS: [f32; 7] = [0.0, 0.01, 0.3, 0.5, 0.7, 0.99, 1.0];

    /// The patch with every knob where `position` puts it (0..=1), given its place in the
    /// list and whether it moves smoothly (as opposed to a switch or a list of choices).
    fn patch_at(position: impl Fn(usize, bool) -> f32) -> Patch {
        let params = SynthParams::default();
        for (i, (_, knob, _)) in params.param_map().into_iter().enumerate() {
            let smooth = matches!(knob, ParamPtr::FloatParam(_));
            // Safe because `params` is still here.
            unsafe { knob._internal_set_normalized_value(position(i, smooth)) };
        }
        Patch::from_values(&params)
    }

    /// Two knob positions that differ for every knob, well spread out.
    fn position_a(i: usize) -> f32 {
        (0.31 + i as f32 * 0.618_034).fract()
    }
    fn position_b(i: usize) -> f32 {
        (0.77 + i as f32 * 0.414_214).fract()
    }

    /// `patch` with every section switched on, and both LFOs using their Rate knobs.
    fn all_on(mut patch: Patch) -> Patch {
        (patch.osc2_amount, patch.filter2_amount, patch.crush_amount) = (1.0, 1.0, 1.0);
        patch.unison_on = true;
        patch.lfos.iter_mut().for_each(|lfo| lfo.sync = false);
        patch
    }

    fn a_and_b() -> (Patch, Patch) {
        (patch_at(|i, _| position_a(i)), patch_at(|i, _| position_b(i)))
    }

    /// `blend` with nothing remembered from before.
    fn blend(p: &SynthParams, a: &Patch, b: &Patch, m: f32) -> (Patch, Routes) {
        super::blend(p, a, b, m, &mut BlendMemo::default())
    }

    #[test]
    fn remembering_never_changes_the_answer() {
        // One memo for everything, with Morph, then A, then B changing in between.
        let p = SynthParams::default();
        let (a, b) = a_and_b();
        let (a, b, c) = (all_on(a), all_on(b), all_on(Patch::default()));
        let mut memo = BlendMemo::default();
        for (a, b) in [(a, b), (c, b), (c, a), (a, c), (a, b)] {
            for m in [0.3, 0.3, 0.7, 1.0, 0.7, 0.0, 0.3] {
                assert_eq!(super::blend(&p, &a, &b, m, &mut memo).0, blend(&p, &a, &b, m).0, "at {m}");
            }
        }
    }

    /// `blend` with the parts it leaves out filled in, apart from the mod slots.
    fn blend_all(a: &Patch, b: &Patch, m: f32) -> Patch {
        let p = SynthParams::default();
        Patch {
            lfos: std::array::from_fn(|i| blend_lfo(p.lfos()[i], &a.lfos[i], &b.lfos[i], m)),
            porta: blend_porta(&p, a.porta, b.porta, m),
            ..blend(&p, a, b, m).0
        }
    }

    fn slot(source: SlotSource, dest: SlotDest, amount: f32) -> SlotPatch {
        SlotPatch { source, dest, amount }
    }

    /// `patch` with these mod slots, and the rest of them Off.
    fn with_slots(patch: Patch, slots: &[SlotPatch]) -> Patch {
        let mut all = [slot(SlotSource::Off, SlotDest::Off, 0.0); MATRIX_SLOTS];
        all[..slots.len()].copy_from_slice(slots);
        Patch { slots: all, ..patch }
    }

    #[test]
    fn the_ends_are_exactly_a_and_b() {
        let (a, b) = a_and_b();
        assert_eq!(blend_all(&a, &b, 0.0), a);
        assert_eq!(blend_all(&a, &b, 1.0), Patch { slots: a.slots, ..b });
        let p = SynthParams::default();
        let routes = |routes: Routes| format!("{:?}", routes.iter().map(|r| (r.source, r.dest, r.amount)).collect::<Vec<_>>());
        assert_eq!(routes(blend(&p, &a, &b, 0.0).1), routes(a.routes()));
        assert_eq!(routes(blend(&p, &a, &b, 1.0).1), routes(b.routes()));
    }

    #[test]
    fn halfway_is_every_knob_turned_halfway() {
        // Compares every setting with a patch whose knobs really were turned halfway. This
        // would catch one blended with the wrong knob's range or another setting's value.
        let (a, b) = a_and_b();
        let (a, b) = (all_on(a), all_on(b));
        let halfway = patch_at(|i, smooth| if smooth { (position_a(i) + position_b(i)) / 2.0 } else { position_b(i) });
        let expected = Patch {
            osc2_ring: (a.osc2_ring + b.osc2_ring) / 2.0,
            filter_parallel: (a.filter_parallel + b.filter_parallel) / 2.0,
            slots: a.slots,
            ..all_on(halfway)
        };
        assert_close(&blend_all(&a, &b, 0.5), &expected);
    }

    /// Checks that two patches match, allowing numbers to be a rounding error apart.
    fn assert_close(got: &Patch, expected: &Patch) {
        // Compared as text, piece by piece.
        let (got, expected) = (format!("{got:#?}"), format!("{expected:#?}"));
        assert_eq!(got.lines().count(), expected.lines().count());
        for (got, expected) in got.lines().zip(expected.lines()) {
            let number = |line: &str| line.rsplit(' ').next().and_then(|n| n.trim_end_matches(',').parse::<f32>().ok());
            match (number(got), number(expected)) {
                (Some(x), Some(y)) => assert!((x - y).abs() <= 1e-3 * y.abs().max(0.1), "{got} should be {expected}"),
                _ => assert_eq!(got, expected),
            }
        }
    }

    #[test]
    fn matching_patches_blend_to_themselves() {
        let (a, _) = a_and_b();
        for m in (0..=1000).map(|i| i as f32 / 1000.0) {
            assert_eq!(blend_all(&a, &a, m), a, "at {m}");
        }
    }

    #[test]
    fn cutoff_blends_by_knob_position() {
        let p = SynthParams::default();
        let (a, _) = a_and_b();
        let (low, high) = (Patch { cutoff: 100.0, ..a }, Patch { cutoff: 10_000.0, ..a });
        let halfway = blend(&p, &low, &high, 0.5).0.cutoff;
        let position = |hz| p.cutoff.preview_normalized(hz);
        assert!((position(halfway) - (position(100.0) + position(10_000.0)) / 2.0).abs() < 1e-5);
        assert!(halfway < 4_000.0, "{halfway} Hz: well under the 5050 Hz in the middle");
    }

    #[test]
    fn section_position_stays_with_the_side_that_uses_it() {
        for m in POSITIONS {
            assert!((section_t(1.0, 1.0, m) - m).abs() < 1e-6); // on in both
            assert_eq!(section_t(0.0, 0.0, m), m); // off in both
            if m < 1.0 {
                assert_eq!(section_t(1.0, 0.0, m), 0.0); // A only
            }
            if m > 0.0 {
                assert_eq!(section_t(0.0, 1.0, m), 1.0); // B only
            }
        }
        // Partway through A's switch fading, A counts for less.
        assert!((section_t(0.5, 1.0, 0.5) - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_section_fades_in_with_its_own_settings() {
        // Osc 2, Filter 2, Crush and Unison are all off in A and on in B.
        let (a, b) = a_and_b();
        let a = Patch { osc2_amount: 0.0, filter2_amount: 0.0, crush_amount: 0.0, unison_on: false, ..a };
        let b = all_on(b);
        for m in POSITIONS.into_iter().filter(|&m| m > 0.0) {
            for (from, to, amount) in [(&a, &b, m), (&b, &a, 1.0 - m)] {
                if from == &b && m == 1.0 {
                    continue; // all A by then
                }
                let got = blend_all(from, to, m);
                let expected = Patch {
                    osc2_morph: b.osc2_morph,
                    osc2_skew: b.osc2_skew,
                    osc2_coarse: b.osc2_coarse,
                    osc2_fine: b.osc2_fine,
                    osc2_sync: b.osc2_sync,
                    osc2_ring: b.osc2_ring,
                    osc_mix: b.osc_mix,
                    unison_detune: b.unison_detune,
                    unison_width: b.unison_width,
                    filter_parallel: b.filter_parallel,
                    filter2_type: b.filter2_type,
                    filter2_slope: b.filter2_slope,
                    cutoff2: b.cutoff2,
                    resonance2: b.resonance2,
                    filter2_drive: b.filter2_drive,
                    crush_bits: b.crush_bits,
                    crush_steps: b.crush_steps,
                    crush_mix: b.crush_mix,
                    ..got
                };
                assert_eq!(got, expected, "at {m}");
                assert_eq!([got.osc2_amount, got.filter2_amount, got.crush_amount], [amount; 3]);
            }
        }
    }

    #[test]
    fn whole_steps_flip_at_the_midpoint() {
        let p = SynthParams::default();
        let (a, _) = a_and_b();
        let a = Patch { coarse: -12, unison_on: false, unison_voices: 5, ..a };
        let b = Patch { coarse: 7, unison_on: true, unison_voices: 3, ..a };
        for m in POSITIONS {
            let (got, _) = blend(&p, &a, &b, m);
            let expected = if m < 0.5 { (-12, 1) } else { (7, 3) };
            assert_eq!((got.coarse, got.unison_copies()), expected, "at {m}");
        }
    }

    #[test]
    fn a_synced_lfo_doesnt_drag_the_rate() {
        let p = SynthParams::default();
        let (a, b) = a_and_b();
        let synced = LfoPatch { sync: true, rate: 0.05, ..a.lfos[0] };
        let free = LfoPatch { sync: false, rate: 8.0, ..b.lfos[0] };
        for m in POSITIONS {
            let got = blend_lfo(&p.lfo, &synced, &free, m);
            assert_eq!(got.sync, m < 0.5);
            if m > 0.0 {
                assert_eq!(got.rate, 8.0, "at {m}");
            }
        }
    }

    #[test]
    fn a_shared_route_blends_its_amount() {
        let p = SynthParams::default();
        let (a, b) = a_and_b();
        let (a, b) = (all_on(a), all_on(b));
        let sources = ModSources { velocity: 1.0, ..Default::default() };
        for dest in [SlotDest::Pitch, SlotDest::Cutoff2] {
            let a = with_slots(a, &[slot(SlotSource::Velocity, dest, 0.5)]);
            let same = with_slots(b, &[slot(SlotSource::Velocity, dest, 0.5)]);
            let flipped = with_slots(b, &[slot(SlotSource::Velocity, dest, -0.5)]);
            let push = |b: &Patch, m: f32| {
                let offsets = modulation::apply(&blend(&p, &a, b, m).1, &sources);
                offsets.pitch_st + offsets.cutoff2_oct
            };
            let full = push(&same, 0.0);
            assert!(full > 0.0);
            for m in POSITIONS {
                assert!((push(&same, m) - full).abs() < 1e-4, "at {m}");
                assert!((push(&flipped, m) - full * (1.0 - 2.0 * m)).abs() < 1e-4, "at {m}");
            }
        }
    }

    #[test]
    fn a_leftover_route_into_an_unused_section_does_nothing() {
        // Filter 2 is off in A, but A still has a Cutoff 2 route.
        let p = SynthParams::default();
        let (a, b) = a_and_b();
        let a = with_slots(
            Patch { filter2_amount: 0.0, ..a },
            &[slot(SlotSource::Lfo, SlotDest::Cutoff2, 1.0), slot(SlotSource::Lfo, SlotDest::Cutoff, 1.0)],
        );
        let b = with_slots(Patch { filter2_amount: 1.0, ..b }, &[]);
        for m in [0.01, 0.3, 0.7, 0.99] {
            let (_, routes) = blend(&p, &a, &b, m);
            let dests: Vec<_> = routes.iter().map(|r| r.dest).collect();
            assert_eq!(dests, [ModDest::Cutoff], "at {m}");
        }
    }

    #[test]
    fn two_full_matrices_fit() {
        let p = SynthParams::default();
        let (a, b) = a_and_b();
        let a = with_slots(a, &[slot(SlotSource::Lfo, SlotDest::Cutoff, 0.5); MATRIX_SLOTS]);
        let b = with_slots(b, &[slot(SlotSource::Velocity, SlotDest::Pitch, 0.5); MATRIX_SLOTS]);
        let (_, routes) = blend(&p, &a, &b, 0.5);
        assert_eq!(routes.iter().count(), MAX_ROUTES);
        assert_eq!(routes.iter().filter(|r| r.dest == ModDest::Pitch).count(), MATRIX_SLOTS);
    }

    /// `patch` saved in a project as B, then loaded into a new synth.
    fn save_and_load(patch: Patch) -> Option<Patch> {
        let saved = SynthParams::default();
        *saved.patch_b.write().unwrap() = Some(patch);
        let mut state = state_with(saved.serialize_fields());
        load(&mut state, &SynthParams::default())
    }

    fn state_with(fields: BTreeMap<String, String>) -> PluginState {
        PluginState { version: String::new(), params: BTreeMap::new(), fields }
    }

    /// Load a project the way nice-plug does, and return the B that comes out.
    fn load(state: &mut PluginState, into: &SynthParams) -> Option<Patch> {
        crate::Johnwave::filter_state(state);
        into.deserialize_fields(&state.fields);
        *into.patch_b.read().unwrap()
    }

    /// Load a project whose saved B is this text.
    fn load_text(b: &str) -> Option<Patch> {
        load(&mut state_with([("patch_b".to_string(), b.to_string())].into()), &SynthParams::default())
    }

    #[test]
    fn b_survives_saving_and_loading() {
        let (a, b) = a_and_b();
        for patch in [a, b, all_on(a), Patch::default()] {
            assert_eq!(save_and_load(patch), Some(patch));
        }
        // Every choice in the longest list comes back as itself.
        for i in 0..SlotDest::variants().len() {
            let patch = with_slots(a, &[slot(SlotSource::Lfo2, SlotDest::from_index(i), 0.5)]);
            assert_eq!(save_and_load(patch), Some(patch));
        }
    }

    #[test]
    fn a_project_without_b_empties_it() {
        // An older project, opened in a synth that already has a B.
        let params = SynthParams::default();
        *params.patch_b.write().unwrap() = Some(Patch::default());
        let mut fields = params.serialize_fields();
        fields.remove("patch_b");
        assert_eq!(load(&mut state_with(fields), &params), None);

        // One saved with B empty does the same.
        *params.patch_b.write().unwrap() = Some(Patch::default());
        let fields = SynthParams::default().serialize_fields();
        assert_eq!(load(&mut state_with(fields), &params), None);
    }

    #[test]
    fn missing_settings_and_unknown_choices_get_the_defaults() {
        let default = Patch::default();
        assert_eq!(load_text("{}"), Some(default));
        let text = r#"{"cutoff": 500.0, "filter_type": "bp", "filter2_type": "??", "filter_slope": "??",
            "lfos": [{"rate": 3.0, "division": "??"}, {"division": "1bar"}], "from_the_future": 1,
            "slots": [{"source": "lfo", "dest": "??", "amount": 0.5}, {"source": "vel", "dest": "pitch"}]}"#;
        let got = load_text(text).expect("it should still load");
        let mut expected = with_slots(
            Patch { cutoff: 500.0, filter_type: FilterType::BandPass, ..default },
            &[slot(SlotSource::Lfo, SlotDest::Off, 0.5), slot(SlotSource::Velocity, SlotDest::Pitch, 0.0)],
        );
        expected.lfos = [
            LfoPatch { rate: 3.0, ..default.lfos[0] },
            LfoPatch { division: SyncDivision::Bar1, ..default.lfos[0] },
        ];
        assert_eq!(got, expected);
    }

    #[test]
    fn unknown_choices_fall_back_to_what_the_knobs_start_at() {
        let text = r#"{"filter_type": "??", "filter_slope": "??", "filter2_type": "??", "filter2_slope": "??",
            "lfos": [{"division": "??"}, {"division": "??"}]}"#;
        let (got, default) = (load_text(text).unwrap(), Patch::default());
        assert_eq!((got.filter_type, got.filter_slope), (default.filter_type, default.filter_slope));
        assert_eq!((got.filter2_type, got.filter2_slope), (default.filter2_type, default.filter2_slope));
        assert_eq!(got.lfos.map(|lfo| lfo.division), default.lfos.map(|lfo| lfo.division));
    }

    #[test]
    fn an_impossible_voice_count_is_safe() {
        let copies = |text: &str| load_text(text).unwrap().unison_copies();
        assert_eq!(copies(r#"{"unison_on": true, "unison_voices": 99}"#), MAX_VOICES);
        assert_eq!(copies(r#"{"unison_on": true, "unison_voices": -3}"#), 1);
    }

    #[test]
    fn saved_names_never_change() {
        // Renaming a field would lose that setting from every saved B. If this fails, put
        // the old name back. New settings can be added to the list.
        let params = SynthParams::default();
        *params.patch_b.write().unwrap() = Some(Patch::default());
        let text = params.serialize_fields()["patch_b"].clone();
        // Every name in the text is in quotes with a colon after it.
        let parts: Vec<&str> = text.split('"').collect();
        let mut names: Vec<&str> = parts.windows(2).filter(|w| w[1].starts_with(':')).map(|w| w[0]).collect();
        names.sort();
        names.dedup();
        let mut expected: Vec<&str> = "morph skew coarse fine osc2_amount osc2_morph osc2_skew osc2_coarse \
            osc2_fine osc2_sync osc2_ring osc_mix noise noise_color unison_on unison_voices unison_detune \
            unison_width lfos rate shape retrigger sync division fade filter_type filter_slope cutoff \
            resonance filter_drive filter2_amount filter_parallel filter2_type filter2_slope cutoff2 \
            resonance2 filter2_drive crush_amount crush_bits crush_steps crush_mix mod_env_attack \
            mod_env_decay mod_env_sustain mod_env_release attack decay sustain release gain pan porta \
            slots source dest amount"
            .split_whitespace()
            .collect();
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn the_audio_thread_keeps_its_copy_while_b_is_locked() {
        let mut synth = synth(&[], 48_000.0);
        let (a, b) = a_and_b();
        *synth.params.patch_b.write().unwrap() = Some(a);
        synth.update_patch_b();
        assert_eq!(synth.patch_b, Some(a));

        // The window is partway through changing it: don't wait.
        let params = synth.params.clone();
        let mut lock = params.patch_b.write().unwrap();
        *lock = Some(b);
        synth.update_patch_b();
        assert_eq!(synth.patch_b, Some(a));

        // Unlocked, the next block gets the new one.
        drop(lock);
        synth.update_patch_b();
        assert_eq!(synth.patch_b, Some(b));
    }

    /// A synth with its knobs scattered, Morph at `m`, and this B.
    fn morphing(b: Option<Patch>, m: f32) -> crate::Johnwave {
        let mut synth = scattered(true);
        synth.patch_b = b;
        synth.params.ab_morph.smoothed.reset(m);
        synth
    }

    /// A moment of a chord, as left and right pairs, with Gain and Pan alongside.
    fn play(mut synth: crate::Johnwave) -> Vec<[f32; 4]> {
        let porta = Porta { seconds: synth.porta_ms() / 1000.0, legato_only: false };
        for note in [40, 52, 59] {
            synth.voices.note_on(note, 0.8, 48_000.0, porta);
        }
        let mut played = Vec::new();
        for _ in 0..50 {
            let rates = [0, 1].map(|i| synth.lfo_patch(i).rate);
            for _ in 0..100 {
                let (p, output) = synth.read_params(rates);
                let (left, right) = synth.voices.next(&p, 48_000.0);
                played.push([left, right, output.gain, output.pan]);
            }
        }
        played
    }

    #[test]
    fn morph_does_nothing_without_b_or_at_zero() {
        let plain = play(morphing(None, 0.0));
        assert!(plain.iter().any(|frame| frame[0].abs() > 0.01), "silent");
        assert_eq!(play(morphing(None, 0.6)), plain);
        assert_eq!(play(morphing(Some(a_and_b().1), 0.0)), plain);
    }

    #[test]
    fn full_morph_sounds_exactly_like_b() {
        // A synth with other knobs, morphed all the way to this one's settings.
        let synth_b = morphing(None, 0.0);
        let b = Patch::from_values(&synth_b.params);
        let mut synth = synth(&[], 48_000.0);
        // `scattered` resets its synth once more, which moves on the random LFO levels.
        synth.reset();
        synth.patch_b = Some(b);
        synth.params.ab_morph.smoothed.reset(1.0);
        let (morphed, expected) = (play(synth), play(synth_b));
        assert_eq!(morphed, expected);
    }

    #[test]
    fn morph_has_its_own_id_at_the_end_of_the_list() {
        let ids: Vec<String> = SynthParams::default().param_map().into_iter().map(|(id, ..)| id).collect();
        assert!(ids.contains(&"morph".to_string())); // Shape
        assert_eq!(ids.last().unwrap(), "ab_morph");
    }

    /// Stands in for the DAW. Like a real one, it doesn't change a knob straight away: the
    /// changes wait until `deliver`.
    #[derive(Default)]
    struct FakeDaw {
        changes: Mutex<Vec<(ParamPtr, f32)>>,
    }

    impl GuiContextInner for FakeDaw {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Vst3
        }
        unsafe fn raw_begin_set_parameter(&self, _: ParamPtr) {}
        unsafe fn raw_set_parameter_normalized(&self, knob: ParamPtr, position: f32) {
            self.changes.lock().unwrap().push((knob, position));
        }
        unsafe fn raw_end_set_parameter(&self, _: ParamPtr) {}
        fn get_state(&self) -> PluginState {
            unimplemented!()
        }
        fn set_state(&self, _: PluginState) {
            unimplemented!()
        }
        fn request_restart(&self) {}
    }

    impl FakeDaw {
        /// Make the changes, and say how many there were.
        fn deliver(&self) -> usize {
            let changes = std::mem::take(&mut *self.changes.lock().unwrap());
            for &(knob, position) in &changes {
                // Safe because the tests keep the parameters around for longer than this.
                unsafe { knob._internal_set_normalized_value(position) };
            }
            changes.len()
        }
    }

    /// Knobs scattered by `position`, B empty.
    fn params_at(position: impl Fn(usize) -> f32) -> SynthParams {
        let params = SynthParams::default();
        for (i, (_, knob, _)) in params.param_map().into_iter().enumerate() {
            // Safe because `params` is still here.
            unsafe { knob._internal_set_normalized_value(position(i)) };
        }
        params
    }

    fn stored(params: &SynthParams) -> Option<Patch> {
        *params.patch_b.read().unwrap()
    }

    #[test]
    fn store_b_copies_the_knobs() {
        let params = params_at(position_a);
        assert_eq!(stored(&params), None);
        store_b(&params);
        assert_eq!(stored(&params), Some(a_and_b().0));
    }

    #[test]
    fn swap_exchanges_a_and_b() {
        let (params, daw) = (params_at(position_a), FakeDaw::default());
        let (a, b) = a_and_b();
        let never_morphed = |p: &SynthParams| {
            (p.voice_mode.value() == crate::VoiceMode::Mono, p.bend_range.value(), p.porta_legato.value(), p.ab_morph.value())
        };
        let before = never_morphed(&params);
        *params.patch_b.write().unwrap() = Some(b);

        swap(&params, &ParamSetter::new(&daw));
        // The old knobs are in B, even though the DAW hasn't turned them yet.
        assert_eq!(stored(&params), Some(a));
        assert_eq!(Patch::from_values(&params), a);
        assert!(daw.deliver() > 80);
        assert_close(&Patch::from_values(&params), &b);

        // Swapping again puts everything back.
        swap(&params, &ParamSetter::new(&daw));
        daw.deliver();
        assert_close(&Patch::from_values(&params), &a);
        assert_close(&stored(&params).unwrap(), &b);
        assert_eq!(never_morphed(&params), before);
    }

    #[test]
    fn swap_only_turns_the_knobs_that_differ() {
        let (params, daw) = (params_at(position_a), FakeDaw::default());
        // Nothing to swap with.
        swap(&params, &ParamSetter::new(&daw));
        assert_eq!((daw.deliver(), stored(&params)), (0, None));
        // The same on both sides.
        store_b(&params);
        swap(&params, &ParamSetter::new(&daw));
        assert_eq!(daw.deliver(), 0);
        // Two settings apart.
        let a = Patch::from_values(&params);
        *params.patch_b.write().unwrap() = Some(Patch { cutoff: 500.0, crush_amount: 1.0 - a.crush_amount, ..a });
        swap(&params, &ParamSetter::new(&daw));
        assert_eq!(daw.deliver(), 2);
    }
}
