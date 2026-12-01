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

/// The same, for when alternate bands are flipped (see `wants_flip`). Neighbours then
/// add where they meet instead of cancelling, so the bank starts out louder and grows
/// less with the band count and with Width.
const FLIP_MAKEUP: f32 = 7.75;
const FLIP_DB_PER_BAND_DOUBLING: f32 = 4.0;
const FLIP_NARROWER_DB_PER_OCTAVE: f32 = 5.6;
const FLIP_WIDER_DB_PER_OCTAVE: f32 = 0.8;

/// Where the bank stops flipping alternate bands as Width goes up, and starts again as
/// it comes down. Two points a little apart, so a Width sitting right on the line
/// doesn't flick back and forth.
const STOP_FLIPPING_ABOVE: f32 = 1.65;
const START_FLIPPING_BELOW: f32 = 1.55;

/// Whether alternate bands should be flipped upside down at this Width, given whether
/// they are now.
///
/// Where two neighbouring bands meet, the lower one lags and the upper one leads by
/// nearly half a cycle, so added as they are they cancel, leaving a notch between every
/// pair of bands: a hollow, comb-filtered sound, deeper the more bands there are.
/// Flipping alternate bands lines neighbours up so they add instead. That only holds
/// while bands mostly just meet: at wide Widths each band overlaps well into its
/// neighbours, and flipped ones start cancelling there instead. So past about 160% the
/// bands are added as they are, which is the flatter of the two up there.
pub fn wants_flip(width: f32, flipping: bool) -> bool {
    if flipping { width < STOP_FLIPPING_ABOVE } else { width < START_FLIPPING_BELOW }
}

/// Band `i`'s centre, of `bands` spread evenly in pitch from `low_hz` to `high_hz`: each
/// is the same step up from the one below.
pub fn band_centre(low_hz: f32, high_hz: f32, bands: usize, i: usize) -> f32 {
    low_hz * step(low_hz, high_hz, bands).powi(i as i32)
}

/// How many times higher each band's centre is than the one below.
fn step(low_hz: f32, high_hz: f32, bands: usize) -> f32 {
    (high_hz / low_hz).powf(1.0 / (bands.max(2) - 1) as f32)
}

/// How steeply Clarity tilts the bands at 100%, in dB per octave away from the pivot.
const CLARITY_DB_PER_OCTAVE: f32 = 6.0;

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
    /// Whether alternate carrier bands are flipped upside down (see `wants_flip`).
    pub flip: bool,
    /// How much the high bands are turned up against the low ones (0..1).
    ///
    /// A voice has most of its energy low down, and a saw has less in each band the
    /// higher it goes. The vocoder multiplies the two, so left flat the low-mid bands
    /// pile up and bury the 1–4 kHz bands that make words understandable. Clarity
    /// tilts the bands back, up to 6 dB per octave (the classic vocoder pre-emphasis),
    /// with the overall level held.
    pub clarity: f32,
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
    /// Each band's gain from Clarity.
    tilt: [f32; MAX_BANDS],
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

/// The overall gain that brings the bank back to about the carrier's level, for these
/// settings (see `MAKEUP`).
fn makeup(bands: usize, width: f32, flip: bool) -> f32 {
    let width_octaves = width.log2();
    let band_doublings = (bands as f32 / MAKEUP_BANDS).log2();
    let (base, per_band_doubling, narrower, wider) = if flip {
        (FLIP_MAKEUP, FLIP_DB_PER_BAND_DOUBLING, FLIP_NARROWER_DB_PER_OCTAVE, FLIP_WIDER_DB_PER_OCTAVE)
    } else {
        // Growing in step with the count is 6 dB per doubling.
        (MAKEUP, 20.0 * 2f32.log10(), NARROWER_DB_PER_OCTAVE, WIDER_DB_PER_OCTAVE)
    };
    let per_octave = if width_octaves < 0.0 { narrower } else { wider };
    let db = band_doublings * per_band_doubling - width_octaves * per_octave;
    base * 10f32.powf(db / 20.0)
}

