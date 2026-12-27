//! Voices: one complete copy of the sound engine per note that is playing.
//!
//! A `Voice` holds everything that differs from note to note: pitch, velocity, the
//! oscillator's phase, filter memory, both envelopes and its LFO. A `VoicePool` holds a
//! fixed set of voices and decides which voice plays each new note.
//!
//! Signal path for one voice: oscillators 1 + 2 (blended by Osc Mix), as several
//! unison copies spread across left and right → bitcrusher → filter → volume envelope ×
//! velocity. Everything after the oscillators runs once per side, so a voice is stereo.

use crate::crush::{self, Crusher};
use crate::env::{Adsr, AdsrSettings};
use crate::filter::{Filter, FilterMemo, FilterSlope, FilterType};
use crate::lfo::{Lfo, LfoOut};
use crate::modulation::{self, ModSource, ModSources, Routes};
use crate::noise::Noise;
use crate::osc::{self, MorphOsc, Ring};
use crate::screen::ScreenWave;
use crate::unison::{self, DetuneMemo, MAX_VOICES as MAX_COPIES};
use nice_plug::prelude::{Smoother, SmoothingStyle};
use nice_plug::util;
use shared::memo::{octaves, Memo};
use std::f32::consts::FRAC_PI_2;

pub const NUM_VOICES: usize = 8;

/// The longest a glide can take, in seconds (the Porta knob's top end). Porta routes
/// can't stretch it further.
pub const MAX_PORTA_S: f32 = 2.0;

/// The Porta (portamento) settings: how a new note slides in from the last one.
#[derive(Clone, Copy, Debug)]
pub struct Porta {
    /// How long every glide takes, whatever the interval. 0 = no glide.
    pub seconds: f32,
    /// Only glide when the new key is pressed while another is still held.
    pub legato_only: bool,
}

impl Porta {
    #[cfg(test)]
    pub const OFF: Porta = Porta { seconds: 0.0, legato_only: false };

    /// The glide for a new note, if it should have one. `from` is the pitch to slide
    /// from (`None` before the very first note), `legato` whether another key is held.
    pub fn glide(self, from: Option<f32>, legato: bool) -> Option<Glide> {
        let from = from?;
        (self.seconds > 0.0 && (legato || !self.legato_only)).then_some(Glide {
            from,
            seconds: self.seconds,
        })
    }
}

/// A slide from one pitch to a new note.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    /// Where to start, in MIDI semitones (60 = middle C, fractions allowed).
    pub from: f32,
    pub seconds: f32,
}

/// A pitch in MIDI semitones (with fractions) as a frequency in Hz.
fn pitch_to_freq(pitch: f32) -> f32 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}

/// One LFO's settings for the current sample.
#[derive(Clone, Copy)]
pub struct LfoSettings {
    pub rate: f32,
    /// 0 = sine, ⅓ = triangle, ⅔ = saw, 1 = square.
    pub shape: f32,
    /// Fade in ms: positive fades in, negative fades out, 0 is Off.
    pub fade_ms: f32,
    /// With Retrigger off: the shared LFO's output this sample, used by every voice so
    /// they all move together. With retrigger on: `None`, and each voice runs its own.
    pub shared: Option<LfoOut>,
}

/// Knob values for the current sample, shared by every voice.
pub struct VoiceParams {
    pub morph: f32,
    /// The Osc 2 switch: 0 = off, 1 = on, fading in between.
    pub osc2_amount: f32,
    pub osc2_morph: f32,
    /// Each oscillator's Skew (`osc::MIN_SKEW..=MAX_SKEW`, 0.5 = unbent).
    pub skew: f32,
    pub osc2_skew: f32,
    /// Osc 2's tuning relative to osc 1, in semitones (Osc 2 Coarse + Fine).
    pub osc2_pitch_st: f32,
    /// Hard sync: osc 2 starts its cycle over each time osc 1 does.
    pub osc2_sync: bool,
    /// The Ring switch: 0 = off, 1 = on (osc 2 is replaced by osc 1 × osc 2), fading
    /// in between.
    pub osc2_ring: f32,
    /// 0 = only osc 1, 1 = only osc 2.
    pub osc_mix: f32,
    /// How loud the noise is (0 = off).
    pub noise: f32,
    /// The noise's tone: −1 = dark, 0 = white, 1 = bright.
    pub noise_color: f32,
    /// How many unison copies each voice plays (1 = no unison).
    pub unison_voices: usize,
    /// How far the outer copies are detuned, in cents.
    pub unison_detune_ct: f32,
    /// Left/right gains of each copy (see `unison::pans`).
    pub unison_pan: [(f32, f32); MAX_COPIES],
    /// LFO 1 and LFO 2.
    pub lfos: [LfoSettings; 2],
    /// Pitch shift for every voice in semitones (bend wheel + Coarse + Fine).
    pub pitch_st: f32,
    pub filter_type: FilterType,
    pub filter_slope: FilterSlope,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub filter_drive: f32,
    /// The Filter 2 switch: 0 = off, 1 = on, fading in between.
    pub filter2_amount: f32,
    /// The PAR switch: 0 = serial, 1 = parallel, fading in between.
    pub filter_parallel: f32,
    pub filter2_type: FilterType,
    pub filter2_slope: FilterSlope,
    pub cutoff2_hz: f32,
    pub resonance2: f32,
    pub filter2_drive: f32,
    /// The Crush switch: 0 = bypassed, 1 = on, fading in between.
    pub crush_amount: f32,
    /// Bitcrusher bit depth (`crush::MIN_BITS..=MAX_BITS`).
    pub crush_bits: f32,
    /// Bitcrusher stairs per wave cycle (`crush::MIN_STEPS..=MAX_STEPS`, top = off).
    pub crush_steps: f32,
    /// 0 = clean, 1 = fully crushed.
    pub crush_mix: f32,
    /// Which modulation source moves which setting (see `modulation.rs`).
    pub routes: Routes,
    pub amp_env: AdsrSettings,
    pub mod_env: AdsrSettings,
}

/// The newest voice, as the window sees it.
#[derive(Clone, Copy)]
pub struct DisplayVoice {
    /// What the screen draws.
    pub wave: ScreenWave,
    /// The mod sources, for mod mode's live tick.
    pub sources: ModSources,
    /// Where osc 1's first copy is in its cycle (0..1), and its frequency in Hz. The
    /// screen uses them to line the real output up with osc 1.
    pub osc1_phase: f32,
    pub osc1_freq: f32,
}

