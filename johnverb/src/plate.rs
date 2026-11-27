//! The Dattorro plate reverb, from Jon Dattorro's "Effect Design, Part 1: Reverberator
//! and Other Filters" (J. Audio Eng. Soc., 1997), after the Lexicon designs of the 80s.
//!
//! The signal path:
//! 1. Mono input (left and right summed), through a pre-delay.
//! 2. A gentle lowpass ("bandwidth"), then four allpasses in a row (the input
//!    diffusers). They smear a click into a short wash before it reaches the tank.
//! 3. The tank: two halves in a figure-of-eight loop, each feeding the other. Each half
//!    is a slowly wobbling allpass, a long delay, a damping lowpass, the decay gain,
//!    another allpass, another long delay, and the decay gain again. The wobble keeps
//!    the tail from ringing at fixed pitches.
//! 4. The stereo output is a sum of seven taps from inside the tank per side, at
//!    different places, which is what makes it wide and dense.
//!
//! All the delay lengths are Dattorro's, given in samples at his 29 761 Hz and scaled to
//! the host's sample rate. The Size knob stretches every one of them together (taps
//! included), so a bigger plate keeps the same character, just roomier and sparser.

use shared::delay::{Allpass, DelayLine};
use std::f32::consts::TAU;

/// The sample rate Dattorro's delay lengths are given at.
const DATTORRO_RATE: f32 = 29_761.0;

/// The input diffusers: (delay at `DATTORRO_RATE`, gain).
const INPUT_DIFFUSERS: [(f32, f32); 4] = [(142.0, 0.75), (107.0, 0.75), (379.0, 0.625), (277.0, 0.625)];

/// Gain of each tank half's first (wobbling) allpass, "decay diffusion 1". Negative, as
/// in the paper's figure.
const DECAY_DIFFUSION_1: f32 = -0.70;
/// Gain of each tank half's second allpass, "decay diffusion 2".
const DECAY_DIFFUSION_2: f32 = 0.50;

/// The input lowpass coefficient (Dattorro's "bandwidth"). Close to 1 = barely filtered.
const BANDWIDTH: f32 = 0.9995;

/// How far the wobbling allpasses' delays swing either way, in samples at `DATTORRO_RATE`.
const EXCURSION: f32 = 8.0;
/// How fast they wobble, in Hz.
const WOBBLE_RATE: f32 = 1.0;

/// How loud the taps are summed, so a full-scale input doesn't come out much louder.
const OUTPUT_GAIN: f32 = 0.6;

/// Longest pre-delay, in ms. The pre-delay knob's top end.
pub const MAX_PREDELAY_MS: f32 = 500.0;

/// The Size knob's range: how much every delay is stretched. 1 is Dattorro's plate.
pub const MIN_SIZE: f32 = 0.1;
pub const MAX_SIZE: f32 = 5.75;

/// One tank half's delay lengths, in samples: at `DATTORRO_RATE` in `LEFT` and `RIGHT`,
/// at the host's rate inside `Half`.
struct HalfLengths {
    wobble_allpass: f32,
    delay_1: f32,
    allpass: f32,
    delay_2: f32,
}

const LEFT: HalfLengths = HalfLengths { wobble_allpass: 672.0, delay_1: 4453.0, allpass: 1800.0, delay_2: 3720.0 };
const RIGHT: HalfLengths = HalfLengths { wobble_allpass: 908.0, delay_1: 4217.0, allpass: 2656.0, delay_2: 3163.0 };

/// How long sound takes to go once round a tank half at Size 1, in seconds, averaged over
/// the two halves. The decay gain is applied twice per half, which is what turns a decay
/// time into a gain (see `decay_gain`).
const HALF_LOOP_S: f32 = (LEFT.wobble_allpass + LEFT.delay_1 + LEFT.allpass + LEFT.delay_2
    + RIGHT.wobble_allpass + RIGHT.delay_1 + RIGHT.allpass + RIGHT.delay_2)
    / 2.0
    / DATTORRO_RATE;

/// A tap into the tank: which line, how far back (at `DATTORRO_RATE`), and its sign.
#[derive(Clone, Copy)]
enum Line {
    LeftDelay1,
    LeftAllpass,
    LeftDelay2,
    RightDelay1,
    RightAllpass,
    RightDelay2,
}

