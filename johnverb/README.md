# johnverb

A stereo plate reverb (CLAP + VST3), the companion effect to the
[johnwave](/README.md) synth. It's built from the same UI kit and DSP, in the
`shared` crate.

- **Reverb:** Pre-delay, Size, Decay, Damping and Mix, on a Dattorro plate
- **Filters:** two filters on the reverb only (off by default), placed before or
  after the plate, with a FREQ curve showing their combined response

![reverb-image](/johnverb/docs/images/johnverb_1.jpg)

## Build

```sh
cargo xtask bundle johnverb --release
```

This writes `target/bundled/johnverb.vst3` and `target/bundled/johnverb.clap`.
Install them the same way as johnwave (see the main [README](/README.md#deploy-macos)).

## Test

```sh
cargo test -p johnverb
```
