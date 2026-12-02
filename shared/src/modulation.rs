//! The parts of modulation routing that don't depend on which plugin it is.
//!
//! Each plugin has its own list of *sources* (things that move on their own, like an LFO)
//! and *destinations* (settings they can move, like Cutoff), and its own mod matrix of
//! slots. What's the same everywhere lives here:
//! - `Routes`: the matrix turned into a plain list of source → destination by amount.
//! - `mod_span` / `mod_offset`: how far routes push a destination (the knobs' mod arc
//!   and live tick).
//! - `LiveValues`: the sources' current values, passed from the audio thread to the
//!   window.
//! - `SlotChoice` / `MatrixSlot`: what a plugin's matrix slots look like, so the shared
//!   knob glue (`matrix_target`) and the mod chips (`widgets::mod_chips`) can read and
//!   edit them.
//!
//! A plugin plugs in by implementing `Source` for its source enum and `Dest` for its
//! destination enum. The traits say only what this file needs to know.

use nice_plug::prelude::{AtomicF32, Enum, EnumParam, FloatParam};
use std::sync::atomic::Ordering;

/// What the shared code needs to know about a plugin's mod source.
pub trait Source: Copy + PartialEq {
    /// The lowest and highest values this source can reach: `(-1.0, 1.0)` for an LFO,
    /// `(0.0, 1.0)` for an envelope.
    fn range(self) -> (f32, f32);
}

/// What the shared code needs to know about a plugin's mod destination.
pub trait Dest: Copy + PartialEq {
    /// How far a matrix slot at 100% pushes this destination, in its own unit.
    fn max_amount(self) -> f32;
    /// A slot amount (−1..=1) written in this destination's unit, like "+2.0 oct".
    fn format_amount(self, amount: f32) -> String;
}

/// One source → destination connection.
#[derive(Clone, Copy, Debug)]
pub struct Route<S, D> {
    pub source: S,
    pub dest: D,
    /// In the destination's unit. Can be negative, which flips it.
    pub amount: f32,
}

/// A fixed-size list of up to `N` routes. It uses a plain array instead of a `Vec`, so
/// building it every sample never allocates memory (allocating on the audio thread can
/// glitch).
///
/// `S` and `D` are the plugin's source and destination types, and `N` is a number fixed
/// when the code is compiled (a "const generic"), normally its matrix's slot count.
#[derive(Clone, Copy, Debug)]
pub struct Routes<S, D, const N: usize> {
    list: [Option<Route<S, D>>; N],
    len: usize,
}

impl<S: Copy, D: Copy, const N: usize> Routes<S, D, N> {
    /// An empty slot in the list. A named constant, so `[NONE; N]` can copy it.
    const NONE: Option<Route<S, D>> = None;

    /// No routes. `const` means it can be used to build constants, like in the tests.
    pub const EMPTY: Self = Self { list: [Self::NONE; N], len: 0 };

    /// Add a route. Ignored if the list is full, or if `amount` is 0 (it would do nothing).
    pub fn add(&mut self, source: S, dest: D, amount: f32) {
        if amount != 0.0 && self.len < N {
            self.list[self.len] = Some(Route { source, dest, amount });
            self.len += 1;
        }
    }

    /// The routes added so far.
    pub fn iter(&self) -> impl Iterator<Item = &Route<S, D>> {
        self.list[..self.len].iter().flatten()
    }
}

/// Turn matrix slots (source, destination, amount −1..=1) into routes, scaling each
/// amount to its destination's unit. A slot whose source or destination is `None`
/// (Off) is skipped.
pub fn matrix_routes<S: Source, D: Dest, const N: usize>(
    slots: impl Iterator<Item = (Option<S>, Option<D>, f32)>,
) -> Routes<S, D, N> {
    let mut routes = Routes::EMPTY;
    for (source, dest, amount) in slots {
        if let (Some(source), Some(dest)) = (source, dest) {
            routes.add(source, dest, amount * dest.max_amount());
        }
    }
    routes
}

/// How far the routes can push `dest`, as `(lowest, highest)` offsets in its unit, or
/// `None` if nothing is routed there. With `only` set, just that source's routes count
/// (mod mode's view). The knobs draw this as their mod arc.
///
/// Each route reaches from `amount × source's lowest` to `amount × source's highest`
/// (swapped when the amount is negative). Routes to the same destination add up, so
/// their lowest points add and their highest points add.
pub fn mod_span<S: Source, D: Dest, const N: usize>(
    routes: &Routes<S, D, N>,
    dest: D,
    only: Option<S>,
) -> Option<(f32, f32)> {
    let mut span = None;
    for route in routes.iter().filter(|r| r.dest == dest && only.is_none_or(|s| r.source == s)) {
        let (lo, hi) = route.source.range();
        let (a, b) = (lo * route.amount, hi * route.amount);
        let (total_lo, total_hi) = span.unwrap_or((0.0, 0.0));
        span = Some((total_lo + a.min(b), total_hi + a.max(b)));
    }
    span
}

/// Where `source`'s routes to `dest` push it right now, when the source is at `value`:
/// the sum of `value × amount` over those routes, or `None` if `source` doesn't reach
/// `dest`. Mod mode draws this as the live tick on the arc.
pub fn mod_offset<S: Source, D: Dest, const N: usize>(
    routes: &Routes<S, D, N>,
    dest: D,
    source: S,
    value: f32,
) -> Option<f32> {
    routes
        .iter()
        .filter(|r| r.dest == dest && r.source == source)
        .map(|r| value * r.amount)
        .reduce(|a, b| a + b)
}

/// `N` source values passed from the audio thread to the window, for the live tick. One
/// atomic number each, NaN while there's nothing to show (no note playing). Each plugin
/// decides which source sits at which index.
pub struct LiveValues<const N: usize>([AtomicF32; N]);

