//! Noten des Plans im Audio Thread (ADR 0019 Schritt 6).
//!
//! Jede Plan Spur bis [`PLAN_NOTE_TRACKS`] hat ein eingebautes Instrument: einen einfachen
//! polyphonen Synth mit [`NOTE_VOICES`] festen Stimmen aus `dsp`. Die Instrumente gehoeren der
//! Engine, nicht dem Plan. Sie werden einmal ausserhalb des Audio Threads angelegt (mit der
//! Engine) und ueberleben jeden Plan Tausch, so klingen Stimmen ueber einen Tausch hinweg sauber
//! aus, und Live Noten gehen in dieselben Stimmen.
//!
//! **Klang.** Der Plan nennt ihn je Spur (`PlanTrack::instrument`, ADR 0077), ohne Angabe gilt die
//! Vorgabe aus `synth_table`. Er gilt ab dem naechsten Stueck, klingende Stimmen wechseln ohne
//! Knacksen (`Synth::change_params`).
//!
//! **Sampler.** Je Spur steht neben dem Synth ein Sampler bereit, der Plan sagt, wer spielt. Wechselt
//! das, klingt der andere kurz aus. Samples kommen und gehen mit dem Plan
//! ([`NoteBank::take_samples`]), im Audio Thread entsteht und vergeht keines.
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
//! **Mischung.** Jedes Instrument spielt in den Bus seiner Plan Spur im [`PlanMixer`], dort laeuft
//! es mit den Audio Bereichen der Spur ueber deren Fader (Pegel, Pan, Mute und Solo als Rampe ueber
//! `PARAM_RAMP_MS`, live aenderbar). Die Ueberblendung der Bereiche (Schweif) gilt fuer Noten nicht,
//! sie blenden ueber ihre Huellkurven.
//!
//! **Fremde Instrumente.** Hat die Kette der Spur ein Instrument aus `external`, gehen ihre Noten
//! dorthin und das eingebaute Instrument schweigt. Ein Loslassen geht an beide, falls das
//! Instrument mitten in einer Note dazukam.
//!
//! **Speicher.** Alles wird in [`NoteBank::new`] angelegt, `render` und die anderen Methoden
//! allokieren nicht, sperren nicht und geben nichts frei.

use crate::engine::{PLAN_FADE_FRAMES, PLAN_NOTE_TRACKS};
use crate::external::{ExternalControl, ExternalNote};
use crate::live::{LiveKind, LiveNote};
use crate::plan::{Plan, PlanInstrument};
use crate::plan_mix::{PLAN_MIX_TRACKS, PlanMixer};
use rustdaw_dsp::sample_player::SamplePlayer;
use rustdaw_dsp::synth::{Synth, SynthParams};
use rustdaw_dsp::synth_table::synth_params;

/// Stimmen je eingebautem Instrument.
pub const NOTE_VOICES: usize = 16;

/// Groesstes Stueck, das [`NoteBank::render`] auf einmal rechnet (Laenge der Zwischenpuffer).
pub(crate) const NOTE_BLOCK: usize = 256;

/// Ob der Sampler spielt und nicht der Synth.
fn samples(sound: &Option<PlanInstrument>) -> bool {
    matches!(sound, Some(PlanInstrument::Sampler(_)))
}

// Jedes Instrument braucht einen Bus im Mixer.
const _: () = assert!(PLAN_NOTE_TRACKS <= PLAN_MIX_TRACKS);

