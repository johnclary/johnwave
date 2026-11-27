//! Delay lines: the building block of reverbs (and later chorus, flanger, echo).
//!
//! A delay line remembers the last few thousand samples in a ring buffer: a fixed-size
//! array where writing wraps round to the start once it reaches the end, so it never has
//! to grow or move memory. Reading "d samples ago" just looks back d slots from where
//! the next write will go.
//!
//! The buffer is allocated once, up front (`new`), because allocating memory on the audio
//! thread can stall it. Effects create their delay lines in `activate()`, when the
//! sample rate is known, and only read and write them while processing.

/// A ring buffer of past samples, read back at any delay up to its capacity.
pub struct DelayLine {
    buffer: Vec<f32>,
    /// `buffer.len() - 1`. The length is a power of two, so wrapping an index round is a
    /// cheap `& mask` instead of a division.
    mask: usize,
    /// Where the next sample goes.
    write: usize,
}

impl DelayLine {
    /// A delay line that can look back at least `max_delay` samples (fractional reads
    /// included), filled with silence.
    pub fn new(max_delay: usize) -> Self {
        // +2: one for the sample being read right as it's written, one for the
        // interpolation's second point.
        let len = (max_delay + 2).next_power_of_two();
        Self { buffer: vec![0.0; len], mask: len - 1, write: 0 }
    }

    /// The longest delay `read` and `read_frac` can reach.
    pub fn max_delay(&self) -> usize {
        self.buffer.len() - 2
    }

    /// Store the next sample.
    pub fn write(&mut self, x: f32) {
        self.buffer[self.write] = x;
        self.write = (self.write + 1) & self.mask;
    }

    /// The sample written `delay` writes ago: 1 is the newest. Reading `N` and then
    /// writing the input each sample makes a delay of exactly `N` samples.
    pub fn read(&self, delay: usize) -> f32 {
        debug_assert!(delay >= 1 && delay <= self.max_delay());
        self.buffer[self.write.wrapping_sub(delay) & self.mask]
    }

    /// Like `read`, for a delay between whole samples (like 100.25), drawing a straight
    /// line between the two nearest ones. Used where the delay moves smoothly (modulated
    /// allpasses, a pre-delay knob being turned), where jumping a whole sample would click.
    pub fn read_frac(&self, delay: f32) -> f32 {
        let delay = delay.clamp(1.0, self.max_delay() as f32 - 1.0);
        let whole = delay as usize;
        let t = delay - whole as f32;
        let a = self.read(whole);
        let b = self.read(whole + 1);
        a + (b - a) * t
    }

    /// Back to silence, without reallocating.
    pub fn clear(&mut self) {
        self.buffer.fill(0.0);
    }
}

/// A Schroeder allpass: a delay with feedback and feedforward of opposite sign, so every
/// frequency comes out at the same level, just smeared in time. Chains of these turn a
/// click into a dense wash, which is how reverbs get their diffusion.
pub struct Allpass {
    line: DelayLine,
    /// The delay in samples (fractional, so it can be modulated).
    delay: f32,
}

impl Allpass {
    /// An allpass with a delay of `delay` samples, with room for the delay to swing up to
    /// `headroom` samples longer when it's modulated.
    pub fn new(delay: f32, headroom: f32) -> Self {
        Self { line: DelayLine::new((delay + headroom).ceil() as usize), delay }
    }

    /// One sample through, with gain `g` (-1..1, larger is more smearing), its delay
    /// pushed `offset` samples longer than its base delay.
    ///
    /// The maths: `v = x - g·delayed`, `out = delayed + g·v`, and `v` is what's stored.
    /// As a transfer function that's `(g + z⁻ᴺ) / (1 + g·z⁻ᴺ)`, which has a gain of 1 at
    /// every frequency.
    pub fn process(&mut self, x: f32, g: f32, offset: f32) -> f32 {
        let delayed = self.line.read_frac(self.delay + offset);
        let v = x - g * delayed;
        self.line.write(v);
        delayed + g * v
    }

    /// The value stored `delay` samples ago, for reverbs that take their output from
    /// inside the allpass (the Dattorro plate's output taps).
    pub fn tap(&self, delay: usize) -> f32 {
        self.line.read(delay)
    }

    pub fn clear(&mut self) {
        self.line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_whole_samples() {
        let mut line = DelayLine::new(10);
        let mut out = Vec::new();
        for i in 0..20 {
            out.push(line.read(5));
            line.write(i as f32);
        }
        // Five samples of silence, then the input, five samples late.
        assert_eq!(&out[..5], &[0.0; 5]);
        for i in 5..20 {
            assert_eq!(out[i], (i - 5) as f32);
        }
    }

    #[test]
    fn wraps_round_the_buffer() {
        let mut line = DelayLine::new(3);
        // Far more writes than the buffer holds.
        for i in 0..1000 {
            line.write(i as f32);
        }
        assert_eq!(line.read(1), 999.0);
        assert_eq!(line.read(3), 997.0);
    }

    #[test]
    fn fractional_read_is_between_neighbours() {
        let mut line = DelayLine::new(8);
        for x in [0.0, 1.0, 2.0, 3.0] {
            line.write(x);
        }
        // 1 ago is 3.0, 2 ago is 2.0.
        assert_eq!(line.read_frac(1.0), 3.0);
        assert!((line.read_frac(1.5) - 2.5).abs() < 1e-6);
        assert!((line.read_frac(1.25) - 2.75).abs() < 1e-6);
    }

    #[test]
    fn clear_silences_it() {
        let mut line = DelayLine::new(4);
        line.write(1.0);
        line.clear();
        assert_eq!(line.read(1), 0.0);
    }

    #[test]
    fn allpass_keeps_the_energy_of_a_click() {
        // An allpass only moves sound around in time, so a click's energy (sum of
        // squares) comes out the same, just spread out.
        let mut ap = Allpass::new(37.0, 0.0);
        let energy: f32 = (0..20_000)
            .map(|i| ap.process(if i == 0 { 1.0 } else { 0.0 }, 0.6, 0.0))
            .map(|y| y * y)
            .sum();
        assert!((energy - 1.0).abs() < 1e-3, "energy {energy}");
    }

    #[test]
    fn allpass_spreads_a_click_out() {
        let mut ap = Allpass::new(10.0, 0.0);
        let out: Vec<f32> = (0..100).map(|i| ap.process(if i == 0 { 1.0 } else { 0.0 }, 0.5, 0.0)).collect();
        // Straight through at `g`, then echoes every 10 samples.
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!(out[10].abs() > 0.1);
        assert!(out[20].abs() > 0.01);
        assert_eq!(out[5], 0.0);
    }
}
