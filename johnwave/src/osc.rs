//! The morphing oscillator: sine → triangle → saw → square, bent by Skew.
//!
//! The waves are phase-aligned, so they all start at 0 and rise together and their
//! fundamentals line up. That way a crossfade between two neighbouring shapes never
//! partially cancels and sounds thin. Saw and square use PolyBLEP to cut aliasing at
//! their jumps. Every shape is scaled to the same RMS level, so turning Morph changes
//! the timbre, not the volume.
//!
//! Skew bends the cycle. At 50% nothing changes. Otherwise the first half of each
//! shape is squeezed into `skew` of the cycle and the second half is stretched over
//! the rest. On the square that's pulse width; the triangle leans toward a ramp and
//! the sine tilts. A lopsided wave has a DC offset (it sits above or below 0 on
//! average), so that is taken back out, and the shape is scaled down if needed so its
//! peaks stay within ±1. That makes strong skews a little quieter, as on analog synths.

use std::f32::consts::{FRAC_2_PI, TAU};

/// RMS of the triangle and saw (1/√3). Every shape is scaled to this level, which also
/// keeps all peaks within ±1.
const TARGET_RMS: f32 = 0.577_350_3;
const SINE_GAIN: f32 = TARGET_RMS / std::f32::consts::FRAC_1_SQRT_2; // ≈ 0.816
const SQUARE_GAIN: f32 = TARGET_RMS; // a square's RMS is 1

/// Skew's range. Past this, a pulse gets so thin it nearly vanishes.
pub const MIN_SKEW: f32 = 0.05;
pub const MAX_SKEW: f32 = 0.95;
/// The skew that leaves every shape as it is.
pub const CENTER_SKEW: f32 = 0.5;

#[derive(Default)]
pub struct MorphOsc {
    /// Position in the current cycle, always in `[0, 1)`.
    phase: f32,
    /// Smoothing still owed to the next sample after a sync restart (see `next`).
    carry: f32,
}

impl MorphOsc {
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.carry = 0.0;
    }

    /// Where in the cycle it is (0..1).
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Jump to a point in the cycle (0..1). Osc 2 uses this to start each note at a
    /// random point, so two oscillators at the same pitch don't always line up the same way.
    pub fn set_phase(&mut self, phase: f32) {
        self.phase = wrap(phase);
    }

    /// Produce one sample and advance the phase.
    ///
    /// `morph` runs 0..=1: 0 = sine, ⅓ = triangle, ⅔ = saw, 1 = square, crossfading in between.
    /// `skew` is `MIN_SKEW..=MAX_SKEW`, 0.5 = unbent.
    ///
    /// Also returns whether this oscillator started a new cycle on the way to the next
    /// sample, and if so how far past that point the next sample is, as a fraction of a
    /// sample (0..1). That's what hard sync passes on to the other oscillator.
    ///
    /// `sync` is `None` normally. For hard sync it's the leading oscillator's report
    /// from the same sample: when that one started a new cycle, this one restarts its
    /// cycle at the same moment.
    /// The restart is a sudden jump in the wave, which would alias, so it gets the same
    /// PolyBLEP smoothing as the saw and square's own jumps: half on this sample, half
    /// on the next.
    pub fn next(
        &mut self,
        freq: f32,
        sample_rate: f32,
        morph: f32,
        skew: f32,
        sync: Option<f32>,
    ) -> (f32, Option<f32>) {
        // Phase advance per sample. Clamped below Nyquist so PolyBLEP stays valid.
        let dt = (freq / sample_rate).clamp(0.0, 0.49);
        let mut out = shape(self.phase, dt, morph, skew) + std::mem::take(&mut self.carry);

        match sync {
            Some(f) if dt > 0.0 => {
                // `f` of a sample is left after the restart, so the restart came `1 − f`
                // of a sample after this one. The wave jumps from where it had got to
                // by then to the start of the cycle.
                let f = f.clamp(0.0, 1.0);
                let start = shape(0.0, 0.0, morph, skew);
                let jump = start - shape(wrap(self.phase + (1.0 - f) * dt), 0.0, morph, skew);
                // The square already jumps at the start of every cycle, and `shape`
                // smooths the sample after that itself. Only the rest is owed there.
                let own_jump = start - shape(1.0 - 1e-6, 0.0, morph, skew);
                // `poly_blep`'s two halves, for a jump of height `jump` (theirs is 2).
                out += 0.5 * jump * f * f;
                self.carry = -0.5 * (jump - own_jump) * (1.0 - f) * (1.0 - f);
                self.phase = (f * dt).min(0.999_999);
                (out, Some(f))
            }
            _ => {
                self.phase += dt;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                    // How far past the new cycle's start the next sample is, in samples.
                    (out, Some(self.phase / dt))
                } else {
                    (out, None)
                }
            }
        }
    }
}

