//! Wiedergabe des Plans im Audio Thread (ADR 0019 Schritt 2).
//!
//! Die Songposition ist ein `u64` Zaehler in Samples ab Songanfang und die einzige Wahrheit fuer
//! die Zeit, solange ein Plan da ist. Je Block spielt [`Playback::render`] alle Bereiche, die
//! `[pos, pos + frames)` ueberlappen, sample genau in den Master Bus (vor Master Lautstaerke,
//! Master Inserts und Begrenzer). Jede Plan Spur wirkt mit Pegel, Pan, Mute und Solo aus dem Plan,
//! live aenderbar ueber `Command::SetPlanTrack` (siehe [`crate::plan_mix`]).
//!
//! **Songende.** Ohne Schleife springt die Wiedergabe am Songende (`Plan::song_end`, Ende des
//! letzten Clips) an Sample 0 und spielt weiter, mit derselben Ueberblendung wie am
//! Schleifenende. Ist die Schleife eingeschaltet und hat der Plan einen Bereich, gilt nur sie.
//! Eine laufende Wiedergabe am oder hinter dem Songende (Seek dorthin, kuerzerer Plan, Schleife
//! aus) springt sofort an den Anfang. Im Stillstand bleibt die Position stehen, Play beginnt
//! dann am Anfang. Ohne Songende (leerer Song) oder mit einem Songende unter
//! [`PLAN_FADE_FRAMES`] laeuft die Position weiter wie bisher.
//!
//! **Ueberblendung.** Seek, Schleifen und Songende, Plan Tausch, Play und Stop springen nicht
//! hart: der bisherige Strom (Plan und Position) laeuft als "Schweif" weiter und blendet in
//! [`PLAN_FADE_FRAMES`] Frames linear aus, waehrend der neue linear einblendet. Kommt waehrend
//! einer Ueberblendung das naechste Ereignis, bleibt von den beiden auslaufenden Stroemen nur der
//! lautere, der andere bricht ab (hoechstens mit dem Pegel, auf den er schon gesunken war).
//!
//! **Noten** (Schritt 6) spielen die eingebauten Instrumente in [`NoteBank`], sample genau in
//! dieselbe Summe. Seek, Schleifenende, Songende, Stop und Plan Tausch lassen alle Stimmen kurz
//! ausklingen.
//!
//! **Speicher.** Hier wird nichts angelegt und nichts freigegeben. Ein ersetzter Plan (und mit
//! ihm seine Quellen) geht ueber den Rueckgabe Ring an die Sendeseite, sobald der Schweif ihn nicht
//! mehr braucht.

use crate::engine::{CommandReceiver, PLAN_FADE_FRAMES};
use crate::guide::{GuideView, SongClock};
use crate::insert::InsertChain;
use crate::live::LiveNote;
use crate::meter::MeterWriter;
use crate::monitor::{MonitorMask, mask_is_empty};
use crate::notes::{NOTE_BLOCK, NoteBank};
use crate::plan::{AudioRegion, MAX_CLICK_FRAMES, Plan, stream_cell};
use crate::plan_mix::{self, PLAN_MIX_TRACKS, PlanMixer, PlanTrackValue};
use crate::position::{Run, SongPosition};
use std::f32::consts::FRAC_PI_4;

/// Kleinster Abstand zwischen zwei Teilungen des Stuecks an Stufen von Lanes (Mute, `Hold`) in
/// Frames, rund 0,7 ms bei 48 kHz. Eine Stufe, die weniger als so viele Frames nach der letzten
/// Teilung liegt, wirkt erst nach dieser Zeit: sehr dichte Stufen (Issue #304) kosten sonst fuer
/// jede einen eigenen Durchlauf von `begin_at`, Effekten und `finish` aller Spuren. Die erste
/// Stufe nach Ruhe beginnt weiter auf ihrem Sample, ebenso jede, die mindestens so weit hinter
/// der Teilung davor liegt. Mute und `Hold` laufen ohnehin ueber eine Rampe von mehreren Millisekunden,
/// ein Versatz unter 0,7 ms ist dort nicht zu hoeren.
pub const LANE_MIN_STEP_FRAMES: u64 = 32;

/// Ort der Teilung des Stuecks `[pos, limit)` fuer die erste Stufe `step` darin, `None` ohne
/// Teilung. `hold` ist das Ende der Sperrzeit nach der letzten Teilung an einer Stufe: liegt
/// `step` davor, wird bis dorthin gewartet, die Stufe ist dann im naechsten Stueck sichtbar (die
/// Auswertung am Anfang eines Stuecks sieht alle Stufen davor). Nur eine Teilung setzt die
/// Sperrzeit neu.
fn step_cut(pos: u64, limit: u64, step: u64, hold: &mut u64) -> Option<u64> {
    let live = *hold > pos && *hold - pos <= LANE_MIN_STEP_FRAMES;
    let cut = if live { step.max(*hold) } else { step };
    if cut >= limit {
        return None;
    }
    *hold = cut.saturating_add(LANE_MIN_STEP_FRAMES);
    Some(cut)
}

/// Ein auslaufender Strom.
struct Tail {
    /// Der Plan des Schweifs, `None` heisst: der aktuelle Plan (Seek, Schleife, Stop).
    plan: Option<Box<Plan>>,
    /// Position des Schweifs, laeuft mit.
    pos: u64,
    /// Pegel zu Beginn der Ausblendung, faellt linear auf 0.
    gain: f32,
}

