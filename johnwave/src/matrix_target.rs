//! The synth's side of a mod destination knob: `shared::knob::ModTarget` implemented
//! over this synth's mod matrix slots.
//!
//! The knob (in `shared`) knows how to draw a mod arc and how dragging and removing
//! feel, but not how routes are stored. This file is the glue: it finds, adds, changes
//! and removes routes in the matrix slots, so the knob can stay the same for every plugin.

use crate::modulation::{ModDest, ModSlotParams, ModSource, SlotDest, SlotSource};
use nice_plug::prelude::{Param, ParamSetter};
use shared::knob::ModTarget;

/// One knob's view of the matrix: which destination it is, what the routes do to it,
/// and the slots mod mode edits.
pub struct MatrixTarget<'a> {
    /// Which matrix destination this knob is.
    pub dest: ModDest,
    /// The source armed in mod mode, if any. The editing methods are only called then.
    pub armed: Option<ModSource>,
    /// How far the routes push it, as knob positions 0..1 (see `ModTarget::span`).
    pub span: Option<(f32, f32)>,
    /// Where the armed source has it right now, 0..1 (see `ModTarget::live`).
    pub live: Option<f32>,
    /// The matrix slots, which mod mode reads and writes.
    pub slots: &'a [ModSlotParams],
}

impl MatrixTarget<'_> {
    fn slot_source(&self) -> SlotSource {
        self.armed.map(SlotSource::of).unwrap_or(SlotSource::Off)
    }

    fn slot_dest(&self) -> SlotDest {
        SlotDest::of(self.dest)
    }

    /// Whether slot `i` routes the armed source to this knob.
    fn routed(&self, i: usize) -> bool {
        let slot = &self.slots[i];
        self.armed.is_some() && slot.source.value() == self.slot_source() && slot.dest.value() == self.slot_dest()
    }

    /// The first slot routing the armed source to this knob.
    fn existing(&self) -> Option<usize> {
        (0..self.slots.len()).find(|&i| self.routed(i))
    }

    /// A slot is free if it's switched off, or its amount was dragged back to zero (it
    /// does nothing, and there's no remove button for it since it shows no arc).
    fn free(&self) -> Option<usize> {
        (0..self.slots.len()).find(|&i| {
            let slot = &self.slots[i];
            slot.source.value() == SlotSource::Off || slot.dest.value() == SlotDest::Off || slot.amount.value() == 0.0
        })
    }
}

impl ModTarget for MatrixTarget<'_> {
    fn span(&self) -> Option<(f32, f32)> {
        self.span
    }

    fn live(&self) -> Option<f32> {
        self.live
    }

    fn amount(&self) -> Option<f32> {
        self.existing().map(|i| self.slots[i].amount.value())
    }

    fn can_add(&self) -> bool {
        self.free().is_some()
    }

    fn begin_edit(&self, setter: &ParamSetter) -> Option<(usize, f32)> {
        match self.existing() {
            Some(i) => {
                setter.begin_set_parameter(&self.slots[i].amount);
                Some((i, self.slots[i].amount.value()))
            }
            None => self.free().map(|i| {
                let slot = &self.slots[i];
                set_once(setter, &slot.source, self.slot_source());
                set_once(setter, &slot.dest, self.slot_dest());
                setter.begin_set_parameter(&slot.amount);
                setter.set_parameter(&slot.amount, 0.0);
                (i, 0.0)
            }),
        }
    }

    fn set_amount(&self, setter: &ParamSetter, slot: usize, amount: f32) {
        setter.set_parameter(&self.slots[slot].amount, amount);
    }

    fn end_edit(&self, setter: &ParamSetter, slot: usize) {
        setter.end_set_parameter(&self.slots[slot].amount);
    }

    fn remove(&self, setter: &ParamSetter) {
        for i in (0..self.slots.len()).filter(|&i| self.routed(i)) {
            let slot = &self.slots[i];
            set_once(setter, &slot.source, SlotSource::Off);
            set_once(setter, &slot.dest, SlotDest::Off);
            set_once(setter, &slot.amount, 0.0);
        }
    }

    fn route_name(&self) -> String {
        format!("{} > {}", self.slot_source().name(), self.slot_dest().name())
    }

    fn format_amount(&self, amount: f32) -> String {
        self.slot_dest().format_amount(amount)
    }
}

/// Change a parameter in one go, as one undo step.
fn set_once<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}
