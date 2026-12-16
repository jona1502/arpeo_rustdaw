//! Noten des Plans im Audio Thread (ADR 0019 Schritt 6).
//!
//! Jede Plan Spur bis [`PLAN_NOTE_TRACKS`] hat ein eingebautes Instrument: einen einfachen
//! polyphonen Synth mit [`NOTE_VOICES`] festen Stimmen aus `dsp`. Die Instrumente gehoeren der
//! Engine, nicht dem Plan. Sie werden einmal ausserhalb des Audio Threads angelegt (mit der
//! Engine) und ueberleben jeden Plan Tausch, so klingen Stimmen ueber einen Tausch hinweg sauber
//! aus, und spaeter koennen Live Noten (`NoteOn` aus 0016) in dieselben Stimmen gehen. Die Wahl
//! des Instruments je Spur oder Channel kommt mit 0016 (`ChannelSource`).
//!
//! **Zeit.** Je Stueck plant [`NoteBank::render`] alle Ereignisse in `[pos, pos + frames)` mit
//! ihrem Versatz im Stueck ein, die Synths spielen sie sample genau.
//!
//! **Kein Haengen.** Seek, Schleifenende, Stop und Plan Tausch rufen [`NoteBank::release_all`]:
//! alle Stimmen klingen in [`PLAN_FADE_FRAMES`] Frames aus, auch schon losgelassene. Eine Note,
//! die vor der neuen Position begann, startet nicht neu. `Plan::normalize` sorgt dafuer, dass
//! jedes Ein ein Aus hat. Laeuft die Warteschlange eines Synths in einem Stueck voll, fallen Ein
//! und Aus einer Note gemeinsam weg, und ein Aus, das nicht mehr passt, greift am Ende des Stuecks.
//!
//! **Mischung.** Jedes Instrument laeuft ueber Pegel, Pan, Mute und Solo seiner Plan Spur, als
//! Rampe ueber [`PARAM_RAMP_MS`], in dieselbe Summe wie die Audio Bereiche. Die Ueberblendung der
//! Bereiche (Schweif) gilt fuer Noten nicht, sie blenden ueber ihre Huellkurven.
//!
//! **Speicher.** Alles wird in [`NoteBank::new`] angelegt, `render` und die anderen Methoden
//! allokieren nicht, sperren nicht und geben nichts frei.

use crate::engine::{NOTE_RELEASE_SECONDS, PARAM_RAMP_MS, PLAN_FADE_FRAMES, PLAN_NOTE_TRACKS};
use crate::plan::Plan;
use crate::playback::pan_gains;
use rustdaw_dsp::envelope::AdsrParams;
use rustdaw_dsp::osc::Waveform;
use rustdaw_dsp::smooth::{Ramp, ramp_len};
use rustdaw_dsp::svf::FilterMode;
use rustdaw_dsp::synth::{Synth, SynthParams};
use rustdaw_dsp::voices::{StealPolicy, VoiceMode};

/// Stimmen je eingebautem Instrument.
pub const NOTE_VOICES: usize = 16;

/// Groesstes Stueck, das [`NoteBank::render`] auf einmal rechnet (Laenge der Zwischenpuffer).
pub(crate) const NOTE_BLOCK: usize = 256;

/// Klang des eingebauten Instruments: weich (Dreieck und Sinus), ohne Spruenge in der Welle,
/// mittig, damit Pan und Pegel der Spur allein bestimmen, wo und wie laut es klingt.
fn instrument_params() -> SynthParams {
    SynthParams {
        osc1_wave: Waveform::Triangle,
        osc2_wave: Waveform::Sine,
        osc2_detune_cents: 0.0,
        osc2_semitones: 12.0,
        osc_mix: 0.25,
        filter_mode: FilterMode::LowPass,
        cutoff_hz: 6000.0,
        resonance: 0.1,
        filter_env_amount: 0.0,
        amp_env: AdsrParams {
            attack: 0.003,
            decay: 0.25,
            sustain: 0.7,
            release: NOTE_RELEASE_SECONDS,
        },
        lfo_to_pitch: 0.0,
        lfo_to_cutoff: 0.0,
        velocity_amount: 0.7,
        gain: 0.25,
        stereo_spread: 0.0,
        voice_mode: VoiceMode::Poly,
        steal_policy: StealPolicy::Oldest,
        ..SynthParams::default()
    }
}

/// Die Instrumente der Plan Spuren mit ihren Fadern.
pub(crate) struct NoteBank {
    /// Ein Instrument je Plan Spur, Index wie `Plan::tracks`.
    instruments: Box<[Synth<NOTE_VOICES>]>,
    /// Faktor links und rechts je Spur aus Pegel, Pan, Mute und Solo, als Rampe zum Ziel.
    faders: Box<[(Ramp, Ramp)]>,
    /// Ob im laufenden Stueck Ereignisse fuer das Instrument eingeplant sind.
    pending: Box<[bool]>,
    /// Je Instrument die Tonhoehen (ein Bit je Tonhoehe 0 bis 255), deren Ein nicht mehr in die
    /// Warteschlange passte. Ihr Aus wird ebenfalls verworfen.
    dropped: Box<[[u128; 2]]>,
    scratch_l: Box<[f32]>,
    scratch_r: Box<[f32]>,
    /// Ausklingzeit von `release_all` in Sekunden.
    cut_seconds: f32,
}