pub(crate) struct Playback {
    plan: Option<Box<Plan>>,
    pos: u64,
    loop_on: bool,
    /// Frames, die die laufende Ueberblendung noch dauert, 0 ohne Ueberblendung.
    fade_left: u32,
    /// Frames, die der Vorzaehler noch dauert, 0 ohne Vorzaehler (`Plan::count_in`).
    count_in_left: u64,
    /// Frames des Vorzaehlers, die schon gespielt sind.
    count_in_done: u64,
    tail: Option<Tail>,
    /// Seek, Schleife oder Sprung an den Anfang: die Stroeme der gestreamten Bereiche sollen
    /// vorab auf die neue Position (ADR 0031). Wartet das Ende der Ueberblendung ab, denn der
    /// Schweif liest noch vom alten Platz.
    preseek_due: bool,
    /// Rate der Engine in Hz, ein Plan fuer eine andere Rate spielt Stille.
    rate: u32,
    /// Instrumente der Plan Spuren fuer die Noten.
    notes: NoteBank,
    /// Busse und Fader der Plan Spuren.
    mixer: PlanMixer,
    /// Faktor der Master Lautstaerke Lane am Ende des zuletzt gerenderten Blocks (linear,
    /// hoechstens 2,0), `None` ohne Lane. Die Engine multipliziert die feste Master Stufe damit
    /// und liest ihn nach [`Playback::render`].
    master_lane: Option<f32>,
    /// Position, bis zu der weitere Stufen der Lanes zusammengefasst werden, siehe [`step_cut`].
    /// Ein Wert, der nicht in `(pos, pos + LANE_MIN_STEP_FRAMES]` liegt, gilt nicht (Seek,
    /// Schleife, Stillstand).
    step_hold: u64,
    /// Ob die Position im letzten Stueck lief (nicht bei Stop, Vorzaehler oder ohne Plan).
    moving: bool,
    /// Tick, an dem der letzte Lauf begann.
    run_from: u64,
    /// Frames, in denen die Position lief. Der Rest aller gerenderten Frames stand sie.
    moved: u64,
    /// Wo der Song zuletzt stand, fuer Effekte, die Noten folgen.
    clock: SongClock,
}

impl Playback {
    pub(crate) fn new(sample_rate: f32) -> Self {
        Self {
            plan: None,
            pos: 0,
            loop_on: false,
            fade_left: 0,
            count_in_left: 0,
            count_in_done: 0,
            tail: None,
            preseek_due: false,
            rate: sample_rate.round() as u32,
            notes: NoteBank::new(sample_rate),
            mixer: PlanMixer::new(sample_rate),
            master_lane: None,
            step_hold: 0,
            moving: false,
            run_from: 0,
            moved: 0,
            clock: SongClock::new(),
        }
    }

    /// Faktor der Master Lautstaerke Lane am Ende des Blocks, den [`Playback::render`] zuletzt
    /// gerendert hat (linear, hoechstens 2,0), `None` ohne Lane im Plan. Bei Override der Lane ist
    /// es der Fader der Oberflaeche (`SetMasterLive`). Die Engine multipliziert damit ihre feste
    /// Master Stufe.
    pub(crate) fn master_lane(&self) -> Option<f32> {
        self.master_lane
    }

    /// `SetMasterLive`: der Fader der Oberflaeche als Live Wert der Master Lane.
    pub(crate) fn set_master_live(&mut self, gain: f32) {
        self.mixer.set_master_live(gain);
    }

    /// `SetLaneOverride`: schaltet den Override der Lane mit der Kennung `lane` (siehe
    /// `PlanMixer::set_override`).
    pub(crate) fn set_lane_override(&mut self, lane: u32, on: bool) {
        self.mixer.set_override(lane, on);
    }

    /// Merkt den Live Wert eines Insert Parameters fuer Lanes mit Override, siehe
    /// `PlanMixer::note_insert_value`. `chain` ist die Nummer der Plan Kette, `None` der Master.
    pub(crate) fn note_insert_value(
        &mut self,
        chain: Option<usize>,
        slot: usize,
        param: u8,
        value: f32,
    ) {
        let (Some(plan), Ok(slot)) = (self.plan.as_deref(), u8::try_from(slot)) else {
            return;
        };
        self.mixer
            .note_insert_value(plan, (chain, slot, param), value);
    }

    /// Vergisst die an die Effekte gesendeten Lane Werte, siehe `PlanMixer::invalidate_lanes`.
    pub(crate) fn invalidate_lanes(&mut self) {
        self.mixer.invalidate_lanes();
    }

