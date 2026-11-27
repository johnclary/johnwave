//! Fades for on/off switches, so flipping one while sound plays doesn't click.

use nice_plug::prelude::{Smoother, SmoothingStyle};

/// An on/off switch as a 0..1 fade (10 ms), so flipping it mid-note doesn't click.
pub struct SwitchFade {
    fade: Smoother<f32>,
    /// Where the fade is heading, to spot when the switch flips.
    on: bool,
}

impl Default for SwitchFade {
    fn default() -> Self {
        Self {
            fade: Smoother::new(SmoothingStyle::Linear(10.0)),
            on: false,
        }
    }
}

impl SwitchFade {
    /// Jump straight to the switch's position, with no fade.
    pub fn reset(&mut self, on: bool) {
        self.on = on;
        self.fade.reset(if on { 1.0 } else { 0.0 });
    }

    /// Once per block. Only starts a new fade when the switch flips, since setting the
    /// target restarts the fade from wherever it is.
    pub fn update(&mut self, on: bool, sample_rate: f32) {
        if on != self.on {
            self.on = on;
            self.fade.set_target(sample_rate, if on { 1.0 } else { 0.0 });
        }
    }

    /// The fade for this sample.
    pub fn next(&mut self) -> f32 {
        self.fade.next()
    }
}