/// The output taps from the paper's table: seven per side, each from the other side's
/// lines as much as its own, so the two sides are related but never the same.
const LEFT_TAPS: [(Line, f32, f32); 7] = [
    (Line::RightDelay1, 266.0, 1.0),
    (Line::RightDelay1, 2974.0, 1.0),
    (Line::RightAllpass, 1913.0, -1.0),
    (Line::RightDelay2, 1996.0, 1.0),
    (Line::LeftDelay1, 1990.0, -1.0),
    (Line::LeftAllpass, 187.0, -1.0),
    (Line::LeftDelay2, 1066.0, -1.0),
];
const RIGHT_TAPS: [(Line, f32, f32); 7] = [
    (Line::LeftDelay1, 353.0, 1.0),
    (Line::LeftDelay1, 3627.0, 1.0),
    (Line::LeftAllpass, 1228.0, -1.0),
    (Line::LeftDelay2, 2673.0, 1.0),
    (Line::RightDelay1, 2111.0, -1.0),
    (Line::RightAllpass, 335.0, -1.0),
    (Line::RightDelay2, 121.0, -1.0),
];

/// The knob settings the plate needs each sample.
#[derive(Clone, Copy)]
pub struct PlateSettings {
    /// Pre-delay, in ms.
    pub predelay_ms: f32,
    /// Roughly how long the tail takes to fall by 60 dB, in seconds (before damping
    /// shortens the highs).
    pub decay_s: f32,
    /// The tank's lowpass cutoff, in Hz: lower makes the tail darker.
    pub damping_hz: f32,
    /// How much every delay is stretched (`MIN_SIZE..=MAX_SIZE`, 1 = Dattorro's plate).
    pub size: f32,
}

/// One tank half: its lines, and the damping lowpass's memory.
struct Half {
    wobble_allpass: Allpass,
    delay_1: DelayLine,
    allpass: Allpass,
    delay_2: DelayLine,
    /// The lengths in samples at the host's rate, at Size 1.
    lengths: HalfLengths,
    damping_state: f32,
}

impl Half {
    /// `scale` turns Dattorro's lengths into the host's samples. Every line gets room for
    /// `MAX_SIZE` (and the wobble's swing on top), so Size never needs to reallocate.
    fn new(lengths: &HalfLengths, scale: f32, excursion: f32) -> Self {
        let lengths = HalfLengths {
            wobble_allpass: whole_samples(lengths.wobble_allpass * scale),
            delay_1: whole_samples(lengths.delay_1 * scale),
            allpass: whole_samples(lengths.allpass * scale),
            delay_2: whole_samples(lengths.delay_2 * scale),
        };
        let room = |n: f32| n * MAX_SIZE + 2.0;
        Self {
            wobble_allpass: Allpass::new(room(lengths.wobble_allpass) + excursion),
            delay_1: DelayLine::new(room(lengths.delay_1) as usize),
            allpass: Allpass::new(room(lengths.allpass)),
            delay_2: DelayLine::new(room(lengths.delay_2) as usize),
            lengths,
            damping_state: 0.0,
        }
    }

    /// One sample round this half. `input` is the diffused input plus the other half's
    /// output; the return value goes to the other half. `wobble` is how many samples
    /// longer the first allpass is right now.
    fn process(&mut self, input: f32, size: f32, wobble: f32, decay: f32, damping: f32) -> f32 {
        let len = &self.lengths;
        let x = self.wobble_allpass.process(input, DECAY_DIFFUSION_1, len.wobble_allpass * size + wobble);
        let x = {
            let delayed = self.delay_1.read_frac(len.delay_1 * size);
            self.delay_1.write(x);
            delayed
        };
        // One-pole lowpass: each sample moves part of the way toward the input.
        self.damping_state = x * (1.0 - damping) + self.damping_state * damping;
        let x = self.damping_state * decay;
        let x = self.allpass.process(x, DECAY_DIFFUSION_2, len.allpass * size);
        let delayed = self.delay_2.read_frac(len.delay_2 * size);
        self.delay_2.write(x);
        delayed * decay
    }

    fn clear(&mut self) {
        self.wobble_allpass.clear();
        self.delay_1.clear();
        self.allpass.clear();
        self.delay_2.clear();
        self.damping_state = 0.0;
    }
}