pub struct Voice {
    /// MIDI key this voice is playing (or last played).
    note: u8,
    /// True while the key is physically held down.
    held: bool,
    /// When this voice was started. Higher means newer. Used to pick a voice to steal.
    age: u64,
    /// The pitch being played, in MIDI semitones. Equal to `note` except mid-glide.
    pitch: f32,
    /// `pitch` as a frequency in Hz.
    freq: f32,
    /// Where the current glide started, in MIDI semitones.
    glide_from: f32,
    /// How long the current glide takes before modulation, in seconds (the Porta knob
    /// when the note started).
    glide_s: f32,
    /// How far along the glide is: 0 at the start, 1 when it has arrived (and when not
    /// gliding). An `f64`, so adding a tiny step every sample for seconds on end doesn't
    /// pile up rounding errors.
    glide_progress: f64,
    velocity: Smoother<f32>,
    /// Osc 1 and osc 2 of each unison copy. Only the first `unison_voices` run.
    osc1: [MorphOsc; MAX_COPIES],
    osc2: [MorphOsc; MAX_COPIES],
    /// The ring mod of each unison copy (see `osc::Ring`).
    ring: [Ring; MAX_COPIES],
    /// State of a tiny random number generator, for the oscillators' start phases.
    rng: u32,
    /// The noise source, mixed in after the oscillators.
    noise: Noise,
    /// One of each filter and one crusher per side: [left, right].
    filter: [Filter; 2],
    filter2: [Filter; 2],
    /// Remembers each filter's worked-out settings while they don't move. Both sides
    /// share them.
    filter_memo: FilterMemo,
    filter2_memo: FilterMemo,
    /// The same for the pitch shift, osc 2's tuning, the two gains of the osc mix, and
    /// the unison copies' detuning.
    pitch_memo: Memo,
    ratio2_memo: Memo,
    mix_memo: Memo<(f32, f32)>,
    detune_memo: DetuneMemo,
    crusher: [Crusher; 2],
    amp_env: Adsr,
    mod_env: Adsr,
    /// This voice's own LFO 1 and LFO 2 (used while their Retrigger is on).
    lfos: [Lfo; 2],
    /// Seconds since this note started, for the LFO Fade. Stops counting at the
    /// longest fade, since nothing changes after that.
    since_start_s: f32,
    /// What the window's screen shows for this voice (both Shapes after modulation, Osc
    /// 2's tuning and mix, and the level), from the latest sample. `screen.level` is also
    /// the amp envelope times velocity that the voice is scaled by.
    screen: ScreenWave,
    /// The frequency osc 1's first copy played on the latest sample, in Hz. With its
    /// phase, it tells the screen where the cycles start in the real output.
    osc1_freq: f32,
    /// The modulation sources from the latest sample. Read by the window's live tick,
    /// which only shows sources that are routed somewhere (an LFO that isn't can read 0).
    sources: ModSources,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 0,
            held: false,
            age: 0,
            pitch: 69.0,
            freq: 440.0,
            glide_from: 69.0,
            glide_s: 0.0,
            glide_progress: 1.0,
            velocity: Smoother::new(SmoothingStyle::Linear(5.0)),
            osc1: Default::default(),
            osc2: Default::default(),
            ring: Default::default(),
            rng: 0x2545_F491, // any non-zero starting value works
            noise: Noise::default(),
            filter: Default::default(),
            filter2: Default::default(),
            filter_memo: FilterMemo::default(),
            filter2_memo: FilterMemo::default(),
            pitch_memo: Memo::default(),
            ratio2_memo: Memo::default(),
            mix_memo: Memo::default(),
            detune_memo: DetuneMemo::default(),
            crusher: Default::default(),
            amp_env: Adsr::default(),
            mod_env: Adsr::default(),
            lfos: Default::default(),
            since_start_s: 0.0,
            screen: ScreenWave::default(),
            osc1_freq: 440.0,
            sources: ModSources::default(),
        }
    }
}

impl Voice {
    /// Still making sound (held, or ringing out in its release).
    pub fn is_active(&self) -> bool {
        !self.amp_env.is_idle()
    }

    /// Begin a note, sliding in if `glide` says so. The voice's own LFOs restart (used
    /// when their Retrigger is on).
    pub fn start(&mut self, note: u8, velocity: f32, age: u64, sample_rate: f32, glide: Option<Glide>) {
        // A silent voice starts with an empty filter and crusher. A voice that's still
        // sounding keeps their memory, so the takeover doesn't click.
        if !self.is_active() {
            self.filter.iter_mut().for_each(Filter::reset);
            self.filter2.iter_mut().for_each(Filter::reset);
            self.crusher.iter_mut().for_each(Crusher::reset);
            self.ring.iter_mut().for_each(Ring::reset);
            // A silent voice can also start its oscillators anywhere without a click.
            // Each starts at a random point in its cycle: if the unison copies started
            // together, every note would open with a "whoosh" as they drift apart, and
            // osc 2 would line up with osc 1 differently from note to note. Osc 1's
            // first copy just keeps running, as it always has, so a patch without
            // unison or osc 2 sounds exactly as before.
            for i in 0..MAX_COPIES {
                if i > 0 {
                    let phase = self.random_phase(age);
                    self.osc1[i].set_phase(phase);
                }
                let phase = self.random_phase(age);
                self.osc2[i].set_phase(phase);
            }
        }
        self.glide_to(note, glide);
        self.held = true;
        self.age = age;
        self.velocity.set_target(sample_rate, velocity);
        self.amp_env.trigger();
        self.mod_env.trigger();
        // Seeding from `age` (different for every note) gives each voice its own random
        // levels, so a chord's voices don't all jump to the same place.
        // LFO 2 mixes in a constant, so its levels aren't the same as LFO 1's.
        self.lfos[0].seed(age);
        self.lfos[1].seed(age ^ 0x5bd1_e995_7f4a_7c15);
        self.lfos.iter_mut().for_each(Lfo::reset);
        // The LFO Fade starts over with each note, even when RETRIG is off and the LFO
        // itself keeps running. A legato pitch change doesn't come through here, so it
        // carries on fading, like the envelopes do.
        self.since_start_s = 0.0;
        // Each voice of a chord gets its own noise (mono notes, all age 0, just carry on).
        self.noise.stir(age);
    }