/// Ring mod's level boost. Two waves at the target RMS multiplied together come out at
/// about RMS², so this brings them back to roughly the level of a single shape.
pub const RING_GAIN: f32 = 1.0 / TARGET_RMS; // √3

/// Where the ring mod's DC blocker starts cutting, in Hz. Well below anything audible.
const RING_DC_HZ: f32 = 10.0;

/// Ring mod: osc 1 × osc 2. That gives the sum and difference of their frequencies
/// instead of either one, which is where its bell-like, metallic sound comes from.
///
/// When the two share a pitch, or harmonics, the product sits partly above 0 on
/// average (a DC offset), which would thump as notes start and stop. A gentle one-pole
/// high-pass at `RING_DC_HZ` takes that back out.
#[derive(Default)]
pub struct Ring {
    /// The last input and output, for the high-pass.
    last_in: f32,
    last_out: f32,
}

impl Ring {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The high-pass's feedback for `sample_rate`. Work it out once per sample and
    /// share it between the copies.
    pub fn coefficient(sample_rate: f32) -> f32 {
        1.0 - TAU * RING_DC_HZ / sample_rate
    }

    /// One sample of `a` × `b`, at about the level of a single shape.
    pub fn next(&mut self, a: f32, b: f32, coefficient: f32) -> f32 {
        let x = a * b * RING_GAIN;
        let y = x - self.last_in + coefficient * self.last_out;
        self.last_in = x;
        self.last_out = y;
        y
    }
}

/// The morph blend at phase `p`. A pure function, so it's easy to test, and the plugin
/// window uses it to draw the wave (with `dt = 0`, which skips the PolyBLEP smoothing).
pub fn shape(p: f32, dt: f32, morph: f32, skew: f32) -> f32 {
    let w = skew.clamp(MIN_SKEW, MAX_SKEW);
    // The bent phase the shapes are read at. The jumps still happen in real phase `p`
    // (at 0 and at `w`), which is where their PolyBLEP goes.
    let q = warp(p, w);

    // Split 0..=1 into three segments: [sine→tri], [tri→saw], [saw→square].
    let pos = morph.clamp(0.0, 1.0) * 3.0;
    let i = (pos as usize).min(2);
    let t = pos - i as f32;

    // Only calculate the two shapes being blended.
    let (a, b) = match i {
        0 => (sine(q, w), triangle(q, w)),
        1 => (triangle(q, w), saw(p, q, dt, w)),
        _ => (saw(p, q, dt, w), square(p, dt, w)),
    };
    a + (b - a) * t
}

/// Squeeze the first half of the cycle into `0..w` and stretch the second over `w..1`.
/// At `w = 0.5` it returns `p` exactly.
fn warp(p: f32, w: f32) -> f32 {
    if p < w {
        0.5 * p / w
    } else {
        0.5 + 0.5 * (p - w) / (1.0 - w)
    }
}

/// Take a bent shape's DC offset `dc` back out, then scale it down if its peaks (it
/// spanned ±`peak` before) would now pass ±1. At `w = 0.5`, `dc` is 0 and nothing changes.
fn recentre(x: f32, dc: f32, peak: f32) -> f32 {
    (x - dc) * (1.0 / (peak + dc.abs())).min(1.0)
}

fn sine(q: f32, w: f32) -> f32 {
    // The positive half lasts `w` of the cycle and the negative half the rest. Each
    // half-sine averages 2/π of its peak.
    let dc = SINE_GAIN * FRAC_2_PI * (2.0 * w - 1.0);
    recentre((q * TAU).sin() * SINE_GAIN, dc, SINE_GAIN)
}

/// Peaks at q = ¼ and troughs at q = ¾, like the sine. Its kinks alias only a little
/// (harmonics fall off as 1/n²), so it's left naive for now.
fn triangle(q: f32, w: f32) -> f32 {
    let r = wrap(q + 0.25);
    // The positive half (averaging ½) lasts `w` and the negative half the rest.
    recentre(1.0 - 4.0 * (r - 0.5).abs(), w - 0.5, 1.0)
}