    /// Ob ein Plan mit Bereichen oder Noten da ist. Dann schweigt das Testmuster.
    pub(crate) fn has_content(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.has_content())
    }

    /// Lauf der Position fuer die Aufnahme (siehe [`crate::Motion`]), `rendered` sind alle
    /// bisher gerenderten Frames.
    pub(crate) fn run(&self, rendered: u64) -> Run {
        Run {
            moving: self.moving,
            held: rendered.saturating_sub(self.moved),
            from: self.run_from,
            count_in: self.count_in_beat(),
        }
    }

    /// Schlaege des Vorzaehlers, die noch klingen, der gerade laufende eingerechnet (3, 2, 1).
    /// 0 ohne Vorzaehler. Je Klick ein Schlag, die Liste ist nach Beginn sortiert.
    fn count_in_beat(&self) -> u32 {
        let Some(plan) = self.plan.as_ref().filter(|_| self.count_in_left > 0) else {
            return 0;
        };
        let clicks = &plan.count_in;
        let begun = clicks.partition_point(|c| c.start_sample < self.count_in_done);
        let left = (clicks.len() - begun) + usize::from(begun > 0);
        u32::try_from(left).unwrap_or(u32::MAX)
    }

    /// Wie viele der naechsten `n` Frames noch zum Vorzaehler gehoeren.
    pub(crate) fn count_in_frames_left(&self, n: usize) -> usize {
        usize::try_from(self.count_in_left).map_or(n, |left| left.min(n))
    }

    /// Ein Stueck von `len` Frames laeuft ab `pos`. Vor dem Vorschieben aufrufen: am Beginn
    /// eines Laufs ist die aktuelle Stelle sein Tick.
    fn note_moving(&mut self, len: usize) {
        if !self.moving {
            self.moving = true;
            self.run_from = self.position().tick;
        }
        self.moved += len as u64;
    }

    /// Position in Ticks des aktuellen Plans, ohne Plan `(0, 0)`.
    pub(crate) fn position(&self) -> SongPosition {
        self.plan
            .as_ref()
            .map_or(SongPosition::default(), |p| SongPosition {
                tick: p.tempo.sample_to_tick(self.pos),
                plan: p.id,
            })
    }

    /// Uebernimmt den neuesten Plan aus dem Ring, aeltere gehen ungespielt zurueck.
    ///
    /// Aendert sich die Tempo Tabelle, bleibt der Tick stehen und die Sample Position folgt, sonst
    /// bleibt die Sample Position. Liefert `true`, wenn damit Inhalt dazukommt, wo vorher keiner
    /// war (dann blendet die Engine die Stimmen des Testmusters aus).
    pub(crate) fn take_plans(&mut self, rx: &mut CommandReceiver, playing: bool) -> bool {
        let mut newest = None;
        while let Some(plan) = rx.take_plan() {
            if let Some(older) = newest.replace(plan) {
                rx.give_back_plan(older);
            }
        }
        let Some(new) = newest else {
            return false;
        };
        let had_content = self.has_content();
        let old_pos = self.pos;
        // Ein neuer Plan ohne Vorzaehler beendet ihn, sonst gilt der Rest weiter.
        self.count_in_left = self
            .count_in_left
            .min(new.count_in_frames.saturating_sub(self.count_in_done));
        if let Some(old) = &self.plan
            && old.tempo != new.tempo
        {
            self.clock.retune(&old.tempo, &new.tempo);
            self.pos = new.tempo.tick_to_sample(old.tempo.sample_to_tick(old_pos));
        }
        let gain = self.stream_gain(playing);
        // Klingende Noten des alten Plans enden, die Fader folgen ab dem naechsten Stueck den
        // Spuren des neuen (seine Startwerte ersetzen alle Live Werte, siehe `plan_mix`).
        self.notes.release_all(&mut self.mixer);
        let mut new = new;
        hand_over_streams(self.plan.as_deref_mut(), &mut new, playing);
        let old = self.plan.replace(new);
        // Andere Lanes im Feld: alle Effekt Werte neu senden.
        self.mixer.invalidate_lanes();
        self.begin_fade(gain, old, old_pos, rx);
        // Uebergebene Stroeme stehen, wo ihr Bereich vorher war.
        self.preseek_due = true;
        !had_content && self.has_content()
    }

    /// `Play`: blendet ab der stehenden Position ein, mit `count_in` erst nach dem Vorzaehler.
    pub(crate) fn play(&mut self, was_playing: bool, count_in: bool, rx: &mut CommandReceiver) {
        if !was_playing {
            // Ein neuer Lauf, auch wenn Stop und Play im selben Block kamen.
            self.moving = false;
            // Aus dem Stand: erst der Vorzaehler des Plans, falls er einen hat.
            let plan = self.plan.as_ref().filter(|_| count_in);
            self.count_in_left = plan.map_or(0, |p| p.count_in_frames);
            self.count_in_done = 0;
            self.begin_fade(0.0, None, self.pos, rx);
        }
    }

    /// `Stop`: blendet aus, die Position bleibt stehen.
    pub(crate) fn stop(&mut self, was_playing: bool, rx: &mut CommandReceiver) {
        self.count_in_left = 0;
        if was_playing {
            let gain = self.stream_gain(true);
            self.begin_fade(gain, None, self.pos, rx);
            self.notes.release_all(&mut self.mixer);
        }
    }

    /// `Seek`: springt mit der Tempo Tabelle des Plans an `tick`. Ohne Plan wirkungslos.
    pub(crate) fn seek(&mut self, tick: u64, playing: bool, rx: &mut CommandReceiver) {
        let Some(target) = self.plan.as_ref().map(|p| p.tempo.tick_to_sample(tick)) else {
            return;
        };
        // Ein Sprung bricht den Vorzaehler ab, die Wiedergabe laeuft ab dem Ziel.
        self.count_in_left = 0;
        let gain = self.stream_gain(playing);
        self.begin_fade(gain, None, self.pos, rx);
        self.notes.release_all(&mut self.mixer);
        self.pos = target;
        self.preseek_due = true;
    }

    pub(crate) fn set_loop(&mut self, on: bool) {
        self.loop_on = on;
        // Mit Schleife stehen die Stroeme auf dem Schleifenanfang bereit, sobald es soweit ist.
        self.preseek_due |= on;
    }

    /// Stellt die Stroeme aller gestreamten Bereiche auf die aktuelle Position (siehe
    /// [`StreamCell::preseek`]): ein Bereich unter der Position auf den Frame der Quelle dort,
    /// einer, der erst beginnt, auf seinen Anfang. Bereiche dahinter bleiben, wie sie sind.
    fn preseek_streams(&mut self) {
        self.preseek_due = false;
        let pos = self.pos;
        let Some(plan) = self.plan.as_deref_mut() else {
            return;
        };
        let Plan {
            regions, streams, ..
        } = plan;
        for region in regions.iter() {
            if !region.audio.is_streamed() {
                continue;
            }
            let end = region.start_sample.saturating_add(region.len_samples);
            if pos >= end {
                continue;
            }
            let src = region.source_offset_samples + pos.saturating_sub(region.start_sample);
            if let Some(cell) = stream_cell(streams, region) {
                cell.preseek(src, pos > region.start_sample);
            }
        }
    }

    /// Schreibt die Pegel der Plan Spuren seit dem letzten Aufruf in die Meter, fuer ein Stueck
    /// von `frames` Frames. Ohne Plan messen alle Plan Spuren Stille.
    pub(crate) fn commit_meters(&mut self, meters: &mut MeterWriter, frames: usize) {
        self.mixer.commit_meters(meters, frames);
    }

    /// `SetPlanTrack`: setzt einen Live Wert in die Spur des aktuellen Plans. Ohne Plan, fuer
    /// unbekannte Spuren und fuer Spuren ohne Fader (ab `PLAN_MIX_TRACKS`) wirkungslos.
    pub(crate) fn set_track(&mut self, track: usize, value: PlanTrackValue) {
        if track >= PLAN_MIX_TRACKS {
            return;
        }
        if let Some(t) = self.plan.as_mut().and_then(|p| p.tracks.get_mut(track)) {
            plan_mix::apply(t, value);
        }
    }

    /// Songende des aktuellen Plans, an dem die Wiedergabe an den Anfang springt: nur waehrend
    /// sie laeuft und solange keine Schleife gilt (eingeschaltet mit Bereich im Plan). Ein
    /// Songende unter [`PLAN_FADE_FRAMES`] wirkt nicht, sonst sprange der Strom, bevor er
    /// eingeblendet ist, und bliebe in winzigen Stuecken fast still.
    fn song_end(&self, playing: bool) -> Option<u64> {
        let plan = self.plan.as_deref()?;
        let looping = self.loop_on && plan.loop_range.is_some();
        plan.song_end
            .filter(|&end| playing && !looping && end >= u64::from(PLAN_FADE_FRAMES))
    }

    /// Springt mit Ueberblendung an `start` (Schleifenende und Songende), klingende Noten enden.
    fn wrap_to(&mut self, start: u64, playing: bool, rx: &mut CommandReceiver) {
        let gain = self.stream_gain(playing);
        self.begin_fade(gain, None, self.pos, rx);
        self.notes.release_all(&mut self.mixer);
        self.pos = start;
        self.preseek_due = true;
    }

    /// Rechnet den Latenzausgleich des aktuellen Plans, siehe `PlanMixer::update_latency`.
    /// Ohne Plan ist nichts verzoegert.
    pub(crate) fn update_latency(&mut self) -> (usize, bool) {
        match self.plan.as_deref() {
            Some(plan) => self.mixer.update_latency(plan),
            None => (0, false),
        }
    }

    /// Leitmelodien fuer die Summe der letzten `frames` Frames, um den laengsten Weg verzoegert.
    pub(crate) fn guides(&self, frames: usize) -> Option<GuideView<'_>> {
        let guides = guides_of(self.plan.as_deref(), self.rate, &self.clock, frames)?;
        Some(guides.late(self.mixer.longest()))
    }

    /// Schaltet wartende Latenzen um, siehe `PlanMixer::commit_switches`. Nicht waehrend einer
    /// Ueberblendung: deren alter Plan haengt an der Rechnung des Ausgleichs von davor.
    pub(crate) fn commit_switches(&mut self) -> bool {
        self.fade_left == 0 && self.mixer.commit_switches()
    }

    /// Insert Kette der Plan Spuren mit der Nummer `chain` (siehe `plan_mix`).
    pub(crate) fn chain(&self, chain: usize) -> Option<&crate::insert::InsertChain> {
        self.mixer.chain(chain)
    }

    /// Ob die Kette rechnet (siehe `PlanMixer::running`).
    pub(crate) fn chain_running(&self, chain: usize) -> bool {
        self.mixer.running(chain)
    }

    /// Alle Ketten, ohne sie zu wecken.
    pub(crate) fn chains_mut(&mut self) -> impl Iterator<Item = &mut crate::insert::InsertChain> {
        self.mixer.chains_mut()
    }

    /// Wie [`Playback::chain`], veraenderlich.
    pub(crate) fn chain_mut(&mut self, chain: usize) -> Option<&mut crate::insert::InsertChain> {
        self.mixer.chain_mut(chain)
    }

    /// Pegel des aktuellen Stroms im zuletzt gerenderten Frame.
    fn stream_gain(&self, playing: bool) -> f32 {
        if !playing || self.plan.is_none() {
            0.0
        } else if self.fade_left > 0 {
            (PLAN_FADE_FRAMES - self.fade_left) as f32 / PLAN_FADE_FRAMES as f32
        } else {
            1.0
        }
    }

    /// Startet eine Ueberblendung. Der bisherige Strom (`plan`, `pos`, Pegel `gain`) wird zum
    /// Schweif, der aktuelle blendet von 0 ein. Laeuft schon ein Schweif, bleibt der lautere.
    fn begin_fade(
        &mut self,
        gain: f32,
        plan: Option<Box<Plan>>,
        pos: u64,
        rx: &mut CommandReceiver,
    ) {
        // Jeder Sprung der Wiedergabe (Seek, Schleife, Songende, Plan Tausch, Play, Stop) macht
        // die Sperrzeit der Stufen ungueltig: am neuen Ort beginnt eine einzelne Stufe wieder
        // auf ihrem Sample.
        self.step_hold = 0;
        let left = self.fade_left.min(PLAN_FADE_FRAMES);
        let old = self.tail.take();
        let old_gain = old.as_ref().map_or(0.0, |t| {
            if left > 0 {
                t.gain * left as f32 / PLAN_FADE_FRAMES as f32
            } else {
                0.0
            }
        });
        self.tail = match old {
            // Der bisherige Strom ist lauter als der alte Schweif: er wird der neue Schweif.
            old if gain > 0.0 && gain >= old_gain => {
                if let Some(p) = old.and_then(|t| t.plan) {
                    rx.give_back_plan(p);
                }
                Some(Tail { plan, pos, gain })
            }
            // Der alte Schweif ist lauter und laeuft mit seinem Pegel neu aus.
            Some(mut t) if old_gain > 0.0 => {
                t.gain = old_gain;
                match (&t.plan, plan) {
                    // Der Schweif spielte den aktuellen Plan, und der wird gerade ersetzt.
                    (None, Some(p)) => t.plan = Some(p),
                    (_, Some(p)) => rx.give_back_plan(p),
                    (_, None) => {}
                }
                Some(t)
            }
            // Beide sind still.
            old => {
                for p in [plan, old.and_then(|t| t.plan)].into_iter().flatten() {
                    rx.give_back_plan(p);
                }
                None
            }
        };
        self.fade_left = PLAN_FADE_FRAMES;
    }

    /// Mischt den Plan fuer `l.len()` Frames in `l` und `r` (additiv) und schiebt die Position.
    /// `monitor` ist der Eingang des Monitorings fuer dieselben Frames (siehe `monitor`), dazu die Live Noten des Stuecks.
    /// Die Klicks des Metronoms gehen nicht dorthin, sondern in `cl` und `cr` (additiv): die
    /// Engine legt sie erst hinter dem Master Abgriff dazu, damit die Lautheit sie nicht misst.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        playing: bool,
        l: &mut [f32],
        r: &mut [f32],
        monitor: MonitorBlock<'_>,
        (cl, cr): (&mut [f32], &mut [f32]),
        master_chain: &mut InsertChain,
        rx: &mut CommandReceiver,
    ) {
        self.master_lane = None;
        if self.plan.is_none() {
            self.moving = false;
            return;
        }
        let n = l.len().min(r.len());
        let rate = self.rate;
        let fade = PLAN_FADE_FRAMES as f32;
        // Live Noten wirken am Anfang des Stuecks, auch bei stehendem Transport (ADR 0045).
        if let Some(plan) = self.plan.as_deref() {
            for e in monitor.live {
                self.notes.live(plan, &mut self.mixer, e);
            }
        }
        let mut off = 0;
        while off < n {
            let mut len = n - off;
            if self.preseek_due && self.fade_left == 0 {
                self.preseek_streams();
            }
            // Vorzaehler: nur seine Klicks, die Position steht, Bereiche und Noten schweigen.
            if self.count_in_left > 0 {
                len = len.min(usize::try_from(self.count_in_left).unwrap_or(usize::MAX));
                let (Some(sl), Some(sr), Some(kl), Some(kr)) = (
                    l.get_mut(off..off + len),
                    r.get_mut(off..off + len),
                    cl.get_mut(off..off + len),
                    cr.get_mut(off..off + len),
                ) else {
                    break; // kann nicht vorkommen, off + len ist hoechstens n
                };
                if let Some(plan) = self.plan.as_deref() {
                    mix_click_list(
                        &plan.count_in,
                        plan.sample_rate == self.rate,
                        self.count_in_done,
                        (kl, kr),
                        1.0,
                        0.0,
                    );
                    // Der Vorzaehler steht an der Startposition, dort gelten die Lanes.
                    self.mixer.begin_at(
                        plan,
                        (plan.sample_rate == self.rate).then_some((self.pos, 0)),
                        len,
                        Some(&mut *master_chain),
                    );
                    self.master_lane = self.mixer.master_gain_end();
                }
                // Der erste Ton nach dem Vorzaehler steht schon fest.
                self.clock
                    .play(None, Some((self.count_in_left, self.pos, u64::MAX)));
                let guides = guides_of(self.plan.as_deref(), rate, &self.clock, 0);
                self.mixer.finish(sl, sr, guides, monitor.heard);
                self.clock.advance(len);
                self.moving = false;
                self.count_in_done += len as u64;
                self.count_in_left -= len as u64;
                off += len;
                continue;
            }
            // Ohne Schleife springt eine Position am oder hinter dem Songende sofort an den
            // Anfang (Seek dorthin, kuerzerer Plan, Schleife ausgeschaltet).
            let song_end = self.song_end(playing);
            if song_end.is_some_and(|end| self.pos >= end) {
                self.wrap_to(0, playing, rx);
            }
            // Die Schleife greift nur beim Ueberqueren ihres Endes, nicht dahinter.
            let loop_range = self
                .plan
                .as_ref()
                .and_then(|p| p.loop_range)
                .filter(|&(start, end)| playing && self.loop_on && start < end && self.pos < end);
            let seam = loop_range.or(song_end.map(|end| (0, end)));
            if let Some((_, end)) = seam {
                len = len.min(usize::try_from(end - self.pos).unwrap_or(usize::MAX));
            }
            if self.fade_left > 0 {
                len = len.min(self.fade_left as usize);
            }
            len = len.min(NOTE_BLOCK);
            // Eine Stufe einer Lane (Mute, `Hold`) beginnt genau auf ihrem Sample: das Stueck
            // endet davor (ADR 0040). Stufen dichter als `LANE_MIN_STEP_FRAMES` fasst
            // `step_cut` zusammen.
            if playing
                && let Some(plan) = self.plan.as_deref()
                && plan.sample_rate == self.rate
                && let Some(step) =
                    self.mixer
                        .next_step(plan, self.pos, self.pos.saturating_add(len as u64))
                && let Some(cut) = step_cut(
                    self.pos,
                    self.pos.saturating_add(len as u64),
                    step,
                    &mut self.step_hold,
                )
            {
                len = len.min(
                    usize::try_from(cut.saturating_sub(self.pos))
                        .unwrap_or(usize::MAX)
                        .max(1),
                );
            }
            let (Some(sl), Some(sr)) = (l.get_mut(off..off + len), r.get_mut(off..off + len))
            else {
                break; // kann nicht vorkommen, off + len ist hoechstens n
            };
            let (Some(kl), Some(kr)) = (cl.get_mut(off..off + len), cr.get_mut(off..off + len))
            else {
                break; // wie oben, die Klick Puffer haben dieselbe Laenge
            };

            let start = self.pos;
            if let Some(plan) = self.plan.as_deref() {
                // Lanes ab der Position, bei stehendem Transport mit Laenge 0 (Wert an der Stelle).
                let frames = if playing { len as u64 } else { 0 };
                self.mixer.begin_at(
                    plan,
                    (plan.sample_rate == self.rate).then_some((start, frames)),
                    len,
                    Some(&mut *master_chain),
                );
                self.master_lane = self.mixer.master_gain_end();
            }
            if playing {
                self.note_moving(len);
            } else {
                self.moving = false;
            }
            if playing {
                let (g0, dg) = if self.fade_left > 0 {
                    (
                        (PLAN_FADE_FRAMES - self.fade_left + 1) as f32 / fade,
                        1.0 / fade,
                    )
                } else {
                    (1.0, 0.0)
                };
                if let Some(plan) = self.plan.as_deref_mut() {
                    let may_seek = self.fade_left == 0;
                    mix(
                        plan,
                        self.rate,
                        self.pos,
                        sl,
                        sr,
                        &mut self.mixer,
                        (g0, dg),
                        may_seek,
                    );
                    mix_clicks(plan, self.rate, self.pos, kl, kr, g0, dg);
                }
                self.pos = self.pos.saturating_add(len as u64);
            }
            if self.fade_left > 0 {
                if let Some(t) = &mut self.tail {
                    let g0 = t.gain * (self.fade_left - 1) as f32 / fade;
                    let dg = -t.gain / fade;
                    // Ein alter Plan zaehlt seine Spuren anders.
                    self.mixer.mix_old_plan(t.plan.is_some());
                    if let Some(plan) = t.plan.as_deref_mut().or(self.plan.as_deref_mut()) {
                        mix(
                            plan,
                            self.rate,
                            t.pos,
                            sl,
                            sr,
                            &mut self.mixer,
                            (g0, dg),
                            false,
                        );
                        mix_clicks(plan, self.rate, t.pos, kl, kr, g0, dg);
                    }
                    self.mixer.mix_old_plan(false);
                    t.pos = t.pos.saturating_add(len as u64);
                }
                self.fade_left -= len as u32;
                if self.fade_left == 0
                    && let Some(p) = self.tail.take().and_then(|t| t.plan)
                {
                    rx.give_back_plan(p);
                }
            }
            // Noten nach den Bereichen, ausserhalb der Ueberblendung: sie blenden ueber ihre
            // Huellkurven. Bei fremder Rate schweigen sie wie die Bereiche.
            if let Some(plan) = self.plan.as_deref() {
                let play = playing && plan.sample_rate == self.rate;
                self.notes.render(plan, play, start, &mut self.mixer, len);
            }
            // Der Eingang des Monitorings in die Busse der ueberwachten Spuren.
            if !mask_is_empty(&monitor.mask)
                && let (Some(ml), Some(mr)) =
                    (monitor.l.get(off..off + len), monitor.r.get(off..off + len))
            {
                self.mixer.add_input(monitor.mask, ml, mr);
            }
            // Alle Busse ueber ihre Fader in die Summe.
            let turn = seam.filter(|_| playing);
            let turn =
                turn.map(|(to, end)| (end.saturating_sub(start), to, end.saturating_sub(to)));
            self.clock.play(playing.then_some(start), turn);
            let guides = guides_of(self.plan.as_deref(), rate, &self.clock, 0);
            self.mixer.finish(sl, sr, guides, monitor.heard);
            self.clock.advance(len);
            off += len;

            if let Some((start, end)) = seam
                && self.pos >= end
            {
                self.wrap_to(start, playing, rx);
            }
        }
    }
}