    /// A random number in 0..1. Mixing in `age` stops a chord's voices all picking the
    /// same number. Mono notes all have age 0, but the generator moves on every call,
    /// so they still differ.
    fn random_phase(&mut self, age: u64) -> f32 {
        let mut x = self.rng ^ (age as u32).wrapping_mul(0x9E37_79B9);
        if x == 0 {
            x = 1; // xorshift gets stuck at 0
        }
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        // The top 24 bits, as a fraction (an f32 holds 24 bits exactly).
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Change pitch without retriggering anything (mono legato): slide there with a
    /// `glide`, or jump straight there without one.
    ///
    /// The slide is a straight line in semitones, so it sounds even all the way. It
    /// tracks how far along it is rather than counting samples, so Porta routes can
    /// speed it up or slow it down as it goes, and it lands exactly on the note.
    pub fn glide_to(&mut self, note: u8, glide: Option<Glide>) {
        self.note = note;
        match glide {
            Some(g) => {
                self.pitch = g.from;
                self.freq = pitch_to_freq(g.from);
                self.glide_from = g.from;
                self.glide_s = g.seconds;
                self.glide_progress = 0.0;
            }
            None => {
                self.pitch = note as f32;
                self.freq = util::midi_key_to_freq(note);
                self.glide_progress = 1.0;
            }
        }
    }

    /// The pitch being played right now, in MIDI semitones (mid-glide, somewhere
    /// between two notes).
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// Move one sample further along the glide, if there is one. `porta_oct` is how
    /// far the Porta routes stretch it right now: +1 doubles the time, −1 halves it.
    fn advance_glide(&mut self, porta_oct: f32, sample_rate: f32) {
        if self.glide_progress >= 1.0 {
            return;
        }
        let seconds = (self.glide_s * porta_oct.exp2()).min(MAX_PORTA_S);
        // At least one sample long, so even the shortest glide still moves.
        let samples = (seconds * sample_rate).max(1.0) as f64;
        self.glide_progress += 1.0 / samples;
        // The tolerance soaks up the last bit of rounding, so it arrives on the sample
        // it should rather than one late.
        if self.glide_progress >= 1.0 - 1e-9 {
            // Land exactly on the note, with no rounding left over.
            self.glide_progress = 1.0;
            self.pitch = self.note as f32;
            self.freq = util::midi_key_to_freq(self.note);
        } else {
            let distance = self.note as f32 - self.glide_from;
            self.pitch = self.glide_from + distance * self.glide_progress as f32;
            self.freq = pitch_to_freq(self.pitch);
        }
    }

    pub fn release(&mut self) {
        self.held = false;
        self.amp_env.release();
        self.mod_env.release();
    }

    pub fn reset(&mut self) {
        self.held = false;
        self.osc1.iter_mut().for_each(MorphOsc::reset);
        self.osc2.iter_mut().for_each(MorphOsc::reset);
        self.ring.iter_mut().for_each(Ring::reset);
        self.filter.iter_mut().for_each(Filter::reset);
        self.filter2.iter_mut().for_each(Filter::reset);
        self.crusher.iter_mut().for_each(Crusher::reset);
        self.amp_env.reset();
        self.mod_env.reset();
        self.lfos.iter_mut().for_each(Lfo::reset);
        self.since_start_s = 0.0;
        self.velocity.reset(0.0);
    }

    /// One sample of this voice's output, as (left, right).
    pub fn next(&mut self, p: &VoiceParams, sample_rate: f32) -> (f32, f32) {
        if !self.is_active() {
            return (0.0, 0.0);
        }
        // 1. This voice's modulation sources for this sample.
        // Each LFO: the shared one, or this voice's own. Its Fade scales both its outputs
        // (wave and random), so every route from it fades together. A voice only works out
        // its own LFO's wave if a route uses it.
        let mut lfo = [LfoOut::default(); 2];
        for (i, settings) in p.lfos.iter().enumerate() {
            let source = [ModSource::Lfo, ModSource::Lfo2][i];
            let wave_wanted = settings.shared.is_none() && p.routes.iter().any(|r| r.source == source);
            let own = self.lfos[i].next_if(wave_wanted, settings.rate, sample_rate, settings.shape);
            let out = settings.shared.unwrap_or(own);
            let fade = crate::lfo::fade_gain(settings.fade_ms, self.since_start_s);
            lfo[i] = LfoOut { wave: out.wave * fade, random: out.random * fade };
        }
        self.since_start_s =
            (self.since_start_s + 1.0 / sample_rate).min(crate::lfo::MAX_FADE_MS / 1000.0);
        let velocity = self.velocity.next();
        let sources = ModSources {
            lfo: lfo[0].wave,
            lfo2: lfo[1].wave,
            mod_env: self.mod_env.next(&p.mod_env, sample_rate),
            velocity,
            // RAND is LFO 1's sample & hold.
            random: lfo[0].random,
        };

        self.sources = sources;

        // 2. Run them through the routes to get how far each setting is pushed.
        let off = modulation::apply(&p.routes, &sources);
        self.advance_glide(off.porta_oct, sample_rate);

        // 3. Knob value + offset. Pitch and cutoff work in semitones and octaves, then
        // turn into a frequency multiplier: +12 st or +1 oct doubles, −1 oct halves.
        // The oscillator clamps morph to 0..=1 and the filter clamps resonance.
        // Fine routes are in cents: 100 cents make a semitone.
        let shift_oct = (p.pitch_st + off.pitch_st + off.fine_ct / 100.0) / 12.0;
        let freq = self.freq * self.pitch_memo.get(shift_oct, f32::exp2);
        let morph = (p.morph + off.morph).clamp(0.0, 1.0);
        let skew = (p.skew + off.skew).clamp(osc::MIN_SKEW, osc::MAX_SKEW);

        // Osc 2 is tuned relative to osc 1, so bend, Coarse, Fine and Pitch routes move
        // both together. With the switch fully off it isn't run at all.
        let osc2_on = p.osc2_amount > 0.0;
        let skew2 = (p.osc2_skew + off.osc2_skew).clamp(osc::MIN_SKEW, osc::MAX_SKEW);
        let (ratio2, morph2, gain1, gain2) = if osc2_on {
            let tuning_oct = (p.osc2_pitch_st + off.osc2_pitch_st + off.osc2_fine_ct / 100.0) / 12.0;
            let ratio2 = self.ratio2_memo.get(tuning_oct, f32::exp2);
            let morph2 = (p.osc2_morph + off.osc2_morph).clamp(0.0, 1.0);
            // Equal-power crossfade: detuned oscillators add like noise (by power), so a
            // plain 50/50 blend would dip about 3 dB in the middle. Fading the switch
            // off slides the mix back to pure osc 1.
            let mix = (p.osc_mix + off.osc_mix).clamp(0.0, 1.0) * p.osc2_amount;
            let angle = mix * FRAC_PI_2;
            // Both at once: worked out separately, they can round very slightly
            // differently.
            let (gain1, gain2) = self.mix_memo.get(angle, |a| (a.cos(), a.sin()));
            (ratio2, morph2, gain1, gain2)
        } else {
            (1.0, 0.0, 1.0, 0.0)
        };

        // 4. The unison copies, each detuned and panned by its position (see
        // `unison.rs`), added up into left and right. One copy is just the plain sound.
        let copies = p.unison_voices.clamp(1, MAX_COPIES);
        let detune_ct = (p.unison_detune_ct + off.unison_detune_ct).clamp(0.0, unison::MAX_DETUNE_CT);
        let detune = self.detune_memo.get(copies, detune_ct);
        let ring_coefficient = Ring::coefficient(sample_rate);
        let mut sides = [0.0_f32; 2];
        for i in 0..copies {
            let copy_freq = if copies == 1 {
                freq
            } else {
                freq * detune[i]
            };
            if i == 0 {
                self.osc1_freq = copy_freq;
            }
            let (mut s, wrapped) = self.osc1[i].next(copy_freq, sample_rate, morph, skew, None);
            if osc2_on {
                // With Sync on, each copy's osc 2 follows that copy's osc 1, so the
                // unison detune still spreads the copies apart.
                let sync = if p.osc2_sync { wrapped } else { None };
                let (mut s2, _) = self.osc2[i].next(copy_freq * ratio2, sample_rate, morph2, skew2, sync);
                // With Ring on, osc 2's place in the mix goes to osc 1 × osc 2, so Mix
                // fades from plain osc 1 to the ring tone. While it's off the ring
                // isn't run, and starts fresh when it next fades in.
                if p.osc2_ring > 0.0 {
                    let ring = self.ring[i].next(s, s2, ring_coefficient);
                    s2 += (ring - s2) * p.osc2_ring;
                } else {
                    self.ring[i].reset();
                }
                s = s * gain1 + s2 * gain2;
            }
            let (left, right) = p.unison_pan[i];
            sides[0] += s * left;
            sides[1] += s * right;
        }
        let unison_level = unison::level(copies);

        // The noise: once per voice, not per unison copy (extra copies of noise would
        // only make it louder). It goes into both sides the same, before the crusher and
        // filters, so they and the amp envelope shape it like the oscillators. At 0
        // (routes included) it isn't run at all.
        let noise_level = (p.noise + off.noise).clamp(0.0, 1.0);
        let noise = if noise_level > 0.0 {
            self.noise.next(p.noise_color + off.noise_color, sample_rate) * noise_level
        } else {
            0.0
        };

        // 5. Crush straight after the oscillators, so the filter can smooth its harsh
        // edges, and before the volume envelope, so the grit stays the same as a note
        // fades. The stairs follow osc 1's `freq` (bend and pitch mod included) to stay
        // in tune. Steps are moved in octaves, like cutoff: −1 oct halves them. With the
        // switch off the crusher is skipped entirely, routes and all.
        let crush = (p.crush_amount > 0.0).then(|| {
            let bits = (p.crush_bits + off.crush_bits).clamp(crush::MIN_BITS, crush::MAX_BITS);
            let steps = (p.crush_steps * octaves(off.crush_steps_oct))
                .clamp(crush::MIN_STEPS, crush::MAX_STEPS);
            let mix = (p.crush_mix + off.crush_mix).clamp(0.0, 1.0) * p.crush_amount;
            (bits, crush::hold_length(steps, freq, sample_rate), mix)
        });
        let cutoff = p.cutoff_hz * octaves(off.cutoff_oct);
        let resonance = p.resonance + off.resonance;
        let drive = p.filter_drive + off.drive;
        // With the Filter 2 switch fully off it isn't run at all.
        let filter2_on = p.filter2_amount > 0.0;
        let cutoff2 = p.cutoff2_hz * octaves(off.cutoff2_oct);
        let resonance2 = p.resonance2 + off.resonance2;
        let drive2 = p.filter2_drive + off.drive2;

        // The amp envelope's routes: times in octaves, sustain in level units.
        let amp_env = p.amp_env.modulated(off.amp_attack_oct, off.amp_decay_oct, off.amp_sustain, off.amp_release_oct);
        let amp = self.amp_env.next(&amp_env, sample_rate);
        self.screen = ScreenWave {
            morph,
            skew,
            skew2,
            level: amp * velocity,
            morph2,
            ratio2,
            gain1,
            gain2,
            sync: osc2_on && p.osc2_sync,
            ring: if osc2_on { p.osc2_ring } else { 0.0 },
            cutoff_hz: cutoff,
            resonance,
            cutoff2_hz: cutoff2,
            resonance2,
        };

        let filter = self.filter_memo.coefs(p.filter_type, p.filter_slope, cutoff, resonance, drive, sample_rate);
        let filter2 = filter2_on.then(|| {
            self.filter2_memo.coefs(p.filter2_type, p.filter2_slope, cutoff2, resonance2, drive2, sample_rate)
        });

        // Each side gets its own crusher and filter. Fed the same signal (one copy, or
        // Width at 0) they come out identical.
        for (side, x) in sides.iter_mut().enumerate() {
            *x = *x * unison_level + noise;
            if let Some((bits, hold, mix)) = crush {
                let crushed = self.crusher[side].process(*x, bits, hold);
                *x += (crushed - *x) * mix;
            }
            let dry = *x;
            *x = self.filter[side].run(dry, &filter);
            if let Some(filter2) = &filter2 {
                // Serial feeds Filter 1's output into Filter 2 and keeps only Filter 2's.
                // Parallel feeds Filter 2 the same sound as Filter 1 and mixes the two
                // 50/50. Mid-fade between them, both blend smoothly.
                let par = p.filter_parallel;
                let input2 = *x + (dry - *x) * par;
                let out2 = self.filter2[side].run(input2, filter2);
                let routed = out2 + ((*x + out2) * 0.5 - out2) * par;
                // Fading the switch off slides back to Filter 1 alone.
                *x += (routed - *x) * p.filter2_amount;
            }
            *x *= self.screen.level;
        }
        (sides[0], sides[1])
    }
}

#[derive(Default)]
pub struct VoicePool {
    voices: [Voice; NUM_VOICES],
    /// Counts note starts, so each voice's `age` says how recent it is.
    started: u64,
    /// The last note played (`None` before the first), for Porta to glide from.
    last_note: Option<u8>,
}

impl VoicePool {
    /// Play a note on a free voice, taking one over if all 8 are busy. With Porta on,
    /// it slides in from the last note played.
    pub fn note_on(&mut self, note: u8, velocity: f32, sample_rate: f32, porta: Porta) {
        self.started += 1;
        // Legato: another key is still down as this one goes down.
        let legato = self.voices.iter().any(|v| v.held);
        let glide = porta.glide(self.last_note.map(f32::from), legato);
        let i = self.pick_voice(note);
        self.voices[i].start(note, velocity, self.started, sample_rate, glide);
        self.last_note = Some(note);
    }