/// Rising saw, shifted so it crosses 0 at q = 0 and drops at q = ½ (real phase `w`).
fn saw(p: f32, q: f32, dt: f32, w: f32) -> f32 {
    let naive = 2.0 * wrap(q + 0.5) - 1.0;
    // The 0..1 half lasts `w` and the −1..0 half the rest.
    let dc = w - 0.5;
    recentre(naive - poly_blep(after_jump(p, w), dt), dc, 1.0)
}

/// +1 for the first `w` of the cycle, −1 for the rest.
fn square(p: f32, dt: f32, w: f32) -> f32 {
    let naive = if p < w { 1.0 } else { -1.0 };
    let dc = SQUARE_GAIN * (2.0 * w - 1.0);
    let x = (naive + poly_blep(p, dt) - poly_blep(after_jump(p, w), dt)) * SQUARE_GAIN;
    recentre(x, dc, SQUARE_GAIN)
}

/// PolyBLEP correction for a jump at t = 0 (t is phase in 0..1, dt is the phase step).
/// Smooths the jump over one sample on each side, which removes most aliasing cheaply.
fn poly_blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        0.0
    } else if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

/// How far past the jump at real phase `w` the cycle is (0..1), for its PolyBLEP.
/// Written as `p + (1 − w)` rather than `p − w`, so at w = ½ it rounds exactly as it
/// did before Skew existed.
fn after_jump(p: f32, w: f32) -> f32 {
    wrap(p + (1.0 - w))
}

