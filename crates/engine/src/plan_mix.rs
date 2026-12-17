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
//!
//! **Ausgang.** Hat eine Spur einen Ausgang (`PlanTrack::output`, ein Bus), geht ihr Signal nach
//! dem Fader nicht in die Summe, sondern in den Bus des Ziels. Die Busse laufen in
//! `Plan::mix_order`, jede Spur vor ihrem Ziel, so summiert ein Bus alle Eingaenge (und seinen
//! eigenen Inhalt), bevor er selbst durch seine Insert Kette und ueber seinen Fader geht, ohne einen Block Verzoegerung. Die
//! Reihenfolge rechnet `Plan::normalize` auf der Sendeseite, [`PlanMixer::begin`] kopiert sie
//! nur in feste Puffer. Solo folgt dem Weg: eine Spur ist auch hoerbar, wenn ein Solo auf einer
//! Spur liegt, die in sie ausgibt (der Bus einer Solo Spur), oder auf einem Bus, in den sie
//! ausgibt (die Quellen eines Solo Busses). Mute eines Busses macht alle seine Eingaenge stumm.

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
    /// Reihenfolge der Busse im laufenden Stueck, aus `Plan::mix_order`, danach die uebrigen
    /// Busse nach Index. Immer eine Anordnung von `0..PLAN_MIX_TRACKS`.
    order: Box<[usize]>,
    /// Ausgang je Spur im laufenden Stueck, `None` in die Summe.
    output: Box<[Option<usize>]>,
    /// Ob die Spur selbst Solo hat oder eine Solo Spur in sie ausgibt (Puffer fuer
    /// [`PlanMixer::begin`]).
    soloed: Box<[bool]>,
    /// Ob die Spur selbst Solo hat oder in einen Solo Bus ausgibt (Puffer fuer
    /// [`PlanMixer::begin`]).
    feeds_solo: Box<[bool]>,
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
            order: (0..PLAN_MIX_TRACKS).collect(),
            output: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            soloed: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            feeds_solo: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
        }
    }

    /// Uebernimmt Reihenfolge und Ausgaenge aus `plan` und markiert, welche Spuren ueber ihren
    /// Weg an einem Solo haengen. Ein Plan, dessen `mix_order` nicht zu seinen Spuren passt
    /// (nicht normalisiert), laeuft nach Index und ohne Ausgaenge.
    fn wire(&mut self, plan: &Plan) {
        let mixed = plan.tracks.len().min(PLAN_MIX_TRACKS);
        let valid = plan.mix_order.len() == mixed;
        for (i, out) in self.output.iter_mut().enumerate() {
            *out = plan
                .tracks
                .get(i)
                .and_then(|t| t.output)
                .filter(|&b| valid && b < PLAN_MIX_TRACKS);
        }
        let mut n = 0;
        if valid {
            for (slot, &i) in self.order.iter_mut().zip(&plan.mix_order) {
                *slot = i;
                n += 1;
            }
        } else {
            for (slot, i) in self.order.iter_mut().zip(0..mixed) {
                *slot = i;
                n += 1;
            }
        }
        for (slot, i) in self.order.iter_mut().skip(n).zip(mixed..PLAN_MIX_TRACKS) {
            *slot = i;
        }
        // Solo entlang des Weges. Vorwaerts (jede Spur vor ihrem Ziel): der Bus einer Solo Spur
        // haengt am Solo. Rueckwaerts (jeder Bus vor seinen Quellen): die Quellen eines Solo
        // Busses haengen am Solo. Zwei Puffer, damit ein Bus mit einer Solo Quelle nicht auch
        // seine anderen Quellen hoerbar macht.
        for (i, (up, down)) in self
            .soloed
            .iter_mut()
            .zip(self.feeds_solo.iter_mut())
            .enumerate()
        {
            let solo = plan.tracks.get(i).is_some_and(|t| t.solo);
            *up = solo;
            *down = solo;
        }
        for k in 0..PLAN_MIX_TRACKS {
            let Some(&i) = self.order.get(k) else { break };
            if let (Some(true), Some(Some(b))) =
                (self.soloed.get(i).copied(), self.output.get(i).copied())
                && let Some(up) = self.soloed.get_mut(b)
            {
                *up = true;
            }
        }
        for k in (0..PLAN_MIX_TRACKS).rev() {
            let Some(&i) = self.order.get(k) else {
                continue;
            };
            let Some(Some(b)) = self.output.get(i).copied() else {
                continue;
            };
            if self.feeds_solo.get(b).copied() == Some(true)
                && let Some(down) = self.feeds_solo.get_mut(i)
            {
                *down = true;
            }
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
        self.wire(plan);
        for (i, ((fl, fr), &had_content)) in
            self.faders.iter_mut().zip(self.content.iter()).enumerate()
        {
            let on_solo_path = self.soloed.get(i).copied() == Some(true)
                || self.feeds_solo.get(i).copied() == Some(true);
            let (gl, gr) = match plan.tracks.get(i) {
                Some(t) if !t.mute && (!solo || on_solo_path) => pan_gains(t.pan, t.gain),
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

    /// Mischt den Eingang des Monitorings in den Bus jeder Spur, deren Bit in `mask` steht
    /// (ADR 0027). Der Bus laeuft danach wie jeder andere durch Kette, Fader, Mute und Solo.
    pub(crate) fn add_input(&mut self, mask: u64, in_l: &[f32], in_r: &[f32]) {
        let n = in_l.len().min(in_r.len());
        for track in (0..PLAN_MIX_TRACKS).filter(|t| mask & (1u64 << t) != 0) {
            if let Some((bl, br)) = self.bus(track, n) {
                for (d, s) in bl.iter_mut().zip(in_l) {
                    *d += s;
                }
                for (d, s) in br.iter_mut().zip(in_r) {
                    *d += s;
                }
            }
        }
    }

    /// Fuehrt jeden benutzten Bus durch seine Insert Kette und ueber seinen Fader, in der
    /// Reihenfolge aus [`PlanMixer::begin`], und sammelt die Werte nach dem Fader fuer die Meter.
    /// Ohne Ausgang geht das Signal additiv in `out_l` und `out_r`, sonst in den Bus des Ziels,
    /// der danach an der Reihe ist. Ein Bus ohne Signal laesst seinen Fader auf das Ziel
    /// springen, hoerbar ist das nicht. Hat seine Spur eine arbeitende Kette, laeuft der Bus
    /// trotzdem mit Stille durch, damit Fahnen ausklingen.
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
            order,
            output,
            soloed: _,
            feeds_solo: _,
        } = self;
        let frames_per_ms = *frames_per_ms;
        let base = hold_frames(TAIL_BASE_MS, frames_per_ms);
        for &i in order.iter() {
            let (Some(&is_used), Some(&chain_no), Some(&target), Some((fl, fr)), Some(stats)) = (
                used.get(i),
                route.get(i),
                output.get(i),
                faders.get_mut(i),
                stats.get_mut(i),
            ) else {
                continue; // kann nicht vorkommen, `order` haelt nur Indizes unter PLAN_MIX_TRACKS
            };
            let mut chain = None;
            if let Some(c) = chain_no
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
                if is_used {
                    wake(ch, asleep, quiet, stale);
                }
                if !ch.is_idle() && !*asleep {
                    chain = Some((ch, quiet, asleep, stale));
                }
            }
            if !is_used && chain.is_none() {
                fl.snap();
                fr.snap();
                continue;
            }
            let at = i * NOTE_BLOCK;
            if !is_used {
                // Reine Fahne: der Bus bekam im Stueck nichts, die Kette laeuft mit Stille, und
                // die Spur hat Inhalt (ein Mute faehrt die Rampe).
                if let Some(l) = bus_l.get_mut(at..at + n) {
                    l.fill(0.0);
                }
                if let Some(r) = bus_r.get_mut(at..at + n) {
                    r.fill(0.0);
                }
                if let Some(c) = content.get_mut(i) {
                    *c = true;
                }
            }
            if let Some(b) = target {
                // Das Ziel beim ersten Zugriff im Stueck leeren, wie `bus`.
                if let Some(u) = used.get_mut(b)
                    && !*u
                {
                    *u = true;
                    let at = b * NOTE_BLOCK;
                    if let Some(l) = bus_l.get_mut(at..at + NOTE_BLOCK) {
                        l.fill(0.0);
                    }
                    if let Some(r) = bus_r.get_mut(at..at + NOTE_BLOCK) {
                        r.fill(0.0);
                    }
                }
                if let Some(c) = content.get_mut(b) {
                    *c = true;
                }
            }
            let (bl, br, dst) = match target {
                None => {
                    let (Some(bl), Some(br)) =
                        (bus_l.get_mut(at..at + n), bus_r.get_mut(at..at + n))
                    else {
                        continue; // kann nicht vorkommen, die Busse fassen `NOTE_BLOCK` Frames
                    };
                    (bl, br, None)
                }
                Some(b) => {
                    let (Some((sl, dl)), Some((sr, dr))) =
                        (split_pair(bus_l, i, b, n), split_pair(bus_r, i, b, n))
                    else {
                        continue; // kann nicht vorkommen, `normalize` verwirft `b == i`
                    };
                    (sl, sr, Some((dl, dr)))
                }
            };
            // Pre Fader: die Kette sieht den Bus mit allen Eingaengen vor Pegel, Pan, Mute und
            // Solo.
            if let Some((chain, quiet, asleep, stale)) = chain {
                chain.process(bl, br);
                if !is_used {
                    // Ist die Fahne lange genug verklungen, schlaeft die Kette.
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
            match dst {
                None => fade_into(bl, br, out_l, out_r, fl, fr, stats),
                Some((dl, dr)) => fade_into(bl, br, dl, dr, fl, fr, stats),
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

/// Fuehrt `src` ueber die Fader additiv in `dst` und sammelt die Werte nach dem Fader.
fn fade_into(
    src_l: &[f32],
    src_r: &[f32],
    dst_l: &mut [f32],
    dst_r: &mut [f32],
    fl: &mut Ramp,
    fr: &mut Ramp,
    stats: &mut ChunkStats,
) {
    for (((dl, dr), &l), &r) in dst_l
        .iter_mut()
        .zip(dst_r.iter_mut())
        .zip(src_l.iter())
        .zip(src_r.iter())
    {
        let (l, r) = (l * fl.tick(), r * fr.tick());
        *dl += l;
        *dr += r;
        stats.add(l, r);
    }
}

/// Bus `src` und Bus `dst` getrennt veraenderlich aus einem Puffer mit `NOTE_BLOCK` Frames je Bus,
/// je `n` Frames. `None`, wenn beide gleich sind oder ausserhalb liegen.
fn split_pair(
    buf: &mut [f32],
    src: usize,
    dst: usize,
    n: usize,
) -> Option<(&mut [f32], &mut [f32])> {
    let (s, d) = (src.checked_mul(NOTE_BLOCK)?, dst.checked_mul(NOTE_BLOCK)?);
    if src < dst {
        let (lo, hi) = buf.split_at_mut_checked(d)?;
        Some((lo.get_mut(s..s + n)?, hi.get_mut(..n)?))
    } else if dst < src {
        let (lo, hi) = buf.split_at_mut_checked(s)?;
        Some((hi.get_mut(..n)?, lo.get_mut(d..d + n)?))
    } else {
        None
    }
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
