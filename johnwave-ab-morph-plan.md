# Plan: A/B patch morphing in johnwave

Written against commit `6bc4b59` (Dec 4, 2026) by reading the code. Nothing has been
built or tested yet. Line numbers are from that commit, so go by the names if they've moved.

Updated Dec 27, 2026, after the performance pass on `johnwave-performance`. That added the
measuring tests in `johnwave/src/bench.rs` and `read_params()`, both used below.

Updated again the same day, before starting, after checking it against the code: mod routes
into a section follow `t`, the filter curve can draw a part-way Filter 2, LFO speed and
Porta are blended on their own, and the Morph slider is a new widget.

## Goal

One automatable **Morph** knob that blends the whole sound between two versions of a
patch, A and B.

- **A is the live parameters**, as they are today.
- **B is a stored snapshot**, saved with the patch. It isn't a set of DAW parameters.
- **Store B** copies the current knobs into B.
- **Swap** exchanges A and B, so B can be edited with the normal knobs.

The user runs Ableton Live Intro (no Max for Live) with johnwave in an Instrument Rack.
Live's macro variations can't be crossfaded, and this feature is the way around that.

### Must hold

1. With no B stored, or Morph at 0%, output is identical to today's. Old projects load
   and sound the same.
2. No existing `#[id]` or `#[persist]` key changes.
3. Nothing on the audio thread allocates, blocks on a lock or looks things up by string.
4. Each parameter smoother still advances exactly once per sample, at every Morph position.

### Not in this version

Click-free changes of filter type or slope, fading unison copies in and out, more than
two snapshots, Morph as a mod matrix destination, and any change to johnverb or johncoder.

## Decisions already made

| Topic | Decision |
| --- | --- |
| Parameter id | `ab_morph`. **`morph` is taken**: it's the Shape knob's saved id and must not be reused. |
| Parameter name | "Morph", 0–100%, default 0, `SmoothingStyle::Linear(20.0)` |
| Position | Declare it last in `SynthParams`, so existing controller banks don't shift |
| Code naming | `morph` already means Shape throughout the code. Use `ab_morph` / `ab` for this feature. |
| Coarse, Osc 2 Coarse | Snap at the midpoint, don't glide |
| Hard switches | Flip at the midpoint. A click on held notes is acceptable. |

## How each parameter behaves

`m` is the smoothed Morph position, 0 to 1.

| Parameters | Rule |
| --- | --- |
| Shape, Skew, Fine, Noise, Noise Color, Gain, Pan, Porta, both envelopes' ADSR, LFO shape and fade | Blend by `m` |
| Filter 1 cutoff, resonance, drive | Blend by `m` |
| Filter 1 type and slope, Coarse | Flip at `m >= 0.5` |
| Osc 2, Filter 2 and Crush: on/off | Blend the 0–1 amount by `m` |
| Osc 2, Filter 2 and Crush: everything inside | Use the section position `t` (below) |
| Unison on/off and voice count | Flip the *effective* count at `m >= 0.5` (off counts as 1) |
| Unison detune and width | Blend by `t`, using Unison on/off as 0/1 amounts |
| LFO sync, division, retrigger | Flip at `m >= 0.5` |
| LFO rate | Blend by `t`, using "not synced" as the amount |
| All 16 mod slots | Run both sets of routes (below) |
| Voice Mode, Bend Range, Porta Legato | **Never morphed.** Always read live, not stored in B. Changing Voice Mode releases every note. |
| Screen, filter and LFO tab settings | Not part of the morph |

What sits inside each section:

- **Osc 2:** shape, skew, coarse, fine, sync, ring amount, Osc Mix
- **Filter 2:** parallel amount, type, slope, cutoff, resonance, drive
- **Crush:** bits, steps, mix

### Blend by knob position, not raw value

Cutoff, times, rates and Crush Steps use skewed ranges. Blend normalized values and
convert back, so Morph moves them the way turning the knob would:

```rust
fn blend(param: &FloatParam, a: f32, b: f32, t: f32) -> f32 {
    let (na, nb) = (param.preview_normalized(a), param.preview_normalized(b));
    param.preview_plain(na + (nb - na) * t)
}
```

Return `a` or `b` directly at `t == 0`, `t == 1` or `a == b`. That keeps the ends exact
and skips the `powf` calls for settings that match.

### Section position `t`

If Filter 2 is off in A and on in B, its knobs must sit at B's values while it fades in.
Otherwise the listener hears a stray sweep from A's unused settings. Weight each side by
how audible the section is there:

