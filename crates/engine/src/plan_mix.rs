//! Live Werte der Plan Spuren (ADR 0019, Nachtrag "Live Mixer der Plan Spuren").
//!
//! Pegel, Pan, Mute und Solo einer Plan Spur kommen als Startwerte mit dem Plan. Der Befehl
//! `Command::SetPlanTrack` aendert sie live, ohne neuen Plan, mit den Rampen aus
//! `PARAM_RAMP_MS`.
//!
//! **Regel beim Tausch.** Live Werte schreibt die Engine in die Spuren des aktuellen Plans. Ein
//! neuer Plan bringt seine eigenen Startwerte mit und ersetzt sie, die Fader fahren per Rampe
//! dorthin. Das Modell bleibt so die einzige Wahrheit: die app baut jeden Plan aus dem aktuellen
//! Modell und traegt Live Werte auch in einen Plan ein, der noch auf die Engine wartet.
//!
//! **Mischung.** Jede Plan Spur bis [`PLAN_MIX_TRACKS`] hat einen Bus. Ihre Bereiche (mit Pegel
//! des Bereichs und Ueberblendung) und ihr Instrument mischen dort hinein, der Bus laeuft ueber den
//! Fader der Spur (Pegel, Pan mit gleicher Leistung, Mute, Solo) in die Summe vor dem Master. Nach
//! dem Fader misst das Meter der Spur. Spuren dahinter mischen wie vorher mit den festen Werten
//! ihres Plans direkt in die Summe, ohne Meter.
//!
//! **Inserts.** Es gibt [`PLAN_MIX_TRACKS`] Insert Ketten. Welche eine Spur nimmt, steht in
//! `PlanTrack::inserts`, die Nummer vergibt die app je Spur und nicht je Index: zieht ein neuer
//! Plan eine Spur an einen anderen Index, nimmt sie dieselbe Kette mit, Fahnen und Parameter
//! bleiben. Der Bus laeuft vor dem Fader durch die Kette (Pre Fader, wie beim Testmuster). Eine
//! Kette mit Effekt laeuft auch, wenn der Bus im Stueck kein Signal bekommt (mit Stille), so
//! klingen Hall und Delay nach dem Clip aus. Eine leere oder ganz umgangene Kette laeuft nicht,
//! der Bus bleibt bitgleich. Eine Fahne, die verklungen ist (der Bus ohne Signal und der Ausgang
//! der Kette laenger als ihre Haltezeit unter [`TAIL_FLOOR`], etwa -120 dB), schlaeft: die Kette
//! rechnet nicht mehr, bis ihr Bus wieder Signal bekommt oder ein Befehl sie trifft. So kosten
//! stumme Spuren und der Stop nach dem Ausklingen nichts. Die Haltezeit ist [`TAIL_BASE_MS`] plus
//! die Pausen der arbeitenden Plaetze (`InsertChain::silent_gap_ms`: 2 s je Delay, 200 ms je
//! Hall, 30 ms je Chorus oder Flanger), so geht auch das Echo zweier Delays in Reihe nach einer
//! langen Pause nicht verloren. Berechnet wird sie erst, wenn die Grundzeit um ist. Schlimmster
//! Fall: jede der 64 Ketten mit zehn Delays rechnet nach dem letzten hoerbaren Ausgang noch
//! 20,5 s Stille, mit einem Delay 2,5 s.
//!
//! Beim Einschlafen setzt die Kette ihre Effekte zurueck, sonst laege die Absenkung eines
//! Kompressors noch auf dem naechsten Clip, oder ein Delay mit Mischung 0 braechte beim Aufdrehen
//! seinen alten Puffer zurueck. Huellkurven und Filter sofort (billig), die grossen Puffer von
//! Delay, Hall, Chorus und Flanger spaeter: hoechstens [`BUFFER_RESETS_PER_CHUNK`] Ketten je
//! Stueck, damit 64 gleichzeitig einschlafende Ketten keine Spitze machen, und sofort, falls eine
//! Kette vorher aufwacht. Waehrend eine Fahne ohne Signal im Bus
//! laeuft, zaehlt die Spur als Inhalt, ein Mute in der Fahne faehrt also die Rampe. Instanzen kommen wie bei allen Ketten ueber `InsertTarget::Plan`
//! und den Instanzring.