pub struct Plate {
    sample_rate: f32,
    /// Dattorro's lengths times this = lengths at the host's rate.
    scale: f32,
    predelay: DelayLine,
    bandwidth_state: f32,
    diffusers: [Allpass; 4],
    /// The diffusers' delays in samples at the host's rate, at Size 1.
    diffuser_lengths: [f32; 4],
    left: Half,
    right: Half,
    /// What each half sent the other last sample (the figure-of-eight's crossover).
    left_out: f32,
    right_out: f32,
    /// The wobble's phase, 0..1.
    wobble_phase: f32,
}

impl Plate {
    /// A plate for `sample_rate`, with all its delay lines allocated. Call this from
    /// `activate()`, never while processing.
    pub fn new(sample_rate: f32) -> Self {
        let scale = sample_rate / DATTORRO_RATE;
        let diffuser_lengths = INPUT_DIFFUSERS.map(|(len, _)| whole_samples(len * scale));
        let max_predelay = (MAX_PREDELAY_MS / 1000.0 * sample_rate).ceil() as usize + 1;
        Self {
            sample_rate,
            scale,
            predelay: DelayLine::new(max_predelay),
            bandwidth_state: 0.0,
            diffusers: diffuser_lengths.map(|len| Allpass::new(len * MAX_SIZE + 2.0)),
            diffuser_lengths,
            left: Half::new(&LEFT, scale, EXCURSION * scale + 1.0),
            right: Half::new(&RIGHT, scale, EXCURSION * scale + 1.0),
            left_out: 0.0,
            right_out: 0.0,
            wobble_phase: 0.0,
        }
    }

    /// Back to silence (the host calls `reset` when playback restarts).
    pub fn clear(&mut self) {
        self.predelay.clear();
        self.bandwidth_state = 0.0;
        for d in &mut self.diffusers {
            d.clear();
        }
        self.left.clear();
        self.right.clear();
        self.left_out = 0.0;
        self.right_out = 0.0;
        self.wobble_phase = 0.0;
    }

    /// One stereo sample in, the reverb's stereo sample out (wet only).
    pub fn process(&mut self, left: f32, right: f32, settings: PlateSettings) -> (f32, f32) {
        // 1. Mono in, through the pre-delay.
        self.predelay.write((left + right) * 0.5);
        let predelay = (settings.predelay_ms / 1000.0 * self.sample_rate).max(1.0);
        let x = self.predelay.read_frac(predelay);

        // 2. Bandwidth lowpass, then the input diffusers.
        self.bandwidth_state += BANDWIDTH * (x - self.bandwidth_state);
        let mut x = self.bandwidth_state;
        let size = settings.size.clamp(MIN_SIZE, MAX_SIZE);
        for ((diffuser, &(_, gain)), &len) in
            self.diffusers.iter_mut().zip(INPUT_DIFFUSERS.iter()).zip(self.diffuser_lengths.iter())
        {
            x = diffuser.process(x, gain, len * size);
        }

        // 3. The tank. The two halves wobble a quarter-cycle apart.
        self.wobble_phase = (self.wobble_phase + WOBBLE_RATE / self.sample_rate).fract();
        let angle = TAU * self.wobble_phase;
        let excursion = EXCURSION * self.scale;
        let decay = decay_gain(settings.decay_s, size);
        let damping = damping_coefficient(settings.damping_hz, self.sample_rate);
        let into_left = x + self.right_out;
        let into_right = x + self.left_out;
        self.left_out = self.left.process(into_left, size, excursion * angle.sin(), decay, damping);
        self.right_out = self.right.process(into_right, size, excursion * angle.cos(), decay, damping);

        // 4. The output taps, stretched with everything else.
        let out_l = LEFT_TAPS.iter().map(|&tap| self.tap(tap, size)).sum::<f32>();
        let out_r = RIGHT_TAPS.iter().map(|&tap| self.tap(tap, size)).sum::<f32>();
        (out_l * OUTPUT_GAIN, out_r * OUTPUT_GAIN)
    }

