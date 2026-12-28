# johnwave user manual

A small polyphonic synth: two morphing oscillators with stereo unison, a noise source, a
pitch-tracking bitcrusher, two resonant multi-type filters, two envelopes, two LFOs and 16
mod routes to connect them to the knobs.

## Parameters

Grouped as they appear in the window, one column at a time from the left.

**Using the controls.** Drag a knob up or down to turn it, holding Shift for fine control.
You can also scroll over it to nudge it. Double-click to go back to its default. The
readout at the top right shows the exact value of whatever you last hovered over or changed,
including changes from automation or a MIDI controller.

### Header

| Param      | Range       | Default | What it does                                                                                                                   |
| ---------- | ----------- | ------- | ------------------------------------------------------------------------------------------------------------------------------ |
| Voice Mode | Poly / Mono | Poly    | Poly plays up to 8 notes at once. Mono plays one note, legato (see below).                                                     |
| LEGATO     | on / off    | off     | On: only slide when the new key is pressed while another is still held. Off: every note slides. Greyed out while Porta is Off. |
| Morph      | 0–100%      | 0%      | The **A–B** slider. Blends the whole sound from the knobs (A) to a stored patch (B). Can be automated.                         |
| STORE B    | button      |         | Copies the knobs into B, replacing any B already there. This can't be undone.                                                  |
| SWAP       | button      |         | Exchanges the knobs and B, so you can hear and edit B with the knobs.                                                          |