use crate::engine::PARAM_RAMP_MS;
use crate::insert::InsertChain;
use crate::meter::{ChunkStats, MeterWriter};
use crate::notes::NOTE_BLOCK;
use crate::plan::{MAX_TRACK_GAIN, Plan, PlanTrack};
use crate::playback::pan_gains;
use rustdaw_dsp::smooth::{Ramp, ramp_len};

/// Grundzeit, die eine Fahne ohne Signal im Bus unter [`TAIL_FLOOR`] bleiben muss, bevor ihre
/// Kette schlaeft. Dazu kommen die Pausen der Plaetze (siehe Moduldoku).
pub const TAIL_BASE_MS: f32 = 500.0;

/// So viele Ketten loeschen je Stueck die Puffer ihrer Delays und Halls nach dem Einschlafen.
pub const BUFFER_RESETS_PER_CHUNK: usize = 2;

/// Ausgang einer Kette, ab dem eine Fahne als verklungen gilt, etwa -120 dBFS.
pub const TAIL_FLOOR: f32 = 1e-6;

/// Plan Spuren mit eigenem Fader und Meter. Spuren ab diesem Index spielen mit den festen
/// Werten ihres Plans, ohne Rampe und ohne Meter.
pub const PLAN_MIX_TRACKS: usize = 64;

/// Ein Live Wert fuer eine Plan Spur, siehe `Command::SetPlanTrack`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanTrackValue {
    /// Pegel linear, begrenzt auf `0..=MAX_TRACK_GAIN`. Nicht endlich wird ignoriert.
    Gain(f32),
    /// Pan von -1.0 links bis 1.0 rechts. Nicht endlich wird ignoriert.
    Pan(f32),
    /// Stumm.
    Mute(bool),
    /// Solo.
    Solo(bool),
}

/// Bus, Fader und Messwerte je Plan Spur, gehoert der Wiedergabe (Audio Thread).
///
/// Je Stueck (hoechstens `NOTE_BLOCK` Frames) setzt [`PlanMixer::begin`] die Ziele der Fader aus
/// den Spuren des aktuellen Plans, Bereiche und Instrumente mischen in den Bus ihrer Spur
/// ([`PlanMixer::bus`]), und [`PlanMixer::finish`] fuehrt jeden benutzten Bus ueber seinen Fader
/// in die Summe. Alles wird in [`PlanMixer::new`] angelegt, die anderen Methoden allokieren
/// nicht, sperren nicht und geben nichts frei.
pub(crate) struct PlanMixer {
    /// `PLAN_MIX_TRACKS` Busse zu je `NOTE_BLOCK` Frames hintereinander.
    bus_l: Box<[f32]>,
    bus_r: Box<[f32]>,
    /// Ob der Bus im laufenden Stueck Signal bekommen hat (und damit geleert ist).
    used: Box<[bool]>,
    /// Ob die Spur im laufenden Stueck Inhalt hatte, auch wenn er bei stehendem Fader auf 0 nicht
    /// gemischt wurde ([`PlanMixer::mark_content`]).
    content: Box<[bool]>,
    /// Faktor links und rechts je Spur aus Pegel, Pan, Mute und Solo, als Rampe zum Ziel.
    faders: Box<[(Ramp, Ramp)]>,
    /// Werte nach dem Fader fuer die Meter seit dem letzten [`PlanMixer::commit_meters`].
    stats: Box<[ChunkStats]>,
    /// Insert Ketten, Nummer aus `PlanTrack::inserts`.
    chains: Box<[InsertChain]>,
    /// Kette je Spur (Index im Plan) im laufenden Stueck, aus [`PlanMixer::begin`].
    route: Box<[Option<usize>]>,
    /// Frames, die die Fahne jeder Kette schon ohne Signal im Bus unter `TAIL_FLOOR` liegt.
    quiet: Box<[u32]>,
    /// Ob die Fahne der Kette verklungen ist und die Kette nicht rechnet.
    asleep: Box<[bool]>,
    /// Ob die Kette eingeschlafen ist und ihre grossen Puffer noch geloescht werden muessen.
    stale: Box<[bool]>,
    /// Frames je Millisekunde, fuer die Haltezeit.
    frames_per_ms: f32,
}