impl NoteBank {
    /// Legt alle Instrumente an, ausserhalb des Audio Threads.
    pub(crate) fn new(sample_rate: f32) -> Self {
        let params = instrument_params();
        let instruments = (0..PLAN_NOTE_TRACKS)
            .map(|_| {
                let mut s = Synth::new(sample_rate);
                s.set_params(&params);
                s
            })
            .collect();
        let ramp = ramp_len(PARAM_RAMP_MS / 1000.0, sample_rate);
        Self {
            instruments,
            faders: vec![(Ramp::new(0.0, ramp), Ramp::new(0.0, ramp)); PLAN_NOTE_TRACKS]
                .into_boxed_slice(),
            pending: vec![false; PLAN_NOTE_TRACKS].into_boxed_slice(),
            dropped: vec![[0; 2]; PLAN_NOTE_TRACKS].into_boxed_slice(),
            scratch_l: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            scratch_r: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            cut_seconds: PLAN_FADE_FRAMES as f32 / sample_rate,
        }
    }

    /// Alle Stimmen klingen in `PLAN_FADE_FRAMES` Frames aus, eingeplante Ereignisse verfallen.
    pub(crate) fn release_all(&mut self) {
        for s in self.instruments.iter_mut() {
            s.release_all_in(self.cut_seconds);
        }
        self.pending.fill(false);
        self.dropped.fill([0; 2]);
    }

    /// Uebernimmt Pegel, Pan, Mute und Solo der Spuren eines neuen Plans als Ziel der Fader.
    /// Ein stilles Instrument springt auf das Ziel, ein klingendes faehrt die Rampe.
    pub(crate) fn set_tracks(&mut self, plan: &Plan) {
        let solo = plan.tracks.iter().any(|t| t.solo);
        for (i, ((fl, fr), s)) in self
            .faders
            .iter_mut()
            .zip(self.instruments.iter())
            .enumerate()
        {
            let (gl, gr) = match plan.tracks.get(i) {
                Some(t) if !t.mute && (!solo || t.solo) => pan_gains(t.pan, t.gain),
                _ => (0.0, 0.0),
            };
            fl.set_target(gl);
            fr.set_target(gr);
            if s.active_voices() == 0 {
                fl.snap();
                fr.snap();
            }
        }
    }

    /// Plant die Noten von `plan` in `[pos, pos + frames)` ein (nur wenn `play`) und mischt alle
    /// Instrumente additiv in `out_l` und `out_r`. Klingende Stimmen rechnen auch ohne `play`
    /// weiter, damit sie ausklingen. Hoechstens [`NOTE_BLOCK`] Frames, der Rest bleibt unberuehrt.
    pub(crate) fn render(
        &mut self,
        plan: &Plan,
        play: bool,
        pos: u64,
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let n = out_l.len().min(out_r.len()).min(NOTE_BLOCK);
        if play {
            self.schedule(plan, pos, n);
        }
        let (Some(sl), Some(sr)) = (self.scratch_l.get_mut(..n), self.scratch_r.get_mut(..n))
        else {
            return; // kann nicht vorkommen, n ist hoechstens NOTE_BLOCK
        };
        for ((s, pending), (fl, fr)) in self
            .instruments
            .iter_mut()
            .zip(self.pending.iter_mut())
            .zip(self.faders.iter_mut())
        {
            if !*pending && s.active_voices() == 0 {
                // Still: der Fader steht sofort auf dem Ziel, der Ausgang bleibt bitgleich.
                fl.snap();
                fr.snap();
                continue;
            }
            *pending = false;
            s.render(sl, sr);
            for (((dl, dr), &l), &r) in out_l
                .iter_mut()
                .zip(out_r.iter_mut())
                .zip(sl.iter())
                .zip(sr.iter())
            {
                *dl += l * fl.tick();
                *dr += r * fr.tick();
            }
        }
    }