/// Die Leitmelodien des Plans fuer ein Stueck, das vor `ago` Frames begann.
fn guides_of<'a>(
    plan: Option<&'a Plan>,
    rate: u32,
    clock: &'a SongClock,
    ago: usize,
) -> Option<GuideView<'a>> {
    let plan = plan.filter(|p| p.sample_rate == rate && !p.guides.is_empty())?;
    Some(GuideView::new(&plan.guides, clock, ago))
}

/// Die Eingaenge von aussen fuer ein Stueck: Maske der ueberwachten Spuren und die Frames des
/// Monitorings, dazu die Live Noten (ADR 0045), die in diesem Stueck beginnen.
#[derive(Clone, Copy)]
pub(crate) struct MonitorBlock<'a> {
    pub(crate) live: &'a [LiveNote],
    pub(crate) mask: MonitorMask,
    pub(crate) l: &'a [f32],
    pub(crate) r: &'a [f32],
    /// Latenz des Ausgangs in Frames: so viel spaeter hoert, wer hier hineinsingt.
    pub(crate) heard: usize,
}

/// Uebergibt die laufenden Stroeme von `old` an `new`: zu jeder Zelle von `new` die erste noch
/// freie Zelle von `old` mit demselben Schluessel (Datei und Offset). Getauscht werden nur die
/// Zeiger auf Strom und Puffer, nichts wird angelegt oder freigegeben. Die frischen Zellen
/// wandern mit dem alten Plan (dem Schweif) zurueck zur Steuerseite, ohne je gelesen zu haben.
///
/// Beide Listen sind nach Schluessel sortiert (`Plan::normalize`), die Zuordnung ist ein
/// Durchgang wie beim Mischen zweier sortierter Listen: ohne Grenze, ohne Speicher, linear in der
/// Zahl der Zellen. Doppelte Schluessel paaren sich der Reihe nach. Eine Zelle von `new` ohne
/// Gegenstueck (neuer Bereich, anderer Offset, oder kein alter Plan) wird auf ihren Offset
/// gestellt, damit sie bereit steht, wenn der Bereich beginnt.
fn hand_over_streams(old: Option<&mut Plan>, new: &mut Plan, playing: bool) {
    let mut olds = old
        .into_iter()
        .flat_map(|p| p.streams.iter_mut())
        .peekable();
    for n in &mut new.streams {
        while olds.next_if(|o| o.key() < n.key()).is_some() {}
        match olds.next_if(|o| o.key() == n.key()) {
            Some(o) => n.hand_over(o, playing),
            None => n.start(),
        }
    }
}

