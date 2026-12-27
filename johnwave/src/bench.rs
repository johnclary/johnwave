//! Two measuring tools, for changing the sound engine safely. Both are marked `#[ignore]`,
//! so a normal `cargo test` skips them. To run them (`--release` matters, as the normal
//! test build is many times slower):
//!
//! ```text
//! cargo test --release -p johnwave bench:: -- --ignored --nocapture --test-threads=1
//! ```
//!
//! - `speed` says how much of one CPU core each setup uses.
//! - `fingerprint` boils each setup's exact output down to one number. If a change leaves
//!   every number the same, it left the sound the same, bit for bit. Only compare numbers
//!   from the same computer: `sin`, `exp` and friends round differently between CPUs.

use crate::ab::Patch;
use crate::modulation::{SlotDest, SlotSource};
use crate::voice::{Porta, NUM_VOICES};
use crate::Johnwave;
use nice_plug::prelude::*;
use std::hint::black_box;
use std::time::Instant;

const SR: f32 = 48_000.0;

/// A knob's id and the value to set it to, in its own unit (switches: 0 or 1; choices:
/// their place in the list).
type Knob = (&'static str, f32);

/// The patches to measure: a name, and what's changed from the default patch.
fn setups() -> Vec<(&'static str, Vec<Knob>)> {
    let osc2 = [("osc2_on", 1.0), ("osc2_morph", 0.6), ("osc2_fine", 7.0)];
    let filter2 = [("filter2_on", 1.0), ("cutoff2", 200.0), ("filter2_type", 1.0)];
    let unison = |voices| [("uni_on", 1.0), ("uni_voices", voices), ("uni_width", 0.8)];
    let lfo = [
        ("lfo_rate", 3.0),
        ("mod_src_1", SlotSource::Lfo.to_index() as f32),
        ("mod_dst_1", SlotDest::Cutoff.to_index() as f32),
        ("mod_amt_1", 0.3),
        ("mod_src_2", SlotSource::Lfo.to_index() as f32),
        ("mod_dst_2", SlotDest::Pitch.to_index() as f32),
        ("mod_amt_2", 0.02),
    ];
    let everything = [
        &osc2[..],
        &filter2,
        &unison(7.0),
        &lfo,
        &[
            ("osc2_sync", 1.0),
            ("osc2_ring", 1.0),
            ("filter_slope", 1.0),
            ("filter_drive", 0.5),
            ("filter2_slope", 1.0),
            ("filter2_drive", 0.5),
            ("filter_parallel", 1.0),
            ("noise", 0.2),
            ("noise_color", -0.4),
            ("crush_on", 1.0),
            ("crush_bits", 8.0),
            ("crush_steps", 32.0),
        ],
    ]
    .concat();
    // Both LFOs shared by every voice. LFO 1's wave isn't used, only its random levels.
    let free_lfos = vec![
        ("lfo_rate", 5.0),
        ("lfo_retrig", 0.0),
        ("lfo2_rate", 2.0),
        ("lfo2_shape", 0.5),
        ("lfo2_retrig", 0.0),
        ("mod_src_1", SlotSource::Random.to_index() as f32),
        ("mod_dst_1", SlotDest::Cutoff.to_index() as f32),
        ("mod_amt_1", 0.3),
        ("mod_src_2", SlotSource::Lfo2.to_index() as f32),
        ("mod_dst_2", SlotDest::Shape.to_index() as f32),
        ("mod_amt_2", 0.4),
    ];
    // Everything, with a moving source on each kind of setting that needs slow maths.
    let mut routed = everything.clone();
    let routes = [
        ("mod_src_3", "mod_dst_3", "mod_amt_3", SlotSource::Lfo, SlotDest::Detune),
        ("mod_src_4", "mod_dst_4", "mod_amt_4", SlotSource::ModEnv, SlotDest::AmpDecay),
        ("mod_src_5", "mod_dst_5", "mod_amt_5", SlotSource::Velocity, SlotDest::AmpRelease),
        ("mod_src_6", "mod_dst_6", "mod_amt_6", SlotSource::Lfo, SlotDest::CrushSteps),
        ("mod_src_7", "mod_dst_7", "mod_amt_7", SlotSource::Random, SlotDest::OscMix),
        ("mod_src_8", "mod_dst_8", "mod_amt_8", SlotSource::ModEnv, SlotDest::Pitch2),
        ("mod_src_9", "mod_dst_9", "mod_amt_9", SlotSource::Lfo, SlotDest::Cutoff2),
        ("mod_src_10", "mod_dst_10", "mod_amt_10", SlotSource::ModEnv, SlotDest::Drive),
    ];
    for (source_id, dest_id, amount_id, source, dest) in routes {
        routed.push((source_id, source.to_index() as f32));
        routed.push((dest_id, dest.to_index() as f32));
        routed.push((amount_id, 0.3));
    }
    let mut setups = vec![
        ("plain", vec![]),
        ("drive", vec![("filter_drive", 0.5)]),
        ("24 dB + drive", vec![("filter_slope", 1.0), ("filter_drive", 0.5)]),
        ("filter 2", filter2.to_vec()),
        ("osc 2", osc2.to_vec()),
        ("unison 3", unison(3.0).to_vec()),
        ("unison 7", unison(7.0).to_vec()),
        ("LFO on cutoff + pitch", lfo.to_vec()),
        ("LFOs not retriggered", free_lfos),
        ("everything", everything),
        ("everything, routed", routed),
    ];
    // A cutoff in the middle of its range, where the filter does something.
    setups.iter_mut().for_each(|(_, knobs)| knobs.push(("cutoff", 1_500.0)));
    setups
}

/// Turn a knob, as the DAW would. `jump` skips the smoothing.
fn turn(synth: &Johnwave, (id, value): Knob, jump: bool) {
    let map = synth.params.param_map();
    let (_, knob, _) = map.iter().find(|(name, ..)| name == id).unwrap_or_else(|| panic!("no knob {id}"));
    // Safe because `synth` owns the parameters and outlives this call.
    unsafe {
        knob._internal_set_normalized_value(knob.preview_normalized(value));
        knob._internal_update_smoother(synth.sample_rate, jump);
    }
}

/// A synth with these knobs set, ready to play.
pub(crate) fn synth(knobs: &[Knob], sample_rate: f32) -> Johnwave {
    let mut synth = Johnwave { sample_rate, ..Default::default() };
    // Start every smoother at its knob's value, as loading a patch does.
    for (_, knob, _) in synth.params.param_map() {
        unsafe { knob._internal_update_smoother(sample_rate, true) };
    }
    knobs.iter().for_each(|&knob| turn(&synth, knob, true));
    synth.reset();
    synth
}

/// The busiest setup, with the settings that take slow maths to blend moved elsewhere.
fn busy_b() -> Patch {
    let mut knobs = setups().pop().expect("there are setups").1;
    knobs.extend([
        ("cutoff", 4_000.0),
        ("cutoff2", 700.0),
        ("crush_steps", 90.0),
        ("uni_detune", 35.0),
        ("lfo_fade", 300.0),
        ("lfo2_fade", -800.0),
        ("menv_att", 40.0),
        ("menv_dec", 900.0),
        ("menv_rel", 700.0),
        ("attack", 30.0),
        ("decay", 1_500.0),
        ("release", 900.0),
        ("gain", 0.2),
    ]);
    Patch::from_values(&synth(&knobs, SR).params)
}

/// Both LFO speeds, as `process` works them out while they're not synced.
fn lfo_rates(synth: &Johnwave) -> [f32; 2] {
    synth.params.lfos().map(|lfo| lfo.rate.value())
}

const PORTA: Porta = Porta { seconds: 0.05, legato_only: false };

fn chord(synth: &mut Johnwave) {
    for i in 0..NUM_VOICES as u8 {
        synth.voices.note_on(40 + i * 5, 0.8, synth.sample_rate, PORTA);
    }
}

/// How much of one core `work` uses, as a percentage, when it's called for every sample
/// of 5 seconds of sound. The best of 3 tries, since other programs can only slow it down.
fn load(mut work: impl FnMut()) -> f64 {
    const SECONDS: f64 = 5.0;
    let samples = (SECONDS * SR as f64) as usize;
    let best = (0..3)
        .map(|_| {
            let start = Instant::now();
            (0..samples).for_each(|_| work());
            start.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min);
    best / SECONDS * 100.0
}

#[test]
#[ignore = "a benchmark: run it by hand, in release mode"]
fn speed() {
    println!("\n8 held voices at 48 kHz, % of one core");
    println!("{:<24}{:>8}{:>8}{:>8}", "", "knobs", "voices", "total");
    let row = |name: &str, mut synth: Johnwave, playing: bool, moving: bool| {
        let rates = lfo_rates(&synth);
        if playing {
            chord(&mut synth);
        }
        let mut m = 0.25;
        let reading = load(|| {
            if moving {
                // Somewhere new every sample, from 25% to 75%.
                m = if m < 0.75 { m + 1e-5 } else { 0.25 };
                synth.params.ab_morph.smoothed.reset(m);
            }
            black_box(synth.read_params(rates));
        });
        // The two are timed apart, so the voices get one fixed set of knob values.
        let (p, _) = synth.read_params(rates);
        let voices = load(|| {
            black_box(synth.voices.next(black_box(&p), SR));
        });
        println!("{name:<24}{reading:>7.2}%{voices:>7.2}%{:>7.2}%", reading + voices);
    };
    row("idle", synth(&[], SR), false, false);
    for (name, knobs) in setups() {
        row(name, synth(&knobs, SR), true, false);
    }
    // Partway to a B with everything on and nearly every knob somewhere else.
    let morphing = |knobs: &[Knob]| {
        let mut synth = synth(knobs, SR);
        synth.patch_b = Some(busy_b());
        synth.params.ab_morph.smoothed.reset(0.5);
        synth
    };
    let routed = setups().pop().expect("there are setups").1;
    row("morph 50%, from plain", morphing(&[]), true, false);
    row("morph 50%, from routed", morphing(&routed), true, false);
    row("morph moving", morphing(&routed), true, true);
}

/// FNV-1a: a simple hash that changes completely if any bit of its input does.
struct Hash(u64);

impl Hash {
    fn add(&mut self, x: f32) {
        for byte in x.to_bits().to_le_bytes() {
            self.0 = (self.0 ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Plays a phrase that starts, steals, glides and releases notes while knobs and
/// switches move, and hashes every sample, plus what the window's screen would show.
fn fingerprint_of(knobs: &[Knob], sample_rate: f32) -> u64 {
    let mut synth = synth(knobs, sample_rate);
    let mut hash = Hash(0xcbf2_9ce4_8422_2325);
    let osc2_on = synth.params.osc2_on.value();
    let filter2_on = synth.params.filter2_on.value();
    let flip = |on: bool| if on { 0.0 } else { 1.0 };
    // Each step is a tenth of a second.
    for step in 0..20 {
        match step {
            0 => chord(&mut synth),
            // More notes than voices, so some get stolen.
            2 => synth.voices.note_on(72, 0.5, sample_rate, PORTA),
            4 => turn(&synth, ("cutoff", 400.0), false),
            5 => turn(&synth, ("resonance", 0.7), false),
            6 => turn(&synth, ("uni_detune", 40.0), false),
            7 => turn(&synth, ("uni_width", 0.3), false),
            8 => turn(&synth, ("filter_drive", 0.8), false),
            9 => turn(&synth, ("fine", 30.0), false),
            // The sections switched the other way, then back.
            10 => {
                turn(&synth, ("osc2_on", flip(osc2_on)), false);
                turn(&synth, ("filter2_on", flip(filter2_on)), false);
            }
            11 => turn(&synth, ("cutoff2", 900.0), false),
            12 => {
                turn(&synth, ("osc2_on", flip(!osc2_on)), false);
                turn(&synth, ("filter2_on", flip(!filter2_on)), false);
            }
            13 => turn(&synth, ("sustain", 0.4), false),
            14 => synth.voices.release_all(),
            15 => turn(&synth, ("release", 80.0), false),
            16 => synth.voices.note_on(33, 1.0, sample_rate, PORTA),
            18 => synth.voices.note_off(33),
            _ => {}
        }
        synth.osc2_fade.update(synth.params.osc2_on.value(), sample_rate);
        synth.filter2_fade.update(synth.params.filter2_on.value(), sample_rate);
        let rates = lfo_rates(&synth);
        for _ in 0..(sample_rate / 10.0) as usize {
            let (p, _) = synth.read_params(rates);
            let (left, right) = synth.voices.next(&p, sample_rate);
            hash.add(left);
            hash.add(right);
            if let Some(shown) = synth.voices.newest_display() {
                let w = shown.wave;
                [w.level, w.ratio2, w.gain1, w.gain2, w.cutoff_hz, w.cutoff2_hz, shown.osc1_freq]
                    .into_iter()
                    .for_each(|x| hash.add(x));
            }
        }
    }
    hash.0
}

#[test]
#[ignore = "prints numbers to compare by hand, before and after a change"]
fn fingerprint() {
    println!("\nfingerprints at 44.1 and 96 kHz");
    for (name, knobs) in setups() {
        let [a, b] = [44_100.0, 96_000.0].map(|rate| fingerprint_of(&knobs, rate));
        println!("{name:<24}{a:016x}  {b:016x}");
    }
}
