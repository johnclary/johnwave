//! Remembering the last answer to a slow bit of maths.
//!
//! `tan`, `exp` and friends take far longer than adding or multiplying. The sound
//! engine needs them every sample, but usually for the same number as last time, because
//! no knob or modulation has moved. A `Memo` keeps the last input and its answer, and
//! only does the maths again when the input changes. The answer is exactly the same
//! either way.

/// The last input to a calculation, and what came out: one number, unless `T` says
/// otherwise (`Memo<(f32, f32)>` remembers a pair).
pub struct Memo<T = f32> {
    input: f32,
    output: T,
}

impl<T: Default> Default for Memo<T> {
    fn default() -> Self {
        // NaN is never equal to anything, itself included, so the first call always
        // does the maths.
        Self { input: f32::NAN, output: T::default() }
    }
}

impl<T: Copy> Memo<T> {
    /// `calculate(input)`, or the remembered answer if `input` is the same as last time.
    ///
    /// Always pass the same `calculate`, and one that depends on nothing but `input`.
    /// Otherwise the remembered answer could be out of date.
    pub fn get(&mut self, input: f32, calculate: impl FnOnce(f32) -> T) -> T {
        if input != self.input {
            self.input = input;
            self.output = calculate(input);
        }
        self.output
    }
}

/// How much `oct` octaves multiplies something by: +1 doubles it, −1 halves it. Most
/// settings have no modulation, which is 0 octaves and exactly 1, so that skips the maths.
pub fn octaves(oct: f32) -> f32 {
    // The maths is in its own function because the compiler otherwise runs `exp2` every
    // time and then picks between the answers, which skips nothing.
    #[inline(never)]
    fn slow(oct: f32) -> f32 {
        oct.exp2()
    }
    if oct == 0.0 {
        1.0
    } else {
        slow(oct)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octaves_double_and_halve() {
        assert_eq!([octaves(0.0), octaves(1.0), octaves(-2.0)], [1.0, 2.0, 0.25]);
        // The shortcut gives exactly what the maths would.
        assert_eq!(octaves(0.0), 0.0_f32.exp2());
    }

    #[test]
    fn only_calculates_when_the_input_changes() {
        let mut memo: Memo = Memo::default();
        let mut runs = 0;
        for input in [2.0, 2.0, 2.0, 3.0, 3.0, 2.0] {
            let output = memo.get(input, |x| {
                runs += 1;
                x.exp2()
            });
            assert_eq!(output, input.exp2());
        }
        assert_eq!(runs, 3);
    }
}