/// Die Instrumente der Plan Spuren.
pub(crate) struct NoteBank {
    /// Ein Instrument je Plan Spur, Index wie `Plan::tracks`.
    instruments: Box<[Synth<NOTE_VOICES>]>,
    /// Dazu je Spur ein Sampler.
    players: Box<[SamplePlayer<NOTE_VOICES>]>,
    /// Der Klang ohne Angabe im Plan.
    preset: SynthParams,
    /// Je Instrument der Klang aus dem Plan, den es schon hat.
    sounds: Box<[Option<PlanInstrument>]>,
    /// Ob der Plan andere nennen kann.
    stale: bool,
    /// Ob im laufenden Stueck Ereignisse fuer das Instrument eingeplant sind.
    pending: Box<[bool]>,
    /// Je Instrument die Tonhoehen (ein Bit je Tonhoehe 0 bis 255), deren Ein nicht mehr in die
    /// Warteschlange passte. Ihr Aus wird ebenfalls verworfen.
    dropped: Box<[[u128; 2]]>,
    scratch_l: Box<[f32]>,
    scratch_r: Box<[f32]>,
    /// Hinter diesem Index (Anzahl) ist kein Instrument eingeplant oder klingend, `render`
    /// schaut dort nicht nach. Ein Projekt mit 8 Spuren prueft 8 Instrumente, nicht
    /// `PLAN_NOTE_TRACKS`.
    span: usize,
    /// Ausklingzeit von `release_all` in Sekunden.
    cut_seconds: f32,
}

impl NoteBank {
    /// Legt alle Instrumente an, ausserhalb des Audio Threads.
    pub(crate) fn new(sample_rate: f32) -> Self {
        let preset = synth_params(&[]);
        let instruments = (0..PLAN_NOTE_TRACKS)
            .map(|_| {
                let mut s = Synth::new(sample_rate);
                s.set_params(&preset);
                s
            })
            .collect();
        let players = (0..PLAN_NOTE_TRACKS).map(|_| SamplePlayer::new(sample_rate));
        Self {
            instruments,
            players: players.collect(),
            preset,
            sounds: vec![None; PLAN_NOTE_TRACKS].into_boxed_slice(),
            stale: false,
            pending: vec![false; PLAN_NOTE_TRACKS].into_boxed_slice(),
            dropped: vec![[0; 2]; PLAN_NOTE_TRACKS].into_boxed_slice(),
            scratch_l: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            scratch_r: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            span: 0,
            cut_seconds: PLAN_FADE_FRAMES as f32 / sample_rate,
        }
    }

    /// Ein neuer Plan oder ein Live Wert kann den Klang einer Spur geaendert haben.
    pub(crate) fn instruments_changed(&mut self) {
        self.stale = true;
    }

    /// Gibt jedem Instrument den Klang, den der Plan nennt, wenn er sich geaendert hat.
    fn take_sounds(&mut self, plan: &Plan) {
        if !std::mem::replace(&mut self.stale, false) {
            return;
        }
        let instruments = self.instruments.iter_mut().zip(self.players.iter_mut());
        let instruments = instruments.zip(self.sounds.iter_mut());
        for (track, ((synth, player), has)) in plan.tracks.iter().zip(instruments) {
            if *has == track.instrument {
                continue;
            }
            if samples(has) != samples(&track.instrument) {
                synth.release_all_in(self.cut_seconds);
                player.release_all_in(self.cut_seconds);
            }
            *has = track.instrument;
            match &track.instrument {
                Some(PlanInstrument::Synth(params)) => synth.change_params(params),
                Some(PlanInstrument::Sampler(params)) => player.change_params(params),
                None => synth.change_params(&self.preset),
            }
        }
    }

    /// Nimmt die Samples aus einem neuen Plan und legt die abgeloesten hinein. Spuren, die es nicht
    /// mehr gibt, behalten ihres, bis wieder eine an ihre Stelle kommt.
    pub(crate) fn take_samples(&mut self, plan: &mut Plan) {
        for (player, slot) in self.players.iter_mut().zip(plan.samples.iter_mut()) {
            player.swap_sample(slot);
        }
    }

    /// Alle Stimmen klingen in `PLAN_FADE_FRAMES` Frames aus, eingeplante Ereignisse verfallen.
    /// Fremde Instrumente lassen los und klingen auf ihre Art aus.
    pub(crate) fn release_all(&mut self, mixer: &mut PlanMixer) {
        mixer.external_notes_off();
        for s in self.instruments.iter_mut() {
            s.release_all_in(self.cut_seconds);
        }
        for p in self.players.iter_mut() {
            p.release_all_in(self.cut_seconds);
        }
        self.pending.fill(false);
        self.dropped.fill([0; 2]);
    }