/// Faktor links und rechts einer Spur: Pan mit gleicher Leistung mal Pegel, wie beim Testmuster.
pub(crate) fn pan_gains(pan: f32, gain: f32) -> (f32, f32) {
    let angle = (pan + 1.0) * FRAC_PI_4;
    (angle.cos() * gain, angle.sin() * gain)
}

/// Mischt alle Bereiche von `plan`, die `[pos, pos + len)` ueberlappen. Der Pegel des Stroms ist
/// `g0 + dg * i` im Frame `i` (ohne Ueberblendung genau 1).
///
/// Bereiche auf Spuren bis `PLAN_MIX_TRACKS` gehen mit dem Pegel des Bereichs in den Bus ihrer Spur,
/// Fader, Mute und Solo wirken dort. Spuren dahinter mischen mit den festen Werten des Plans
/// direkt in `out_l` und `out_r`.
///
/// Die Bereiche sind nach Beginn sortiert, eine Binaersuche schneidet alle ab, die erst nach dem
/// Stueck beginnen. Die davor werden einzeln geprueft, fuer M2 reicht das (Hunderte Bereiche).
#[allow(clippy::too_many_arguments)]
fn mix(
    plan: &mut Plan,
    rate: u32,
    pos: u64,
    out_l: &mut [f32],
    out_r: &mut [f32],
    mixer: &mut PlanMixer,
    (g0, dg): (f32, f32),
    may_seek: bool,
) {
    if plan.sample_rate != rate {
        return;
    }
    // Die Stroeme veraenderlich, der Rest nur lesend.
    let Plan {
        tracks,
        regions,
        streams,
        ..
    } = plan;
    let len = out_l.len().min(out_r.len());
    let end = pos.saturating_add(len as u64);
    let solo = tracks.iter().any(|t| t.solo);
    let cut = regions.partition_point(|r| r.start_sample < end);
    for region in regions.get(..cut).unwrap_or_default() {
        let r_end = region.start_sample.saturating_add(region.len_samples);
        if r_end <= pos {
            continue;
        }
        let Some(track) = tracks.get(region.track) else {
            continue;
        };
        let from = region.start_sample.max(pos);
        let to = r_end.min(end);
        let src = region
            .source_offset_samples
            .saturating_add(from - region.start_sample);
        let audio_len = region.audio.len() as u64;
        if src >= audio_len {
            continue;
        }
        // Beides ist hoechstens `len`, passt also in usize.
        let mut count = (to - from).min(audio_len - src) as usize;
        let o = (from - pos) as usize;
        let (dl, dr, gl, gr) = if region.track < PLAN_MIX_TRACKS {
            if mixer.is_silent(region.track) {
                mixer.mark_content(region.track);
                continue;
            }
            let Some((bl, br)) = mixer.bus(region.track, len) else {
                continue;
            };
            (bl, br, region.gain, region.gain)
        } else {
            if !plan_mix::audible(track, solo) {
                continue;
            }
            let (pl, pr) = pan_gains(track.pan, track.gain);
            (&mut *out_l, &mut *out_r, region.gain * pl, region.gain * pr)
        };
        // Gestreamte Quellen holen ihre Frames hier, danach laeuft dieselbe Schleife wie aus dem
        // Speicher: Offset, Pegel und Blenden wirken gleich.
        let (al, ar) = if region.audio.is_streamed() {
            let Some(cell) = stream_cell(streams, region) else {
                continue;
            };
            let Some(got) = cell.fetch(src, count, may_seek) else {
                continue;
            };
            count = got;
            (cell.left(got), cell.right(got))
        } else {
            let s = src as usize;
            let (Some(al), Some(ar)) = (
                region.audio.left().get(s..s + count),
                region.audio.right().get(s..s + count),
            ) else {
                continue;
            };
            (al, ar)
        };
        let (Some(dl), Some(dr)) = (dl.get_mut(o..o + count), dr.get_mut(o..o + count)) else {
            continue;
        };
        for (i, (((dl, dr), &a), &b)) in dl
            .iter_mut()
            .zip(dr.iter_mut())
            .zip(al.iter())
            .zip(ar.iter())
            .enumerate()
        {
            let mut g = g0 + dg * (o + i) as f32;
            if !region.fade.is_none() {
                // Exakt pro Sample, unabhaengig von der Blockgrenze (reine Funktion der
                // Position im Bereich, kein Zustand).
                g *= region.fade.gain(from - region.start_sample + i as u64);
            }
            *dl += a * gl * g;
            *dr += b * gr * g;
        }
    }
}

