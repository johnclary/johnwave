//! johnverb's two filters, run in series on the reverb only (never the dry sound).
//!
//! Where they sit is a switch (`FilterPlace`):
//! - **Pre**: on the mono signal going into the plate. It shapes what gets reverberated:
//!   drive feeds saturation into the plate, and cutoff sweeps get smeared into the tail.
//! - **Post**: on the plate's stereo output. It shapes the tail itself, and cutoff
//!   sweeps act at once on everything that's ringing.
//!
//! With drive at 0 and the knobs still, the two sound the same: the plate is linear, so
//! the order doesn't matter. The difference is drive, and how moving the knobs feels.
//!
//! Each filter has its own ON switch, which fades (`SwitchFade`) instead of clicking.
//! Both are off by default, so johnverb sounds unchanged until one is switched on.

use nice_plug::prelude::Enum;
use shared::filter::{Filter, FilterSlope, FilterType};

/// Where the filters sit: before or after the plate.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterPlace {
    /// On what goes into the plate.
    #[id = "pre"]
    #[name = "Pre (into the plate)"]
    Pre,
    /// On the plate's output.
    #[id = "post"]
    #[name = "Post (on the tail)"]
    Post,
}

/// One filter's settings for this sample.
#[derive(Clone, Copy)]
pub struct FilterSettings {
    /// How far switched on, 0..1 (fading between off and on).
    pub amount: f32,
    pub kind: FilterType,
    pub slope: FilterSlope,
    pub cutoff_hz: f32,
    /// 0..1.
    pub resonance: f32,
    /// 0..1.
    pub drive: f32,
}

/// The two filters, for each of up to two channels (Pre only uses the first).
#[derive(Default)]
pub struct FilterChain {
    filter1: [Filter; 2],
    filter2: [Filter; 2],
}

impl FilterChain {
    /// One sample of `channel` (0 or 1) through Filter 1 then Filter 2.
    pub fn process(
        &mut self,
        channel: usize,
        x: f32,
        f1: FilterSettings,
        f2: FilterSettings,
        sample_rate: f32,
    ) -> f32 {
        let x = through(&mut self.filter1[channel], x, f1, sample_rate);
        through(&mut self.filter2[channel], x, f2, sample_rate)
    }

    /// Empty every filter (playback restarted, or Pre/Post flipped: the filters' memory
    /// belongs to the signal they were on).
    pub fn reset(&mut self) {
        for filter in self.filter1.iter_mut().chain(self.filter2.iter_mut()) {
            filter.reset();
        }
    }
}

/// `x` through one filter, blended by how far it's switched on. While fully off it's
/// skipped (and emptied, so switching it on starts it fresh), so off is exactly `x`.
fn through(filter: &mut Filter, x: f32, s: FilterSettings, sample_rate: f32) -> f32 {
    if s.amount <= 0.0 {
        filter.reset();
        return x;
    }
    let y = filter.process(x, s.kind, s.slope, s.cutoff_hz, s.resonance, s.drive, sample_rate);
    x + (y - x) * s.amount
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: f32 = 48_000.0;

    fn filter(amount: f32, kind: FilterType, cutoff_hz: f32) -> FilterSettings {
        FilterSettings { amount, kind, slope: FilterSlope::Db12, cutoff_hz, resonance: 0.0, drive: 0.0 }
    }

    fn off() -> FilterSettings {
        filter(0.0, FilterType::LowPass, 1000.0)
    }

    /// The level (RMS) of a sine at `hz` after the chain, once it has settled.
    fn level_after(f1: FilterSettings, f2: FilterSettings, hz: f32) -> f32 {
        let mut chain = FilterChain::default();
        let n = RATE as usize;
        let out: Vec<f32> = (0..n)
            .map(|i| chain.process(0, (TAU * hz * i as f32 / RATE).sin(), f1, f2, RATE))
            .collect();
        let settled = &out[n / 2..];
        (settled.iter().map(|y| y * y).sum::<f32>() / settled.len() as f32).sqrt()
    }

    #[test]
    fn off_is_exactly_transparent() {
        let mut chain = FilterChain::default();
        for i in 0..1000 {
            let x = (i as f32 * 0.37).sin();
            assert_eq!(chain.process(1, x, off(), off(), RATE), x);
        }
    }

    #[test]
    fn high_pass_cuts_the_lows_and_keeps_the_highs() {
        let hp = filter(1.0, FilterType::HighPass, 500.0);
        let sine = 1.0 / 2f32.sqrt();
        assert!(level_after(hp, off(), 50.0) < 0.1 * sine);
        assert!(level_after(hp, off(), 5000.0) > 0.9 * sine);
    }

    #[test]
    fn low_cut_and_high_cut_together_keep_the_middle() {
        let hp = filter(1.0, FilterType::HighPass, 200.0);
        let lp = filter(1.0, FilterType::LowPass, 4000.0);
        let middle = level_after(hp, lp, 1000.0);
        assert!(level_after(hp, lp, 30.0) < 0.2 * middle);
        assert!(level_after(hp, lp, 16_000.0) < 0.2 * middle);
    }

    #[test]
    fn fading_on_has_no_jump() {
        // Switching on over 10 ms: the output never leaps between samples more than the
        // sine itself does.
        let mut chain = FilterChain::default();
        let fade_len = (0.01 * RATE) as usize;
        let hz = 200.0;
        let max_step = TAU * hz / RATE * 1.5;
        let mut last = 0.0;
        for i in 0..fade_len * 3 {
            let amount = (i as f32 / fade_len as f32).min(1.0);
            let x = (TAU * hz * i as f32 / RATE).sin();
            let y = chain.process(0, x, filter(amount, FilterType::LowPass, 300.0), off(), RATE);
            assert!((y - last).abs() < max_step, "jump at sample {i}");
            last = y;
        }
    }

    #[test]
    fn maxed_out_stays_finite() {
        // Full resonance and drive, both filters, 24 dB, on loud noise.
        let wild = FilterSettings {
            amount: 1.0,
            kind: FilterType::BandPass,
            slope: FilterSlope::Db24,
            cutoff_hz: 2000.0,
            resonance: 1.0,
            drive: 1.0,
        };
        let mut chain = FilterChain::default();
        let mut seed = 1u32;
        for _ in 0..RATE as usize {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (seed as f32 / u32::MAX as f32) * 4.0 - 2.0;
            let y = chain.process(0, x, wild, wild, RATE);
            assert!(y.is_finite() && y.abs() < 100.0);
        }
    }
}