```rust
/// How far a section's own settings are from A to B, given how "on" it is in each.
fn section_t(amount_a: f32, amount_b: f32, m: f32) -> f32 {
    let (a, b) = ((1.0 - m) * amount_a, m * amount_b);
    if a + b > 0.0 { b / (a + b) } else { m }
}
```

- On in both: `t == m`.
- On in one only: `t` stays on that side.
- During the existing 10 ms `SwitchFade`, it moves smoothly.

Switches inside a section flip at `t >= 0.5`. So if only one side uses the section, they
never flip while it can be heard.

Use A's live `SwitchFade` value as `amount_a`, not its raw bool. B's amount is 0 or 1.

### Mod matrix

Slots can't be blended one by one when A and B route different things. `modulation::apply`
already sums every route, so include both sets:

- A's routes with each amount × `(1 - m)`
- B's routes with each amount × `m`

Routes to something inside a section (Osc 2, Filter 2, Crush, Unison Detune) use that
section's `t` in place of `m`. Otherwise a leftover Cutoff 2 route in A, where Filter 2 is
off, would wobble B's filter as it fades in.

Matching routes add up to an exact linear blend, and different ones crossfade.

Set `MAX_ROUTES = MATRIX_SLOTS * 2` in `johnwave/src/modulation.rs`, make it non-test, and
use it in the `Routes` type alias. Keep `MATRIX_SLOTS` at 16, since the parameters use it.
`Routes::add` drops zero amounts, so at Morph 0% the list matches today's.

## Implementation steps

Make each step its own commit, with `cargo test` passing.

### 0. Baseline

Run `cargo test` and a release bundle before changing anything. Note any existing failures.

Then run the measuring tests, and keep what they print to compare against later:

```text
cargo test --release -p johnwave bench:: -- --ignored --nocapture --test-threads=1
```

### 1. Pull the settings into one struct (no change in sound)

Add `johnwave/src/ab.rs` with a `Copy` struct, `Patch`, holding every morphed setting in
plain units, including the 16 slots as `(SlotSource, SlotDest, f32)`. Leave out Voice Mode,
Bend Range and Porta Legato.

`read_params()` already reads every knob except Gain and Pan once per sample and returns
`VoiceParams`. Split it in two: build A's `Patch` from the smoothers and fades, then build
`VoiceParams`, gain and pan from that `Patch`.

LFO speed (rate, sync and division) is needed once per block and Porta only when a note
arrives, so the per-sample blend leaves them out and two small functions handle them.

Three reads happen outside the per-sample block and need care:

- `update_lfo_rate()` runs once per block, before the sample loop. Use the last smoothed
  Morph value there. Keep its `follow_song` behaviour.
- `handle_event()` reads Porta when a note arrives. Use the blended time, with live Porta
  Legato.
- `adsr_settings()` and `mod_env_settings()` read unsmoothed values. Keep that for A.

### 2. Blending

In `ab.rs`, write `blend(params, a, b, m) -> Patch` using the rules above. Keep it a pure
function so it can be tested without the plugin. Return `a` unchanged at `m == 0`.

While Morph is parked partway, the blend's `powf` calls give the same answers every sample.
If they show up in the `speed` test, remember each knob's result until `a`, `b` or `t`
changes, the way `unison::DetuneMemo` does. (`shared::memo::Memo` only watches one input.)

### 3. Storing B

Add to `SynthParams`:

```rust
#[persist = "patch_b"]
pub patch_b: Arc<RwLock<Option<Snapshot>>>,
```

- `Snapshot` is the saved form of `Patch`, in plain units. It can be the same type if that
  stays simple.
- Save enum choices by their `#[id]` string, never by position. The code promises that
  variants can be reordered. `shared::modulation::enum_id` gets the id from a choice. A
  small serde helper is needed for the way back. An unknown id falls back to the default.
- Missing fields fall back to their defaults (`#[serde(default)]`), so parameters added
  later don't break old patches.
- Add `serde` with `derive` to the workspace. It's already in `Cargo.lock` indirectly.
- `Arc<RwLock<T>>` can be persisted as it is in nice-plug 0.4.2 (checked in its source), as
  long as `T` can be serialized. No custom `PersistentField` is needed.

On the audio thread, call `try_read()` once per block and copy the snapshot into a field on
`Johnwave`. If the lock is busy, keep the previous copy. The window thread should hold the
write lock only for the assignment, after building the snapshot.

A project saved without `patch_b` must load with B empty. nice-plug 0.4.2 only sets the
fields it finds in the saved state (checked in its source), so loading an old project into
an instance that already has a B would leave that B in place. Clear it in `filter_state`:
if `state.fields` has no `patch_b`, insert it with the text `null`, which loads as `None`.
Add a test for this.

