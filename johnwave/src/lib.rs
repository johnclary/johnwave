use nice_plug::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

mod ab;
#[cfg(test)]
mod bench;
mod editor;
mod env;
mod modulation;
mod noise;
mod notes;
mod osc;
mod screen;
mod spectrum;
mod trail;
mod unison;
mod voice;
// Shared with the other plugins; imported at the crate root so `crate::filter` etc. still work.
use shared::fade::SwitchFade;
use shared::{crush, filter, freq_view, knob, lfo, neon, readout, theme, widgets};
use ab::{BlendMemo, LfoPatch, Patch, SlotPatch};
use env::AdsrSettings;
use filter::{FilterSlope, FilterType};
use lfo::{Lfo, SyncDivision};
use modulation::{enum_id, LiveSources, ModSlotParams, Routes, SlotDest, SlotSource, MATRIX_SLOTS};
use shared::modulation::Dest;
use nice_plug::plugin::ParamValue;
use notes::NoteStack;
use screen::{OutputCapture, SharedScreen};
use unison::PanMemo;
use voice::{LfoSettings, Porta, VoiceParams, VoicePool};
use editor::JohnwaveEditor;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, RepaintNotifier};

/// Wave-morphing synth: 8-voice polyphonic, or mono with legato.
pub struct Johnwave {
    params: Arc<SynthParams>,
    sample_rate: f32,

    voices: VoicePool,
    /// Held keys, most recent last. Only used in mono mode (last-note priority).
    notes: NoteStack,
    /// One always-running copy of each LFO. With an LFO's retrigger off, every voice
    /// follows its copy, so they all wobble in step (and, when synced, in time with the
    /// song).
    free_lfos: [Lfo; 2],
    /// The mode in effect last sample, to detect when the Voice Mode switch changes.
    mode: VoiceMode,
    /// The pitch bend wheel, 0..1 with 0.5 = centred. Smoothed, because MIDI sends the
    /// wheel as a series of small jumps that would otherwise sound steppy.
    bend: Smoother<f32>,
    /// The Crush switch as a 0..1 fade, so flipping it mid-note doesn't click.
    crush_fade: SwitchFade,
    /// The same for the Osc 2 switch.
    osc2_fade: SwitchFade,
    /// The same for Osc 2's Ring switch.
    ring_fade: SwitchFade,
    /// The same for the Filter 2 switch.
    filter2_fade: SwitchFade,
    /// The PAR switch as a 0..1 fade (1 = parallel), so it doesn't click
    /// either.
    routing_fade: SwitchFade,
    /// Remembers where each unison copy is panned, until Width or the count changes.
    unison_pan: PanMemo,
    /// The audio thread's own copy of the stored B patch, refreshed once per block.
    patch_b: Option<Patch>,
    /// Remembers the slow parts of blending A and B, until a knob or Morph moves.
    blend_memo: BlendMemo,
    /// The plugin window's size and whether it's open.
    editor_state: Arc<EguiEditorState>,
    /// What the window's screen shows: the newest voice's oscillators, or nothing when
    /// silent. The audio thread writes it and the window reads it (see `screen.rs`).
    display: Arc<SharedScreen>,
    /// The last moment of real output, for the screen's OUT line.
    capture: Arc<OutputCapture>,
    /// Whether the capture was running last block, to notice it starting again.
    capturing: bool,
    /// The newest voice's mod source values, for mod mode's live tick.
    live_sources: Arc<LiveSources>,
    /// Lets the audio thread tell the window to redraw (the waveform moved).
    repaint: RepaintNotifier,
}

/// What happens to the voices' sound on the way out: how loud, and where between the
/// speakers.
#[derive(Clone, Copy)]
struct Output {
    gain: f32,
    pan: f32,
}

#[derive(Enum, PartialEq, Clone, Copy)]
pub enum VoiceMode {
    #[id = "poly"]
    Poly,
    #[id = "mono"]
    #[name = "Mono"]
    Mono,
}

#[derive(Params)]
pub struct SynthParams {
    #[id = "voice_mode"]
    pub voice_mode: EnumParam<VoiceMode>,

    /// 0 = sine, 33% = triangle, 67% = saw, 100% = square.
    #[id = "morph"]
    pub morph: FloatParam,
    /// Bends the wave: how much of the cycle its first half takes. 50% = unbent; on the
    /// square it's pulse width.
    #[id = "skew"]
    pub skew: FloatParam,

    // The second oscillator. Off by default, so older patches sound the same.
    #[id = "osc2_on"]
    pub osc2_on: BoolParam,
    /// Osc 2's wave, like Shape.
    #[id = "osc2_morph"]
    pub osc2_morph: FloatParam,
    /// Osc 2's Skew.
    #[id = "osc2_skew"]
    pub osc2_skew: FloatParam,
    /// Osc 2's tuning against osc 1, in whole semitones.
    #[id = "osc2_coarse"]
    pub osc2_coarse: IntParam,
    /// Osc 2's tuning against osc 1, in cents.
    #[id = "osc2_fine"]
    pub osc2_fine: FloatParam,
    /// Hard sync: osc 2 starts its cycle over each time osc 1 does, so it plays at osc
    /// 1's pitch and its own tuning changes its tone instead.
    #[id = "osc2_sync"]
    pub osc2_sync: BoolParam,
    /// Ring mod: osc 2's place in the mix goes to osc 1 × osc 2.
    #[id = "osc2_ring"]
    pub osc2_ring: BoolParam,
    /// The blend: 0 = only osc 1, 100% = only osc 2.
    #[id = "osc_mix"]
    pub osc_mix: FloatParam,

    // The noise source (see `noise.rs`). At 0 it's off, so older patches sound the same.
    /// How loud the noise is, mixed in after the oscillators.
    #[id = "noise"]
    pub noise: FloatParam,
    /// The noise's tone: −1 = dark, 0 = white, 1 = bright.
    #[id = "noise_color"]
    pub noise_color: FloatParam,

    // Unison (see `unison.rs`).
    /// The on/off switch. While off, each note plays one copy, whatever Voices says.
    #[id = "uni_on"]
    pub unison_on: BoolParam,
    /// How many copies of the oscillators each note plays (while Unison is on).
    #[id = "uni_voices"]
    pub unison_voices: IntParam,
    /// How far the outer copies are detuned, in cents.
    #[id = "uni_detune"]
    pub unison_detune: FloatParam,
    /// How far the copies spread across the speakers.
    #[id = "uni_width"]
    pub unison_width: FloatParam,

    // The two LFOs. `id_prefix` puts "lfo_" or "lfo2_" in front of each id inside
    // `LfoParams`, so LFO 1's are `lfo_rate`, `lfo_shape`, ... as they were before there
    // was an LFO 2, and old patches load.
    #[nested(id_prefix = "lfo")]
    pub lfo: LfoParams,
    #[nested(id_prefix = "lfo2")]
    pub lfo2: LfoParams,

