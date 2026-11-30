//! The vocoder itself: two matching filter banks and a level follower per band.
//!
//! The modulator (mono) goes through one bank of band-passes. Each band's level is
//! followed by an envelope: it rises at the Attack speed when the band gets louder and
//! falls at the Release speed when it gets quieter. The carrier (stereo) goes through a
//! second, identical bank, and each of its bands is turned up and down by the matching
//! envelope. Adding the carrier's bands back together gives the vocoded sound: the
//! carrier's pitch and tone, with the modulator's changing spectrum (its vowels) on top.
//!
//! The band centres are spaced evenly in pitch (log-spaced) from Low to High, and each
//! band is as wide as the gap to its neighbours times Width, so the bands meet at any
//! count. Formant moves the carrier's bands up or down in pitch while the modulator's
//! stay put: each vowel then lands higher or lower on the carrier, which makes the voice
//! sound smaller (up) or bigger (down) without changing the notes. Everything is sized for `MAX_BANDS` up front so the audio thread never
//! allocates.

use shared::filter::{BandPass, BandPassCoefs};

/// The most bands the bank can run.
pub const MAX_BANDS: usize = 32;

/// Overall gain on the vocoded sound at 16 bands and Width 1. A band-pass keeps only a slice of each
/// signal, and the envelope is the modulator's slice again, so the raw result is much
/// quieter than either input; this brings it back to roughly the carrier's level (see
/// the `noise_in_noise_out_at_about_the_same_level` test). With more bands each one is
/// narrower and passes less, so the gain grows in step with the count.
const MAKEUP: f32 = 12.2;
const MAKEUP_BANDS: f32 = 16.0;

/// How much quieter the bank gets per halving of Width (below 1), and louder per
/// doubling (above 1), in dB. Measured with noise in both inputs: narrower bands pass less,
/// and wider ones overlap so neighbours add up, which is why the second is steeper.
const NARROWER_DB_PER_OCTAVE: f32 = 4.1;
const WIDER_DB_PER_OCTAVE: f32 = 9.2;

/// Band `i`'s centre, of `bands` spread evenly in pitch from `low_hz` to `high_hz`: each
/// is the same step up from the one below. The window uses this too, to place the meters.
pub fn band_centre(low_hz: f32, high_hz: f32, bands: usize, i: usize) -> f32 {
    low_hz * step(low_hz, high_hz, bands).powi(i as i32)
}

/// How many times higher each band's centre is than the one below.
fn step(low_hz: f32, high_hz: f32, bands: usize) -> f32 {
    (high_hz / low_hz).powf(1.0 / (bands.max(2) - 1) as f32)
}

/// The bank's settings, read from the knobs each sample.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BankSettings {
    pub bands: usize,
    pub low_hz: f32,
    pub high_hz: f32,
    /// How wide each band is compared with the gap between bands: 1 = they just meet,
    /// less = narrower and more resonant ("robotic"), more = overlapping and smoother.
    pub width: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// How far the carrier's bands sit from the modulator's, in semitones.
    pub formant_st: f32,
}

pub struct Bank {
    modulator: [BandPass; MAX_BANDS],
    /// The carrier's bands, left and right.
    carrier: [[BandPass; MAX_BANDS]; 2],
    /// Each band's followed level.
    envelopes: [f32; MAX_BANDS],
    /// The modulator's bands, and the carrier's (the same, moved by Formant).
    coefs: [BandPassCoefs; MAX_BANDS],
    carrier_coefs: [BandPassCoefs; MAX_BANDS],
    /// How far an envelope moves toward a louder or quieter level each sample (0..1).
    attack: f32,
    release: f32,
    /// `MAKEUP` corrected for Width and the band count, so the level holds as they move.
    makeup: f32,
    /// What the coefficients were worked out for, so they're only redone when a knob
    /// moves. `None` until the first sample.
    settings: Option<BankSettings>,
    sample_rate: f32,
}