impl<const N: usize> Default for LiveValues<N> {
    fn default() -> Self {
        // `std::array::from_fn` builds the array by calling the closure once per slot.
        Self(std::array::from_fn(|_| AtomicF32::new(f32::NAN)))
    }
}

impl<const N: usize> LiveValues<N> {
    /// Called by the audio thread: every source's value, or `None` when silent.
    pub fn store(&self, values: Option<[f32; N]>) {
        for (i, slot) in self.0.iter().enumerate() {
            slot.store(values.map_or(f32::NAN, |v| v[i]), Ordering::Relaxed);
        }
    }

    /// Called by the window: source `index`'s value right now, or `None` when silent.
    pub fn get(&self, index: usize) -> Option<f32> {
        let value = self.0[index].load(Ordering::Relaxed);
        (!value.is_nan()).then_some(value)
    }
}

/// A matrix slot's source or destination choice: an enum parameter with an Off choice.
pub trait SlotChoice: Enum + PartialEq + Copy + 'static {
    /// The blank choice.
    const OFF: Self;

    /// Its name as the window shows it ("Mod Env").
    fn name(self) -> &'static str {
        Self::variants()[self.to_index()]
    }
}

/// A matrix slot's destination choice also knows how to write an amount.
pub trait SlotDestChoice: SlotChoice {
    /// A slot amount (−1..=1) as text, in the destination's unit.
    fn format_amount(self, amount: f32) -> String;
}

/// One of a plugin's mod matrix slots: source → destination, by an amount −1..=1.
pub trait MatrixSlot {
    type Source: SlotChoice;
    type Dest: SlotDestChoice;
    fn source(&self) -> &EnumParam<Self::Source>;
    fn dest(&self) -> &EnumParam<Self::Dest>;
    fn amount(&self) -> &FloatParam;
}

/// True if any slot sends `source` somewhere with a non-zero amount.
pub fn is_routed<T: MatrixSlot>(slots: &[T], source: T::Source) -> bool {
    slots.iter().any(|s| {
        s.source().value() == source && s.dest().value() != T::Dest::OFF && s.amount().value() != 0.0
    })
}

/// The id an enum choice is saved under in patches (its `#[id = "..."]`).
pub fn enum_id<T: Enum>(choice: T) -> &'static str {
    T::ids().expect("every choice has an #[id]")[choice.to_index()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Src {
        Lfo,
        Env,
    }

    impl Source for Src {
        fn range(self) -> (f32, f32) {
            match self {
                Src::Lfo => (-1.0, 1.0),
                Src::Env => (0.0, 1.0),
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Dst {
        Cutoff,
        Pitch,
    }

    impl Dest for Dst {
        fn max_amount(self) -> f32 {
            match self {
                Dst::Cutoff => 6.0,
                Dst::Pitch => 24.0,
            }
        }

        fn format_amount(self, amount: f32) -> String {
            format!("{:+.1}", amount * self.max_amount())
        }
    }

    type TestRoutes = Routes<Src, Dst, 4>;

    #[test]
    fn zero_amounts_are_skipped_and_a_full_list_ignores_extras() {
        let mut routes = TestRoutes::EMPTY;
        routes.add(Src::Lfo, Dst::Cutoff, 0.0);
        assert_eq!(routes.iter().count(), 0);
        for _ in 0..7 {
            routes.add(Src::Env, Dst::Pitch, 1.0);
        }
        assert_eq!(routes.iter().count(), 4);
    }

    #[test]
    fn matrix_slots_scale_to_the_destinations_unit() {
        let routes: TestRoutes = matrix_routes(
            [(Some(Src::Lfo), Some(Dst::Cutoff), 0.5), (None, Some(Dst::Pitch), 1.0), (Some(Src::Env), None, 1.0)]
                .into_iter(),
        );
        let list: Vec<_> = routes.iter().collect();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].amount, 3.0);
    }

    #[test]
    fn span_follows_the_sources_range_and_sign() {
        let mut routes = TestRoutes::EMPTY;
        routes.add(Src::Lfo, Dst::Cutoff, 2.0);
        routes.add(Src::Env, Dst::Pitch, -12.0);
        routes.add(Src::Env, Dst::Cutoff, 1.0);
        assert_eq!(mod_span(&routes, Dst::Cutoff, Some(Src::Lfo)), Some((-2.0, 2.0)));
        assert_eq!(mod_span(&routes, Dst::Pitch, Some(Src::Env)), Some((-12.0, 0.0)));
        assert_eq!(mod_span(&routes, Dst::Pitch, Some(Src::Lfo)), None);
        assert_eq!(mod_span(&routes, Dst::Cutoff, None), Some((-2.0, 3.0)));
    }

    #[test]
    fn offset_sums_only_the_chosen_sources_routes() {
        let mut routes = TestRoutes::EMPTY;
        routes.add(Src::Lfo, Dst::Cutoff, 0.4);
        routes.add(Src::Lfo, Dst::Cutoff, 0.1);
        routes.add(Src::Env, Dst::Cutoff, 0.5);
        let offset = mod_offset(&routes, Dst::Cutoff, Src::Lfo, -0.5).unwrap();
        assert!((offset + 0.25).abs() < 1e-6);
        assert_eq!(mod_offset(&routes, Dst::Pitch, Src::Lfo, 1.0), None);
    }

    #[test]
    fn live_values_are_none_while_silent() {
        let live = LiveValues::<2>::default();
        assert_eq!(live.get(0), None);
        live.store(Some([0.25, -1.0]));
        assert_eq!(live.get(1), Some(-1.0));
        live.store(None);
        assert_eq!(live.get(0), None);
    }
}