    /// Which part of the sound the filter keeps (low-pass, high-pass, ...).
    #[id = "filter_type"]
    pub filter_type: EnumParam<FilterType>,
    /// 12 dB/octave (one stage) or 24 dB/octave (two, steeper).
    #[id = "filter_slope"]
    pub filter_slope: EnumParam<FilterSlope>,
    /// Filter cutoff in Hz.
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    /// Peak at the cutoff: 0 = none, 1 = strong ringing (stops short of self-oscillation).
    #[id = "resonance"]
    pub resonance: FloatParam,
    /// How hard the sound is pushed into the filter: 0 = clean, 1 = thick and gritty.
    #[id = "filter_drive"]
    pub filter_drive: FloatParam,

    // The second filter. Off by default, so older patches sound the same.
    #[id = "filter2_on"]
    pub filter2_on: BoolParam,
    /// Off = serial (Filter 1 into Filter 2). On = parallel (side by side, mixed 50/50).
    #[id = "filter_parallel"]
    pub filter_parallel: BoolParam,
    /// Filter 2's type, slope, cutoff, resonance and drive, like Filter 1's.
    #[id = "filter2_type"]
    pub filter2_type: EnumParam<FilterType>,
    #[id = "filter2_slope"]
    pub filter2_slope: EnumParam<FilterSlope>,
    #[id = "cutoff2"]
    pub cutoff2: FloatParam,
    #[id = "resonance2"]
    pub resonance2: FloatParam,
    #[id = "filter2_drive"]
    pub filter2_drive: FloatParam,

    // Bitcrusher, applied in each voice before the filter (see `crush.rs`).
    /// The on/off switch. While off, the knobs (and routes to them) do nothing.
    #[id = "crush_on"]
    pub crush_on: BoolParam,
    /// Bit depth: 16 = clean, 1 = harshest.
    #[id = "crush_bits"]
    pub crush_bits: FloatParam,
    /// Sample-rate reduction, following the note: how many stairs each wave cycle is
    /// cut into. Fewer = rougher. The top setting is off.
    #[id = "crush_steps"]
    pub crush_steps: FloatParam,
    /// Blend between the clean (0) and crushed (1) sound.
    #[id = "crush_mix"]
    pub crush_mix: FloatParam,

    // The Mod Env is a second ADSR. What it moves is set in the mod matrix.
    #[id = "menv_att"]
    pub mod_env_attack: FloatParam,
    #[id = "menv_dec"]
    pub mod_env_decay: FloatParam,
    /// Level held while the key is down. 0 (the default) makes it an attack/decay envelope.
    #[id = "menv_sus"]
    pub mod_env_sustain: FloatParam,
    #[id = "menv_rel"]
    pub mod_env_release: FloatParam,

    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "sustain"]
    pub sustain: FloatParam,
    #[id = "release"]
    pub release: FloatParam,

    #[id = "gain"]
    pub gain: FloatParam,
    /// Where the sound sits between the speakers: −1 = left, 0 = centre, 1 = right.
    #[id = "pan"]
    pub pan: FloatParam,

    /// How far the pitch bend wheel goes, in semitones each way.
    #[id = "bend_range"]
    pub bend_range: IntParam,
    /// Transpose in whole semitones.
    #[id = "coarse"]
    pub coarse: IntParam,
    /// Fine tune in cents (100 cents = 1 semitone).
    #[id = "fine"]
    pub fine: FloatParam,
    /// Portamento: how long each new note takes to slide in from the last, in ms.
    /// 0 = off.
    #[id = "porta"]
    pub porta: FloatParam,
    /// Only slide when the new key is pressed while another is still held.
    #[id = "porta_legato"]
    pub porta_legato: BoolParam,

    /// The mod matrix: each slot routes one source to one destination.
    /// `nested(array)` saves slot 1 as `mod_src_1`, `mod_dst_1`, `mod_amt_1`, and so on.
    #[nested(array, group = "Mod Matrix")]
    pub mod_slots: [ModSlotParams; MATRIX_SLOTS],

    /// How far the sound is from A (the knobs) to B (the stored patch). It does nothing
    /// while B is empty. It isn't called `morph` because that's the Shape knob's id. Last
    /// in the list, so the knobs before it keep their places on controllers.
    #[id = "ab_morph"]
    pub ab_morph: FloatParam,

    // Which lines the oscillator screen shows, from its chips. These are saved with the
    // patch but aren't parameters: the DAW doesn't list them and they can't be
    // automated. An atomic bool can be shared between threads without locking.
    /// The WAVE view's OSC chip: both oscillators blended. Still saved as "screen_mix"
    /// (its old name), so older patches keep their setting.
    #[persist = "screen_mix"]
    pub screen_mix: Arc<AtomicBool>,
    #[persist = "screen_out"]
    pub screen_out: Arc<AtomicBool>,
    /// The WAVE view's DEPTH chip: the last moment of waves going back to the horizon.
    #[persist = "screen_depth"]
    pub screen_depth: Arc<AtomicBool>,
    /// The FREQ view's filter curve.
    #[persist = "screen_filter"]
    pub screen_filter: Arc<AtomicBool>,
    /// The FREQ view's live spectrum of the output (its OUT chip).
    #[persist = "screen_spectrum"]
    pub screen_spectrum: Arc<AtomicBool>,
    /// Which view the screen shows: `editor::SCREEN_VIEW_WAVE` or `SCREEN_VIEW_FREQ`.
    #[persist = "screen_view"]
    pub screen_view: Arc<AtomicU8>,
    /// Which filter the Filter panel shows: `editor::FILTER_TAB_1` or `FILTER_TAB_2`.
    #[persist = "filter_tab"]
    pub filter_tab: Arc<AtomicU8>,
    /// Which LFO the Modulation panel shows: `editor::LFO_TAB_1` or `LFO_TAB_2`.
    #[persist = "lfo_tab"]
    pub lfo_tab: Arc<AtomicU8>,

    /// The stored B patch, or `None` while it's empty (see `ab.rs`). The lock keeps the
    /// audio thread from reading it halfway through a change. The window should hold it
    /// only long enough to swap in a finished patch.
    #[persist = "patch_b"]
    pub patch_b: Arc<RwLock<Option<Patch>>>,
}

impl SynthParams {
    /// Both LFOs' settings, LFO 1 first.
    pub fn lfos(&self) -> [&LfoParams; 2] {
        [&self.lfo, &self.lfo2]
    }
}

/// One LFO's settings. `SynthParams` holds two of these (see its `id_prefix`es).
#[derive(Params)]
pub struct LfoParams {
    /// Speed in Hz.
    #[id = "rate"]
    pub rate: FloatParam,
    /// The wave: 0 = sine, 33% = triangle, 67% = saw, 100% = square.
    #[id = "shape"]
    pub shape: FloatParam,
    /// Restart the cycle on each fresh (non-legato) note.
    #[id = "retrig"]
    pub retrigger: BoolParam,
    /// Follow the DAW's tempo instead of the Rate knob.
    #[id = "sync"]
    pub sync: BoolParam,
    /// Cycle length when synced.
    #[id = "div"]
    pub division: EnumParam<SyncDivision>,
    /// Fades the LFO in (positive) or out (negative) over this many ms from each note's
    /// start. 0 = Off.
    #[id = "fade"]
    pub fade: FloatParam,
}

