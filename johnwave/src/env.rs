//! A simple ADSR envelope.
//!
//! - **Attack** rises in a straight line from the *current* level to full. A retriggered
//!   note therefore never snaps to zero, so it can't click.
//! - **Decay** falls exponentially toward the sustain level and stays there. If you move
//!   the Sustain knob while a note is held, the level glides smoothly to the new value.
//! - **Release** falls exponentially to silence.
//!
//! "Time" for decay and release means roughly how long it takes to get 99% of the way.

use shared::memo::octaves;

/// Shortest allowed stage time. Anything quicker would click.
const MIN_TIME_S: f32 = 0.001;
/// How many time constants make up a "stage time": e^-4.6 ≈ 1%.
const TIME_CONSTANTS: f32 = 4.6;
/// Below this the envelope is treated as silent (about −100 dB).
const SILENCE: f32 = 1e-5;
/// This close to where it's heading, a decay or release has arrived (about −180 dB).
const ARRIVED: f32 = 1e-9;

/// The longest each amp envelope stage can be, in seconds (the knobs' top ends).
/// Modulation can't push a time past these.
pub const MAX_ATTACK_S: f32 = 5.0;
pub const MAX_DECAY_S: f32 = 5.0;
pub const MAX_RELEASE_S: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdsrSettings {
    pub attack_s: f32,
    pub decay_s: f32,
    pub sustain: f32,
    pub release_s: f32,
}

impl AdsrSettings {
    /// These settings moved by the amp envelope's mod routes. The times move in
    /// octaves (+1 doubles the time, −1 halves it) and stay within 1 ms and the knob's
    /// top end. Sustain moves in level units and stays within 0..1.
    pub fn modulated(self, attack_oct: f32, decay_oct: f32, sustain: f32, release_oct: f32) -> Self {
        let time = |s: f32, oct: f32, max: f32| (s * octaves(oct)).clamp(MIN_TIME_S, max);
        Self {
            attack_s: time(self.attack_s, attack_oct, MAX_ATTACK_S),
            decay_s: time(self.decay_s, decay_oct, MAX_DECAY_S),
            sustain: (self.sustain + sustain).clamp(0.0, 1.0),
            release_s: time(self.release_s, release_oct, MAX_RELEASE_S),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Idle,
    Attack,
    /// Decay toward sustain, then hold there for as long as the key is down.
    DecaySustain,
    Release,
}

pub struct Adsr {
    stage: Stage,
    level: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            level: 0.0,
        }
    }
}

impl Adsr {
    /// Key pressed: start (or restart) the attack from wherever the level is now.
    pub fn trigger(&mut self) {
        self.stage = Stage::Attack;
    }

    /// Key released: fade out from wherever the level is now.
    pub fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    /// True once the note has fully faded out (or never started).
    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    pub fn reset(&mut self) {
        self.stage = Stage::Idle;
        self.level = 0.0;
    }

    /// Advance one sample and return the level (0..=1).
    pub fn next(&mut self, s: &AdsrSettings, sample_rate: f32) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += 1.0 / (s.attack_s.max(MIN_TIME_S) * sample_rate);
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::DecaySustain;
                }
            }
            Stage::DecaySustain => {
                let target = s.sustain.clamp(0.0, 1.0);
                self.level = approach(self.level, target, s.decay_s, sample_rate);
            }
            Stage::Release => {
                self.level = approach(self.level, 0.0, s.release_s, sample_rate);
                if self.level < SILENCE {
                    self.reset();
                }
            }
        }
        self.level
    }
}