impl PlanMixer {
    /// Legt Busse, Fader und Messwerte an, ausserhalb des Audio Threads.
    pub(crate) fn new(sample_rate: f32) -> Self {
        let ramp = ramp_len(PARAM_RAMP_MS / 1000.0, sample_rate);
        Self {
            bus_l: vec![0.0; PLAN_MIX_TRACKS * NOTE_BLOCK].into_boxed_slice(),
            bus_r: vec![0.0; PLAN_MIX_TRACKS * NOTE_BLOCK].into_boxed_slice(),
            used: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            content: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            faders: vec![(Ramp::new(0.0, ramp), Ramp::new(0.0, ramp)); PLAN_MIX_TRACKS]
                .into_boxed_slice(),
            stats: vec![ChunkStats::default(); PLAN_MIX_TRACKS].into_boxed_slice(),
            chains: (0..PLAN_MIX_TRACKS)
                .map(|_| InsertChain::new(sample_rate))
                .collect(),
            route: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            quiet: vec![0; PLAN_MIX_TRACKS].into_boxed_slice(),
            asleep: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            stale: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            // Eine kaputte Rate (die Engine prueft sie schon) nimmt 48 kHz statt einer Haltezeit
            // von 0 oder unendlich.
            frames_per_ms: if sample_rate.is_finite() && sample_rate > 0.0 {
                sample_rate.min(1.0e6) / 1000.0
            } else {
                48.0
            },
        }
    }

    /// Insert Kette mit der Nummer `chain`, `None` ab `PLAN_MIX_TRACKS`.
    pub(crate) fn chain(&self, chain: usize) -> Option<&InsertChain> {
        self.chains.get(chain)
    }

    /// Wie [`PlanMixer::chain`], veraenderlich. Weckt die Kette: jeder Befehl (Art, Parameter,
    /// Bypass) kann ihren Ausgang aendern.
    pub(crate) fn chain_mut(&mut self, chain: usize) -> Option<&mut InsertChain> {
        self.wake(chain);
        self.chains.get_mut(chain)
    }

    fn wake(&mut self, chain: usize) {
        if let (Some(ch), Some(asleep), Some(quiet), Some(stale)) = (
            self.chains.get_mut(chain),
            self.asleep.get_mut(chain),
            self.quiet.get_mut(chain),
            self.stale.get_mut(chain),
        ) {
            wake(ch, asleep, quiet, stale);
        }
    }

    /// Ob die Kette rechnet: ein Effekt arbeitet und ihre Fahne schlaeft nicht.
    pub(crate) fn running(&self, chain: usize) -> bool {
        self.chains.get(chain).is_some_and(|c| !c.is_idle())
            && self.asleep.get(chain).is_some_and(|a| !a)
    }

    /// Beginnt ein Stueck: die Fader zielen auf die Werte der Spuren von `plan` (Startwerte des
    /// Plans mit allen Live Werten seither), Spuren, die der Plan nicht kennt, auf 0. Ein Fader,
    /// dessen Spur im letzten Stueck keinen Inhalt hatte, springt auf das Ziel, so beginnt ein
    /// Bereich oder eine Note sofort mit dem vollen Pegel. Lief Inhalt nur ungemischt (Fader auf
    /// 0, etwa stumm), faehrt die Rampe, das Einschalten knackt nicht. Danach gelten alle Busse
    /// als leer.
    pub(crate) fn begin(&mut self, plan: &Plan) {
        let solo = plan.tracks.iter().any(|t| t.solo);
        for (i, route) in self.route.iter_mut().enumerate() {
            *route = plan.tracks.get(i).and_then(|t| t.inserts);
        }
        for (i, ((fl, fr), &had_content)) in
            self.faders.iter_mut().zip(self.content.iter()).enumerate()
        {
            let (gl, gr) = match plan.tracks.get(i) {
                Some(t) if audible(t, solo) => pan_gains(t.pan, t.gain),
                _ => (0.0, 0.0),
            };
            fl.set_target(gl);
            fr.set_target(gr);
            if !had_content {
                fl.snap();
                fr.snap();
            }
        }
        self.used.fill(false);
        self.content.fill(false);
    }