impl Bank {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            modulator: Default::default(),
            carrier: Default::default(),
            envelopes: [0.0; MAX_BANDS],
            coefs: [BandPassCoefs::default(); MAX_BANDS],
            carrier_coefs: [BandPassCoefs::default(); MAX_BANDS],
            attack: 1.0,
            release: 1.0,
            makeup: MAKEUP,
            settings: None,
            sample_rate,
        }
    }

    /// Empty every filter and envelope.
    pub fn reset(&mut self) {
        self.modulator.iter_mut().for_each(BandPass::reset);
        self.carrier.iter_mut().flatten().for_each(BandPass::reset);
        self.envelopes = [0.0; MAX_BANDS];
    }

    /// Each band's followed level, for the meters.
    pub fn levels(&self) -> &[f32] {
        let bands = self.settings.map_or(0, |s| s.bands);
        &self.envelopes[..bands]
    }

    /// Redo the band centres and widths, and the envelope speeds, for new settings.
    fn configure(&mut self, s: BankSettings) {
        let bands = s.bands.clamp(2, MAX_BANDS);
        // Widths are in octaves, so the step between centres, in octaves, sets the width.
        let octaves = step(s.low_hz, s.high_hz, bands).log2() * s.width;
        // The Q of a band `octaves` wide (centre over the width between its edges).
        let wide = 2f32.powf(octaves);
        let q = wide.sqrt() / (wide - 1.0);
        let shift = 2f32.powf(s.formant_st / 12.0);
        for i in 0..bands {
            let centre = band_centre(s.low_hz, s.high_hz, bands, i);
            self.coefs[i] = BandPassCoefs::new(centre, q, self.sample_rate);
            // Bands pushed past the top of the sample rate are held just below it.
            self.carrier_coefs[i] = BandPassCoefs::new(centre * shift, q, self.sample_rate);
        }
        // One-pole followers: the fraction of the gap closed each sample, so that the
        // envelope gets about 63% of the way there in the given time.
        let speed = |ms: f32| 1.0 - (-1000.0 / (ms.max(0.1) * self.sample_rate)).exp();
        self.attack = speed(s.attack_ms);
        self.release = speed(s.release_ms);
        let width_octaves = s.width.log2();
        let per_octave = if width_octaves < 0.0 { NARROWER_DB_PER_OCTAVE } else { WIDER_DB_PER_OCTAVE };
        self.makeup = MAKEUP * 10f32.powf(-width_octaves * per_octave / 20.0) * bands as f32 / MAKEUP_BANDS;
        self.settings = Some(BankSettings { bands, ..s });
    }

    /// Vocode one sample: the modulator (mono) shapes the carrier (stereo).
    pub fn process(&mut self, modulator: f32, carrier: [f32; 2], settings: BankSettings) -> [f32; 2] {
        if self.settings != Some(settings) {
            self.configure(settings);
        }
        let bands = self.settings.map_or(0, |s| s.bands);
        let mut out = [0.0; 2];
        for b in 0..bands {
            let level = self.modulator[b].process(modulator, self.coefs[b]).abs();
            let env = &mut self.envelopes[b];
            let speed = if level > *env { self.attack } else { self.release };
            *env += (level - *env) * speed;
            for (ch, out) in out.iter_mut().enumerate() {
                *out += self.carrier[ch][b].process(carrier[ch], self.carrier_coefs[b]) * *env;
            }
        }
        out.map(|o| o * self.makeup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn settings() -> BankSettings {
        BankSettings {
            bands: 16,
            low_hz: 100.0,
            high_hz: 8_000.0,
            width: 1.0,
            attack_ms: 5.0,
            release_ms: 50.0,
            formant_st: 0.0,
        }
    }

    /// A repeatable noise source (a small xorshift), so tests don't need a random crate.
    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    /// Run one second through the bank, returning the output's RMS over the second half.
    fn run(s: BankSettings, mut modulator: impl FnMut(usize) -> f32, mut carrier: impl FnMut(usize) -> f32) -> (Bank, f32) {
        let mut bank = Bank::new(SR);
        let n = SR as usize;
        let mut sum = 0.0;
        for i in 0..n {
            let c = carrier(i);
            let [l, _] = bank.process(modulator(i), [c, c], s);
            if i >= n / 2 {
                sum += l * l;
            }
        }
        (bank, (sum / (n / 2) as f32).sqrt())
    }

    #[test]
    fn a_silent_modulator_gives_silence() {
        let mut noise = Noise(1);
        let (_, rms) = run(settings(), |_| 0.0, |_| noise.next());
        assert!(rms < 1e-6, "{rms}");
    }

    #[test]
    fn a_sine_lights_up_its_own_band_most() {
        let s = settings();
        // The 6th band's centre.
        let centre = band_centre(s.low_hz, s.high_hz, s.bands, 5);
        let mut noise = Noise(2);
        let (bank, _) = run(s, |i| (i as f32 * centre / SR * TAU).sin(), |_| noise.next());
        let levels = bank.levels();
        let loudest = (0..levels.len()).max_by(|&a, &b| levels[a].total_cmp(&levels[b])).unwrap();
        assert_eq!(loudest, 5, "{levels:?}");
        // Its neighbours pick up some, and it falls away fast further off.
        assert!(levels[3] < levels[5] * 0.2, "{levels:?}");
        assert!(levels[7] < levels[5] * 0.2, "{levels:?}");
        assert!(levels[1] < levels[5] * 0.05, "{levels:?}");
        assert!(levels[9] < levels[5] * 0.05, "{levels:?}");
    }

    /// The output's level in dB compared with the input's, with noise as both signals.
    fn noise_level_db(s: BankSettings) -> f32 {
        let mut m = Noise(3);
        let mut c = Noise(4);
        let (_, rms) = run(s, |_| m.next(), |_| c.next());
        let input_rms = 1.0 / 3f32.sqrt();
        20.0 * (rms / input_rms).log10()
    }

    #[test]
    fn noise_in_noise_out_at_about_the_same_level() {
        // With noise as both signals, the vocoder passes the carrier's level through
        // roughly unchanged, at every Width, band count and Formant.
        for width in [0.25, 0.35, 0.5, 0.7, 1.0, 1.4, 2.0, 2.8, 4.0] {
            let db = noise_level_db(BankSettings { width, ..settings() });
            assert!(db.abs() < 2.0, "width {width}: {db:.1} dB");
        }
        for bands in [8, 12, 16, 24, 32] {
            let db = noise_level_db(BankSettings { bands, ..settings() });
            assert!(db.abs() < 2.0, "{bands} bands: {db:.1} dB");
        }
        // Formant gets a little more room: moving the carrier's bands down an octave
        // halves their width in Hz, so white noise (the same energy at every Hz) loses
        // up to 3 dB. Real carriers have more energy low down, which evens it out.
        for formant_st in [-12.0, -5.0, 5.0, 12.0] {
            let db = noise_level_db(BankSettings { formant_st, ..settings() });
            assert!(db.abs() < 3.0, "formant {formant_st}: {db:.1} dB");
        }
    }

    #[test]
    fn formant_moves_where_the_carrier_is_let_through() {
        // A modulator sine lights one band. With Formant up an octave, the carrier comes
        // through an octave higher: a carrier sine there passes, and one at the original
        // pitch comes out far quieter (it only meets the edges of other bands).
        let s = BankSettings { formant_st: 12.0, ..settings() };
        let centre = band_centre(s.low_hz, s.high_hz, s.bands, 5);
        let sine = |hz: f32| move |i: usize| (i as f32 * hz / SR * TAU).sin();
        let (_, shifted) = run(s, sine(centre), sine(centre * 2.0));
        let (_, original) = run(s, sine(centre), sine(centre));
        assert!(shifted > original * 4.0, "shifted {shifted}, original {original}");
    }
}