    /// Mono: a fresh key press (no other key held) on the single voice. With Porta on
    /// and Legato off, it slides from wherever the voice's pitch is now.
    pub fn mono_start(&mut self, note: u8, velocity: f32, sample_rate: f32, porta: Porta) {
        let from = self.last_note.map(|_| self.voices[0].pitch());
        let glide = porta.glide(from, false);
        self.voices[0].start(note, velocity, 0, sample_rate, glide);
        self.last_note = Some(note);
    }

    /// Mono: move the single voice to `note` while a key is held, without
    /// retriggering. With Porta on it slides from wherever its pitch is now.
    pub fn mono_glide(&mut self, note: u8, porta: Porta) {
        let glide = porta.glide(Some(self.voices[0].pitch()), true);
        self.voices[0].glide_to(note, glide);
        self.last_note = Some(note);
    }

    /// Which voice should play `note`, in order of preference:
    /// 1. a voice already playing this same key (so it isn't doubled up),
    /// 2. a silent voice,
    /// 3. the oldest voice that's already ringing out after release,
    /// 4. the oldest held voice.
    fn pick_voice(&self, note: u8) -> usize {
        let v = &self.voices;
        let oldest = |pred: &dyn Fn(&Voice) -> bool| {
            (0..NUM_VOICES)
                .filter(|&i| pred(&v[i]))
                .min_by_key(|&i| v[i].age)
        };
        oldest(&|x| x.is_active() && x.note == note)
            .or_else(|| oldest(&|x| !x.is_active()))
            .or_else(|| oldest(&|x| !x.held))
            .or_else(|| oldest(&|_| true))
            .unwrap()
    }

    pub fn note_off(&mut self, note: u8) {
        for v in self.voices.iter_mut().filter(|v| v.held && v.note == note) {
            v.release();
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.held) {
            v.release();
        }
    }