### 4. The Morph parameter

Add `ab_morph` and connect it. Advance its smoother every sample, even with no B stored.
With no B, treat `m` as 0.

### 5. Store B and Swap

**Store B** reads the current values (`.value()`, not the smoothers) into a `Snapshot`.

**Swap**, in this order:

1. Read A into a new snapshot.
2. Copy B out.
3. Write B's values to the parameters with `widgets::set`, skipping those already equal.
4. Store the snapshot from step 1 as B.

Read everything before the first write, because parameter writes may not be visible straight
away. Leave Morph where it is. Swap is disabled while B is empty.

Known limits to note in the manual: the DAW's undo covers the parameter changes but not B,
and a brief glitch is possible if Swap is clicked while a note plays.

### 6. Window

The header has a title, POLY/MONO and LEGATO on the left, with the readout filling the
other two columns. Shrink the readout to `RIGHT_WIDTH` and put the new controls in the
middle column's 290 px: a compact Morph slider, `STORE B` and `SWAP`. Check that the
longest readout texts still fit. If they don't, use a slim row under the header.

- Grey out Morph and `SWAP` while B is empty.
- Reuse the existing widgets, readout reporting and mod-mode fade.
- Knobs always show and edit A, even when Morph is up.
- The wave screen already draws from the voice's blended values. The filter curve in
  `freq_view` reads type, slope, Filter 2 on/off and routing from the parameters, so it
  would be wrong once Morph moves. Feed it the blended values. `combined_response` only
  takes Filter 2 as on or off, so add `blended_response` beside it in `shared/src/filter.rs`,
  with Filter 2's amount and the routing as 0 to 1, mixed the way `Voice::next` does.
- There's no slider in the UI kit yet. Add one to `shared/src/widgets.rs` that drags, resets
  and reports like the knobs do.

### 7. Docs

Update `johnwave/docs/user_manual.md` (Header table, plus a Morph section under "How it
works") and the README if needed. Match the code's existing plain-language comment style.

## Tests

Unit tests in `ab.rs`:

- `m == 0` returns A exactly, and `m == 1` gives B's settings.
- Cutoff at 50% is halfway by knob position, not in Hz.
- `section_t`: on in both, A only, B only, and off in both.
- Filter 2 off in A and on in B: its cutoff and type stay at B's for every `m > 0`.
- Identical routes in A and B give the same total offset at every `m`.
- 16 routes in A plus 16 different ones in B all survive.
- Coarse flips at the midpoint, with no in-between values.
- A snapshot survives saving and loading. Missing fields and unknown enum ids fall back
  to defaults.
- `ab_morph` and `morph` both exist as separate parameter ids.

One audio check: with no B stored, the `fingerprint` test must print the same numbers as in
step 0, on the same computer. Run it after every step. It renders each setup through
`read_params()` and the voices, so it doesn't cover Gain and Pan: check those with a unit
test.

## Check in Ableton

1. Load an existing project. It sounds the same, and its automation still works.
2. Store B with a very different sound, then sweep Morph on a held chord. There are no
   zipper noises or level jumps apart from the hard switches.
3. Test Osc 2, Filter 2 and Crush each on in only one of A and B. Each fades in with no
   stray sweep.
4. Store B, save, close and reopen the set. B is still there. Also test changing *only*
   B, since Live may not mark the set as unsaved.
5. Duplicate the track. Each copy has its own B.
6. Automate Morph and export. The export matches playback.
7. Compare CPU with 8 voices held: today's build, Morph 0%, and Morph 50%. Add a Morph 50%
   setup to the `speed` test too. If 50% is noticeably heavier, first remember results as in
   step 2, and only then work out the blend every 16 samples and ramp between.
8. Try the rack workflow below.

### Rack workflow this should support

This needs the rack's macros mapped to johnwave's parameters.

1. Recall variation 2, then click `STORE B`.
2. Recall variation 1. That's now A.
3. Map Morph to a spare macro, and exclude that macro from variations so recalling one
   doesn't move it.

If Morph isn't listed on the device in Live, click Configure and move the knob in
johnwave's window to add it.

## Later ideas

- Blend filter types directly. `Stage::process` computes the low-pass and band-pass
  together and derives the others, so this should be cheap.
- Fade unison copies in and out rather than flipping the count.
- A Glide option for Coarse, mainly for Osc 2 with Sync on, where sweeping pitch is the
  classic sync sound.
  