    /// Plant die Noten von `plan` in `[pos, pos + n)` ein (nur wenn `play`) und mischt jedes
    /// klingende Instrument additiv in den Bus seiner Spur im `mixer`. Klingende Stimmen rechnen
    /// auch ohne `play` weiter, damit sie ausklingen. Hoechstens [`NOTE_BLOCK`] Frames.
    pub(crate) fn render(
        &mut self,
        plan: &Plan,
        play: bool,
        pos: u64,
        mixer: &mut PlanMixer,
        n: usize,
    ) {
        let n = n.min(NOTE_BLOCK);
        self.take_sounds(plan);
        if play {
            self.schedule(plan, pos, mixer, n);
        }
        let (Some(sl), Some(sr)) = (self.scratch_l.get_mut(..n), self.scratch_r.get_mut(..n))
        else {
            return; // kann nicht vorkommen, n ist hoechstens NOTE_BLOCK
        };
        let mut busy = 0;
        for (track, ((s, player), pending)) in self
            .instruments
            .iter_mut()
            .zip(self.players.iter_mut())
            .zip(self.pending.iter_mut())
            .enumerate()
            .take(self.span)
        {
            let pending = std::mem::take(pending);
            let sampled = matches!(self.sounds.get(track), Some(s) if samples(s));
            for sampler in [false, true] {
                let active = if sampler {
                    player.active_voices()
                } else {
                    s.active_voices()
                };
                // Ereignisse hat nur, wer gerade spielt.
                if active == 0 && !(pending && sampler == sampled) {
                    continue;
                }
                busy = track + 1;
                if sampler {
                    player.render(sl, sr);
                } else {
                    s.render(sl, sr);
                }
                let Some((bl, br)) = mixer.bus(track, n) else {
                    continue; // kann nicht vorkommen, siehe die Pruefung oben
                };
                for (((dl, dr), &l), &r) in bl
                    .iter_mut()
                    .zip(br.iter_mut())
                    .zip(sl.iter())
                    .zip(sr.iter())
                {
                    *dl += l;
                    *dr += r;
                }
            }
        }
        // Was jetzt noch klingt, schaut das naechste Stueck wieder an, der Rest ist fertig.
        self.span = busy;
    }

    /// Reicht die Ereignisse in `[pos, pos + n)` mit Versatz an die Instrumente (siehe `apply`).
    fn schedule(&mut self, plan: &Plan, pos: u64, mixer: &mut PlanMixer, n: usize) {
        let end = pos.saturating_add(n as u64);
        let lo = plan.notes.partition_point(|e| e.sample < pos);
        let hi = plan.notes.partition_point(|e| e.sample < end);
        let Some(events) = plan.notes.get(lo..hi) else {
            return;
        };
        for e in events {
            // Kleiner als `n`, passt also in usize.
            let offset = (e.sample - pos) as usize;
            self.apply(plan, mixer, e.track, e.on, e.pitch, e.velocity, offset);
        }
    }

    /// Reicht ein Live Ereignis (ADR 0045) am Anfang des Stuecks an das Instrument der Spur,
    /// mit denselben Regeln wie die Noten des Plans (Mute und Solo, verworfene Ein).
    pub(crate) fn live(&mut self, plan: &Plan, mixer: &mut PlanMixer, e: &LiveNote) {
        match e.kind {
            LiveKind::On => {
                let velocity = f32::from(e.velocity.min(127)) / 127.0;
                self.apply(plan, mixer, e.track, true, e.pitch, velocity, 0);
            }
            LiveKind::Off => self.apply(plan, mixer, e.track, false, e.pitch, 0.0, 0),
            LiveKind::Control { number, value } => {
                let control = ExternalControl { number, value };
                mixer.external_control(plan, e.track, control);
            }
            LiveKind::AllOff => {
                mixer.external_track_off(plan, e.track);
                if let (Some(s), Some(dropped)) = (
                    self.instruments.get_mut(e.track),
                    self.dropped.get_mut(e.track),
                ) {
                    s.release_all_in(self.cut_seconds);
                    if let Some(p) = self.players.get_mut(e.track) {
                        p.release_all_in(self.cut_seconds);
                    }
                    *dropped = [0; 2];
                }
            }
        }
    }