    /// Silence immediately (host reset, or a "choke" from the DAW).
    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::reset);
        self.last_note = None;
    }

    /// What the window needs from the most recently started voice that's still
    /// sounding, or `None` when nothing is playing.
    pub fn newest_display(&self) -> Option<DisplayVoice> {
        self.voices
            .iter()
            .filter(|v| v.is_active())
            .max_by_key(|v| v.age)
            .map(|v| DisplayVoice {
                wave: v.screen,
                sources: v.sources,
                osc1_phase: v.osc1[0].phase(),
                osc1_freq: v.osc1_freq,
            })
    }

    /// The single voice used in mono mode.
    pub fn mono(&mut self) -> &mut Voice {
        &mut self.voices[0]
    }

    /// The sum of all voices for one sample, as (left, right).
    pub fn next(&mut self, p: &VoiceParams, sample_rate: f32) -> (f32, f32) {
        // `Voice::next` checks for silence too, but it's a big function, and skipping the
        // call altogether makes silent voices cheaper.
        self.voices.iter_mut().filter(|v| v.is_active()).fold((0.0, 0.0), |(l, r), v| {
            let (vl, vr) = v.next(p, sample_rate);
            (l + vl, r + vr)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modulation::ModDest;

    const SR: f32 = 48_000.0;
    /// An LFO at 1 Hz, sine, no Fade, Retrigger on.
    const LFO: LfoSettings = LfoSettings { rate: 1.0, shape: 0.0, fade_ms: 0.0, shared: None };

    /// LFO 1 held at `out` (as if Retrigger were off), with this Fade. LFO 2 as `LFO`.
    fn held_lfo1(out: LfoOut, fade_ms: f32) -> [LfoSettings; 2] {
        [LfoSettings { shared: Some(out), fade_ms, ..LFO }, LFO]
    }
    const PARAMS: VoiceParams = VoiceParams {
        morph: 0.5,
        // Osc 2 off, with its knobs where you'd find them on first switching it on.
        osc2_amount: 0.0,
        osc2_morph: 0.0,
        skew: osc::CENTER_SKEW,
        osc2_skew: osc::CENTER_SKEW,
        osc2_pitch_st: 0.07,
        osc2_sync: false,
        osc2_ring: 0.0,
        osc_mix: 0.5,
        // No noise.
        noise: 0.0,
        noise_color: 0.0,
        // No unison.
        unison_voices: 1,
        unison_detune_ct: 25.0,
        unison_pan: [(1.0, 1.0); MAX_COPIES],
        lfos: [LFO; 2],
        pitch_st: 0.0,
        filter_type: FilterType::LowPass,
        filter_slope: FilterSlope::Db12,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        filter_drive: 0.0,
        // Filter 2 off, set up as it starts: a high-pass at the bottom, in serial.
        filter2_amount: 0.0,
        filter_parallel: 0.0,
        filter2_type: FilterType::HighPass,
        filter2_slope: FilterSlope::Db12,
        cutoff2_hz: 20.0,
        resonance2: 0.0,
        filter2_drive: 0.0,
        // Switched on, but with both knobs at their top ("Off"), so the tests start
        // from the clean sound and turn on only the crush they're testing.
        crush_amount: 1.0,
        crush_bits: crate::crush::MAX_BITS,
        crush_steps: crate::crush::MAX_STEPS,
        crush_mix: 1.0,
        routes: Routes::EMPTY,
        amp_env: AdsrSettings {
            attack_s: 0.005,
            decay_s: 0.1,
            sustain: 0.7,
            release_s: 0.05,
        },
        mod_env: AdsrSettings {
            attack_s: 0.001,
            decay_s: 0.5,
            sustain: 0.0,
            release_s: 0.5,
        },
    };

    fn on(pool: &mut VoicePool, note: u8) {
        pool.note_on(note, 1.0, SR, Porta::OFF);
    }

    fn run(pool: &mut VoicePool, seconds: f32) -> Vec<f32> {
        (0..(seconds * SR) as usize).map(|_| pool.next(&PARAMS, SR).0).collect()
    }

    /// The keys of all voices currently making sound, sorted.
    fn sounding(pool: &VoicePool) -> Vec<u8> {
        let mut notes: Vec<u8> = pool
            .voices
            .iter()
            .filter(|v| v.is_active())
            .map(|v| v.note)
            .collect();
        notes.sort();
        notes
    }

    fn held(pool: &VoicePool) -> Vec<u8> {
        let mut notes: Vec<u8> = pool.voices.iter().filter(|v| v.held).map(|v| v.note).collect();
        notes.sort();
        notes
    }

    /// How bright a voice sounds: the RMS of the sample-to-sample change, which grows with
    /// high-frequency content.
    fn brightness(p: &VoiceParams) -> f32 {
        let mut v = Voice::default();
        v.start(45, 1.0, 1, SR, None);
        let out: Vec<f32> = (0..(0.3 * SR) as usize).map(|_| v.next(p, SR).0).collect();
        let diffs: Vec<f32> = out.windows(2).map(|w| w[1] - w[0]).collect();
        (diffs.iter().map(|d| d * d).sum::<f32>() / diffs.len() as f32).sqrt()
    }

    #[test]
    fn lfo_moves_the_cutoff_both_ways() {
        // A square through a 300 Hz filter, with the shared LFO held at its peak (+1).
        let with = |octaves: f32| {
            let mut routes = Routes::EMPTY;
            routes.add(ModSource::Lfo, ModDest::Cutoff, octaves);
            VoiceParams {
                morph: 1.0,
                cutoff_hz: 300.0,
                lfos: held_lfo1(LfoOut { wave: 1.0, random: 0.0 }, 0.0),
                routes,
                ..PARAMS
            }
        };
        let opened = brightness(&with(4.0)); // cutoff pushed up to 4.8 kHz
        let plain = brightness(&with(0.0));
        let closed = brightness(&with(-4.0)); // pushed down to ~19 Hz
        assert!(opened > plain * 2.0, "opened {opened} vs plain {plain}");
        assert!(closed < plain * 0.5, "closed {closed} vs plain {plain}");
    }

    #[test]
    fn filter2_off_changes_nothing() {
        // A square, with Filter 2 set to a dark low-pass but switched off.
        let plain = VoiceParams { morph: 1.0, ..PARAMS };
        let dark_but_off = VoiceParams {
            filter2_type: FilterType::LowPass,
            cutoff2_hz: 200.0,
            ..plain
        };
        assert_eq!(brightness(&plain), brightness(&dark_but_off));
    }

    #[test]
    fn filter2_in_serial_filters_filter1s_output() {
        // Filter 1 wide open, Filter 2 a 300 Hz low-pass: the sound gets darker.
        let plain = VoiceParams { morph: 1.0, ..PARAMS };
        let serial = VoiceParams {
            filter2_amount: 1.0,
            filter2_type: FilterType::LowPass,
            cutoff2_hz: 300.0,
            ..plain
        };
        let (plain, serial) = (brightness(&plain), brightness(&serial));
        assert!(serial < plain * 0.5, "serial {serial} vs plain {plain}");
    }

    #[test]
    fn lfo_moves_filter2s_cutoff() {
        // Filter 2 a 300 Hz low-pass in serial, with the shared LFO held at its peak.
        let with = |octaves: f32| {
            let mut routes = Routes::EMPTY;
            routes.add(ModSource::Lfo, ModDest::Cutoff2, octaves);
            VoiceParams {
                morph: 1.0,
                filter2_amount: 1.0,
                filter2_type: FilterType::LowPass,
                cutoff2_hz: 300.0,
                lfos: held_lfo1(LfoOut { wave: 1.0, random: 0.0 }, 0.0),
                routes,
                ..PARAMS
            }
        };
        let opened = brightness(&with(4.0));
        let plain = brightness(&with(0.0));
        assert!(opened > plain * 2.0, "opened {opened} vs plain {plain}");
    }

    #[test]
    fn filter2_in_parallel_mixes_both() {
        // Filter 1 a dark 200 Hz low-pass; Filter 2 a high-pass at 20 Hz, which lets
        // almost everything through. In serial that's still dark. In parallel half the
        // mix is the unfiltered sound, so it's much brighter.
        let base = VoiceParams {
            morph: 1.0,
            cutoff_hz: 200.0,
            filter2_amount: 1.0,
            ..PARAMS
        };
        let serial = brightness(&base);
        let parallel = brightness(&VoiceParams { filter_parallel: 1.0, ..base });
        let filter1_alone = brightness(&VoiceParams { filter2_amount: 0.0, ..base });
        assert!((serial - filter1_alone).abs() < filter1_alone * 0.1, "serial {serial} vs F1 {filter1_alone}");
        assert!(parallel > serial * 3.0, "parallel {parallel} vs serial {serial}");
    }

    /// Pitch of a sine voice playing A3 (220 Hz), counted from upward zero crossings
    /// over one second.
    fn measured_freq(p: &VoiceParams) -> f32 {
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        let out: Vec<f32> = (0..SR as usize).map(|_| v.next(p, SR).0).collect();
        out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32
    }

    #[test]
    fn pitch_offsets_shift_by_semitones() {
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let at = |shared: f32, routed: f32| {
            // A route from velocity (1.0 here) adds `routed` semitones on top of the
            // shared bend/tuning offset.
            let mut routes = Routes::EMPTY;
            routes.add(ModSource::Velocity, ModDest::Pitch, routed);
            measured_freq(&VoiceParams { pitch_st: shared, routes, ..sine })
        };
        let near = |f: f32, hz: f32| (f - hz).abs() <= 2.0;
        assert!(near(at(0.0, 0.0), 220.0), "{}", at(0.0, 0.0));
        assert!(near(at(12.0, 0.0), 440.0), "{}", at(12.0, 0.0));
        assert!(near(at(-12.0, 0.0), 110.0), "{}", at(-12.0, 0.0));
        assert!(near(at(5.0, 7.0), 440.0), "{}", at(5.0, 7.0)); // the two add up
    }

    #[test]
    fn chord_uses_separate_voices() {
        let mut pool = VoicePool::default();
        for n in [60, 64, 67] {
            on(&mut pool, n);
        }
        assert_eq!(sounding(&pool), vec![60, 64, 67]);
    }

    #[test]
    fn note_off_releases_only_that_key() {
        let mut pool = VoicePool::default();
        on(&mut pool, 60);
        on(&mut pool, 64);
        pool.note_off(60);
        assert_eq!(held(&pool), vec![64]);
        // After the 50 ms release, 60 has gone silent and 64 still plays.
        run(&mut pool, 0.5);
        assert_eq!(sounding(&pool), vec![64]);
    }

    #[test]
    fn repeating_a_key_reuses_its_voice() {
        let mut pool = VoicePool::default();
        on(&mut pool, 60);
        pool.note_off(60);
        on(&mut pool, 60); // pressed again while still ringing out
        assert_eq!(sounding(&pool), vec![60]);
    }

    #[test]
    fn steals_the_oldest_held_voice_when_full() {
        let mut pool = VoicePool::default();
        for n in 60..(60 + NUM_VOICES as u8) {
            on(&mut pool, n);
        }
        on(&mut pool, 100);
        // 60 was the oldest, so it was replaced.
        let expected: Vec<u8> = (61..(60 + NUM_VOICES as u8)).chain([100]).collect();
        assert_eq!(held(&pool), expected);
    }

    #[test]
    fn prefers_stealing_a_released_voice() {
        let mut pool = VoicePool::default();
        for n in 60..(60 + NUM_VOICES as u8) {
            on(&mut pool, n);
        }
        pool.note_off(63); // still ringing out, so not idle yet
        on(&mut pool, 100);
        // 63 was taken over instead of the older 60, and every held key survives.
        let expected: Vec<u8> = (60..(60 + NUM_VOICES as u8))
            .filter(|&n| n != 63)
            .chain([100])
            .collect();
        assert_eq!(held(&pool), expected);
        assert!(!sounding(&pool).contains(&63));
    }

    #[test]
    fn goes_silent_after_everything_is_released() {
        let mut pool = VoicePool::default();
        for n in [48, 55, 60, 64] {
            on(&mut pool, n);
        }
        run(&mut pool, 0.2);
        pool.release_all();
        run(&mut pool, 1.0);
        assert!(sounding(&pool).is_empty());
        assert!(run(&mut pool, 0.01).iter().all(|&x| x == 0.0));
    }

    fn render(p: &VoiceParams) -> Vec<f32> {
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        (0..(0.1 * SR) as usize).map(|_| v.next(p, SR).0).collect()
    }

    #[test]
    fn crusher_defaults_leave_the_sound_alone() {
        // Mix 0 skips the crusher entirely, so it's the true clean sound.
        let clean = render(&VoiceParams { crush_mix: 0.0, ..PARAMS });
        let default = render(&PARAMS);
        for (i, (a, b)) in clean.iter().zip(&default).enumerate() {
            assert!((a - b).abs() < 1e-4, "sample {i}: {a} vs {b}");
        }
    }

    #[test]
    fn crushing_adds_high_end_and_mix_blends_it() {
        // A sine is smooth, so its sample-to-sample changes are small. Steps from the
        // crusher make big jumps, which `brightness` picks up.
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let clean = brightness(&sine);
        let bits = brightness(&VoiceParams { crush_bits: 3.0, ..sine });
        let rate = brightness(&VoiceParams { crush_steps: 8.0, ..sine });
        let half = brightness(&VoiceParams { crush_bits: 3.0, crush_mix: 0.5, ..sine });
        assert!(bits > clean * 2.0, "bits {bits} vs clean {clean}");
        assert!(rate > clean * 2.0, "rate {rate} vs clean {clean}");
        assert!(half > clean && half < bits, "half {half}, clean {clean}, full {bits}");
    }

    #[test]
    fn modulation_can_bring_in_the_crusher_from_off() {
        // Both crush knobs at Off. A full-velocity note with a velocity route pushing
        // Bits or Steps down should sound rougher than with no route.
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let clean = brightness(&sine);
        let routed = |dest: ModDest, amount: f32| {
            let mut routes = Routes::EMPTY;
            routes.add(ModSource::Velocity, dest, amount);
            brightness(&VoiceParams { routes, ..sine })
        };
        let bits = routed(ModDest::CrushBits, -13.0); // 16 → 3 bits
        let steps = routed(ModDest::CrushSteps, -5.0); // 256 → 8 steps
        assert!(bits > clean * 2.0, "bits {bits} vs clean {clean}");
        assert!(steps > clean * 2.0, "steps {steps} vs clean {clean}");
        // Pushing Mix to 0 turns a fully crushed sound clean again.
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::CrushMix, -1.0);
        let unmixed = brightness(&VoiceParams { crush_bits: 3.0, routes, ..sine });
        assert!((unmixed - clean).abs() < clean * 0.01, "unmixed {unmixed} vs clean {clean}");
    }

    #[test]
    fn switched_off_crusher_is_bypassed_even_with_routes() {
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let clean = render(&VoiceParams { crush_mix: 0.0, ..sine }); // exactly the oscillator
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::CrushBits, -13.0);
        let off = VoiceParams { crush_amount: 0.0, crush_bits: 3.0, crush_steps: 4.0, routes, ..sine };
        assert_eq!(render(&off), clean);
    }

    /// RMS level of a rendered voice.
    fn loudness(p: &VoiceParams) -> f32 {
        let out = render(p);
        (out.iter().map(|x| x * x).sum::<f32>() / out.len() as f32).sqrt()
    }

    #[test]
    fn noise_at_zero_changes_nothing() {
        let quiet = VoiceParams { noise: 0.0, noise_color: -0.7, ..PARAMS };
        assert_eq!(render(&quiet), render(&PARAMS));
    }

    #[test]
    fn noise_plays_on_its_own_and_color_darkens_it() {
        // The same patch with and without noise, through an open filter.
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let with_noise = VoiceParams { noise: 1.0, ..sine };
        assert!(loudness(&with_noise) > loudness(&sine) * 1.2);
        // Noise is much brighter than a low sine, and the dark end tames it.
        let white = brightness(&with_noise);
        let dark = brightness(&VoiceParams { noise_color: -1.0, ..with_noise });
        let bright = brightness(&VoiceParams { noise_color: 1.0, ..with_noise });
        assert!(white > brightness(&sine) * 5.0, "white {white}");
        assert!(dark < white * 0.5, "dark {dark} vs white {white}");
        assert!(bright > white, "bright {bright} vs white {white}");
    }

    #[test]
    fn modulation_can_bring_in_the_noise_from_off() {
        let sine = VoiceParams { morph: 0.0, ..PARAMS };
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Noise, 1.0);
        let routed = brightness(&VoiceParams { routes, ..sine });
        assert!(routed > brightness(&sine) * 5.0);
    }

    /// Osc 2 on at full Mix, so only osc 2 is heard. Both oscillators are sines.
    const OSC2_ONLY: VoiceParams = VoiceParams {
        morph: 0.0,
        osc2_amount: 1.0,
        osc2_morph: 0.0,
        osc2_pitch_st: 0.0,
        osc_mix: 1.0,
        ..PARAMS
    };

    #[test]
    fn osc2_switched_off_changes_nothing() {
        let plain = render(&PARAMS);
        // Osc 2's knobs and routes do nothing while it's off...
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::OscMix, 1.0);
        routes.add(ModSource::Velocity, ModDest::Osc2Pitch, 7.0);
        routes.add(ModSource::Velocity, ModDest::Osc2Fine, 50.0);
        let off = VoiceParams { osc2_morph: 1.0, osc_mix: 1.0, routes, ..PARAMS };
        assert_eq!(render(&off), plain);
        // ...and switched on at Mix 0 it's exactly osc 1 too.
        let mix_zero = VoiceParams { osc2_amount: 1.0, osc_mix: 0.0, ..PARAMS };
        assert_eq!(render(&mix_zero), plain);
    }

    #[test]
    fn skew_knobs_and_routes_bend_the_wave() {
        let square = VoiceParams { morph: 1.0, ..PARAMS };
        let plain = render(&square);
        let knob = render(&VoiceParams { skew: 0.25, ..square });
        assert_ne!(knob, plain);
        // Velocity is 1 here, so a −25% route lands on the same Skew as the knob, once
        // the velocity has glided in (5 ms). Compare from 10 ms on.
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Skew, -0.25);
        let routed = render(&VoiceParams { routes, ..square });
        let settled = (0.01 * SR) as usize;
        let gap = routed[settled..].iter().zip(&knob[settled..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(gap < 1e-3, "routed and knob differ by {gap}");
        // Osc 2's Skew moves osc 2 only.
        let osc2 = VoiceParams { osc2_morph: 1.0, ..OSC2_ONLY };
        assert_eq!(render(&VoiceParams { skew: 0.25, ..osc2 }), render(&osc2));
        assert_ne!(render(&VoiceParams { osc2_skew: 0.25, ..osc2 }), render(&osc2));
    }

    #[test]
    fn osc2_is_tuned_relative_to_osc1() {
        let near = |f: f32, hz: f32| (f - hz).abs() <= 2.0;
        let up = measured_freq(&VoiceParams { osc2_pitch_st: 12.0, ..OSC2_ONLY });
        assert!(near(up, 440.0), "{up}");
        let down = measured_freq(&VoiceParams { osc2_pitch_st: -36.0, ..OSC2_ONLY });
        assert!(near(down, 27.5), "{down}");
        // Shared pitch (bend, Coarse) moves osc 2 along with osc 1.
        let shared = measured_freq(&VoiceParams { pitch_st: 12.0, ..OSC2_ONLY });
        assert!(near(shared, 440.0), "{shared}");
        // A Pitch 2 route adds on top of the knob.
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Osc2Pitch, 5.0);
        let routed = measured_freq(&VoiceParams { osc2_pitch_st: 7.0, routes, ..OSC2_ONLY });
        assert!(near(routed, 440.0), "{routed}");
        // So does a Fine 2 route, in cents.
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Osc2Fine, 100.0);
        let fine = measured_freq(&VoiceParams { osc2_pitch_st: 11.0, routes, ..OSC2_ONLY });
        assert!(near(fine, 440.0), "{fine}");
    }

    /// How strong `hz` is in the second half of a one-second A3 (220 Hz).
    fn strength(p: &VoiceParams, hz: f32) -> f32 {
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        let out: Vec<f32> = (0..SR as usize).map(|_| v.next(p, SR).0).collect();
        let (mut re, mut im) = (0.0, 0.0);
        for (i, x) in out[out.len() / 2..].iter().enumerate() {
            let angle = std::f32::consts::TAU * hz * i as f32 / SR;
            re += x * angle.cos();
            im += x * angle.sin();
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn sync_puts_osc2_at_osc1s_pitch() {
        // Osc 1 plays A3 (220 Hz) and osc 2 a fifth above (329.6 Hz). Free, osc 2 is
        // heard at its own pitch. Synced, its wave repeats at 220 Hz, and 329.6 Hz isn't
        // part of that (it isn't a whole multiple of 220).
        let free = VoiceParams { osc2_pitch_st: 7.0, ..OSC2_ONLY };
        let synced = VoiceParams { osc2_sync: true, ..free };
        let fifth = 220.0 * (7.0_f32 / 12.0).exp2();
        assert!(strength(&free, fifth) > strength(&free, 220.0) * 20.0);
        assert!(strength(&synced, 220.0) > strength(&synced, fifth) * 20.0);
        // Osc 1 on its own doesn't change at all.
        let osc1_only = |sync| render(&VoiceParams { osc_mix: 0.0, osc2_sync: sync, ..free });
        assert_eq!(osc1_only(true), osc1_only(false));
    }

    #[test]
    fn ring_gives_the_sum_and_difference() {
        // Two sines, osc 1 at 220 Hz and osc 2 an octave and a fifth up (660 Hz).
        // Multiplied, they make 440 Hz (the difference) and 880 Hz (the sum), and
        // neither of the originals.
        let plain = VoiceParams { osc2_pitch_st: 19.0, osc_mix: 1.0, ..OSC2_ONLY };
        let ring = VoiceParams { osc2_ring: 1.0, ..plain };
        let (osc2, diff, sum) = (220.0 * (19.0_f32 / 12.0).exp2(), 440.0, 880.0);
        assert!(strength(&plain, osc2) > strength(&plain, diff) * 20.0);
        for hz in [diff, sum] {
            assert!(strength(&ring, hz) > strength(&ring, 220.0) * 20.0, "{hz} Hz");
            assert!(strength(&ring, hz) > strength(&ring, osc2) * 20.0, "{hz} Hz");
        }
        // At Mix 0 only osc 1 is heard, so Ring changes nothing.
        let osc1_only = |ring| render(&VoiceParams { osc_mix: 0.0, osc2_ring: ring, ..plain });
        assert_eq!(osc1_only(1.0), osc1_only(0.0));
    }

    #[test]
    fn osc2_starts_each_note_somewhere_new() {
        // The same voice, played again once silent (as in mono, where every note has
        // age 0).
        let mut v = Voice::default();
        let mut phases = Vec::new();
        for _ in 0..4 {
            v.start(60, 1.0, 0, SR, None);
            phases.push(v.osc2[0].phase());
            v.reset();
        }
        // A chord: fresh voices, which all start with the same generator state.
        let mut pool = VoicePool::default();
        for n in [60, 64, 67] {
            on(&mut pool, n);
        }
        phases.extend(pool.voices[..3].iter().map(|v| v.osc2[0].phase()));
        // And every unison copy after osc 1's first, within one voice.
        phases.extend(pool.voices[0].osc1[1..].iter().map(MorphOsc::phase));
        for (i, a) in phases.iter().enumerate() {
            assert!((0.0..1.0).contains(a));
            for b in &phases[i + 1..] {
                assert!((a - b).abs() > 1e-3, "repeated phase {a} in {phases:?}");
            }
        }
    }

    #[test]
    fn screen_shows_osc2() {
        let screen = |p: &VoiceParams| {
            let mut pool = VoicePool::default();
            on(&mut pool, 57);
            pool.next(p, SR);
            pool.newest_display().expect("a note is playing").wave
        };
        // Off: the screen is osc 1 alone.
        let off = screen(&PARAMS);
        assert_eq!((off.gain1, off.gain2), (1.0, 0.0));
        // On and an octave up: twice the frequency, and half each in the mix.
        let up = screen(&VoiceParams { osc2_pitch_st: 12.0, osc_mix: 0.5, ..OSC2_ONLY });
        assert!((up.ratio2 - 2.0).abs() < 1e-5, "{}", up.ratio2);
        assert!((up.gain1 - up.gain2).abs() < 1e-5 && up.gain2 > 0.0);
    }

    #[test]
    fn mix_keeps_the_level_even() {
        // Osc 2 a semitone up, so the two drift in and out of phase like a real detune.
        // Level is measured once the envelope has settled, over enough beats to average.
        let rms_at = |mix: f32| {
            let p = VoiceParams { osc2_pitch_st: 1.0, osc_mix: mix, ..OSC2_ONLY };
            let mut v = Voice::default();
            v.start(57, 1.0, 1, SR, None);
            let out: Vec<f32> = (0..(1.5 * SR) as usize).map(|_| v.next(&p, SR).0).collect();
            let tail = &out[(0.5 * SR) as usize..];
            (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
        };
        let solo = rms_at(0.0);
        for mix in [0.25, 0.5, 0.75, 1.0] {
            let level = rms_at(mix);
            assert!((level - solo).abs() / solo < 0.05, "mix {mix}: {level} vs {solo}");
        }
    }

    /// Both sides of a voice playing A3, for `seconds`.
    fn render_stereo(p: &VoiceParams, seconds: f32) -> (Vec<f32>, Vec<f32>) {
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        (0..(seconds * SR) as usize).map(|_| v.next(p, SR)).unzip()
    }

    /// Unison with `copies` voices, `detune` cents and `width` (0..1), on a saw.
    fn unison(copies: usize, detune: f32, width: f32) -> VoiceParams {
        VoiceParams {
            morph: 2.0 / 3.0,
            unison_voices: copies,
            unison_detune_ct: detune,
            unison_pan: unison::pans(copies, width),
            ..PARAMS
        }
    }

    #[test]
    fn one_unison_voice_is_the_plain_mono_sound() {
        // Detune and Width do nothing with a single copy, and both sides match.
        let plain = render_stereo(&unison(1, 0.0, 0.0), 0.1);
        let knobs_up = render_stereo(&unison(1, 100.0, 1.0), 0.1);
        assert_eq!(plain, knobs_up);
        assert_eq!(plain.0, plain.1);
    }

    #[test]
    fn width_spreads_the_copies_apart() {
        let (l, r) = render_stereo(&unison(5, 30.0, 0.0), 0.2);
        assert_eq!(l, r, "Width 0 should be identical on both sides");
        let (l, r) = render_stereo(&unison(5, 30.0, 1.0), 0.2);
        let diff = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(diff > 0.05, "sides barely differ: {diff}");
    }

    #[test]
    fn unison_keeps_the_level_even() {
        // A wide detune, so the copies drift through each other several times within
        // the measured stretch and their phases average out.
        let rms_at = |copies: usize| {
            let (l, _) = render_stereo(&unison(copies, 100.0, 0.0), 2.0);
            let tail = &l[(0.5 * SR) as usize..];
            (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
        };
        let solo = rms_at(1);
        for copies in 2..=MAX_COPIES {
            let level = rms_at(copies);
            assert!((level - solo).abs() / solo < 0.15, "{copies} copies: {level} vs {solo}");
        }
    }

    #[test]
    fn detune_routes_add_to_the_knob() {
        // The shared LFO held at +1, so the route pushes the same amount from the start.
        let held = held_lfo1(LfoOut { wave: 1.0, random: 0.0 }, 0.0);
        let knob = render_stereo(&VoiceParams { lfos: held, ..unison(3, 40.0, 0.5) }, 0.1);
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::UnisonDetune, 30.0);
        let routed = VoiceParams { lfos: held, routes, ..unison(3, 10.0, 0.5) };
        let routed = render_stereo(&routed, 0.1);
        for (a, b) in knob.0.iter().zip(&routed.0) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }

    const GLIDE: Porta = Porta { seconds: 0.1, legato_only: false };

    /// The pitch of the voice playing `note`.
    fn pitch_of(pool: &VoicePool, note: u8) -> f32 {
        pool.voices.iter().find(|v| v.held && v.note == note).unwrap().pitch()
    }

    #[test]
    fn glide_slides_evenly_and_lands_on_time() {
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        v.glide_to(69, Some(Glide { from: 57.0, seconds: 0.1 }));
        let step = |v: &mut Voice, seconds: f32| {
            for _ in 0..(seconds * SR) as usize {
                v.next(&PARAMS, SR);
            }
        };
        step(&mut v, 0.05);
        assert!((v.pitch() - 63.0).abs() < 0.01, "halfway at {}", v.pitch());
        step(&mut v, 0.05);
        assert_eq!(v.pitch(), 69.0);
        assert_eq!(v.freq, util::midi_key_to_freq(69));
        // Glides take the same time whatever the interval.
        v.glide_to(45, Some(Glide { from: 69.0, seconds: 0.1 }));
        step(&mut v, 0.05);
        assert!((v.pitch() - 57.0).abs() < 0.01, "halfway at {}", v.pitch());
    }

    #[test]
    fn porta_routes_stretch_the_glide_as_it_goes() {
        // The shared LFO held at +1, routed +1 oct: the 0.1 s glide takes 0.2 s.
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Lfo, ModDest::Porta, 1.0);
        let lfos = held_lfo1(LfoOut { wave: 1.0, random: 0.0 }, 0.0);
        let p = VoiceParams { lfos, routes, ..PARAMS };
        let mut v = Voice::default();
        v.start(57, 1.0, 1, SR, None);
        v.glide_to(69, Some(Glide { from: 57.0, seconds: 0.1 }));
        for _ in 0..(0.1 * SR) as usize {
            v.next(&p, SR);
        }
        assert!((v.pitch() - 63.0).abs() < 0.01, "halfway at {}", v.pitch());
        // Halfway, the route goes away: the rest takes the knob's time, 0.05 s.
        for _ in 0..(0.05 * SR) as usize {
            v.next(&PARAMS, SR);
        }
        assert_eq!(v.pitch(), 69.0);
    }

    #[test]
    fn porta_routes_cant_switch_porta_on() {
        let mut routes = Routes::EMPTY;
        routes.add(ModSource::Velocity, ModDest::Porta, 6.0);
        let mut pool = VoicePool::default();
        pool.note_on(60, 1.0, SR, Porta::OFF);
        pool.note_on(72, 1.0, SR, Porta::OFF);
        pool.next(&VoiceParams { routes, ..PARAMS }, SR);
        assert_eq!(pitch_of(&pool, 72), 72.0);
    }

    #[test]
    fn porta_off_and_the_first_note_jump_straight_there() {
        assert!(Porta::OFF.glide(Some(60.0), true).is_none());
        assert!(GLIDE.glide(None, true).is_none());
        let mut pool = VoicePool::default();
        pool.note_on(60, 1.0, SR, GLIDE); // first note: nothing to glide from
        assert_eq!(pitch_of(&pool, 60), 60.0);
        pool.note_on(64, 1.0, SR, Porta::OFF);
        assert_eq!(pitch_of(&pool, 64), 64.0);
    }

    #[test]
    fn poly_notes_glide_from_the_last_note_played() {
        let mut pool = VoicePool::default();
        pool.note_on(60, 1.0, SR, GLIDE);
        pool.note_off(60);
        pool.note_on(72, 1.0, SR, GLIDE); // detached, but Legato is off
        assert_eq!(pitch_of(&pool, 72), 60.0);
    }

    #[test]
    fn legato_porta_only_glides_while_a_key_is_held() {
        let legato = Porta { legato_only: true, ..GLIDE };
        let mut pool = VoicePool::default();
        pool.note_on(60, 1.0, SR, legato);
        pool.note_off(60);
        pool.note_on(72, 1.0, SR, legato); // detached: jumps
        assert_eq!(pitch_of(&pool, 72), 72.0);
        pool.note_on(76, 1.0, SR, legato); // 72 still held: glides
        assert_eq!(pitch_of(&pool, 76), 72.0);
    }

    #[test]
    fn mono_glides_from_where_the_pitch_is_now() {
        let mut pool = VoicePool::default();
        pool.mono_start(60, 1.0, SR, GLIDE);
        assert_eq!(pool.voices[0].pitch(), 60.0);
        pool.mono_glide(72, GLIDE);
        // Halfway there, change course: the new glide starts from 66, not 72.
        for _ in 0..(0.05 * SR) as usize {
            pool.next(&PARAMS, SR);
        }
        let now = pool.voices[0].pitch();
        assert!((now - 66.0).abs() < 0.01, "at {now}");
        pool.mono_glide(60, GLIDE);
        assert_eq!(pool.voices[0].pitch(), now);
    }

    /// The LFO and Random source levels a voice sees at each of `times_s` after its
    /// note starts, with the shared LFO held at +1 (wave and random) and this Fade.
    fn faded_lfo(fade_ms: f32, times_s: &[f32]) -> Vec<(f32, f32)> {
        let p = VoiceParams { lfos: held_lfo1(LfoOut { wave: 1.0, random: 1.0 }, fade_ms), ..PARAMS };
        let mut v = Voice::default();
        v.start(60, 1.0, 1, SR, None);
        let mut done = 0;
        times_s
            .iter()
            .map(|&t| {
                while done < (t * SR) as usize {
                    v.next(&p, SR);
                    done += 1;
                }
                (v.sources.lfo, v.sources.random)
            })
            .collect()
    }

    #[test]
    fn lfo_fade_off_gives_the_full_lfo_straight_away() {
        for (lfo, random) in faded_lfo(0.0, &[0.0001, 0.5]) {
            assert_eq!((lfo, random), (1.0, 1.0));
        }
    }

    #[test]
    fn lfo_fade_in_ramps_from_nothing_to_full() {
        let got = faded_lfo(1_000.0, &[0.001, 0.5, 1.0, 3.0]);
        assert!(got[0].0 < 0.01, "start {:?}", got[0]);
        assert!((got[1].0 - 0.5).abs() < 0.01, "half {:?}", got[1]);
        assert!((got[2].0 - 1.0).abs() < 0.01, "end {:?}", got[2]);
        assert_eq!(got[3], (1.0, 1.0)); // and stays there
        // Random fades along with the wave.
        assert!((got[1].1 - 0.5).abs() < 0.01, "random {:?}", got[1]);
    }

    #[test]
    fn lfo_fade_out_ramps_from_full_to_nothing() {
        let got = faded_lfo(-1_000.0, &[0.001, 0.5, 1.0, 3.0]);
        assert!(got[0].0 > 0.99, "start {:?}", got[0]);
        assert!((got[1].0 - 0.5).abs() < 0.01, "half {:?}", got[1]);
        assert!(got[2].0 < 0.01, "end {:?}", got[2]);
        assert_eq!(got[3], (0.0, 0.0));
    }

    #[test]
    fn lfo_fade_restarts_with_each_note() {
        let p = VoiceParams { lfos: held_lfo1(LfoOut { wave: 1.0, random: 1.0 }, 1_000.0), ..PARAMS };
        let mut v = Voice::default();
        v.start(60, 1.0, 1, SR, None);
        for _ in 0..(2.0 * SR) as usize {
            v.next(&p, SR);
        }
        assert!(v.sources.lfo > 0.99);
        // A new note on the same voice (still ringing) fades in again from nothing.
        v.start(64, 1.0, 2, SR, None);
        v.next(&p, SR);
        assert!(v.sources.lfo < 0.01, "lfo {}", v.sources.lfo);
    }

    #[test]
    fn lfo2_moves_the_cutoff() {
        // As `lfo_moves_the_cutoff_both_ways`, but from LFO 2, with LFO 1 left alone.
        let with = |octaves: f32| {
            let mut routes = Routes::EMPTY;
            routes.add(ModSource::Lfo2, ModDest::Cutoff, octaves);
            let held = LfoSettings { shared: Some(LfoOut { wave: 1.0, random: 0.0 }), ..LFO };
            VoiceParams { morph: 1.0, cutoff_hz: 300.0, lfos: [LFO, held], routes, ..PARAMS }
        };
        let opened = brightness(&with(4.0));
        let plain = brightness(&with(0.0));
        assert!(opened > plain * 2.0, "opened {opened} vs plain {plain}");
    }

    #[test]
    fn each_lfo_has_its_own_fade_and_rand_stays_lfo1s() {
        // Both held at +1, but LFO 2's random at −1. LFO 1 has no Fade, LFO 2 fades in
        // over a second.
        let lfo1 = LfoSettings { shared: Some(LfoOut { wave: 1.0, random: 1.0 }), ..LFO };
        let lfo2 = LfoSettings { shared: Some(LfoOut { wave: 1.0, random: -1.0 }), fade_ms: 1_000.0, ..LFO };
        let p = VoiceParams { lfos: [lfo1, lfo2], ..PARAMS };
        let mut v = Voice::default();
        v.start(60, 1.0, 1, SR, None);
        for _ in 0..(0.5 * SR) as usize {
            v.next(&p, SR);
        }
        assert_eq!(v.sources.lfo, 1.0);
        assert!((v.sources.lfo2 - 0.5).abs() < 0.01, "lfo2 {}", v.sources.lfo2);
        assert_eq!(v.sources.random, 1.0);
    }
}
