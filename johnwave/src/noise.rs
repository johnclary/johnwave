//! The noise source: a hiss with no pitch, mixed in after the oscillators.
//!
//! *White* noise is a fresh random number every sample. That spreads its energy evenly
//! over every frequency, so it sounds bright and hissy. The Color knob tilts it:
//!
//! - **Left (dark):** less and less of the highs, down to a muffled rumble (like the
//!   pink and brown noise on old synths, but continuous).
//! - **Centre:** plain white noise.
//! - **Right (bright):** less and less of the lows, up to a thin, airy hiss.
//!
//! It does this with one simple filter that splits the noise into lows and highs at
//! `PIVOT_HZ`, then turns one half down. Turning half of it down makes it quieter, so
//! the result is scaled back up to the same loudness (see `makeup`), and Color changes
//! only the tone.

use shared::memo::Memo;

/// Where the Color knob splits the noise into lows and highs.
const PIVOT_HZ: f32 = 1_000.0;

/// One voice's noise generator.
pub struct Noise {
    /// State of a tiny random number generator (xorshift). Never 0, where it'd get stuck.
    rng: u32,
    /// The low half: the noise through a gentle low-pass (one pole) at `PIVOT_HZ`.
    low: f32,
    /// Remembers the low-pass's step size, which only depends on the sample rate.
    step: Memo,
}

impl Default for Noise {
    fn default() -> Self {
        Self { rng: 0x9E37_79B9, low: 0.0, step: Memo::default() }
    }
}

impl Noise {
    /// Stir `seed` into the generator, so each voice of a chord hisses differently (if
    /// they all made the same noise, a chord's noise would just be louder, not fuller).
    /// A seed of 0 changes nothing, and the noise carries on from where it was.
    pub fn stir(&mut self, seed: u64) {
        let mixed = (seed as u32 ^ (seed >> 32) as u32).wrapping_mul(0x85EB_CA6B);
        self.rng ^= mixed;
        if self.rng == 0 {
            self.rng = 1;
        }
    }

    /// The next sample. `color` is −1 (dark) to 1 (bright), with white at 0.
    /// About as loud as a sine wave from an oscillator.
    pub fn next(&mut self, color: f32, sample_rate: f32) -> f32 {
        // A random number from −1 to 1, evenly spread.
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        let white = (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0;

        // Split into lows and highs: `low` follows the noise slowly, and whatever it
        // misses is the highs. Added back together they're the white noise again.
        let a = self.step.get(sample_rate, coefficient);
        self.low += a * (white - self.low);
        let high = white - self.low;

        // Turn one half down: the highs for dark, the lows for bright.
        let color = color.clamp(-1.0, 1.0);
        let (low_gain, high_gain) = if color < 0.0 { (1.0, 1.0 + color) } else { (1.0 - color, 1.0) };
        (self.low * low_gain + high * high_gain) * makeup(a, low_gain, high_gain) * LEVEL
    }
}

/// White noise from −1 to 1 has an RMS level of 1/√3 (0.58), a bit quieter than a full
/// sine's 0.71. This brings it up to match.
const LEVEL: f32 = 1.224_744_9; // √(3/2)

/// The low-pass's step size: how far `low` moves towards the input each sample.
fn coefficient(sample_rate: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * PIVOT_HZ / sample_rate).exp()
}

/// How much to scale the tilted noise by so it's as loud as the white noise was.
///
/// The output is `high_gain × white + (low_gain − high_gain) × low`. For white noise
/// through this filter, `low`'s power is `a / (2 − a)` of the input's, and its overlap
/// with the input is `a`. Adding those up gives the output's power as a fraction of the
/// input's, and the makeup is one over its square root.
fn makeup(a: f32, low_gain: f32, high_gain: f32) -> f32 {
    let d = low_gain - high_gain;
    let power = high_gain * high_gain + 2.0 * high_gain * d * a + d * d * a / (2.0 - a);
    1.0 / power.max(1e-6).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// RMS level and brightness (RMS of the sample-to-sample change) of a second of noise.
    fn measure(color: f32) -> (f32, f32) {
        let mut noise = Noise::default();
        let out: Vec<f32> = (0..SR as usize).map(|_| noise.next(color, SR)).collect();
        let rms = |xs: &mut dyn Iterator<Item = f32>| {
            let (sum, n) = xs.fold((0.0, 0), |(s, n), x| (s + x * x, n + 1));
            (sum / n as f32).sqrt()
        };
        let level = rms(&mut out.iter().copied());
        let bright = rms(&mut out.windows(2).map(|w| w[1] - w[0]));
        (level, bright)
    }

    #[test]
    fn color_changes_the_tone_but_not_the_loudness() {
        let sine_rms = std::f32::consts::FRAC_1_SQRT_2;
        let mut last_bright = 0.0;
        for color in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let (level, bright) = measure(color);
            assert!((level / sine_rms - 1.0).abs() < 0.05, "color {color}: level {level}");
            assert!(bright > last_bright, "color {color}: brightness {bright} after {last_bright}");
            last_bright = bright;
        }
    }

    #[test]
    fn stirred_voices_make_different_noise() {
        let mut a = Noise::default();
        let mut b = Noise::default();
        a.stir(1);
        b.stir(2);
        let same = (0..100).filter(|_| a.next(0.0, SR) == b.next(0.0, SR)).count();
        assert!(same < 5);
    }
}
