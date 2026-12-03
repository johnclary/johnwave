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
}

impl MorphOsc {
    pub fn reset(&mut self) {
        self.phase = 0.0;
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
    pub fn next(&mut self, freq: f32, sample_rate: f32, morph: f32, skew: f32) -> f32 {
        // Phase advance per sample. Clamped below Nyquist so PolyBLEP stays valid.
        let dt = (freq / sample_rate).clamp(0.0, 0.49);
        let out = shape(self.phase, dt, morph, skew);

        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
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
        (0..n).map(|_| osc.next(freq, SR, morph, skew)).collect()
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
            osc.next(13_000.0, SR, 0.5, CENTER_SKEW);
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