/// Mischt die Klicks des Metronoms von `plan`, die `[pos, pos + out_l.len())` treffen, in `out_l`
/// und `out_r`, mit demselben Pegel der Ueberblendung wie `mix`. Fader, Mute, Solo, Inserts und
/// Master Kette sehen sie nicht, die Engine legt den Puffer hinter dem Master Abgriff auf den Ausgang.
fn mix_clicks(
    plan: &Plan,
    rate: u32,
    pos: u64,
    out_l: &mut [f32],
    out_r: &mut [f32],
    g0: f32,
    dg: f32,
) {
    mix_click_list(
        &plan.clicks,
        plan.sample_rate == rate,
        pos,
        (out_l, out_r),
        g0,
        dg,
    );
}

/// Mischt die Klicks aus `list` (nach Beginn sortiert), die `[pos, pos + len)` treffen, in
/// `out`. Nur wenn `same_rate` stimmt, sonst schweigen sie wie die Bereiche.
fn mix_click_list(
    list: &[AudioRegion],
    same_rate: bool,
    pos: u64,
    (out_l, out_r): (&mut [f32], &mut [f32]),
    g0: f32,
    dg: f32,
) {
    if !same_rate {
        return;
    }
    let len = out_l.len().min(out_r.len());
    let end = pos.saturating_add(len as u64);
    // Ein Klick ist hoechstens `MAX_CLICK_FRAMES` lang, so faellt alles weit davor weg.
    let first = list.partition_point(|r| r.start_sample < pos.saturating_sub(MAX_CLICK_FRAMES));
    let cut = list.partition_point(|r| r.start_sample < end);
    for click in list.get(first..cut).unwrap_or_default() {
        let c_end = click.start_sample.saturating_add(click.len_samples);
        if c_end <= pos {
            continue;
        }
        let from = click.start_sample.max(pos);
        let to = c_end.min(end);
        let src = click
            .source_offset_samples
            .saturating_add(from - click.start_sample);
        let audio_len = click.audio.len() as u64;
        if src >= audio_len {
            continue;
        }
        let count = (to - from).min(audio_len - src) as usize;
        let o = (from - pos) as usize;
        let s = src as usize;
        let (Some(al), Some(ar), Some(dl), Some(dr)) = (
            click.audio.left().get(s..s + count),
            click.audio.right().get(s..s + count),
            out_l.get_mut(o..o + count),
            out_r.get_mut(o..o + count),
        ) else {
            continue;
        };
        for (i, (((dl, dr), &a), &b)) in dl
            .iter_mut()
            .zip(dr.iter_mut())
            .zip(al.iter())
            .zip(ar.iter())
            .enumerate()
        {
            let g = click.gain * (g0 + dg * (o + i) as f32);
            *dl += a * g;
            *dr += b * g;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_step_is_cut_on_its_sample() {
        let mut hold = 0;
        assert_eq!(step_cut(100, 1_000, 340, &mut hold), Some(340));
        assert_eq!(hold, 340 + LANE_MIN_STEP_FRAMES);
        // Ein Stueck, das vor der Stufe endet, teilt nicht und merkt nichts.
        let mut hold = 0;
        assert_eq!(step_cut(100, 300, 340, &mut hold), None);
        assert_eq!(hold, 0);
    }

    #[test]
    fn steps_inside_the_hold_wait_for_its_end() {
        let min = LANE_MIN_STEP_FRAMES;
        let mut hold = 0;
        assert_eq!(step_cut(0, 10_000, 500, &mut hold), Some(500));
        // Die naechste Stufe kommt 8 Frames spaeter: das Stueck ab 500 teilt erst am Ende der
        // Sperrzeit, und die setzt sich von dort neu.
        assert_eq!(step_cut(500, 10_000, 508, &mut hold), Some(500 + min));
        assert_eq!(hold, 500 + 2 * min);
        assert_eq!(
            step_cut(500 + min, 10_000, 500 + min + 5, &mut hold),
            Some(500 + 2 * min)
        );
        // Eine Stufe hinter der Sperrzeit teilt auf ihrem Sample.
        assert_eq!(
            step_cut(500 + 2 * min, 10_000, 2_000, &mut hold),
            Some(2_000)
        );
        assert_eq!(hold, 2_000 + min);
    }

    #[test]
    fn a_hold_beyond_the_piece_changes_nothing() {
        let min = LANE_MIN_STEP_FRAMES;
        let mut hold = 500 + min;
        // Das Stueck endet vor dem Ende der Sperrzeit (Blockgrenze): keine Teilung, die
        // Sperrzeit bleibt.
        assert_eq!(step_cut(510, 520, 515, &mut hold), None);
        assert_eq!(hold, 500 + min);
    }

    #[test]
    fn every_jump_of_the_playback_clears_the_hold() {
        use crate::engine::command_queue;
        use crate::plan::TempoTable;
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut p = Playback::new(48_000.0);
        let mut plan = Plan::new(1, 48_000);
        plan.tempo = TempoTable::constant(1.0);
        p.plan = Some(Box::new(plan));
        let held = |p: &mut Playback| p.step_hold = 532;
        held(&mut p);
        p.seek(510, true, &mut rx);
        assert_eq!((p.pos, p.step_hold), (510, 0), "Seek");
        held(&mut p);
        p.wrap_to(0, true, &mut rx);
        assert_eq!(p.step_hold, 0, "Schleife und Songende");
        held(&mut p);
        p.play(false, true, &mut rx);
        assert_eq!(p.step_hold, 0, "Play aus dem Stand");
        held(&mut p);
        p.stop(true, &mut rx);
        assert_eq!(p.step_hold, 0, "Stop");
        held(&mut p);
        let mut next = Plan::new(2, 48_000);
        next.tempo = TempoTable::constant(1.0);
        tx.set_plan(Box::new(next)).unwrap();
        p.take_plans(&mut rx, true);
        assert_eq!(p.step_hold, 0, "Plan Tausch");
    }

    #[test]
    fn a_stale_hold_does_not_hold_anything_back() {
        let min = LANE_MIN_STEP_FRAMES;
        // Nach einem Seek zurueck liegt die Sperrzeit weit voraus, nach dem Ende davor hinter uns.
        let mut hold = 50_000;
        assert_eq!(step_cut(100, 1_000, 105, &mut hold), Some(105));
        let mut hold = 90;
        assert_eq!(step_cut(100, 1_000, 105, &mut hold), Some(105));
        assert_eq!(hold, 105 + min);
    }
}