    /// Merkt, dass die Spur im laufenden Stueck Inhalt hat, ohne in ihren Bus zu mischen (der
    /// Fader steht auf 0, siehe [`PlanMixer::is_silent`]).
    pub(crate) fn mark_content(&mut self, track: usize) {
        if let Some(c) = self.content.get_mut(track) {
            *c = true;
        }
    }

    /// Ob die Spur sicher still ist: ihr Fader steht ohne Rampe auf 0. Dann braucht niemand in
    /// ihren Bus zu mischen.
    pub(crate) fn is_silent(&self, track: usize) -> bool {
        self.faders.get(track).is_none_or(|(l, r)| {
            l.is_settled() && r.is_settled() && l.get() == 0.0 && r.get() == 0.0
        })
    }

    /// Bus der Spur fuer `n` Frames (hoechstens `NOTE_BLOCK`), beim ersten Zugriff im Stueck
    /// geleert. `None` fuer Spuren ab `PLAN_MIX_TRACKS`.
    pub(crate) fn bus(&mut self, track: usize, n: usize) -> Option<(&mut [f32], &mut [f32])> {
        let n = n.min(NOTE_BLOCK);
        let used = self.used.get_mut(track)?;
        let at = track.checked_mul(NOTE_BLOCK)?;
        let l = self.bus_l.get_mut(at..at + n)?;
        let r = self.bus_r.get_mut(at..at + n)?;
        if !*used {
            l.fill(0.0);
            r.fill(0.0);
            *used = true;
        }
        if let Some(c) = self.content.get_mut(track) {
            *c = true;
        }
        Some((l, r))
    }

    /// Fuehrt jeden benutzten Bus durch seine Insert Kette und ueber seinen Fader additiv in
    /// `out_l` und `out_r` und sammelt die Werte nach dem Fader fuer die Meter. Ein Bus ohne
    /// Signal laesst seinen Fader auf das Ziel springen, hoerbar ist das nicht. Hat seine Spur
    /// eine arbeitende Kette, laeuft der Bus trotzdem mit Stille durch, damit Fahnen ausklingen.
    pub(crate) fn finish(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = out_l.len().min(out_r.len()).min(NOTE_BLOCK);
        let Self {
            bus_l,
            bus_r,
            used,
            content,
            faders,
            stats,
            chains,
            route,
            quiet,
            asleep,
            stale,
            frames_per_ms,
        } = self;
        let frames_per_ms = *frames_per_ms;
        let base = hold_frames(TAIL_BASE_MS, frames_per_ms);
        for (i, ((((&used, content), (fl, fr)), stats), &route)) in used
            .iter()
            .zip(content.iter_mut())
            .zip(faders.iter_mut())
            .zip(stats.iter_mut())
            .zip(route.iter())
            .enumerate()
        {
            let mut chain = None;
            if let Some(c) = route
                && let (Some(ch), Some(quiet), Some(asleep), Some(stale)) = (
                    chains.get_mut(c),
                    quiet.get_mut(c),
                    asleep.get_mut(c),
                    stale.get_mut(c),
                )
            {
                if n > 0 {
                    ch.prime();
                }
                if used {
                    wake(ch, asleep, quiet, stale);
                }
                if !ch.is_idle() && !*asleep {
                    chain = Some((ch, quiet, asleep, stale));
                }
            }
            if !used && chain.is_none() {
                fl.snap();
                fr.snap();
                continue;
            }
            let at = i * NOTE_BLOCK;
            let (Some(bl), Some(br)) = (bus_l.get_mut(at..at + n), bus_r.get_mut(at..at + n))
            else {
                continue; // kann nicht vorkommen, die Busse fassen `NOTE_BLOCK` Frames
            };
            if !used {
                bl.fill(0.0);
                br.fill(0.0);
            }
            // Pre Fader: die Kette sieht den Bus vor Pegel, Pan, Mute und Solo.
            if let Some((chain, quiet, asleep, stale)) = chain {
                chain.process(bl, br);
                if !used {
                    // Reine Fahne: die Spur hat Inhalt (ein Mute faehrt die Rampe), und ist sie
                    // lange genug verklungen, schlaeft die Kette.
                    *content = true;
                    let loud = bl.iter().chain(br.iter()).any(|s| s.abs() > TAIL_FLOOR);
                    if loud {
                        *quiet = 0;
                    } else {
                        *quiet = quiet.saturating_add(n as u32);
                        // Die Haltezeit der Kette erst nach der Grundzeit ausrechnen.
                        if *quiet >= base
                            && *quiet
                                >= hold_frames(TAIL_BASE_MS + chain.silent_gap_ms(), frames_per_ms)
                        {
                            *asleep = true;
                            chain.reset_light();
                            *stale = true;
                        }
                    }
                }
            }
            for (((dl, dr), &l), &r) in out_l
                .iter_mut()
                .zip(out_r.iter_mut())
                .zip(bl.iter())
                .zip(br.iter())
            {
                let (l, r) = (l * fl.tick(), r * fr.tick());
                *dl += l;
                *dr += r;
                stats.add(l, r);
            }
        }
        // Puffer eingeschlafener Ketten nach und nach loeschen, nie alle in einem Stueck.
        let mut budget = BUFFER_RESETS_PER_CHUNK;
        for ((ch, stale), &asleep) in chains.iter_mut().zip(stale.iter_mut()).zip(asleep.iter()) {
            if budget == 0 {
                break;
            }
            if *stale && asleep {
                ch.reset_buffers();
                *stale = false;
                budget -= 1;
            }
        }
    }