Morph and SWAP are greyed out until you store a B. See [Morphing between two
patches](#morphing-between-two-patches).

LEGATO belongs to the Porta knob: see [Porta](#porta).

### Global

| Param | Range       | Default | What it does                                                                                        |
| ----- | ----------- | ------- | --------------------------------------------------------------------------------------------------- |
| Gain  | −48 to 0 dB | −12 dB  | Overall output level.                                                                               |
| Pan   | L100 – R100 | C       | Position between the left and right speakers. Type `C`, `L30`, `R100` or a number from −100 to 100. |
| Bend  | 0–24 st     | 2       | How far the pitch bend wheel reaches, each way.                                                     |
| Porta | Off – 2 s   | Off     | Portamento: how long each new note takes to slide in from the last one, whatever the interval.      |
| Mix   | 0–100%      | 50%     | Blend between osc 1 (0%) and osc 2 (100%). Greyed out while Osc 2 is off.                           |

See [Porta](#porta) and [Two oscillators](#two-oscillators).

### Oscillators: Osc 1

| Param  | Range           | Default | What it does                                                                                     |
| ------ | --------------- | ------- | ------------------------------------------------------------------------------------------------ |
| Shape  | 0–100%          | 0%      | Morphs the wave: 0% sine, 33% triangle, 67% saw, 100% square, blending smoothly in between.      |
| Skew   | 5–95%           | 50%     | Bends the wave to one side or the other. 50% leaves it as it is. On the square it's pulse width. |
| Coarse | −24 to +24 st   | 0       | Transpose in semitones. Moves both oscillators.                                                  |
| Fine   | −100 to +100 ct | 0       | Fine tune in cents (100 cents = 1 semitone). Moves both oscillators.                             |

See [The morphing oscillator](#the-morphing-oscillator) and [Skew](#skew).

### Oscillators: Osc 2

| Param  | Range           | Default | What it does                                                                                                                                                           |
| ------ | --------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ON     | on / off        | off     | Switches the second oscillator in. While off, its knobs are greyed out and do nothing, and so do mod routes to them. Flipping it fades over 10 ms, so it never clicks. |
| SYNC   | on / off        | off     | Hard sync: osc 2 starts its cycle over every time osc 1 does, so it plays at osc 1's pitch and its own Coarse and Fine change its tone instead.                        |
| RING   | on / off        | off     | Ring mod: osc 2's place in the mix goes to osc 1 × osc 2, for bell-like and metallic tones. Flipping it fades over 10 ms.                                              |
| Shape  | 0–100%          | 0%      | Osc 2's wave, morphing sine → triangle → saw → square like the main Shape.                                                                                             |
| Skew   | 5–95%           | 50%     | Bends osc 2's wave, like the main Skew.                                                                                                                                |
| Coarse | −36 to +36 st   | 0       | Osc 2's tuning against osc 1, in semitones.                                                                                                                            |
| Fine   | −100 to +100 ct | 0       | Osc 2's tuning against osc 1, in cents. A few cents off gives a thick, slowly beating sound.                                                                           |

See [Two oscillators](#two-oscillators) and [Sync and ring mod](#sync-and-ring-mod).

### Filters

| Param  | Range                | Default | What it does                                                                                                                                 |
| ------ | -------------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Cutoff | 20 Hz – 20 kHz       | 20 kHz  | The frequency the filter works around.                                                                                                       |
| Res    | 0–100%               | 0%      | Resonance: a peak at the cutoff, from none to a strong ring. For BP and NOTCH it narrows the band instead.                                   |
| Drive  | 0–100%               | 0%      | How hard the sound is pushed into the filter. Thickens and adds grit, and makes high resonance grind instead of ring. 0% is perfectly clean. |
| Type   | LP / HP / BP / NOTCH | LP      | Which part of the sound the filter keeps (see [The filter](#the-filter)).                                                                    |
| Slope  | 12 / 24              | 12      | How steeply it cuts past the cutoff: 12 dB/octave (open) or 24 dB/octave (darker, rounder).                                                  |

The **FILT 1** and **FILT 2** tabs at the end of the knob row switch the panel between
Filter 1 and Filter 2. The window remembers which one was showing. Filter 2 has the same
Cutoff, Res, Drive, Type and Slope controls as Filter 1, plus:

| Param | Range    | Default | What it does                                                                                                |
| ----- | -------- | ------- | ----------------------------------------------------------------------------------------------------------- |
| ON    | on / off | off     | Switches Filter 2 into the sound. While it's off its controls grey out and the FILT 2 tab's label dims.     |
| PAR   | on / off | off     | Off: Filter 1 feeds Filter 2 (serial). On: both filter the same sound side by side, mixed 50/50 (parallel). |

Filter 2 starts as a high-pass at 20 Hz, so in serial switching it on changes nothing
until you raise its Cutoff. See [Two filters](#two-filters).

### Amp Envelope

| Param       | Range       | Default | What it does                                |
| ----------- | ----------- | ------- | ------------------------------------------- |
| A (Attack)  | 1 ms – 5 s  | 5 ms    | Time to rise to full volume.                |
| D (Decay)   | 1 ms – 5 s  | 300 ms  | Time to fall to the sustain level.          |
| S (Sustain) | 0–100%      | 70%     | Level held while the key is down.           |
| R (Release) | 1 ms – 10 s | 200 ms  | Time to fade out after the key is released. |

### Modulation

The panel opens with the **Source Select** chips: **LFO 1**, **LFO 2**, **ENV**, **VEL**
and **RAND**. Click one to enter mod mode for that source, and click it again to leave. See
[Mod mode](#mod-mode). A chip is outlined in the mod colour when its source is routed
somewhere. Which one is lit isn't saved with the patch. Under the chips, lines across the
panel mark off its Mod Envelope and LFO sections.

#### Mod Envelope

| Param       | Range       | Default | What it does                                                          |
| ----------- | ----------- | ------- | --------------------------------------------------------------------- |
| A (Attack)  | 1 ms – 5 s  | 1 ms    | Time to rise to its peak.                                             |
| D (Decay)   | 1 ms – 10 s | 500 ms  | Time to fall to the sustain level.                                    |
| S (Sustain) | 0–100%      | 0%      | Level held while the key is down. At 0% it's a one-shot attack/decay. |
| R (Release) | 1 ms – 10 s | 500 ms  | Time to fall back to zero after the key is released.                  |

Choose what it moves in [Mod mode](#mod-mode).

#### LFO

There are two LFOs with the same controls. The **LFO 1** and **LFO 2** tabs above the
knobs switch which one the section shows, and the window remembers which was showing. A
tab that isn't showing gets a small dot in the mod colour while its LFO is routed
somewhere. LFO 1 starts at 1 Hz and LFO 2 at 0.5 Hz; everything else starts the same.

| Param     | Range                    | Default | What it does                                                                                                            |
| --------- | ------------------------ | ------- | ----------------------------------------------------------------------------------------------------------------------- |
| Shape     | 0–100%                   | Sine    | The LFO's wave, morphing sine → triangle → saw → square like the oscillator.                                            |
| Rate      | 0.05–20 Hz               | 1 Hz    | Speed when not synced. Greyed out while SYNC is on.                                                                     |
| Fade      | Out 10 s – Off – In 10 s | Off     | Fades the LFO in (right of centre) or out (left) over this long from the start of each note. See [LFO fade](#lfo-fade). |
| RETRIG    | on / off                 | on      | On: each new note restarts the LFO from the start of its cycle. Off: one free-running LFO shared by all notes.          |
| SYNC      | on / off                 | off     | Follow the DAW's tempo instead of Rate.                                                                                 |
| Sync rate | 8 bars – 1/32            | 1/4     | Cycle length when synced, including dotted and triplet values. Greyed out while SYNC is off.                            |

Each LFO has its own copy of every setting, so the two can run at different speeds, one
synced and one free, or one retriggered per note and one shared. Choose what they move in
[Mod mode](#mod-mode).

### Scope

The screen that shows your sound, with its own chips and views. See
[The screens](#the-screens).

### Unison

| Param  | Range    | Default | What it does                                                                                                                  |
| ------ | -------- | ------- | ----------------------------------------------------------------------------------------------------------------------------- |
| ON     | on / off | off     | Switches unison in. While off, its knobs are greyed out and do nothing, and so do mod routes to Detune.                       |
| Voices | 1–7      | 3       | How many copies of the oscillators each note plays. 1 is the same as no unison.                                               |
| Detune | 0–100 ct | 25 ct   | How far the outer copies are detuned from the note, in cents. The others are spaced evenly in between. Greyed out at 1 voice. |
| Width  | 0–100%   | 50%     | How far the copies spread across the speakers. Greyed out at 1 voice.                                                         |

See [Unison](#unison-1).

### Crush

| Param | Range            | Default  | What it does                                                                                                                                                    |
| ----- | ---------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ON    | on / off         | off      | Switches the bitcrusher in. While off, its knobs are greyed out and do nothing, and so do mod routes to them. Flipping it fades over 10 ms, so it never clicks. |
| Bits  | 1–16 bits, Off   | 8 bits   | Bit depth. Fewer bits = bigger steps in volume = more grit. 16 shows as Off.                                                                                    |
| Steps | 2–256 steps, Off | 16 steps | How many flat stairs each wave cycle is cut into, following the note's pitch. Fewer = rougher and more chiptune-like. 256 shows as Off.                         |
| Mix   | 0–100%           | 100%     | Blend between the clean (0%) and crushed (100%) sound.                                                                                                          |

See [The bitcrusher](#the-bitcrusher).

### Noise

| Param | Range                           | Default | What it does                                                                                                       |
| ----- | ------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------ |
| Noise | 0–100%                          | 0%      | How much noise is mixed in with the oscillators. 0% is none.                                                       |
| Color | Dark 100% – White – Bright 100% | White   | The noise's tone. Left takes away highs, down to a muffled rumble. Right takes away lows, up to a thin, airy hiss. |

See [Noise](#noise-1).

### Mod slots

Each route you make in [Mod mode](#mod-mode) is stored in one of 16 slots. The slots don't
appear in the window, but your DAW lists them as parameters, named like **Mod 1 Source**,
**Mod 1 Dest** and **Mod 1 Amount**, so you can automate an amount. A slot does something
only once both its source and destination are set.

| Param  | Range                                                                                                                                                                                                                              | Default | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Source | Off, LFO 1, LFO 2, Mod Env, Velocity, Random                                                                                                                                                                                       | Off     | What does the moving (see [Modulation](#modulation-1)).                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Dest   | Off, Shape, Shape 2, Skew, Skew 2, Osc Mix, Cutoff, Res, Pitch, Pitch 2, Detune, Bits, Steps, Crush Mix, Drive, Cutoff 2, Res 2, Drive 2, Fine, Fine 2, Amp Attack, Amp Decay, Amp Sustain, Amp Release, Porta, Noise, Noise Color | Off     | What gets moved. Shape 2, Skew 2, Osc Mix and Pitch 2 are the Osc 2 knobs, Detune is the Unison knob, Bits, Steps and Crush Mix are the Crush knobs, Drive is Filter 1's Drive knob, Cutoff 2, Res 2 and Drive 2 are Filter 2's knobs, Fine is osc 1's Fine knob (it moves both oscillators), Fine 2 is osc 2's Fine knob (osc 2 only), Amp Attack, Decay, Sustain and Release are the Amp Envelope's knobs, Porta is the Global Porta knob, and Noise and Noise Color are the Noise knobs. |
| Amount | −100 to +100%                                                                                                                                                                                                                      | 0       | How far, shown in the destination's unit (like `+2.0 oct` or `−8.0 bits`). Negative flips the direction.                                                                                                                                                                                                                                                                                                                                                                                    |

## How it works

### Signal path

Each note gets its own voice, and every voice runs the same chain:

```
osc 1 + osc 2 (synced and/or ring-modded when on, blended by Mix), × unison copies spread left/right
  → + noise → bitcrusher → filter 1 (→ filter 2, when on) → amp envelope × velocity
```

With Filter 2's PAR on, filters 1 and 2 sit side by side instead, both fed by the
bitcrusher, and their outputs are mixed 50/50.

Each voice is stereo: everything after the oscillators runs once for the left side and
once for the right. Without unison (or with Width at 0) both sides are identical.

The voices are added together, scaled by Gain, then panned. Pan uses an equal-power
law, so loudness stays even across the sweep: at centre each side is at −3 dB, and hard
left or right puts the full level on that side only. With unison spreading the sound,
Pan works as a balance between the two sides. All
processing happens one sample at a time, so modulation is smooth with no stepping.

### Morphing between two patches

johnwave can hold two versions of a patch and blend between them with one slider:

- **A** is the knobs, as you see them in the window.
- **B** is a stored copy of the knobs. It's saved with the patch, and each copy of the
  plugin has its own.

To set one up:

1. Make the sound you want at the B end and click **STORE B**.
2. Change the knobs to the sound you want at the A end.
3. Drag the slider between **A** and **B**, or automate **Morph** in your DAW.

The knobs always show and change A, even with Morph turned up, and so do their mod arcs.
STORE B copies the knobs too, not the blend you're hearing. The filter curve on the FREQ
screen does follow the blend. With Morph at 0%, or no B stored, B has no effect.

To edit B, click **SWAP**, turn the knobs, then click SWAP again. Morph stays where it is,
so at 0% you hear B while you edit it.

**What blends and what jumps.** Most settings glide, moving the way their knob would.
Some have nothing in between, so they switch over partway, usually at 50%, and may click
on a held note:

- both Coarse knobs, so you don't hear a pitch slide
- filter Type and Slope
- Osc 2's SYNC
- Unison's ON switch and its number of voices
- each LFO's SYNC, Sync rate and RETRIG

**Sections on in only one patch.** If Osc 2, Filter 2 or Crush is on in just A or just B,
it fades in or out with its knobs held at that patch's settings. Unison's knobs are held
the same way, but its extra copies come or go all at once.

**Mod routes.** A's routes fade out as B's fade in, so each patch can use all 16 slots.

**What isn't part of it.** Voice Mode, Bend and Porta's LEGATO always follow the window.
They aren't stored in B, and SWAP leaves them alone.

Some things to watch for:

- **Undo.** Your DAW's undo covers the knobs but not B. Undoing a SWAP puts the knobs back
  but leaves B holding the same sound, so the old B is lost. Click SWAP again instead.
- **Swapping while a note plays** can cause a brief glitch.
- **Clicking SWAP twice very quickly** could lose one of the patches, if the DAW hasn't
  finished moving the knobs from the first click.

### The morphing oscillator

Shape slides through four classic waves, sine → triangle → saw → square, and crossfades
between the two neighbours at any position in between. For example, 50% is halfway from
triangle to saw.

Three things keep the morph sounding even:

- **Phase-aligned waves.** All four shapes start at zero and rise together, so their
  fundamentals line up. A blend between two shapes never partly cancels out and turns
  thin.
- **Equal loudness.** Every shape is scaled to the same RMS level, so turning Shape
  changes the timbre, not the volume. That's why the square looks smaller on the screen:
  it has more energy per cycle, so it's turned down to match.
- **Less aliasing.** The saw's and square's sudden jumps are smoothed with PolyBLEP, a
  cheap correction that removes most of the harsh, inharmonic overtones those jumps
  cause at high pitches.

Moving from sine toward square adds harmonics: sine has none, triangle has faint odd
harmonics, saw has all of them, and square has strong odd ones. In practice, Shape is a
brightness control with character, and modulating it (with an LFO or the Mod Envelope)
gives movement much like a filter sweep, but from the source itself.

### Skew

Each cycle of a wave has two halves. Skew squeezes the first half into less of the cycle
and stretches the second to fill the rest, or the other way round. At 50% they're equal.
What that does depends on the Shape:

- **Square**: pulse width. It gets thinner and more nasal as you move away from 50%.
- **Triangle**: leans over toward a ramp, which makes it brighter.
- **Sine**: tilts, which adds some soft harmonics.
- **Saw**: its straight ramp gets a bend in it.

Strong skews are a little quieter, as on analog synths. A lopsided wave sits off-centre,
so johnwave centres it again and turns it down if its peaks would go too high.

For the classic pulse-width sound, set Shape to 100% and route a slow LFO to Skew by a
small amount. It gives one oscillator some of the movement of two detuned ones.

### Two oscillators

Osc 2 is a second copy of the morphing oscillator, tuned relative to osc 1. Bend, osc 1's
Coarse and Fine, and Pitch routes move both together, so they always stay in tune with each
other. Osc 2's own Coarse, Fine, Pitch 2 routes and Fine 2 routes add on top.

Some ways to use it:

- **Detune.** Leave Coarse at 0 and set Fine a few cents off (try +7). The two
  drift in and out of phase, which gives the thick, moving sound of classic leads and
  pads. More cents = faster beating.
- **Layers.** Coarse at +12 or +7 adds an octave or a fifth on top; −12 with a sine
  Shape adds a sub.
- **Two timbres.** Give each oscillator a different Shape and use Mix (or a route to
  Osc Mix) to move between them.
- **Moving detune.** A small LFO → Pitch 2 route wobbles osc 2 alone, so the
  thickness breathes.

Mix is an equal-power crossfade. Two detuned oscillators add up by power, not by
level, so a plain 50/50 blend would dip by about 3 dB in the middle. This way the
loudness stays even across the whole knob.

Each note starts osc 2 at a random point in its cycle. If it always started in step
with osc 1, two oscillators at the same pitch could partly cancel on one note and sound
full on the next.

The bitcrusher comes after the blend, and its Steps follow osc 1's pitch. With osc 2
tuned to another interval, its stairs don't land evenly on its own cycle, which adds a
little extra grit.

### Sync and ring mod

Two switches by Osc 2's label change how it relates to osc 1. Both only work while
Osc 2 is on, and they can be used together.

**SYNC** (hard sync) restarts osc 2's cycle every time osc 1 starts a new one. Osc 2 is
then heard at osc 1's pitch whatever it's tuned to, and its Coarse and Fine reshape the
wave instead: osc 2 gets cut off partway through its own cycle, over and over, which
adds bright, tearing harmonics. Turning Coarse 2 up sweeps those harmonics up without
changing the note. The jump at each restart is smoothed with PolyBLEP, like the saw's
and square's own jumps.

- **Sync sweep.** Osc 2 on saw, Mix toward osc 2, then route the Mod Envelope (or an
  LFO) to Pitch 2. This is the classic sync lead.
- **Below 0.** With Coarse 2 below 0, osc 2 never finishes a cycle before it
  restarts, so you hear the same slice of its wave over and over. Most of the classic
  sync sound is from 0 up.

Flipping SYNC while a note plays switches instantly and may click.

**RING** (ring mod) multiplies the two oscillators. The result contains the sum and the
difference of their frequencies, but neither of the originals. With two sines, osc 1 at
220 Hz and osc 2 at 330 Hz, you hear 110 Hz and 550 Hz. When those land off the harmonic series,
the tone turns bell-like or metallic. It takes osc 2's place in the mix, so Mix fades
from plain osc 1 (0%) to the ring tone (100%).

- **Bells.** Both oscillators on sine, Coarse 2 at an odd interval like +7 or +11, a
  fast amp Decay and some Release.
- **Classic ring.** Coarse 2 at 0 and Fine 2 nudged slightly off, for a hollow,
  slowly shifting tone.
- **Metallic sync.** SYNC and RING together, with the Mod Envelope on Pitch 2. Osc 2
  is synced first, then multiplied.

Multiplying two waves makes the result quieter, so the ring tone is turned up by √3 to
about the level of a single shape. Two oscillators at the same pitch multiply to a
wave that sits above zero on average (a DC offset), which would thump as notes start
and stop, so a gentle high-pass at 10 Hz takes that back out.

### Unison

Unison plays several copies of the oscillators (osc 1 and osc 2 together) for every
note, each slightly detuned and placed at a different point between the speakers. As
the copies drift in and out of phase, the sound gets wide and shimmering: with a saw
and 5–7 voices, that's the classic "supersaw". Switch it on with
**ON**. One note still uses one voice, so you can play 8-note chords with unison on, and
it works in Mono too.

The copies are spaced evenly. The outer two sit at ±Detune and furthest left and right
(as set by Width), and the rest fill in between. With an odd number of voices, one copy
sits right on the note in the centre, which keeps the pitch solid even at wide detunes.
Every copy is shifted the same way for osc 1 and osc 2, so osc 2's tuning against osc 1
stays the same in each copy.

The copies are added by power, so the level stays the same whatever the Voices count:
more voices sound wider and thicker, not louder. Each copy starts each note at a random
point in its cycle. If they all started together, every note would open with a
"whoosh" as they spread apart.

Some tips:

- **Detune**: around 10–25 ct is lush; 40 ct and up gets sour and dramatic. Detune is
  skewed, so the small values get more of the knob.
- **Width** at 0% keeps the thickness but makes it mono, which helps a bass sit in the
  middle of a mix.
- **Mod Env → Detune**, negative, with Sustain at 0: each note starts wide and settles
  tight.

Changing Voices or flipping ON while a note is held can give a small tick, as copies come
and go.

### Noise

Noise is a hiss with no pitch. A little adds breath to a pad or air to a lead. A lot, with
a short envelope, makes percussion.

It joins the oscillators before the bitcrusher, so Crush, the filters and the amp envelope
all shape it too. At 100% it's about as loud as one oscillator playing a sine. Each voice
makes its own noise, but the unison copies don't, so it stays in the centre however wide
Unison is.

**Color** tilts the tone around 1 kHz. The loudness is evened out as you turn it, so
only the tone changes.

- **Attack noise.** Leave Noise at 0% and route Mod Env → Noise, positive, with a short
  Decay: each note starts with a puff of noise.
- **Wind.** Turn Noise up, use a BP filter with some Res, and route a slow LFO to Cutoff.

### The filter

A resonant state-variable filter that stays stable and smooth even when the cutoff
moves every sample, which matters because the envelope and LFO sweep it. At full
resonance it rings strongly but stops just short of self-oscillation, so it never
whistles on its own.

The Type switch picks which part of the sound it keeps:

- **LP (low-pass)** keeps everything below the cutoff and cuts above it. The classic
  warm, closing-down sound.
- **HP (high-pass)** keeps everything above the cutoff and cuts below it, thinning the
  sound out. With Cutoff at its default 20 kHz it cuts almost everything, so turn
  Cutoff down when you switch to HP.
- **BP (band-pass)** keeps a band around the cutoff and cuts both sides: a thin, nasal
  sound. Resonance makes the band narrower without making it louder.
- **NOTCH** cuts a band around the cutoff and keeps the rest. Sweeping it gives a
  phaser-like hollow. Resonance makes the cut narrower.

All four types come out of the same filter at once, so switching while a note plays
doesn't reset it.

The Slope switch sets how hard it cuts past the cutoff:

- **12** (12 dB/octave): one filter stage. Gentle and open; the default.
- **24** (24 dB/octave): two stages in a row, so the cut is twice as steep: darker,
  rounder lows, the classic "fat" synth filter. Only the second stage resonates, so you
  still get one clean peak, not two stacked up. The peak is a little softer than at 12,
  which is normal for 4-pole filters. Flipping the slope while a note sounds can click
  slightly.

**Drive** pushes the sound into the filter harder, in two ways at once:

- Before the filter, a soft clipper rounds off the peaks and lifts the quieter parts,
  adding harmonics for the filter to shape. Loud peaks stay at the same level, so
  turning Drive up thickens the sound more than it makes it louder.
- Inside the filter, its resonance saturates the way an analog filter's parts do. At
  high Res the peak gets squashed and grinds instead of ringing cleanly.

Try 24 dB, high Res and high Drive for an aggressive, growling sweep, or Mod Env → Drive
for a bark at the start of every note. At high Drive with the filter wide open, very
bright patches can pick up a faint metallic fizz (aliasing); pulling Cutoff down a little
removes it.

Cutoff modulation is measured in octaves, so a given amount sounds the same anywhere in
the range: +1 octave always doubles the cutoff.

### Two filters

Filter 2 is a second copy of the same filter, with its own Cutoff, Res, Drive, Type and
Slope. It's off by default; switch it on with **ON** on the FILT 2 tab.

- **Serial** (PAR off): the sound goes through Filter 1, then Filter 2. Each one cuts
  on top of the other. The classic use is a high-pass into a low-pass: Filter 2's
  high-pass trims the lows while Filter 1's low-pass shapes the top, leaving a band you
  can move from both ends.
- **Parallel** (PAR on): both filters get the same sound and their outputs are mixed
  50/50. Two band-passes at different cutoffs give two resonant humps, like the
  formants of a voice; sweep one to get vowel-like "wah" and "yow" sounds. A low-pass
  with Filter 2 left wide open blends a filtered sound with the full one.

In parallel, the two filters' outputs can partly cancel where they overlap. A low-pass
and a high-pass at the same cutoff leave a dip there rather than a flat line. The FREQ
screen's curve shows this exactly.

Switching Filter 2 on or off, or flipping PAR, fades over 10 ms, so it doesn't click
mid-note. While Filter 2 is off it isn't run at all and costs no CPU.

Filter 2's knobs are mod destinations too (**Cutoff 2**, **Res 2**, **Drive 2**), in the
same units as Filter 1's. In mod mode the FILT 1 and FILT 2 tabs stay clickable, so you
can arm a source, switch to FILT 2 and drag its knobs. A tab whose knobs have routes, but
isn't showing, gets a small dot in the mod colour, so no route is ever out of sight.

### The bitcrusher

The crusher makes the sound lo-fi in two separate ways, one per knob:

- **Bits** snaps every sample to a coarse grid of volume levels, like an old sampler.
  Fewer bits gives bigger steps, which adds grit and a hiss-like edge.
- **Steps** holds each sample for a while before taking the next, turning the wave into
  a staircase. A plain crusher holds for a fixed time, which adds tones that have
  nothing to do with the note and sounds metallic on a synth. Here the hold follows the
  note's pitch (including bend and pitch modulation), so every cycle gets the same number
  of stairs. The added tones are then all harmonics of the note: it stays in tune and
  sounds like a chiptune or lo-fi sampler rather than clanging. 2–4 steps gives hollow,
  square-ish tones; 8–16 is classic chip crunch.

Each voice has its own crusher, so chords stay clean of each other's steps and every
note can be crushed by a different amount (with Velocity or the Mod Env). It comes
before the filter, so lowering Cutoff smooths its edges into something warmer, and
before the amp envelope, so the grit stays the same as a note fades.

Both knobs move smoothly, including in between whole values (7.5 bits, 10.3 steps), so
they're good to sweep with modulation.

### Envelopes

- **Amp envelope (ADSR)** sets each note's volume over time, multiplied by how hard you
  played the note (velocity). Attack rises from wherever the level currently is, so
  retriggering a note never clicks. Decay and release fall exponentially, and their
  times mean roughly how long it takes to get 99% of the way.
- **Mod envelope (ADSR)** works like the amp envelope, but it moves whatever you route
  it to instead of the volume. With Sustain at 0 (the default) it rises
  to a peak and falls back to zero while the key is still held. That's for one-shot
  movement at the start of a note, such as a filter "pluck" or a bright attack that
  settles into a sine. Turn Sustain up to hold the movement for as long as the key is
  down. Release then sets how long it takes to return to zero after you let go.

### Modulation

Each route connects one source to one destination by an amount. Any source can
go to any destination. Where several routes push the same destination, their amounts add
up, and the result is kept within the destination's range.

Sources:

- **LFO 1**, **LFO 2**: swing both ways, −1 to +1.
- **Mod Env**: 0 to 1, following the mod envelope's shape over each note.
- **Velocity**: 0 to 1, how hard the note was played. Fixed for the length of the note.
- **Random**: LFO 1's sample & hold, −1 to +1. A new random level each LFO 1 cycle,
  following LFO 1's Rate and SYNC. Each note gets its own levels while LFO 1's RETRIG is
  on. (LFO 2 has no Random of its own.)

Each LFO follows its own Fade, so with a fade set it ramps in or out over each note.
Random follows LFO 1's Fade.

Destinations, and what an amount of 100% means for each:

| Dest           | Unit                 | At 100%                                                  |
| -------------- | -------------------- | -------------------------------------------------------- |
| Shape, Shape 2 | Shape range          | the whole 0–100%                                         |
| Skew, Skew 2   | Skew range           | 90% (the whole 5–95%)                                    |
| Osc Mix        | Mix range            | the whole 0–100%                                         |
| Cutoff         | octaves              | 6 oct (+1 oct doubles the cutoff)                        |
| Res            | Res range            | the whole 0–100%                                         |
| Drive          | Drive range          | the whole 0–100%                                         |
| Cutoff 2       | octaves              | 6 oct, like Cutoff                                       |
| Res 2, Drive 2 | Res and Drive ranges | the whole 0–100%                                         |
| Pitch          | semitones            | 24 st (both oscillators)                                 |
| Pitch 2        | semitones            | 36 st (osc 2 only)                                       |
| Fine           | cents                | 100 ct (both oscillators)                                |
| Fine 2         | cents                | 100 ct (osc 2 only)                                      |
| Amp A, D, R    | octaves              | 6 oct (+1 oct doubles the time, −1 halves it)            |
| Amp Sustain    | Sustain range        | the whole 0–100%                                         |
| Porta          | octaves              | 6 oct (+1 oct doubles the glide time, −1 halves it)      |
| Detune         | cents                | 100 ct (the whole Detune range)                          |
| Bits           | bits                 | 15 bits (the whole 1–16)                                 |
| Steps          | octaves              | 7 oct (+1 oct doubles the steps, −7 takes 256 down to 2) |
| Crush Mix      | Crush Mix range      | the whole 0–100%                                         |
| Noise          | Noise range          | the whole 0–100%                                         |
| Noise Color    | Color range          | 200% (all the way from dark to bright)                   |

A positive amount always turns the destination's knob clockwise. For Bits and Steps that
means cleaner, so use a **negative** amount to add crush. Modulation can bring crush in
even with the Bits or Steps knob at Off, as long as Crush is switched ON.

Some starting points:

- Mod Env → Cutoff, positive: a filter pluck on every note.
- Mod Env → Drive, positive: a growl on each note's attack that settles to clean.
- LFO 1 → Shape: the wave slowly morphs, like a filter sweep from the source itself.
- LFO 1 → Pitch, small amount, Fade at In 800 ms: delayed vibrato that arrives once a
  note is held.
- LFO 1 → Cutoff, Fade at Out 1 s: a wobble on the attack that settles to still.
- LFO 1 → Cutoff synced to 1/8, plus LFO 2 → Shape slow and free: a rhythmic wobble
  whose tone keeps drifting.
- Mod Env → Steps, around −4 oct: each note starts chiptune-crunchy and cleans up.
- Velocity → Bits, negative: harder hits get grittier.
- Mod Env → Pitch 2: osc 2 starts off-pitch and slides in, a "zap" on every note.

**Mod arcs.** A knob with a route to it shows an arc in the mod colour (currently cyan)
on a thin outer ring just outside its value arc. The arc covers every position all its
routes together can push it to, while the value arc underneath still shows where the
knob itself is set. Even a tiny amount gets a short visible arc, and a mod-colour dot in
the middle of the knob marks it as modulated at a glance. A faint slice of the same
colour fills the knob from that dot out to the arc, so the range is easy to read from a
distance. Pitch routes show on the
Coarse knob, Pitch 2 routes on Osc 2's Coarse, and Detune routes on the Unison Detune
knob.

### Mod mode

Mod mode is where you set up modulation, by dragging the knobs you want to move.

1. Click a Source Select chip (**LFO 1**, **LFO 2**, **ENV**, **VEL** or **RAND**). It
   lights up in the mod colour and the window switches to an x-ray view of that source:
   - Every knob it can move gets its name in the mod colour, outlined like a chip, so
     you can see at a glance where the source can go.
   - Knobs it already moves show a mod arc (and dot) for **just that source's** reach.
   - Knobs that can't be modulated go dim and ignore the mouse.
2. Drag a target knob up or down to set how much the source moves it. The knob's own
   value doesn't change; you're setting the route's amount, and the readout shows it
   in the destination's unit (like `LFO 1 > Cutoff  +2.0 oct`). Hold Shift for fine control.
   - Hovering a target the source doesn't reach yet shows **drag to add** in the
     readout. The first drag claims the first free slot. If all 16 are used, the
     readout says **Matrix full**.
   - Dragging a knob the source already reaches edits that route.
   - A slot whose amount is dragged back to 0 does nothing, so it counts as free and
     gets reused by the next new route.
3. To remove that source's routes to a knob, hover the knob: its name turns into
   **Remove**. Click it, and it lights up as **Sure?** (the readout says _Click again to
   remove_). Click again to remove. Moving off the knob, dragging it, or waiting a moment
   cancels, so a stray click mid-performance can't lose a route. Double-click doesn't
   remove routes.
4. Click the lit chip again to leave mod mode. (Esc also works in hosts that pass
   keys through to the plugin; Ableton doesn't.)

**The live tick.** While a note plays in mod mode, a short tick in the mod colour rides
across the value arc, showing where the source is pushing that knob right now. It
follows the newest note, like the screen. With an LFO you see it sweep, with ENV rise
and fall, with VEL sit where the key was struck, and with RAND jump each step.

Greyed-out knobs whose section is off (like the Osc 2 knobs with Osc 2 off) can still be
routed in mod mode. They stay dimmer so they read as off, and their routes do nothing
until you switch the section on.

### Poly and Mono

- **Poly:** up to 8 voices. When all 8 are busy, a new note takes over the oldest voice
  that's already fading out, and failing that the oldest held one. Replaying a key that
  is still sounding reuses its voice instead of doubling it.
- **Mono:** one voice. Playing a new key while another is held changes the
  pitch without restarting the envelopes (sliding there with Porta on). Releasing it
  falls back to the key still held.
  Switching modes releases any notes that are playing.

### Porta

Porta (portamento) makes the pitch slide from one note to the next instead of
jumping. The slide is a straight line in semitones, so it sounds even all the way, and
it always takes the Porta time: a semitone and two octaves both arrive on time. Osc 2,
the unison copies and the crusher's Steps all slide along.

- **Mono:** the note slides from wherever the pitch is right now. Change key mid-slide
  and it turns around from that point. Letting go of a key and falling back to one
  still held slides back too. With LEGATO on, only overlapping notes slide and a
  detached note starts on its own pitch: the classic lead setup, where you choose
  per note whether it glides by how you play.
- **Poly:** each new note slides in from the last note played, so chords swoop in.
  With LEGATO on, only notes pressed while other keys are held slide.

The very first note never slides, since there's nothing to slide from.

Porta is also a mod destination. Each note's slide takes the Porta time from when the
note started, stretched or squeezed by any Porta routes as it goes: try **Velocity →
Porta**, negative, so hard hits snap to the note and soft ones drift in. Routes only
change how long a slide takes, up to 2 s. With Porta at Off nothing slides, whatever is routed.

### LFO sync and retrigger

This applies to each LFO on its own. With SYNC on, the LFO's speed follows the DAW's
tempo. With RETRIG off as well, the shared LFO also locks to the song position while the
transport plays, so it lands in the same place on every bar. With RETRIG on, each note
gets its own LFO that starts from the beginning of its cycle, which suits per-note
wobbles that start the same way every time.

### LFO fade

Each LFO has its own Fade. It sets how much of that LFO each note gets over time, counted
from the moment the note starts:

- **Centre (Off)**: the full LFO straight away, as without a fade.
- **Right (In)**: the LFO starts at nothing and rises steadily to full over the set time,
  then stays there. The classic use is delayed vibrato, the way a singer or violinist
  lets a held note start to waver.
- **Left (Out)**: the LFO starts at full and falls steadily to nothing, then stays
  still. Good for a wobble or flutter on the attack only.

The knob is skewed, so short fades (under a second or so) get most of its travel.
Double-click to return it to Off. You can also type a value like `in 500 ms`, `out 2 s`
or `off`.

Every note gets its own fade, even with RETRIG off: the shared LFO keeps running, but each
note's share of it still starts from that note's beginning. A legato pitch change in mono
doesn't restart the fade, just as it doesn't restart the envelopes. Fade scales the LFO's
output, so it affects every route from that LFO at once (for LFO 1, Random too), and the
live tick in mod mode shows the faded value.

### The screens

The **oscillator screen** is in the Scope panel, under the readout. The **WAVE** and **FREQ** chips
underneath switch between its two views. In each view, the chips along the top switch
its lines on and off. All of them start on except DEPTH, and the view and chips are saved
with the patch.

**WAVE** shows two cycles of the newest note's oscillators right now, after modulation,
drawn as tall as the note is loud. So it swells on the attack and shrinks away on the
release.

- **OSC**: both oscillators blended together, before noise, Crush and the filter, as a bold
  line. Recent shapes leave a short fading trail behind it. The line's colour drifts as
  Shape goes from sine to square. (Each oscillator's own shape is the small wave beside
  its Shape knob.)
- **OUT**: what the synth actually played, with noise, Crush, the filter, unison and any
  other notes, lined up with osc 1's cycles. It's a thin trace in the mod colour. With
  none of those in play, it lands right on the OSC line.
- **DEPTH**: a 3D view. The live wave moves to the front, and the last 0.8 seconds of
  waves roll away behind it toward a horizon. It applies to whichever of OSC and OUT are
  on, and replaces OSC's fading trail.

With nothing playing, WAVE shows just a faint centre line.

**FREQ** shows low to high frequencies left to right, from 20 Hz to 20 kHz, with
gridlines at 100 Hz, 1 kHz and 10 kHz.

- **FILTER**: the filter's response curve, showing what it lets through at each
  frequency (−36 to +24 dB, with 0 dB at the faint line across). With Filter 2 on it
  shows both filters together, serial or parallel. While a note plays, it follows that
  note's cutoffs and resonances, mod routes and all. Otherwise it shows the knobs, blended
  with B if Morph is up.
- **OUT**: a live spectrum of the output behind the curve, as a soft filled hill. It has
  its own scale, from 0 dBFS at the top to −90 dBFS at the bottom.

The screen's chips fade and ignore clicks in mod mode. (The Filter panel's FILT 1 and
FILT 2 tabs don't: see [Two filters](#two-filters). Nor do the LFO tabs.)

The **small waves** beside each Shape knob (Osc 1, Osc 2 and whichever LFO is showing)
show the shape that knob is set to (with Skew, for the oscillators), without modulation.
Each sits in a little frame like a tiny copy of the screen, with a centre line. Osc 2's
dims while Osc 2 is off.