    /// Ein Ein oder Aus fuer das Instrument der Spur `track`. Ein Ein auf stummen Spuren (Mute
    /// oder Solo einer anderen Spur, auch live) faellt weg, ausser ein Kabel haengt an der Spur
    /// (Sidechain oder weitere Ausgaenge, ihr Fader schweigt dann allein). Ein Aus geht immer durch, sonst
    /// hinge eine Note, die vor dem Stummschalten begann, und klaenge nach dem Einschalten
    /// wieder. Spuren ohne Eintrag im Plan oder ohne Instrument verwerfen alles.
    ///
    /// Passt ein Ein nicht mehr in die Warteschlange des Synths, faellt auch sein Aus weg, auch in
    /// einem spaeteren Stueck. Das stimmt, weil `Plan::normalize` Ein und Aus je Spur und
    /// Tonhoehe abwechseln laesst (Live Ereignisse tun das auch, solange der Sender zu jedem Ein
    /// ein Aus schickt): das naechste Ereignis dieser Tonhoehe ist das Aus des verworfenen Ein.
    /// Ein Aus, das nicht mehr passt, stellt der Synth selbst zurueck.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        plan: &Plan,
        mixer: &mut PlanMixer,
        track: usize,
        on: bool,
        pitch: u8,
        velocity: f32,
        offset: usize,
    ) {
        let solo = plan.tracks.iter().any(|t| t.solo);
        let wired = || {
            plan.keys.iter().any(|k| k.source == track)
                || plan.taps.iter().any(|t| t.track == track)
        };
        let audible = plan
            .tracks
            .get(track)
            .is_some_and(|t| !on || (!t.mute && (!solo || t.solo)) || wired());
        if audible {
            let note = ExternalNote {
                offset: offset as u32,
                pitch,
                velocity,
                on,
            };
            if mixer.external_note(plan, track, note) && on {
                return;
            }
        }
        let sampled = matches!(self.sounds.get(track), Some(s) if samples(s));
        let (true, Some(s), Some(player), Some(pending), Some(dropped)) = (
            audible,
            self.instruments.get_mut(track),
            self.players.get_mut(track),
            self.pending.get_mut(track),
            self.dropped.get_mut(track),
        ) else {
            return;
        };
        let (half, bit) = (usize::from(pitch >> 7), 1u128 << (pitch & 127));
        let Some(bits) = dropped.get_mut(half) else {
            return; // kann nicht vorkommen, `half` ist 0 oder 1
        };
        if on {
            let taken = if sampled {
                player.note_on(pitch, velocity, offset)
            } else {
                s.note_on(pitch, velocity, offset)
            };
            if !taken {
                *bits |= bit;
                return;
            }
        } else if *bits & bit != 0 {
            *bits &= !bit;
            return;
        } else if sampled {
            player.note_off(pitch, offset);
        } else {
            s.note_off(pitch, offset);
        }
        *pending = true;
        self.span = self.span.max(track + 1);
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
        let mut mixer = PlanMixer::new(SR as f32);
        let mut l = [0.0f32; NOTE_BLOCK];
        let mut r = [0.0f32; NOTE_BLOCK];
        for _ in 0..pieces {
            l.fill(0.0);
            r.fill(0.0);
            mixer.begin(plan);
            bank.render(plan, true, pos, &mut mixer, NOTE_BLOCK);
            mixer.finish(&mut l, &mut r, None, 0);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            pos += NOTE_BLOCK as u64;
        }
        pos
    }

    #[test]
    fn a_crowded_piece_leaves_no_hanging_note() {
        let plan = crowded_plan();
        let mut bank = NoteBank::new(SR as f32);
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
        bank.release_all(&mut PlanMixer::new(SR as f32));
        assert_eq!(bank.dropped(0), [0; 2]);
    }
}
