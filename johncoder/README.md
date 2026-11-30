# johncoder

A stereo filter-bank vocoder (CLAP + VST3), a companion effect to the
[johnwave](/README.md) synth. It's built from the same UI kit and DSP, in the
`shared` crate.

johncoder makes no sound of its own. It takes two signals from the DAW: the
**carrier** (usually a synth), whose pitch and tone you hear, and the
**modulator** (usually a voice), whose changing spectrum shapes it. One comes in
on the track johncoder sits on, the other through its sidechain.

- **Bands:** 8, 12, 16, 24 or 32, spread evenly in pitch from **Low** to
  **High**. **Width** sets how wide each band is: narrow is thin and robotic,
  wide is smooth. The level holds steady as these change.
- **Formant:** moves the carrier's bands up or down against the modulator's
  (±12 semitones). The voice sounds smaller or bigger, and the notes stay the same.
- **Attack / Release:** how fast each band opens and closes as the voice moves.
- **Sibilance:** adds the modulator's top end (above 5 kHz) straight to the
  output, so consonants like "s" and "t" stay crisp.
- **Mix / Out:** dry carrier against vocoded sound, and the final level.
- **Carrier MAIN / SIDE:** which input is the carrier.
- **Meters:** one bar per band, showing the modulator's level in each.

## Using it in Ableton

1. Put johncoder on the synth track (play chords; bright pads and saws work best).
2. In johncoder's title bar, open the sidechain section and pick the vocal track
   as its input.
3. Leave **Carrier** on **MAIN**. To work the other way round, with johncoder
   on the vocal track and the synth in the sidechain, switch it to **SIDE**.

## Build

```sh
cargo xtask bundle johncoder --release
```

This writes `target/bundled/johncoder.vst3` and `target/bundled/johncoder.clap`.
Install them the same way as johnwave (see the main [README](/README.md#deploy-macos)).

## Test

```sh
cargo test -p johncoder
```