    /// Schreibt die seit dem letzten Aufruf gesammelten Werte in die Meter der Plan Spuren, als
    /// ein Stueck von `frames` Frames. Spuren ohne Signal messen Stille.
    pub(crate) fn commit_meters(&mut self, meters: &mut MeterWriter, frames: usize) {
        for (i, stats) in self.stats.iter_mut().enumerate() {
            meters.commit_plan(i, stats, frames);
            *stats = ChunkStats::default();
        }
    }
}

/// Weckt eine Kette. Stehen ihre grossen Puffer noch zum Loeschen an, geschieht das jetzt, damit
/// keine alte Fahne wieder auftaucht.
fn wake(chain: &mut InsertChain, asleep: &mut bool, quiet: &mut u32, stale: &mut bool) {
    if *stale {
        chain.reset_buffers();
        *stale = false;
    }
    *asleep = false;
    *quiet = 0;
}

/// Eine Zeit in ms als Frames, gesaettigt.
fn hold_frames(ms: f32, frames_per_ms: f32) -> u32 {
    // `as` saettigt, beide Werte sind endlich und nicht negativ.
    (ms * frames_per_ms).ceil() as u32
}

/// Ob eine Spur zu hoeren ist: nicht stumm und, wenn irgendeine Spur Solo hat, selbst Solo.
pub(crate) fn audible(track: &PlanTrack, any_solo: bool) -> bool {
    !track.mute && (!any_solo || track.solo)
}

/// Setzt einen Live Wert in `track`, begrenzt wie `Plan::normalize`. Nicht endliche Werte
/// aendern nichts.
pub(crate) fn apply(track: &mut PlanTrack, value: PlanTrackValue) {
    match value {
        PlanTrackValue::Gain(g) if g.is_finite() => track.gain = g.clamp(0.0, MAX_TRACK_GAIN),
        PlanTrackValue::Pan(p) if p.is_finite() => track.pan = p.clamp(-1.0, 1.0),
        PlanTrackValue::Gain(_) | PlanTrackValue::Pan(_) => {}
        PlanTrackValue::Mute(m) => track.mute = m,
        PlanTrackValue::Solo(s) => track.solo = s,
    }
}