    /// One output tap's value: a line read `delay` back (at `DATTORRO_RATE`, stretched
    /// by `size`), signed.
    fn tap(&self, (line, delay, sign): (Line, f32, f32), size: f32) -> f32 {
        let d = whole_samples(delay * self.scale) * size;
        let value = match line {
            Line::LeftDelay1 => self.left.delay_1.read_frac(d),
            Line::LeftAllpass => self.left.allpass.tap(d),
            Line::LeftDelay2 => self.left.delay_2.read_frac(d),
            Line::RightDelay1 => self.right.delay_1.read_frac(d),
            Line::RightAllpass => self.right.allpass.tap(d),
            Line::RightDelay2 => self.right.delay_2.read_frac(d),
        };
        sign * value
    }
}

/// A length rounded to whole samples. Base lengths are whole so that at Size 100% every
/// read lands exactly on a sample. Reading between samples blends two of them, which is
/// a slight lowpass, and inside the tank's loop that would darken the tail a little more
/// each time round. At other sizes the reads fall between samples: the price of a Size
/// knob that glides instead of clicking.
fn whole_samples(n: f32) -> f32 {
    n.round().max(1.0)
}

/// The tank's decay gain for a decay time. Sound loses `gain²` each time round a tank
/// half (`HALF_LOOP_S`, times `size`), so falling 60 dB (to 1/1000) in `decay_s` seconds
/// needs `gain² ^ (decay_s / loop) = 10⁻³`. A bigger plate goes round less often, so it
/// needs less loss each time to take as long: Decay means the same at every Size.
pub fn decay_gain(decay_s: f32, size: f32) -> f32 {
    10f32.powf(-1.5 * HALF_LOOP_S * size / decay_s.max(0.01))
}