    /// Reicht die Ereignisse in `[pos, pos + n)` mit Versatz an die Instrumente. Noten stummer
    /// Spuren, unbekannter Spuren und Spuren ohne Instrument fallen weg.
    ///
    /// Passt ein Ein nicht mehr in die Warteschlange des Synths, faellt auch sein Aus weg, auch in
    /// einem spaeteren Stueck. Das stimmt, weil `Plan::normalize` Ein und Aus je Spur und
    /// Tonhoehe abwechseln laesst: das naechste Ereignis dieser Tonhoehe ist das Aus des
    /// verworfenen Ein. Ein Aus, das nicht mehr passt, stellt der Synth selbst zurueck.
    fn schedule(&mut self, plan: &Plan, pos: u64, n: usize) {
        let end = pos.saturating_add(n as u64);
        let lo = plan.notes.partition_point(|e| e.sample < pos);
        let hi = plan.notes.partition_point(|e| e.sample < end);
        let Some(events) = plan.notes.get(lo..hi) else {
            return;
        };
        let solo = plan.tracks.iter().any(|t| t.solo);
        for e in events {
            let audible = plan
                .tracks
                .get(e.track)
                .is_some_and(|t| !t.mute && (!solo || t.solo));
            let (true, Some(s), Some(pending), Some(dropped)) = (
                audible,
                self.instruments.get_mut(e.track),
                self.pending.get_mut(e.track),
                self.dropped.get_mut(e.track),
            ) else {
                continue;
            };
            // Kleiner als `n`, passt also in usize.
            let offset = (e.sample - pos) as usize;
            let (half, bit) = (usize::from(e.pitch >> 7), 1u128 << (e.pitch & 127));
            let Some(bits) = dropped.get_mut(half) else {
                continue; // kann nicht vorkommen, `half` ist 0 oder 1
            };
            if e.on {
                if !s.note_on(e.pitch, e.velocity, offset) {
                    *bits |= bit;
                    continue;
                }
            } else if *bits & bit != 0 {
                *bits &= !bit;
                continue;
            } else {
                s.note_off(e.pitch, offset);
            }
            *pending = true;
        }
    }

    /// Tonhoehen der Spur `track`, deren Ein verworfen wurde und deren Aus noch aussteht.
    #[cfg(test)]
    fn dropped(&self, track: usize) -> [u128; 2] {
        self.dropped.get(track).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{NoteEvent, PlanTrack};

    const SR: u32 = 48_000;

    fn ev(sample: u64, on: bool, pitch: u8) -> NoteEvent {
        NoteEvent {
            sample,
            on,
            pitch,
            velocity: 1.0,
            track: 0,
        }
    }

    /// Plan mit einer Spur und mehr Ereignissen im ersten Stueck, als ein Synth einreihen kann:
    /// eine lange Note ab 0 (zuerst eingereiht, ihr Aus bei 255 passt nicht mehr), dazu kurze
    /// Noten auf Tonhoehe 50 an jedem Sample und eine Note ab 250, deren Ein verworfen wird und
    /// deren Aus erst im dritten Stueck kommt.
    fn crowded_plan() -> Plan {
        let mut p = Plan::new(1, SR);
        p.tracks = vec![PlanTrack::default()];
        p.notes = vec![ev(0, true, 100), ev(255, false, 100)];
        for s in 1..=200 {
            p.notes.push(ev(s, true, 50));
            p.notes.push(ev(s + 1, false, 50));
        }
        p.notes.push(ev(250, true, 70));
        p.notes.push(ev(600, false, 70));
        p.normalize();
        p
    }

    /// Rechnet `pieces` Stuecke ab `pos` und gibt die naechste Position zurueck.
    fn run(bank: &mut NoteBank, plan: &Plan, mut pos: u64, pieces: usize) -> u64 {
        let mut l = [0.0f32; NOTE_BLOCK];
        let mut r = [0.0f32; NOTE_BLOCK];
        for _ in 0..pieces {
            l.fill(0.0);
            r.fill(0.0);
            bank.render(plan, true, pos, &mut l, &mut r);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            pos += NOTE_BLOCK as u64;
        }
        pos
    }

    #[test]
    fn a_crowded_piece_leaves_no_hanging_note() {
        let plan = crowded_plan();
        let mut bank = NoteBank::new(SR as f32);
        bank.set_tracks(&plan);
        let pos = run(&mut bank, &plan, 0, 1);
        assert!(bank.instruments[0].active_voices() > 0, "es klingt");
        // Release 0,15 s, danach ist alles still.
        run(&mut bank, &plan, pos, 60);
        assert_eq!(bank.instruments[0].active_voices(), 0, "Note haengt");
    }

    #[test]
    fn the_off_of_a_dropped_note_on_is_dropped_too() {
        let plan = crowded_plan();
        let mut bank = NoteBank::new(SR as f32);
        bank.set_tracks(&plan);
        let bit70 = [1u128 << 70, 0];
        let pos = run(&mut bank, &plan, 0, 1);
        assert_eq!(bank.dropped(0), bit70, "das Ein bei 250 passte nicht");
        let pos = run(&mut bank, &plan, pos, 1);
        assert_eq!(bank.dropped(0), bit70, "das Aus steht noch aus");
        run(&mut bank, &plan, pos, 1);
        assert_eq!(bank.dropped(0), [0; 2], "mit dem Aus vergessen");
        // Ein Sprung vergisst verworfene Noten ebenso.
        run(&mut bank, &plan, 0, 1);
        assert_eq!(bank.dropped(0), bit70);
        bank.release_all();
        assert_eq!(bank.dropped(0), [0; 2]);
    }
}