impl LfoParams {
    /// LFO `number` (1 or 2), named so the DAW can tell them apart, starting at `rate_hz`.
    fn new(number: usize, rate_hz: f32) -> Self {
        Self {
            rate: FloatParam::new(
                format!("LFO {number} Rate"),
                rate_hz,
                FloatRange::Skewed {
                    min: 0.05,
                    max: 20.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            shape: FloatParam::new(format!("LFO {number} Shape"), 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_value_to_string(Arc::new(lfo::shape_name))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            retrigger: BoolParam::new(format!("LFO {number} Retrigger"), true),
            sync: BoolParam::new(format!("LFO {number} Sync"), false),
            division: EnumParam::new(format!("LFO {number} Sync Rate"), SyncDivision::Quarter),
            fade: lfo_fade_param(number),
        }
    }
}

/// An envelope time knob in milliseconds. It's skewed so the short times get more
/// of the knob's travel.
fn time_param(name: &str, default_ms: f32, max_ms: f32) -> FloatParam {
    FloatParam::new(
        name,
        default_ms,
        FloatRange::Skewed {
            min: 1.0,
            max: max_ms,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_value_to_string(Arc::new(ms_text))
    .with_string_to_value(Arc::new(ms_from_text))
}

/// A time in milliseconds as text: "250 ms", or "1.50 s" from a second up.
fn ms_text(ms: f32) -> String {
    if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.2} s", ms / 1000.0)
    }
}

/// Read a typed time: "250 ms", "1.5 s", or a plain number of milliseconds.
fn ms_from_text(text: &str) -> Option<f32> {
    let s = text.trim().to_lowercase();
    if let Some(n) = s.strip_suffix("ms") {
        n.trim().parse().ok()
    } else if let Some(n) = s.strip_suffix('s') {
        n.trim().parse::<f32>().ok().map(|secs| secs * 1000.0)
    } else {
        s.parse().ok()
    }
}

/// The LFO Fade knob: −10 s (fade out) to +10 s (fade in), Off in the middle. Skewed
/// both ways from the centre, so short fades get most of the knob.
fn lfo_fade_param(number: usize) -> FloatParam {
    FloatParam::new(
        format!("LFO {number} Fade"),
        0.0,
        FloatRange::SymmetricalSkewed {
            min: -lfo::MAX_FADE_MS,
            max: lfo::MAX_FADE_MS,
            factor: FloatRange::skew_factor(-2.0),
            center: 0.0,
        },
    )
    .with_value_to_string(Arc::new(fade_text))
    .with_string_to_value(Arc::new(fade_from_text))
}

/// Show the fade as "In 500 ms", "Out 2.00 s" or "Off".
fn fade_text(ms: f32) -> String {
    if ms.abs() < 1.0 {
        "Off".to_string()
    } else if ms > 0.0 {
        format!("In {}", ms_text(ms))
    } else {
        format!("Out {}", ms_text(-ms))
    }
}

/// Read a typed fade: "in 500 ms", "out 2 s", "off", or a signed time ("-2 s").
fn fade_from_text(text: &str) -> Option<f32> {
    let s = text.trim().to_lowercase();
    if s == "off" {
        Some(0.0)
    } else if let Some(rest) = s.strip_prefix("out") {
        ms_from_text(rest).map(|ms| -ms.abs())
    } else if let Some(rest) = s.strip_prefix("in") {
        ms_from_text(rest).map(f32::abs)
    } else {
        ms_from_text(&s)
    }
}

/// The Porta knob: 0–2 s, skewed like the envelope times, with 0 shown as Off.
fn porta_param() -> FloatParam {
    FloatParam::new(
        "Porta",
        0.0,
        FloatRange::Skewed {
            min: 0.0,
            max: voice::MAX_PORTA_S * 1000.0,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_value_to_string(Arc::new(|ms| if ms < 0.5 { "Off".into() } else { ms_text(ms) }))
    .with_string_to_value(Arc::new(|s| {
        if s.trim().eq_ignore_ascii_case("off") { Some(0.0) } else { ms_from_text(s) }
    }))
}

/// The Noise Color knob's text: "Dark 40%", "White", "Bright 75%".
fn color_text(color: f32) -> String {
    let percent = (color.abs() * 100.0).round();
    if percent == 0.0 {
        "White".into()
    } else if color < 0.0 {
        format!("Dark {percent:.0}%")
    } else {
        format!("Bright {percent:.0}%")
    }
}

/// Reads what `color_text` writes, or a plain number in % (negative = dark).
fn color_from_text(text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase();
    if text == "white" {
        return Some(0.0);
    }
    let (sign, rest) = if let Some(rest) = text.strip_prefix("dark") {
        (-1.0, rest)
    } else if let Some(rest) = text.strip_prefix("bright") {
        (1.0, rest)
    } else {
        (1.0, text.as_str())
    };
    let number: f32 = rest.trim().trim_end_matches('%').trim().parse().ok()?;
    Some((sign * number / 100.0).clamp(-1.0, 1.0))
}

/// An oscillator's Skew knob. Starts at 50%, which leaves the wave unbent, so older
/// patches sound the same.
fn skew_param(name: &str) -> FloatParam {
    FloatParam::new(
        name,
        crate::osc::CENTER_SKEW,
        FloatRange::Linear { min: crate::osc::MIN_SKEW, max: crate::osc::MAX_SKEW },
    )
    .with_smoother(SmoothingStyle::Linear(20.0))
    .with_unit("%")
    .with_value_to_string(formatters::v2s_f32_percentage(0))
    .with_string_to_value(formatters::s2v_f32_percentage())
}

impl Default for SynthParams {
    fn default() -> Self {
        Self {
            voice_mode: EnumParam::new("Voice Mode", VoiceMode::Poly),
            // Shown as "Shape" (it used to be "Morph"). The code still calls it `morph`,
            // and the id stays "morph" so saved projects and automation keep working.
            morph: FloatParam::new("Shape", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            skew: skew_param("Skew"),

            osc2_on: BoolParam::new("Osc 2", false),
            osc2_morph: FloatParam::new("Osc 2 Shape", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            osc2_skew: skew_param("Osc 2 Skew"),
            osc2_coarse: IntParam::new("Osc 2 Coarse", 0, IntRange::Linear { min: -36, max: 36 })
                .with_unit(" st"),
            osc2_fine: FloatParam::new("Osc 2 Fine", 0.0, FloatRange::Linear { min: -100.0, max: 100.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit(" ct")
                .with_value_to_string(Arc::new(|ct| format!("{ct:+.0}"))),
            osc2_sync: BoolParam::new("Osc 2 Sync", false),
            osc2_ring: BoolParam::new("Osc 2 Ring", false),
            osc_mix: FloatParam::new("Osc Mix", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            noise: FloatParam::new("Noise", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            noise_color: FloatParam::new("Noise Color", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_value_to_string(Arc::new(color_text))
                .with_string_to_value(Arc::new(color_from_text)),

            // Off by default, so a new instance sounds the same as before. Voices starts
            // at 3, so switching Unison on does something straight away (like Crush).
            unison_on: BoolParam::new("Unison", false),
            unison_voices: IntParam::new(
                "Unison Voices",
                3,
                IntRange::Linear { min: 1, max: unison::MAX_VOICES as i32 },
            ),
            // Skewed so the small detunes, where most of the sweet spots are, get more
            // of the knob's travel.
            unison_detune: FloatParam::new(
                "Unison Detune",
                25.0,
                FloatRange::Skewed {
                    min: 0.0,
                    max: unison::MAX_DETUNE_CT,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_unit(" ct")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            unison_width: FloatParam::new("Unison Width", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            // LFO 2 starts slower, so the two are easy to tell apart.
            lfo: LfoParams::new(1, 1.0),
            lfo2: LfoParams::new(2, 0.5),

            cutoff: FloatParam::new(
                "Cutoff",
                20_000.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            filter_type: EnumParam::new("Filter Type", FilterType::LowPass),
            // 12 dB by default, so older patches sound the same.
            filter_slope: EnumParam::new("Filter Slope", FilterSlope::Db12),
            resonance: FloatParam::new("Resonance", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            // Off by default, so older patches sound the same.
            filter_drive: FloatParam::new("Drive", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            // Off by default, so older patches sound the same. It starts as a high-pass
            // at the bottom, so in Serial switching it on changes nothing until Cutoff 2
            // comes up: the classic high-pass into low-pass.
            filter2_on: BoolParam::new("Filter 2", false),
            filter_parallel: BoolParam::new("Filter Parallel", false),
            filter2_type: EnumParam::new("Filter 2 Type", FilterType::HighPass),
            filter2_slope: EnumParam::new("Filter 2 Slope", FilterSlope::Db12),
            cutoff2: FloatParam::new(
                "Cutoff 2",
                20.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance2: FloatParam::new("Resonance 2", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            filter2_drive: FloatParam::new("Drive 2", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            // Off by default, so older patches sound the same. The knobs start somewhere
            // you can hear, so switching Crush on does something straight away.
            crush_on: BoolParam::new("Crush", false),
            crush_bits: FloatParam::new(
                "Crush Bits",
                8.0,
                FloatRange::Linear { min: crush::MIN_BITS, max: crush::MAX_BITS },
            )
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_value_to_string(Arc::new(|bits| {
                if bits >= crush::MAX_BITS { "Off".into() } else { format!("{bits:.1} bit") }
            })),
            crush_steps: FloatParam::new(
                "Crush Steps",
                16.0,
                // Skewed so the low end, where each step is most audible, gets more of
                // the knob's travel.
                FloatRange::Skewed {
                    min: crush::MIN_STEPS,
                    max: crush::MAX_STEPS,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_value_to_string(Arc::new(|steps| {
                if steps >= crush::MAX_STEPS { "Off".into() } else { format!("{steps:.0} steps") }
            })),
            crush_mix: FloatParam::new("Crush Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            mod_env_attack: time_param("Mod Env Attack", 1.0, 5_000.0),
            mod_env_decay: time_param("Mod Env Decay", 500.0, 10_000.0),
            mod_env_sustain: FloatParam::new(
                "Mod Env Sustain",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            mod_env_release: time_param("Mod Env Release", 500.0, 10_000.0),

            attack: time_param("Attack", 5.0, env::MAX_ATTACK_S * 1000.0),
            decay: time_param("Decay", 300.0, env::MAX_DECAY_S * 1000.0),
            sustain: FloatParam::new("Sustain", 0.7, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            release: time_param("Release", 200.0, env::MAX_RELEASE_S * 1000.0),

            gain: FloatParam::new(
                "Gain",
                util::db_to_gain(-12.0),
                FloatRange::gain_range(-48.0, 0.0),
            )
            .with_smoother(SmoothingStyle::Logarithmic(50.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            pan: FloatParam::new("Pan", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_value_to_string(Arc::new(|v| pan_name(v)))
                .with_string_to_value(Arc::new(|s| pan_from_text(s))),

            bend_range: IntParam::new("Bend Range", 2, IntRange::Linear { min: 0, max: 24 })
                .with_unit(" st"),
            coarse: IntParam::new("Coarse", 0, IntRange::Linear { min: -24, max: 24 })
                .with_unit(" st"),
            fine: FloatParam::new("Fine", 0.0, FloatRange::Linear { min: -100.0, max: 100.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit(" ct")
                .with_value_to_string(Arc::new(|ct| format!("{ct:+.0}"))),
            porta: porta_param(),
            porta_legato: BoolParam::new("Porta Legato", false),

            // `from_fn` builds the array by calling this once per slot (i = 0, 1, ...).
            mod_slots: std::array::from_fn(|i| ModSlotParams::new(i + 1)),

            ab_morph: FloatParam::new("Morph", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0))
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),

            // Everything showing to start with.
            screen_mix: Arc::new(AtomicBool::new(true)),
            screen_out: Arc::new(AtomicBool::new(true)),
            screen_depth: Arc::new(AtomicBool::new(false)),
            screen_filter: Arc::new(AtomicBool::new(true)),
            screen_spectrum: Arc::new(AtomicBool::new(true)),
            screen_view: Arc::new(AtomicU8::new(editor::SCREEN_VIEW_WAVE)),
            filter_tab: Arc::new(AtomicU8::new(editor::FILTER_TAB_1)),
            lfo_tab: Arc::new(AtomicU8::new(editor::LFO_TAB_1)),
            patch_b: Arc::new(RwLock::new(None)),
        }
    }
}

/// Show Pan as "L50", "C" or "R50" (percent of the way to that side).
fn pan_name(value: f32) -> String {
    let percent = (value * 100.0).round() as i32;
    match percent {
        0 => "C".to_string(),
        p if p < 0 => format!("L{}", -p),
        p => format!("R{p}"),
    }
}

/// Read typed-in Pan text: "C", "L30", "r 100", or a plain number (−100..100).
fn pan_from_text(text: &str) -> Option<f32> {
    let t = text.trim().to_ascii_uppercase();
    let percent = if t == "C" {
        0.0
    } else if let Some(rest) = t.strip_prefix('L') {
        -rest.trim().parse::<f32>().ok()?
    } else if let Some(rest) = t.strip_prefix('R') {
        rest.trim().parse::<f32>().ok()?
    } else {
        t.parse::<f32>().ok()?
    };
    Some((percent / 100.0).clamp(-1.0, 1.0))
}

/// Left and right levels for a pan position (−1..=1), using the equal-power law: the
/// two levels trace a quarter circle, so left² + right² is always 1 and the sound stays
/// equally loud as it moves. At centre each side is √½ ≈ 0.707 (−3 dB).
fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4; // 0 (left) to π/2 (right)
    (angle.cos(), angle.sin())
}

/// The pitch shift shared by every voice, in semitones: the bend wheel plus tuning.
/// `bend` is 0..1 with 0.5 = centred, so `(bend - 0.5) * 2` runs −1..=1.
fn pitch_offset_st(bend: f32, bend_range_st: f32, coarse_st: f32, fine_cents: f32) -> f32 {
    (bend - 0.5) * 2.0 * bend_range_st + coarse_st + fine_cents / 100.0
}

/// Turn matrix slots (source, destination, amount −1..=1) into routes, scaling each
/// amount to its destination's unit. A slot with a blank source or destination is
/// skipped.
pub(crate) fn matrix_routes(slots: impl Iterator<Item = (SlotSource, SlotDest, f32)>) -> Routes {
    shared::modulation::matrix_routes(slots.map(|(source, dest, amount)| (source.source(), dest.dest(), amount)))
}

/// The four knobs that came before the mod matrix: (old id, source, destination). Their
/// values were already in the destination's unit.
const OLD_MOD_KNOBS: [(&str, SlotSource, SlotDest); 4] = [
    ("lfo_depth", SlotSource::Lfo, SlotDest::Shape),
    ("lfo_cut", SlotSource::Lfo, SlotDest::Cutoff),
    ("menv_amt", SlotSource::ModEnv, SlotDest::Shape),
    ("menv_cut", SlotSource::ModEnv, SlotDest::Cutoff),
];

/// Move an old patch's "LFO/Mod Env to Shape/Cutoff" knobs into matrix slots, so it
/// sounds the same. Each knob that was turned up takes the next slot. Patches saved with
/// the matrix are left alone.
fn migrate_fixed_knobs(params: &mut BTreeMap<String, ParamValue>) {
    if params.contains_key("mod_src_1") {
        return;
    }
    let mut slot = 1;
    for (old_id, source, dest) in OLD_MOD_KNOBS {
        // `remove` takes the old value out of the patch (nothing uses that id any more).
        let Some(ParamValue::F32(value)) = params.remove(old_id) else {
            continue;
        };
        // Every destination in the table is a real one, so `dest()` is never `None`.
        let (Some(scale), true) = (dest.dest().map(|d| d.max_amount()), value != 0.0) else {
            continue;
        };
        params.insert(format!("mod_src_{slot}"), ParamValue::String(enum_id(source).into()));
        params.insert(format!("mod_dst_{slot}"), ParamValue::String(enum_id(dest).into()));
        params.insert(format!("mod_amt_{slot}"), ParamValue::F32(value / scale));
        slot += 1;
    }
}

/// The Mod Env used to have no Release knob: its release time was its decay time.
/// Patches from before then get Release = Decay, so they sound the same. (Their Sustain
/// gets the default of 0, which is what it used to be.)
fn migrate_mod_env_release(params: &mut BTreeMap<String, ParamValue>) {
    if params.contains_key("menv_rel") {
        return;
    }
    if let Some(&ParamValue::F32(decay)) = params.get("menv_dec") {
        params.insert("menv_rel".into(), ParamValue::F32(decay));
    }
}

/// nice-plug only loads the fields a project has, so opening one from before B existed
/// would leave the last project's B in place. This says it's empty instead (`null` is how
/// `None` is saved).
fn migrate_missing_b(fields: &mut BTreeMap<String, String>) {
    fields.entry("patch_b".into()).or_insert_with(|| "null".into());
}

/// A bend smoother that starts with the wheel centred. 5 ms is quick enough to feel
/// immediate but smooths out the jumps between MIDI bend messages.
fn centred_bend() -> Smoother<f32> {
    let bend = Smoother::new(SmoothingStyle::Linear(5.0));
    bend.reset(0.5);
    bend
}

impl Default for Johnwave {
    fn default() -> Self {
        Self {
            params: Arc::new(SynthParams::default()),
            sample_rate: 44_100.0,
            voices: VoicePool::default(),
            notes: NoteStack::default(),
            free_lfos: Default::default(),
            mode: VoiceMode::Poly,
            bend: centred_bend(),
            crush_fade: SwitchFade::default(),
            osc2_fade: SwitchFade::default(),
            ring_fade: SwitchFade::default(),
            filter2_fade: SwitchFade::default(),
            routing_fade: SwitchFade::default(),
            unison_pan: PanMemo::default(),
            patch_b: None,
            blend_memo: BlendMemo::default(),
            editor_state: editor::default_state(),
            display: Arc::new(SharedScreen::default()),
            capture: Arc::new(OutputCapture::default()),
            capturing: false,
            live_sources: Arc::new(LiveSources::default()),
            repaint: RepaintNotifier::new(),
        }
    }
}

impl Johnwave {
    fn handle_event(&mut self, event: NoteEvent<()>) {
        let porta = Porta {
            seconds: self.porta_ms() / 1000.0,
            legato_only: self.params.porta_legato.value(),
        };
        match event {
            NoteEvent::NoteOn { key, velocity, .. } => {
                let note = key.number_or_middle_c();
                match self.mode {
                    VoiceMode::Poly => self.voices.note_on(note, velocity, self.sample_rate, porta),
                    VoiceMode::Mono => {
                        let legato = self.notes.top().is_some();
                        self.notes.push(note);
                        // Another key still held: change pitch only. Fresh press: retrigger.
                        if legato {
                            self.voices.mono_glide(note, porta);
                        } else {
                            self.voices.mono_start(note, velocity, self.sample_rate, porta);
                        }
                    }
                }
            }
            NoteEvent::NoteOff { key, .. } => {
                let note = key.number_or_middle_c();
                match self.mode {
                    VoiceMode::Poly => self.voices.note_off(note),
                    VoiceMode::Mono => {
                        self.notes.remove(note);
                        match self.notes.top() {
                            // Fall back to the previously held key without retriggering
                            // (gliding back, with Porta on).
                            Some(prev) => self.voices.mono_glide(prev, porta),
                            None => self.voices.mono().release(),
                        }
                    }
                }
            }
            // Bend affects every voice. `channel` is ignored: all 16 MIDI channels bend
            // the whole synth.
            NoteEvent::MidiPitchBend { value, .. } => {
                self.bend.set_target(self.sample_rate, value);
            }
            // The DAW wants these notes cut off immediately (e.g. a choke group).
            NoteEvent::Choke { .. } => {
                self.voices.reset();
                self.notes.clear();
            }
            _ => (),
        }
    }

    /// LFO `i`'s speed for this block (0 = LFO 1): its Rate knob, or the note value at
    /// the DAW's tempo when synced. When synced, the playing song and Retrigger off, its
    /// shared copy is also lined up with the song position, so its cycle always lands on
    /// the beat.
    fn update_lfo_rate(&mut self, i: usize, transport: &Transport) -> f32 {
        let lfo = self.lfo_patch(i);
        if !lfo.sync {
            return lfo.rate;
        }
        self.free_lfos[i].synced_rate(lfo.division, transport, !lfo.retrigger)
    }

    /// LFO `i`'s settings, partway to B's if Morph is up. This runs between samples, so it
    /// looks at where Morph last got to (`previous_value`) without moving it on.
    fn lfo_patch(&self, i: usize) -> LfoPatch {
        let lfo = self.params.lfos()[i];
        let a = LfoPatch::read(lfo, lfo.shape.value());
        match &self.patch_b {
            Some(b) => ab::blend_lfo(lfo, &a, &b.lfos[i], self.params.ab_morph.smoothed.previous_value()),
            None => a,
        }
    }

    /// The Porta time in ms, partway to B's in the same way.
    fn porta_ms(&self) -> f32 {
        let a = self.params.porta.value();
        match &self.patch_b {
            Some(b) => ab::blend_porta(&self.params, a, b.porta, self.params.ab_morph.smoothed.previous_value()),
            None => a,
        }
    }

    /// Once per block: copy the stored B, in case it has changed. The audio thread can't
    /// wait, so if the window is changing it right now, the last copy is used for one more
    /// block.
    fn update_patch_b(&mut self) {
        if let Ok(stored) = self.params.patch_b.try_read() {
            self.patch_b = *stored;
        }
    }

    /// Once per block: pass what's being played to the window's screen, and ask it to
    /// redraw if the waves visibly changed. Skipped while the window is closed.
    fn update_display(&self) {
        if !self.editor_state.is_open() {
            return;
        }
        let newest = self.voices.newest_display();
        // The live tick's values go across every block. The window asks for its own
        // redraws while it's showing them, so no repaint request is needed here.
        self.live_sources.store(newest.map(|v| v.sources));
        let wave = newest.map(|v| v.wave);
        let changed = match (wave, self.display.load()) {
            (Some(now), Some(shown)) => now.moved(&shown),
            // Started or stopped playing.
            (now, shown) => now.is_some() != shown.is_some(),
        };
        if changed {
            self.display.store(wave);
            self.repaint.request_repaint();
        }
        // The real output changes all the time (detune drifts, the filter moves), so
        // while the OUT line or the spectrum is showing a note, redraw every block.
        if let Some(v) = newest.filter(|_| self.capturing) {
            self.capture.mark_cycle(v.osc1_phase, v.osc1_freq, self.sample_rate);
            self.repaint.request_repaint();
        }
    }

    /// Read every knob for this sample and blend in B, to share with all voices, plus the
    /// Gain and Pan that go on afterwards. It advances every smoother and fade by one sample, so it's
    /// called exactly once per sample. `lfo_rates` are this block's LFO speeds (see
    /// `update_lfo_rate`).
    fn read_params(&mut self, lfo_rates: [f32; 2]) -> (VoiceParams, Output) {
        let a = self.read_patch();
        // Morph moves on every sample, even while there's no B for it to go to.
        let m = self.params.ab_morph.smoothed.next();
        let (patch, routes) = match &self.patch_b {
            Some(b) => ab::blend(&self.params, &a, b, m, &mut self.blend_memo),
            None => (a, a.routes()),
        };
        (self.voice_params(&patch, routes, lfo_rates), Output { gain: patch.gain, pan: patch.pan })
    }

    /// The knobs as they are this sample. Reading `.smoothed.next()` advances a knob's
    /// smoother by one sample, and the switches' fades work the same way.
    fn read_patch(&mut self) -> Patch {
        let p = &self.params;
        Patch {
            morph: p.morph.smoothed.next(),
            skew: p.skew.smoothed.next(),
            coarse: p.coarse.value(),
            fine: p.fine.smoothed.next(),
            osc2_amount: self.osc2_fade.next(),
            osc2_morph: p.osc2_morph.smoothed.next(),
            osc2_skew: p.osc2_skew.smoothed.next(),
            osc2_coarse: p.osc2_coarse.value(),
            osc2_fine: p.osc2_fine.smoothed.next(),
            osc2_sync: p.osc2_sync.value(),
            osc2_ring: self.ring_fade.next(),
            osc_mix: p.osc_mix.smoothed.next(),
            noise: p.noise.smoothed.next(),
            noise_color: p.noise_color.smoothed.next(),
            unison_on: p.unison_on.value(),
            unison_voices: p.unison_voices.value(),
            unison_detune: p.unison_detune.smoothed.next(),
            unison_width: p.unison_width.smoothed.next(),
            lfos: p.lfos().map(|lfo| LfoPatch::read(lfo, lfo.shape.smoothed.next())),
            filter_type: p.filter_type.value(),
            filter_slope: p.filter_slope.value(),
            cutoff: p.cutoff.smoothed.next(),
            resonance: p.resonance.smoothed.next(),
            filter_drive: p.filter_drive.smoothed.next(),
            filter2_amount: self.filter2_fade.next(),
            filter_parallel: self.routing_fade.next(),
            filter2_type: p.filter2_type.value(),
            filter2_slope: p.filter2_slope.value(),
            cutoff2: p.cutoff2.smoothed.next(),
            resonance2: p.resonance2.smoothed.next(),
            filter2_drive: p.filter2_drive.smoothed.next(),
            crush_amount: self.crush_fade.next(),
            crush_bits: p.crush_bits.smoothed.next(),
            crush_steps: p.crush_steps.smoothed.next(),
            crush_mix: p.crush_mix.smoothed.next(),
            // The envelopes read their knobs directly, with no smoothing.
            mod_env_attack: p.mod_env_attack.value(),
            mod_env_decay: p.mod_env_decay.value(),
            mod_env_sustain: p.mod_env_sustain.value(),
            mod_env_release: p.mod_env_release.value(),
            attack: p.attack.value(),
            decay: p.decay.value(),
            sustain: p.sustain.value(),
            release: p.release.value(),
            gain: p.gain.smoothed.next(),
            pan: p.pan.smoothed.next(),
            porta: p.porta.value(),
            // Every amount smoother advances, even for an Off slot, so turning the slot
            // on later doesn't start from a stale value.
            slots: std::array::from_fn(|i| {
                let slot = &p.mod_slots[i];
                SlotPatch {
                    source: slot.source.value(),
                    dest: slot.dest.value(),
                    amount: slot.amount.smoothed.next(),
                }
            }),
        }
    }

    /// Turn a patch into what the voices need: some settings are combined, some change
    /// unit, and the bend wheel and shared LFOs join in. It advances those by one sample,
    /// so it's also called exactly once per sample.
    fn voice_params(&mut self, patch: &Patch, routes: Routes, lfo_rates: [f32; 2]) -> VoiceParams {
        // Each LFO's settings, and its shared copy's output (used while its
        // Retrigger is off).
        let lfos: [LfoSettings; 2] = std::array::from_fn(|i| {
            let LfoPatch { shape, retrigger, fade, .. } = patch.lfos[i];
            let shared = self.free_lfos[i].next_if(!retrigger, lfo_rates[i], self.sample_rate, shape);
            LfoSettings {
                rate: lfo_rates[i],
                shape,
                fade_ms: fade,
                shared: (!retrigger).then_some(shared),
            }
        });
        let unison_voices = patch.unison_copies();
        VoiceParams {
            morph: patch.morph,
            osc2_amount: patch.osc2_amount,
            osc2_morph: patch.osc2_morph,
            skew: patch.skew,
            osc2_skew: patch.osc2_skew,
            osc2_pitch_st: patch.osc2_coarse as f32 + patch.osc2_fine / 100.0,
            osc2_sync: patch.osc2_sync,
            osc2_ring: patch.osc2_ring,
            osc_mix: patch.osc_mix,
            noise: patch.noise,
            noise_color: patch.noise_color,
            unison_voices,
            unison_detune_ct: patch.unison_detune,
            unison_pan: self.unison_pan.get(unison_voices, patch.unison_width),
            lfos,
            pitch_st: pitch_offset_st(
                self.bend.next(),
                self.params.bend_range.value() as f32,
                patch.coarse as f32,
                patch.fine,
            ),
            filter_type: patch.filter_type,
            filter_slope: patch.filter_slope,
            cutoff_hz: patch.cutoff,
            resonance: patch.resonance,
            filter_drive: patch.filter_drive,
            filter2_amount: patch.filter2_amount,
            filter_parallel: patch.filter_parallel,
            filter2_type: patch.filter2_type,
            filter2_slope: patch.filter2_slope,
            cutoff2_hz: patch.cutoff2,
            resonance2: patch.resonance2,
            filter2_drive: patch.filter2_drive,
            crush_amount: patch.crush_amount,
            crush_bits: patch.crush_bits,
            crush_steps: patch.crush_steps,
            crush_mix: patch.crush_mix,
            routes,
            amp_env: AdsrSettings {
                attack_s: patch.attack / 1000.0,
                decay_s: patch.decay / 1000.0,
                sustain: patch.sustain,
                release_s: patch.release / 1000.0,
            },
            mod_env: AdsrSettings {
                attack_s: patch.mod_env_attack / 1000.0,
                decay_s: patch.mod_env_decay / 1000.0,
                sustain: patch.mod_env_sustain,
                release_s: patch.mod_env_release / 1000.0,
            },
        }
    }
}

impl Plugin for Johnwave {
    const NAME: &'static str = "johnwave";
    const VENDOR: &'static str = "john";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    // `MidiCCs` (not `Basic`) so the DAW also sends pitch bend, not just notes.
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type Editor = EguiEditor<JohnwaveEditor>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    /// Runs on every saved patch just before it loads, so old patches can be updated.
    fn filter_state(state: &mut PluginState) {
        migrate_fixed_knobs(&mut state.params);
        migrate_mod_env_release(&mut state.params);
        migrate_missing_b(&mut state.fields);
    }

    /// The DAW asks for the window when you open the plugin.
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        nice_plug_egui::create_egui_editor(
            self.editor_state.clone(),
            self.repaint.clone(),
            EguiNiceSettings::new().with_tile("johnwave"),
            JohnwaveEditor::new(
                self.params.clone(),
                self.display.clone(),
                self.capture.clone(),
                self.live_sources.clone(),
                self.repaint.clone(),
            ),
        )
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        self.display.set_sample_rate(self.sample_rate);
        true
    }

    fn reset(&mut self) {
        self.voices.reset();
        self.notes.clear();
        self.free_lfos.iter_mut().for_each(Lfo::reset);
        self.bend.reset(0.5);
        // Start at the switches' positions, with no fade.
        self.crush_fade.reset(self.params.crush_on.value());
        self.osc2_fade.reset(self.params.osc2_on.value());
        self.ring_fade.reset(self.params.osc2_ring.value());
        self.filter2_fade.reset(self.params.filter2_on.value());
        self.routing_fade.reset(self.params.filter_parallel.value());
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.update_patch_b();
        let transport = context.transport();
        let lfo_rates = [self.update_lfo_rate(0, transport), self.update_lfo_rate(1, transport)];
        let mut next_event = context.next_event();

        // The Crush, Osc 2, Ring, Filter 2 and PAR switches fade rather than jump.
        self.crush_fade.update(self.params.crush_on.value(), self.sample_rate);
        self.osc2_fade.update(self.params.osc2_on.value(), self.sample_rate);
        self.ring_fade.update(self.params.osc2_ring.value(), self.sample_rate);
        self.filter2_fade.update(self.params.filter2_on.value(), self.sample_rate);
        self.routing_fade.update(self.params.filter_parallel.value(), self.sample_rate);

        // Switching between Poly and Mono releases whatever was playing, so no voice
        // gets stuck on.
        let mode = self.params.voice_mode.value();
        if mode != self.mode {
            self.voices.release_all();
            self.notes.clear();
            self.mode = mode;
        }

        // Only keep the output for the screen while the window is open showing it: the
        // OUT line in WAVE, or the spectrum in FREQ. Starting again, whatever's left in
        // the ring is from earlier, so it's dropped.
        let wanted = match self.params.screen_view.load(Ordering::Relaxed) {
            editor::SCREEN_VIEW_FREQ => &self.params.screen_spectrum,
            _ => &self.params.screen_out,
        };
        let capturing = self.editor_state.is_open() && wanted.load(Ordering::Relaxed);
        if capturing && !self.capturing {
            self.capture.restart();
        }
        self.capturing = capturing;

        for (sample_id, channel_samples) in buffer.iter_samples().enumerate() {
            // Apply all events scheduled at or before this sample.
            while let Some(event) = next_event {
                if event.timing() > sample_id as u32 {
                    break;
                }
                self.handle_event(event);
                next_event = context.next_event();
            }

            let (p, output) = self.read_params(lfo_rates);
            let (out_l, out_r) = self.voices.next(&p, self.sample_rate);
            // The OUT line: both sides together, before Gain and Pan, so it's on the same
            // scale as the screen's other lines.
            if capturing {
                self.capture.push((out_l + out_r) / 2.0);
            }
            let gain = output.gain;
            // Pan works as a balance on the stereo voices. Without unison both sides are
            // the same, so it's the same equal-power pan as ever.
            let (left, right) = pan_gains(output.pan);
            // The layout is always stereo, so there are exactly two channels.
            for (channel, sample) in channel_samples.into_iter().enumerate() {
                *sample = if channel == 0 { out_l * gain * left } else { out_r * gain * right };
            }
        }

        self.update_display();
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Johnwave {
    const CLAP_ID: &'static str = "dev.john.johnwave";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("A simple wave-morphing synth");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Johnwave {
    const VST3_CLASS_ID: [u8; 16] = *b"JohnwaveSynth001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nice_export_clap!(Johnwave);
nice_export_vst3!(Johnwave);

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn pan_centre_is_equal_and_hard_sides_are_silent_opposite() {
        let (l, r) = pan_gains(0.0);
        assert!(close(l, r) && close(l, std::f32::consts::FRAC_1_SQRT_2));
        let (l, r) = pan_gains(-1.0);
        assert!(close(l, 1.0) && close(r, 0.0));
        let (l, r) = pan_gains(1.0);
        assert!(close(l, 0.0) && close(r, 1.0));
    }

    #[test]
    fn pan_keeps_total_power_constant() {
        for i in -10..=10 {
            let (l, r) = pan_gains(i as f32 / 10.0);
            assert!(close(l * l + r * r, 1.0));
        }
    }

    #[test]
    fn pan_text_round_trips() {
        assert_eq!(pan_name(0.0), "C");
        assert_eq!(pan_name(-0.5), "L50");
        assert_eq!(pan_name(1.0), "R100");
        assert_eq!(pan_from_text("c"), Some(0.0));
        assert_eq!(pan_from_text("L50"), Some(-0.5));
        assert_eq!(pan_from_text("r 100"), Some(1.0));
        assert_eq!(pan_from_text("-25"), Some(-0.25));
        assert_eq!(pan_from_text("nonsense"), None);
    }

    fn old_patch(values: &[(&str, f32)]) -> BTreeMap<String, ParamValue> {
        values
            .iter()
            .map(|&(id, v)| (id.to_string(), ParamValue::F32(v)))
            .collect()
    }

    fn text(params: &BTreeMap<String, ParamValue>, id: &str) -> String {
        match params.get(id) {
            Some(ParamValue::String(s)) => s.clone(),
            other => panic!("{id}: {other:?}"),
        }
    }

    fn number(params: &BTreeMap<String, ParamValue>, id: &str) -> f32 {
        match params.get(id) {
            Some(ParamValue::F32(v)) => *v,
            other => panic!("{id}: {other:?}"),
        }
    }

    #[test]
    fn matrix_ids_are_what_migration_writes() {
        // If nice-plug ever named the slots differently, migrated patches would load into
        // nothing. This pins the ids.
        let params = SynthParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, _, _)| id).collect();
        for slot in 1..=MATRIX_SLOTS {
            for name in ["mod_src", "mod_dst", "mod_amt"] {
                assert!(ids.contains(&format!("{name}_{slot}")), "{name}_{slot}");
            }
        }
        assert!(!ids.iter().any(|id| OLD_MOD_KNOBS.iter().any(|k| k.0 == id)));
    }

    #[test]
    fn lfo_ids_are_unchanged_by_lfo2() {
        // LFO 1's settings moved into a nested `LfoParams`. Its ids must be the ones
        // patches were saved with, or old patches would lose their LFO settings.
        let params = SynthParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, _, _)| id).collect();
        for name in ["rate", "shape", "retrig", "sync", "div", "fade"] {
            assert!(ids.contains(&format!("lfo_{name}")), "lfo_{name}");
            assert!(ids.contains(&format!("lfo2_{name}")), "lfo2_{name}");
        }
    }

    #[test]
    fn saved_lfo_slots_still_mean_lfo1() {
        // A slot saved before LFO 2 says "lfo": that's still LFO 1.
        let ids = SlotSource::ids().unwrap();
        let lfo = SlotSource::from_index(ids.iter().position(|&id| id == "lfo").unwrap());
        assert_eq!(lfo.source(), Some(modulation::ModSource::Lfo));
        assert_eq!(enum_id(SlotSource::Lfo2), "lfo2");
    }

    #[test]
    fn old_knobs_move_into_slots_in_order() {
        let mut params = old_patch(&[
            ("lfo_depth", 0.5),
            ("lfo_cut", -3.0),
            ("menv_amt", -0.25),
            ("menv_cut", 6.0),
            ("cutoff", 800.0),
        ]);
        migrate_fixed_knobs(&mut params);
        assert_eq!(text(&params, "mod_src_1"), "lfo");
        assert_eq!(text(&params, "mod_dst_1"), "shape");
        assert_eq!(number(&params, "mod_amt_1"), 0.5);
        assert_eq!(text(&params, "mod_dst_2"), "cutoff");
        assert_eq!(number(&params, "mod_amt_2"), -0.5); // −3 oct of ±6
        assert_eq!(text(&params, "mod_src_3"), "menv");
        assert_eq!(number(&params, "mod_amt_3"), -0.25);
        assert_eq!(number(&params, "mod_amt_4"), 1.0);
        assert!(!params.contains_key("lfo_depth") && !params.contains_key("menv_cut"));
        assert_eq!(number(&params, "cutoff"), 800.0); // other params untouched
    }

    #[test]
    fn knobs_left_at_zero_take_no_slot() {
        let mut params = old_patch(&[("lfo_depth", 0.0), ("lfo_cut", 0.0), ("menv_cut", 2.0)]);
        migrate_fixed_knobs(&mut params);
        assert_eq!(text(&params, "mod_dst_1"), "cutoff");
        assert!(!params.contains_key("mod_src_2"));
        assert!(!params.contains_key("lfo_depth"));
    }

    #[test]
    fn patches_saved_with_the_matrix_are_left_alone() {
        let mut params = old_patch(&[("mod_amt_1", 0.3)]);
        params.insert("mod_src_1".into(), ParamValue::String("vel".into()));
        params.insert("lfo_cut".into(), ParamValue::F32(2.0)); // a stray old value
        migrate_fixed_knobs(&mut params);
        // (`ParamValue` can't be compared with `==`, so check the pieces.)
        assert_eq!(params.len(), 3);
        assert_eq!(text(&params, "mod_src_1"), "vel");
        assert_eq!(number(&params, "mod_amt_1"), 0.3);
        assert!(!params.contains_key("mod_dst_1"));
    }

    #[test]
    fn old_mod_env_release_follows_decay() {
        let mut params = old_patch(&[("menv_dec", 3950.0)]);
        migrate_mod_env_release(&mut params);
        assert_eq!(number(&params, "menv_rel"), 3950.0);

        // A patch that already has a release keeps it.
        let mut params = old_patch(&[("menv_dec", 3950.0), ("menv_rel", 80.0)]);
        migrate_mod_env_release(&mut params);
        assert_eq!(number(&params, "menv_rel"), 80.0);
    }

    #[test]
    fn matrix_slots_scale_to_the_destination() {
        let slots = [
            (SlotSource::Lfo, SlotDest::Cutoff, 0.5),
            (SlotSource::Off, SlotDest::Pitch, 1.0),
            (SlotSource::Random, SlotDest::Off, 1.0),
            (SlotSource::Velocity, SlotDest::Pitch, -0.25),
        ];
        let routes = matrix_routes(slots.into_iter());
        let all: Vec<_> = routes.iter().collect();
        assert_eq!(all.len(), 2); // a blank source or destination adds nothing
        assert_eq!(all[0].amount, 3.0); // half of ±6 oct
        assert_eq!(all[1].amount, -6.0); // a quarter of ±24 st, flipped
    }

    #[test]
    fn centred_wheel_and_no_tuning_leave_pitch_alone() {
        assert_eq!(pitch_offset_st(0.5, 2.0, 0.0, 0.0), 0.0);
        assert_eq!(pitch_offset_st(0.5, 24.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn full_bend_reaches_the_bend_range() {
        assert!(close(pitch_offset_st(1.0, 2.0, 0.0, 0.0), 2.0));
        assert!(close(pitch_offset_st(0.0, 2.0, 0.0, 0.0), -2.0));
        assert!(close(pitch_offset_st(0.75, 12.0, 0.0, 0.0), 6.0));
        assert!(close(pitch_offset_st(1.0, 0.0, 0.0, 0.0), 0.0)); // range 0 = bend off
    }

    #[test]
    fn coarse_and_fine_add_on_top() {
        assert!(close(pitch_offset_st(0.5, 2.0, -12.0, 0.0), -12.0));
        assert!(close(pitch_offset_st(0.5, 2.0, 0.0, 100.0), 1.0)); // 100 cents = 1 st
        assert!(close(pitch_offset_st(1.0, 2.0, 7.0, -50.0), 8.5));
    }

    #[test]
    fn lfo_fade_reads_and_writes_as_in_out_or_off() {
        assert_eq!(fade_text(0.0), "Off");
        assert_eq!(fade_text(500.0), "In 500 ms");
        assert_eq!(fade_text(-2_000.0), "Out 2.00 s");
        assert_eq!(fade_from_text("off"), Some(0.0));
        assert_eq!(fade_from_text("In 500 ms"), Some(500.0));
        assert_eq!(fade_from_text("out 2 s"), Some(-2_000.0));
        assert_eq!(fade_from_text("-1.5 s"), Some(-1_500.0));
    }
}