/// The damping lowpass's coefficient for a cutoff in Hz: how much of last sample's value
/// it keeps. 0 = no damping, close to 1 = very dark.
fn damping_coefficient(cutoff_hz: f32, sample_rate: f32) -> f32 {
    (-TAU * cutoff_hz / sample_rate).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn settings(decay_s: f32) -> PlateSettings {
        PlateSettings { predelay_ms: 0.0, decay_s, damping_hz: 10_000.0, size: 1.0 }
    }

    /// The plate's response to a click, `seconds` long.
    fn impulse_response(decay_s: f32, seconds: f32) -> Vec<(f32, f32)> {
        impulse_response_at(settings(decay_s), seconds)
    }

    fn impulse_response_at(s: PlateSettings, seconds: f32) -> Vec<(f32, f32)> {
        let mut plate = Plate::new(RATE);
        (0..(seconds * RATE) as usize)
            .map(|i| {
                let x = if i == 0 { 1.0 } else { 0.0 };
                plate.process(x, x, s)
            })
            .collect()
    }

    /// How far the level falls over `decay_s` seconds, in dB, measured as the energy
    /// over windows (the tail is noisy, so single samples won't do). Each window is at
    /// least one trip round a tank half: a big plate's tail comes in bursts a loop apart,
    /// and a shorter window would land on a burst or a gap by luck.
    fn measured_drop_db(out: &[(f32, f32)], decay_s: f32, size: f32) -> f32 {
        let window = ((0.1f32).max(HALF_LOOP_S * size) * RATE) as usize;
        let at = |t: f32| {
            let start = (t * RATE) as usize;
            energy(&out[start..start + window])
        };
        10.0 * (at(0.3) / at(0.3 + decay_s)).log10()
    }

    /// How many seconds of response `measured_drop_db` needs.
    fn measure_length(decay_s: f32, size: f32) -> f32 {
        0.3 + decay_s + (0.1f32).max(HALF_LOOP_S * size) + 0.1
    }

    fn energy(samples: &[(f32, f32)]) -> f32 {
        samples.iter().map(|(l, r)| l * l + r * r).sum()
    }

    #[test]
    fn silence_in_silence_out() {
        let mut plate = Plate::new(RATE);
        for _ in 0..10_000 {
            assert_eq!(plate.process(0.0, 0.0, settings(2.0)), (0.0, 0.0));
        }
    }

    #[test]
    fn a_click_rings_and_dies_away() {
        let out = impulse_response(1.0, 4.0);
        assert!(out.iter().all(|(l, r)| l.is_finite() && r.is_finite()));
        let second = RATE as usize;
        let early = energy(&out[..second]);
        let late = energy(&out[3 * second..]);
        assert!(early > 0.01, "early energy {early}");
        // A 1 s decay is down 60 dB a second in, so three seconds later it's long gone.
        assert!(late < early * 1e-6, "early {early}, late {late}");
    }

    #[test]
    fn longer_decay_rings_longer() {
        let short = impulse_response(0.5, 2.0);
        let long = impulse_response(4.0, 2.0);
        let tail = RATE as usize..;
        assert!(energy(&long[tail.clone()]) > 100.0 * energy(&short[tail]));
    }

    #[test]
    fn decay_time_roughly_matches() {
        // With little damping, the level a decay time in should be about -60 dB of where
        // it started. Measured as the energy over short windows; allow a wide margin,
        // since the tail is noisy and the diffusers smear it.
        let decay_s = 2.0;
        let out = impulse_response(decay_s, 3.0);
        let drop_db = measured_drop_db(&out, decay_s, 1.0);
        assert!((45.0..75.0).contains(&drop_db), "dropped {drop_db} dB");
    }

    #[test]
    fn decay_time_holds_at_every_size() {
        // Decay should mean the same number of seconds whatever the Size. At the biggest
        // sizes one trip round the tank takes a couple of seconds, so the decay has to be
        // several times that for there to be a tail to measure at all.
        for size in [MIN_SIZE, 0.5, 1.0, 2.0, MAX_SIZE] {
            let decay_s = (2.0f32).max(4.0 * HALF_LOOP_S * size);
            let s = PlateSettings { size, ..settings(decay_s) };
            let out = impulse_response_at(s, measure_length(decay_s, size));
            let drop_db = measured_drop_db(&out, decay_s, size);
            assert!((45.0..75.0).contains(&drop_db), "size {size}: dropped {drop_db} dB");
        }
    }

    #[test]
    fn bigger_plate_answers_later() {
        // Every delay is longer, so the first sound out of the tank arrives later.
        let first = |size| {
            impulse_response_at(PlateSettings { size, ..settings(2.0) }, 0.5)
                .iter()
                .position(|(l, r)| l.abs() > 1e-6 || r.abs() > 1e-6)
                .unwrap()
        };
        assert!(first(MAX_SIZE) > first(1.0));
        assert!(first(1.0) > first(MIN_SIZE));
    }

    #[test]
    fn sweeping_size_stays_stable() {
        // Turning Size while it rings (back and forth across the whole range) must never
        // blow up or read outside a delay line.
        let mut plate = Plate::new(RATE);
        for i in 0..(4.0 * RATE) as usize {
            let t = i as f32 / RATE;
            let size = MIN_SIZE + (MAX_SIZE - MIN_SIZE) * (0.5 + 0.5 * (TAU * 0.5 * t).sin());
            let x = if i % 4800 == 0 { 1.0 } else { 0.0 };
            let (l, r) = plate.process(x, x, PlateSettings { size, ..settings(10.0) });
            assert!(l.is_finite() && r.is_finite() && l.abs() < 10.0 && r.abs() < 10.0, "at {t} s: {l}, {r}");
        }
    }

    #[test]
    fn stereo_sides_differ() {
        let out = impulse_response(2.0, 1.0);
        let differ = out.iter().filter(|(l, r)| (l - r).abs() > 1e-4).count();
        assert!(differ > out.len() / 2);
    }

    #[test]
    fn predelay_holds_the_reverb_back() {
        let mut plate = Plate::new(RATE);
        let s = PlateSettings { predelay_ms: 100.0, ..settings(2.0) };
        let first_sound = (0..RATE as usize)
            .position(|i| {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let (l, r) = plate.process(x, x, s);
                l != 0.0 || r != 0.0
            })
            .unwrap();
        assert!(first_sound >= (0.1 * RATE) as usize, "first sound at {first_sound}");
    }

    #[test]
    fn clear_empties_the_tank() {
        let mut plate = Plate::new(RATE);
        plate.process(1.0, 1.0, settings(5.0));
        for _ in 0..1000 {
            plate.process(0.0, 0.0, settings(5.0));
        }
        plate.clear();
        assert_eq!(plate.process(0.0, 0.0, settings(5.0)), (0.0, 0.0));
    }
}