impl Bank {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            modulator: Default::default(),
            carrier: Default::default(),
            envelopes: [0.0; MAX_BANDS],
            coefs: [BandPassCoefs::default(); MAX_BANDS],
            carrier_coefs: [BandPassCoefs::default(); MAX_BANDS],
            tilt: [1.0; MAX_BANDS],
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
        // dB per octave as a power of the frequency ratio: 6 dB per octave is a ratio of
        // about 2 per octave, so the gain is the ratio itself raised to this.
        let tilt_power = s.clarity * CLARITY_DB_PER_OCTAVE / (20.0 * 2f32.log10());
        for i in 0..bands {
            let centre = band_centre(s.low_hz, s.high_hz, bands, i);
            // Measured from the lowest band; where from doesn't matter, as the level is
            // put back below.
            self.tilt[i] = (centre / s.low_hz).powf(tilt_power);
            self.coefs[i] = BandPassCoefs::new(centre, q, self.sample_rate);
            // Bands pushed past the top of the sample rate are held just below it.
            self.carrier_coefs[i] = BandPassCoefs::new(centre * shift, q, self.sample_rate);
        }
        // Turning the high bands up makes everything louder, so scale all the gains back
        // until their total power is what it was flat. That holds a voice's level within
        // about 1.5 dB from 0 to 100% (see `clarity_holds_a_voices_level`), while
        // much brighter sounds like white noise still come up somewhat.
        let power = self.tilt[..bands].iter().map(|t| t * t).sum::<f32>() / bands as f32;
        let norm = power.sqrt();
        self.tilt[..bands].iter_mut().for_each(|t| *t /= norm);
        // One-pole followers: the fraction of the gap closed each sample, so that the
        // envelope gets about 63% of the way there in the given time.
        let speed = |ms: f32| 1.0 - (-1000.0 / (ms.max(0.1) * self.sample_rate)).exp();
        self.attack = speed(s.attack_ms);
        self.release = speed(s.release_ms);
        self.makeup = makeup(bands, s.width, s.flip);
        self.settings = Some(BankSettings { bands, ..s });
    }

    /// Vocode one sample: the modulator (mono) shapes the carrier (stereo).
    pub fn process(&mut self, modulator: f32, carrier: [f32; 2], settings: BankSettings) -> [f32; 2] {
        if self.settings != Some(settings) {
            self.configure(settings);
        }
        let (bands, flip) = self.settings.map_or((0, false), |s| (s.bands, s.flip));
        let mut out = [0.0; 2];
        for b in 0..bands {
            let level = self.modulator[b].process(modulator, self.coefs[b]).abs();
            let env = &mut self.envelopes[b];
            let speed = if level > *env { self.attack } else { self.release };
            *env += (level - *env) * speed;
            let gain = *env * self.tilt[b];
            let gain = if flip && b % 2 == 1 { -gain } else { gain };
            for (ch, out) in out.iter_mut().enumerate() {
                *out += self.carrier[ch][b].process(carrier[ch], self.carrier_coefs[b]) * gain;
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
            flip: true,
            clarity: 0.0,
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
        // roughly unchanged, at every Width, band count and Formant. Each Width is
        // checked in the mode the plugin would run it in (flipped below about 160%).
        for width in [0.25, 0.35, 0.5, 0.7, 1.0, 1.4, 1.65, 2.0, 2.8, 4.0] {
            let flip = wants_flip(width, width < 1.6);
            for bands in [8, 16, 32] {
                let db = noise_level_db(BankSettings { width, bands, flip, ..settings() });
                // Wide and unflipped, few bands come out a little quiet (about 3 dB at 8
                // bands and 400%), so that corner gets more room.
                let room = if flip { 2.0 } else { 3.0 };
                assert!(db.abs() < room, "width {width}, {bands} bands: {db:.1} dB");
            }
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

    /// The output's level in dB for a carrier sine at `hz`, with noise as the modulator so
    /// every band is open about the same amount.
    fn sine_through_open_bank_db(s: BankSettings, hz: f32) -> f32 {
        let mut m = Noise(5);
        let (_, rms) = run(s, |_| m.next(), |i| (i as f32 * hz / SR * TAU).sin());
        20.0 * rms.log10()
    }

    #[test]
    fn no_notches_between_bands() {
        // With every band open, a carrier sine should come through at about the same
        // level whether it sits on a band's centre or halfway to the next one. Added
        // as they are, neighbours partly cancel halfway and leave a notch there (3 to 5
        // dB here, as the bands' levels wander apart with noise; deeper the more evenly
        // they're open).
        for bands in [8, 16, 32] {
            let s = BankSettings { bands, ..settings() };
            let centre = band_centre(s.low_hz, s.high_hz, bands, bands / 2);
            let next = band_centre(s.low_hz, s.high_hz, bands, bands / 2 + 1);
            let between = (centre * next).sqrt();
            let gap = |flip| {
                let s = BankSettings { flip, ..s };
                sine_through_open_bank_db(s, centre) - sine_through_open_bank_db(s, between)
            };
            let flipped = gap(true);
            assert!(flipped.abs() < 1.5, "{bands} bands, flipped: {flipped:.1} dB");
            let straight = gap(false);
            assert!(straight > 2.5, "{bands} bands, straight: {straight:.1} dB");
        }
    }

    #[test]
    fn clarity_holds_a_voices_level() {
        // A dark noise (low-passed around 300 Hz) stands in for a voice, which has most
        // of its energy low down. Turning Clarity up shouldn't change how loud it is.
        let level = |clarity| {
            let mut m = Noise(7);
            let mut c = Noise(8);
            let mut lp = 0.0;
            let modulator = |_| {
                lp += (m.next() - lp) * 0.04;
                lp
            };
            let (_, rms) = run(BankSettings { clarity, ..settings() }, modulator, |_| c.next());
            20.0 * rms.log10()
        };
        let flat = level(0.0);
        for clarity in [0.25, 0.5, 0.75, 1.0] {
            let db = level(clarity) - flat;
            assert!(db.abs() < 2.0, "clarity {clarity}: {db:.1} dB");
        }
    }

    #[test]
    fn clarity_tilts_the_high_bands_up_against_the_low() {
        // A carrier sine on a low band and on a high band, with every band open. At
        // 100% Clarity the high one should gain 6 dB per octave on the low one.
        let s = settings();
        let low = band_centre(s.low_hz, s.high_hz, s.bands, 3);
        let high = band_centre(s.low_hz, s.high_hz, s.bands, 12);
        let gap = |clarity| {
            let s = BankSettings { clarity, ..s };
            sine_through_open_bank_db(s, high) - sine_through_open_bank_db(s, low)
        };
        let tilted = gap(1.0) - gap(0.0);
        let wanted = (high / low).log2() * CLARITY_DB_PER_OCTAVE;
        assert!((tilted - wanted).abs() < 1.0, "tilted {tilted:.1} dB, wanted {wanted:.1}");
    }

    #[test]
    fn flipping_stops_at_wide_widths_and_holds_near_the_line() {
        assert!(wants_flip(1.0, true));
        assert!(wants_flip(1.0, false));
        assert!(!wants_flip(2.0, true));
        assert!(!wants_flip(2.0, false));
        // Between the two points it stays as it was.
        assert!(wants_flip(1.6, true));
        assert!(!wants_flip(1.6, false));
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