fn wrap(x: f32) -> f32 {
    x - x.floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn render(freq: f32, morph: f32, n: usize) -> Vec<f32> {
        render_s(freq, morph, CENTER_SKEW, n)
    }

    fn render_s(freq: f32, morph: f32, skew: f32, n: usize) -> Vec<f32> {
        let mut osc = MorphOsc::default();
        (0..n).map(|_| osc.next(freq, SR, morph, skew, None).0).collect()
    }

    fn mean(xs: &[f32]) -> f32 {
        xs.iter().sum::<f32>() / xs.len() as f32
    }

    const SKEWS: [f32; 5] = [MIN_SKEW, 0.2, CENTER_SKEW, 0.8, MAX_SKEW];

    fn rms(xs: &[f32]) -> f32 {
        (xs.iter().map(|x| x * x).sum::<f32>() / xs.len() as f32).sqrt()
    }

    #[test]
    fn stays_in_range_for_all_morphs_and_pitches() {
        for &freq in &[20.0, 110.0, 440.0, 2_000.0, 8_000.0, 20_000.0] {
            for step in 0..=20 {
                let morph = step as f32 / 20.0;
                for x in render(freq, morph, 4_800) {
                    assert!(x.abs() <= 1.0 + 1e-4, "freq {freq} morph {morph}: {x}");
                }
            }
        }
    }

    #[test]
    fn endpoints_are_sine_and_square() {
        for (i, &x) in render(100.0, 0.0, 480).iter().enumerate() {
            let expected = (i as f32 * 100.0 / SR * TAU).sin() * SINE_GAIN;
            assert!((x - expected).abs() < 1e-3);
        }
        // At a low pitch, the square sits at ±level except right at the edges.
        let sq = render(100.0, 1.0, 480);
        assert!((sq[120] - SQUARE_GAIN).abs() < 1e-4);
        assert!((sq[360] + SQUARE_GAIN).abs() < 1e-4);
    }

    #[test]
    fn loudness_is_even_across_the_morph_range() {
        // One full second at 100 Hz = exactly 100 cycles.
        let n = SR as usize;
        for step in 0..=12 {
            let morph = step as f32 / 12.0;
            let level = rms(&render(100.0, morph, n));
            assert!(
                (level - TARGET_RMS).abs() / TARGET_RMS < 0.12,
                "morph {morph}: rms {level}"
            );
        }
    }

    #[test]
    fn phase_wraps_and_stays_in_range() {
        let mut osc = MorphOsc::default();
        for _ in 0..100_000 {
            osc.next(13_000.0, SR, 0.5, CENTER_SKEW, None);
            assert!((0.0..1.0).contains(&osc.phase));
        }
    }

    #[test]
    fn poly_blep_reduces_the_jump() {
        // Naive saw jumps by 2.0 between two samples. The BLEP version should step less.
        let dt = 1_000.0 / SR;
        let before = saw(0.5 - dt * 0.5, 0.5 - dt * 0.5, dt, CENTER_SKEW);
        let after = saw(0.5 + dt * 0.5, 0.5 + dt * 0.5, dt, CENTER_SKEW);
        assert!((before - after).abs() < 1.5);
    }

    #[test]
    fn centre_skew_matches_the_unbent_shapes() {
        // The shapes exactly as they were before Skew existed.
        fn old(p: f32, dt: f32, morph: f32) -> f32 {
            let pos = morph * 3.0;
            let i = (pos as usize).min(2);
            let t = pos - i as f32;
            let sine = (p * TAU).sin() * SINE_GAIN;
            let tri = triangle(p, CENTER_SKEW);
            let tt = wrap(p + 0.5);
            let saw = 2.0 * tt - 1.0 - poly_blep(tt, dt);
            let naive = if p < 0.5 { 1.0 } else { -1.0 };
            let sq = (naive + poly_blep(p, dt) - poly_blep(wrap(p + 0.5), dt)) * SQUARE_GAIN;
            let (a, b) = match i {
                0 => (sine, tri),
                1 => (tri, saw),
                _ => (saw, sq),
            };
            a + (b - a) * t
        }
        let dt = 440.0 / SR;
        for step in 0..=12 {
            let morph = step as f32 / 12.0;
            for k in 0..1_000 {
                let p = k as f32 / 1_000.0;
                assert_eq!(shape(p, dt, morph, CENTER_SKEW), old(p, dt, morph), "morph {morph} p {p}");
            }
        }
    }

    #[test]
    fn every_skew_stays_in_range_without_dc() {
        // 1 second at 100 Hz = exactly 100 cycles, so the mean is the DC offset.
        let n = SR as usize;
        for &skew in &SKEWS {
            for step in 0..=12 {
                let morph = step as f32 / 12.0;
                for &freq in &[100.0, 2_000.0, 12_000.0] {
                    for x in render_s(freq, morph, skew, 4_800) {
                        assert!(x.abs() <= 1.0 + 1e-4, "skew {skew} morph {morph} freq {freq}: {x}");
                    }
                }
                let dc = mean(&render_s(100.0, morph, skew, n));
                assert!(dc.abs() < 0.01, "skew {skew} morph {morph}: dc {dc}");
            }
        }
    }

    #[test]
    fn square_skew_sets_how_long_it_stays_high() {
        // 100 Hz = 480 samples a cycle. At 25% it is high for the first 120.
        let sq = render_s(100.0, 1.0, 0.25, 480);
        let high = sq.iter().filter(|&&x| x > 0.0).count();
        assert!((high as i32 - 120).abs() <= 2, "high for {high} samples");
    }

    #[test]
    fn bending_never_makes_it_louder() {
        let n = SR as usize;
        for &skew in &SKEWS {
            for step in 0..=12 {
                let morph = step as f32 / 12.0;
                let level = rms(&render_s(100.0, morph, skew, n));
                assert!(level < TARGET_RMS * 1.12, "skew {skew} morph {morph}: rms {level}");
                assert!(level > TARGET_RMS * 0.25, "skew {skew} morph {morph}: rms {level}");
            }
        }
    }

    /// Osc 2 hard-synced to osc 1: osc 1 at `freq`, osc 2 at `ratio` times that.
    fn render_synced(freq: f32, ratio: f32, morph: f32, n: usize) -> Vec<f32> {
        let (mut lead, mut follow) = (MorphOsc::default(), MorphOsc::default());
        (0..n)
            .map(|_| {
                let (_, wrapped) = lead.next(freq, SR, 0.0, CENTER_SKEW, None);
                follow.next(freq * ratio, SR, morph, CENTER_SKEW, wrapped).0
            })
            .collect()
    }

    #[test]
    fn reports_where_each_new_cycle_starts() {
        // 1000 Hz at 48 kHz = 48 samples a cycle, so a new cycle every 48 samples, each
        // landing right on a sample (nothing left over past it).
        let mut osc = MorphOsc::default();
        let starts: Vec<(usize, f32)> = (0..200)
            .filter_map(|i| osc.next(1_000.0, SR, 0.0, CENTER_SKEW, None).1.map(|f| (i, f)))
            .collect();
        assert_eq!(starts.len(), 4);
        for pair in starts.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, 48);
        }
        for (_, f) in starts {
            assert!(f < 1e-3 || f > 1.0 - 1e-3, "leftover {f}");
        }
    }

    #[test]
    fn synced_osc_repeats_at_the_leading_pitch() {
        // Osc 1 at 100 Hz (480 samples a cycle) and osc 2 at 1.37× that. Synced, osc 2
        // starts over with every osc 1 cycle, so its wave repeats every 480 samples
        // instead of every 350.
        for &morph in &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0] {
            let out = render_synced(100.0, 1.37, morph, 480 * 4);
            for k in 480..480 * 3 {
                assert!((out[k] - out[k + 480]).abs() < 0.02, "morph {morph} k {k}");
            }
        }
    }

    #[test]
    fn synced_osc_stays_in_range() {
        for &freq in &[55.0, 440.0, 3_000.0] {
            for &ratio in &[0.6, 1.0, 1.37, 2.5, 7.9] {
                for step in 0..=6 {
                    let morph = step as f32 / 6.0;
                    for x in render_synced(freq, ratio, morph, 4_800) {
                        assert!(x.abs() <= 1.0 + 1e-3, "freq {freq} ratio {ratio} morph {morph}: {x}");
                    }
                }
            }
        }
    }

    #[test]
    fn sync_restarts_are_smoothed() {
        // A synced sine at 2.25× its leader restarts at its peak, and a square at 1.75×
        // restarts while low, so each restart is a sudden jump. (The square's jump is
        // also where its own cycle starts, which `shape` already half smooths.) With the
        // smoothing, no step between two samples is the full size of a jump.
        fn biggest_step(xs: &[f32]) -> f32 {
            xs.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
        }
        let freq = 110.0;
        for &(morph, ratio) in &[(0.0, 2.25), (1.0, 1.75)] {
            let smoothed = biggest_step(&render_synced(freq, ratio, morph, 4_800));
            // The same, restarting without any smoothing.
            let (mut lead, mut phase2) = (MorphOsc::default(), 0.0_f32);
            let dt2 = freq * ratio / SR;
            let raw: Vec<f32> = (0..4_800)
                .map(|_| {
                    let x = shape(phase2, 0.0, morph, CENTER_SKEW);
                    phase2 = match lead.next(freq, SR, 0.0, CENTER_SKEW, None).1 {
                        Some(f) => f * dt2,
                        None => wrap(phase2 + dt2),
                    };
                    x
                })
                .collect();
            let raw = biggest_step(&raw);
            assert!(smoothed < raw * 0.8, "morph {morph}: smoothed {smoothed}, raw {raw}");
        }
    }

    #[test]
    fn ring_is_about_as_loud_as_one_shape_without_dc() {
        // 1 second: osc 1 at 100 Hz and osc 2 at 1.5× and 1× (the same pitch, where the
        // product sits above 0 on average before the DC blocker).
        let n = SR as usize;
        let coefficient = Ring::coefficient(SR);
        for &ratio in &[1.0, 1.5] {
            for step in 0..=3 {
                let morph = step as f32 / 3.0;
                let (a, b) = (render(100.0, morph, n), render(100.0 * ratio, morph, n));
                let mut ring = Ring::default();
                let out: Vec<f32> = a.iter().zip(&b).map(|(&a, &b)| ring.next(a, b, coefficient)).collect();
                // Skip the first tenth of a second, while the DC blocker settles.
                let settled = &out[n / 10..];
                let dc = mean(settled);
                assert!(dc.abs() < 0.01, "ratio {ratio} morph {morph}: dc {dc}");
                // At the same pitch, two squares that start together multiply to a
                // constant, which the DC blocker takes out entirely. So the level is
                // only checked when they're apart.
                if ratio == 1.0 {
                    continue;
                }
                let level = rms(settled);
                assert!(
                    level > TARGET_RMS * 0.5 && level < TARGET_RMS * 1.8,
                    "ratio {ratio} morph {morph}: rms {level}"
                );
            }
        }
    }

    #[test]
    fn triangle_leans_toward_a_ramp() {
        // At skew 0.8 the triangle's peak moves from ¼ of the way through to 0.4.
        let peak = (0..1_000)
            .map(|k| k as f32 / 1_000.0)
            .max_by(|&a, &b| shape(a, 0.0, 1.0 / 3.0, 0.8).total_cmp(&shape(b, 0.0, 1.0 / 3.0, 0.8)))
            .unwrap();
        assert!((peak - 0.4).abs() < 0.002, "peak at {peak}");
    }
}