/// One step of an exponential glide from `level` toward `target`.
///
/// On its own the maths never quite arrives, just gets ever closer. Heading for 0 (a held
/// note with Sustain at 0), that leads to numbers so tiny that some CPUs take far longer
/// over them, in everything they touch. So the last sliver is skipped.
fn approach(level: f32, target: f32, time_s: f32, sample_rate: f32) -> f32 {
    let samples = time_s.max(MIN_TIME_S) * sample_rate / TIME_CONSTANTS;
    let coef = (-1.0 / samples).exp();
    let distance = (level - target) * coef;
    if distance.abs() < ARRIVED {
        target
    } else {
        target + distance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const SETTINGS: AdsrSettings = AdsrSettings {
        attack_s: 0.01,
        decay_s: 0.1,
        sustain: 0.5,
        release_s: 0.2,
    };

    fn run(env: &mut Adsr, seconds: f32) -> Vec<f32> {
        (0..(seconds * SR) as usize)
            .map(|_| env.next(&SETTINGS, SR))
            .collect()
    }

    #[test]
    fn idle_is_silent() {
        let mut env = Adsr::default();
        assert!(run(&mut env, 0.1).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn modulation_scales_times_by_octaves_and_stays_in_range() {
        assert_eq!(SETTINGS.modulated(0.0, 0.0, 0.0, 0.0), SETTINGS);
        let m = SETTINGS.modulated(1.0, -1.0, 0.25, 2.0);
        assert!((m.attack_s - 0.02).abs() < 1e-6); // doubled
        assert!((m.decay_s - 0.05).abs() < 1e-6); // halved
        assert!((m.sustain - 0.75).abs() < 1e-6);
        assert!((m.release_s - 0.8).abs() < 1e-6); // two doublings
        // Pushed far past either end, everything stops at the limits.
        let low = SETTINGS.modulated(-20.0, -20.0, -2.0, -20.0);
        assert_eq!((low.attack_s, low.decay_s, low.sustain, low.release_s), (MIN_TIME_S, MIN_TIME_S, 0.0, MIN_TIME_S));
        let high = SETTINGS.modulated(20.0, 20.0, 2.0, 20.0);
        assert_eq!(
            (high.attack_s, high.decay_s, high.sustain, high.release_s),
            (MAX_ATTACK_S, MAX_DECAY_S, 1.0, MAX_RELEASE_S)
        );
    }

    #[test]
    fn attack_reaches_full_level_on_time() {
        let mut env = Adsr::default();
        env.trigger();
        let out = run(&mut env, 0.02);
        let peak_at = out.iter().position(|&x| x >= 1.0).unwrap();
        let expected = (SETTINGS.attack_s * SR) as usize;
        assert!(peak_at.abs_diff(expected) <= 1, "peaked at sample {peak_at}");
    }

    #[test]
    fn decaying_to_nothing_really_gets_there() {
        // A held note with Sustain at 0: the level must reach 0 itself, without passing
        // through "subnormal" numbers, the tiny ones that some CPUs are slow with.
        let settings = AdsrSettings { sustain: 0.0, ..SETTINGS };
        let mut env = Adsr::default();
        env.trigger();
        for i in 0..(5.0 * SR) as usize {
            let level = env.next(&settings, SR);
            assert!(!level.is_subnormal(), "subnormal level {level:e} at sample {i}");
        }
        assert_eq!(env.level, 0.0);
        // It's still held, so turning Sustain up brings it back.
        assert!(!env.is_idle());
        assert!(run(&mut env, 1.0).last().unwrap() > &0.49);
    }

    #[test]
    fn decays_to_sustain_and_holds() {
        let mut env = Adsr::default();
        env.trigger();
        run(&mut env, SETTINGS.attack_s + SETTINGS.decay_s);
        // After the decay time it should be within ~1% of the way to sustain.
        let level = env.next(&SETTINGS, SR);
        assert!((level - 0.5).abs() < 0.01, "level {level}");
        // ...and it holds there.
        assert!(run(&mut env, 1.0).iter().all(|&x| (x - 0.5).abs() < 0.01));
    }

    #[test]
    fn release_fades_to_silence_and_goes_idle() {
        let mut env = Adsr::default();
        env.trigger();
        run(&mut env, 0.5);
        env.release();
        run(&mut env, 2.0);
        assert_eq!(env.stage, Stage::Idle);
        assert_eq!(env.next(&SETTINGS, SR), 0.0);
    }

    #[test]
    fn zero_sustain_works_as_an_attack_decay_envelope() {
        // How the Mod Env uses it: peak at 1, decay to 0, hold at 0 while the
        // key is down, and stay smooth when released mid-decay.
        let ad = AdsrSettings {
            attack_s: 0.005,
            decay_s: 0.2,
            sustain: 0.0,
            release_s: 0.2,
        };
        let mut env = Adsr::default();
        env.trigger();
        let mut out: Vec<f32> = (0..(0.1 * SR) as usize).map(|_| env.next(&ad, SR)).collect();
        assert!(out.iter().any(|&x| x == 1.0), "never reached the peak");
        env.release(); // let go halfway through the decay
        out.extend((0..(0.5 * SR) as usize).map(|_| env.next(&ad, SR)));

        let worst = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(worst <= 1.0 / (ad.attack_s * SR) + 1e-6, "step of {worst}");
        assert_eq!(env.stage, Stage::Idle);

        // Held down instead: decays to ~0 and holds there.
        env.trigger();
        for _ in 0..SR as usize {
            env.next(&ad, SR);
        }
        assert!(env.next(&ad, SR) < 1e-4);
    }

    #[test]
    fn release_takes_its_own_time_not_the_decay_time() {
        // A short decay and a long release: the fade after letting go should follow
        // the release time.
        let s = AdsrSettings {
            attack_s: 0.001,
            decay_s: 0.05,
            sustain: 0.6,
            release_s: 1.0,
        };
        let mut env = Adsr::default();
        env.trigger();
        for _ in 0..(0.5 * SR) as usize {
            env.next(&s, SR);
        }
        assert!((env.next(&s, SR) - 0.6).abs() < 0.01, "not holding at sustain");
        env.release();
        // Halfway through the release it's still well above silence...
        for _ in 0..(0.5 * SR) as usize {
            env.next(&s, SR);
        }
        assert!(env.next(&s, SR) > 0.03, "faded too fast");
        // ...and by the end it's within about 1% of the sustain level.
        for _ in 0..(0.5 * SR) as usize {
            env.next(&s, SR);
        }
        assert!(env.next(&s, SR) < 0.6 * 0.011);
    }

    #[test]
    fn never_jumps_even_when_retriggered_mid_release() {
        // Any stage boundary or retrigger should move smoothly, never in a step.
        // The fastest legal movement is the attack slope.
        let max_step = 1.0 / (SETTINGS.attack_s * SR) + 1e-6;
        let mut env = Adsr::default();
        let mut out = Vec::new();
        env.trigger();
        out.extend(run(&mut env, 0.3));
        env.release();
        out.extend(run(&mut env, 0.05));
        env.trigger(); // press again while still ringing out
        out.extend(run(&mut env, 0.3));

        let worst = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(worst <= max_step, "step of {worst}");
        assert!(out.iter().all(|&x| (0.0..=1.0).contains(&x)));
    }
}
