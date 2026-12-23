//! Abspielkopf der Song Seite zwischen den Ereignissen der Engine, ohne gpui.
//!
//! Die Engine meldet die Songposition als `Event::Position { tick, plan }`, etwa 60 mal pro
//! Sekunde (ADR 0019). Die [`PlayheadClock`] rechnet zwischen zwei Meldungen linear mit Tempo
//! und [`PPQ`] weiter und führt sich bei der nächsten sanft nach, statt zu springen (siehe
//! ADR 0011, Nachtrag flüssiger Abspielkopf).
//!
//! Solange keine Position angekommen ist (die echte Engine meldet bis zur Integration in
//! ADR 0019 Schritt 5 nur Steps), gilt der Übergang: Die Engine meldet nur alle Sechzehntel
//! (`Event::Playhead { step }`), und [`SongPosition`] setzt die Step Meldung (0 bis 15, ein Takt
//! in Endlosschleife) in die Position im Song um, damit der Kopf über den ersten Takt hinaus zu
//! den Clips läuft (ADR 0011, Nachtrag Songposition). Mit der ersten Position entfällt das.

use std::time::Instant;

use rustdaw_model::{DEFAULT_BPM, MAX_BPM, MIN_BPM, PPQ, Project, Tick};
use rustdaw_protocol::Event;

use crate::chrome::time_display::TICKS_PER_STEP;

/// Ein Positions Ereignis setzt die Uhr hart statt sanft, wenn die Abweichung so viele Ticks
/// erreicht (ein Sechzehntel). Jeder Rücksprung ist ebenfalls hart (Songschleife, Seek, Stop),
/// ein Wrap der Engine von Step 15 auf 0 zählt dank [`SongPosition`] nicht dazu.
pub const HARD_JUMP_TICKS: f64 = TICKS_PER_STEP as f64;

/// So weit läuft der Kopf höchstens über das letzte bestätigte Ereignis hinaus: bis kurz vor
/// das nächste Sechzehntel. Bleibt ein Ereignis aus (oder kommt es spät), wartet der Kopf dort,
/// statt über die Schleife hinauszulaufen oder in den nächsten Step der Zeitanzeige zu fallen.
const MAX_AHEAD_TICKS: f64 = HARD_JUMP_TICKS - 1.0;

/// Dauer, in der die Uhr eine kleine Abweichung zur Linie des Ereignisses abbaut, mindestens.
const SMOOTH_MIN_S: f64 = 0.05;

/// Schritte einer Runde des Testmusters der Engine, danach beginnt sie wieder bei Step 0.
const STEPS_PER_LAP: u16 = 16;

/// Länge einer Runde des Testmusters in Ticks (ein Takt in 4/4).
const LAP_TICKS: i64 = STEPS_PER_LAP as i64 * TICKS_PER_STEP as i64;

/// Länge des Songs: das Ende des letzten Clips über alle Spuren, aufgerundet auf einen ganzen
/// Takt der Tempo Karte. Ohne Clips ist es ein Takt.
pub fn song_length(project: &Project) -> Tick {
    let map = &project.tempo_map;
    let end = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| c.end())
        .max()
        .unwrap_or(Tick::ZERO);
    let pos = map.tick_to_barbeat(end);
    let on_bar_start = pos.beat == 1 && pos.tick == 0;
    // Liegt das Ende genau auf einem Taktanfang, bleibt es dort, sonst zählt der nächste Takt.
    let bar = if on_bar_start {
        pos.bar
    } else {
        pos.bar.saturating_add(1)
    };
    // Mindestens ein Takt, auch für ein leeres Projekt (Ende 0).
    map.bar_start_tick(bar).max(map.bar_start_tick(2))
}

/// Rechnet die Step Meldung der Engine in die Position im Song um.
///
/// Die Engine spielt nur ein Muster von 16 Steps (ein Takt in 4/4) in einer Endlosschleife und
/// meldet deshalb Step 0 bis 15. Ein Wrap auf einen kleineren Step, während die Wiedergabe
/// läuft, ist ein Takt weiter im Song. Die Position wächst so über die Runden und beginnt bei
/// der Songlänge wieder bei 0. Das ist ein Übergang, bis die Engine die Songposition selbst
/// meldet (siehe ADR 0011, Nachtrag Songposition).
#[derive(Clone, Copy, Debug)]
pub struct SongPosition {
    /// Verschiebung der Zuordnung in Ticks, 0 nach Stop, nach einem Seek ungleich 0.
    origin: i64,
    /// Zahl der Wraps seit dem Start der Wiedergabe.
    wraps: i64,
    /// Letzter Step der laufenden Wiedergabe, `None` vor dem ersten Ereignis.
    last: Option<u16>,
    /// Songlänge in Ticks, immer größer 0.
    len: u64,
    /// Schleifenbereich `[start, end)` in Ticks mit `start < end`, sonst `None`.
    loop_range: Option<(u64, u64)>,
    /// Zuletzt gemeldete Position der laufenden Wiedergabe, erkennt das Überschreiten des
    /// Schleifenendes. Nach Seek und Stop `None`, damit ein Sprung über das Ende kein Wrap ist.
    prev: Option<u64>,
}

impl Default for SongPosition {
    fn default() -> Self {
        Self::new()
    }
}

impl SongPosition {
    /// Neue Position am Anfang, Songlänge ein Takt in 4/4.
    pub fn new() -> Self {
        Self {
            origin: 0,
            wraps: 0,
            last: None,
            len: LAP_TICKS as u64,
            loop_range: None,
            prev: None,
        }
    }

    /// Setzt die Songlänge, 0 wird ignoriert. Die gezählten Wraps bleiben, die Position fällt
    /// beim nächsten Step in die neue Länge.
    pub fn set_len(&mut self, len: Tick) {
        if len.0 > 0 {
            self.len = len.0;
        }
    }

    /// Setzt den Schleifenbereich `[start, end)` oder hebt ihn auf (`None`). Ein leerer oder
    /// umgekehrter Bereich zählt als `None`.
    pub fn set_loop(&mut self, range: Option<(Tick, Tick)>) {
        self.loop_range = range.and_then(|(s, e)| (s < e).then_some((s.0, e.0)));
    }

    /// Der gültige Schleifenbereich.
    pub fn loop_range(&self) -> Option<(Tick, Tick)> {
        self.loop_range.map(|(s, e)| (Tick(s), Tick(e)))
    }

    /// Länge, nach der die Position wieder bei 0 beginnt. Mit Schleife mindestens ein Takt über
    /// dem Ende, damit eine Schleife bis zum Songende oder darüber hinaus ihr Ende erreicht,
    /// statt vorher auf 0 zu fallen.
    fn modulus(&self) -> i64 {
        let m = match self.loop_range {
            Some((_, end)) => self.len.max(end.saturating_add(LAP_TICKS as u64)),
            None => self.len,
        };
        i64::try_from(m).unwrap_or(i64::MAX)
    }

    /// Aktuelle Songlänge.
    pub fn len(&self) -> Tick {
        Tick(self.len)
    }

    /// Nimmt einen Step der Engine entgegen und gibt die Position im Song zurück. Wraps zählen
    /// nur, solange `playing` gilt, ein Step im Stillstand ändert den Zähler nicht.
    pub fn on_step(&mut self, step: u16, playing: bool) -> Tick {
        if playing {
            if self.last.is_some_and(|last| step < last) {
                self.wraps = self.wraps.saturating_add(1);
            }
            self.last = Some(step);
        }
        let abs = self
            .origin
            .saturating_add(self.wraps.saturating_mul(LAP_TICKS))
            .saturating_add(i64::from(step) * TICKS_PER_STEP as i64);
        // Der Teiler ist größer 0, `rem_euclid` kann nicht durch 0 teilen.
        let pos = abs.rem_euclid(self.modulus()) as u64;
        if !playing {
            return Tick(pos);
        }
        let pos = self.wrap_in_loop(pos);
        self.prev = Some(pos);
        Tick(pos)
    }

    /// Springt hart auf den Beginn der Schleife, wenn die Position das Ende von innen
    /// erreicht oder überschreitet. Der Überhang hinter dem Ende bleibt erhalten, und die
    /// Zuordnung wird verschoben, damit die nächsten Steps von dort aus weiterlaufen.
    fn wrap_in_loop(&mut self, pos: u64) -> u64 {
        let Some((start, end)) = self.loop_range else {
            return pos;
        };
        if pos < end || !self.prev.is_some_and(|p| p < end) {
            return pos;
        }
        let target = start + (pos - end) % (end - start);
        // Beide Werte liegen unter dem Teiler (höchstens `i64::MAX`), der Unterschied passt.
        self.origin = self.origin.saturating_add(target as i64 - pos as i64);
        target
    }

    /// Zurück an den Songanfang (Stop). Die Länge bleibt.
    pub fn reset(&mut self) {
        self.origin = 0;
        self.wraps = 0;
        self.last = None;
        self.prev = None;
    }

    /// Verschiebt die Zuordnung so, dass die aktuelle Position des Musters auf `tick` fällt
    /// (auf das Sechzehntel abgerundet, Seek). Die Engine kann nicht springen, ihre
    /// Step Meldungen laufen weiter und führen von dort aus fort. Im Stillstand legt das den
    /// Start des nächsten Play fest.
    pub fn rebase(&mut self, tick: Tick) {
        let step = TICKS_PER_STEP as i64;
        let target = i64::try_from(tick.0 / TICKS_PER_STEP)
            .unwrap_or(i64::MAX / step)
            .saturating_mul(step);
        self.prev = None;
        let now_step = i64::from(self.last.unwrap_or(0));
        self.origin = target
            .saturating_sub(self.wraps.saturating_mul(LAP_TICKS))
            .saturating_sub(now_step * step);
    }
}

/// Abspielkopf zwischen den Engine Ereignissen.
///
/// Die Uhr hält das letzte bestätigte Ereignis (Tick und Zeitpunkt), das Tempo und ob die
/// Wiedergabe läuft. [`PlayheadClock::now_tick`] rechnet daraus linear weiter. Kommt das
/// nächste Ereignis, baut die Uhr eine kleine Abweichung innerhalb von mindestens 50 ms ab,
/// statt zu springen. Bei einer Abweichung ab einem Sechzehntel oder einem Rücksprung (Ende der
/// Songschleife, Seek, Stop) springt sie hart. Solange die Wiedergabe läuft, geht der Kopf nie
/// rückwärts, außer bei diesem harten Sprung.
///
/// Die Zeit kommt immer als Parameter, die Uhr liest selbst nie die Systemzeit.
#[derive(Clone, Copy, Debug)]
pub struct PlayheadClock {
    playing: bool,
    /// Tempo in bpm, immer endlich und in 20 bis 400.
    bpm: f64,
    /// Tick der Linie zum Zeitpunkt `at`.
    anchor: f64,
    at: Instant,
    /// Abstand des Kopfes zur Linie zum Zeitpunkt `at`, klingt linear in `smooth_s` auf 0 ab.
    offset: f64,
    smooth_s: f64,
    /// Höchster Tick, den der Kopf ohne neues Ereignis erreicht.
    ceiling: f64,
    /// Letzter bestätigter Tick, gegen den ein Rücksprung erkannt wird.
    confirmed: f64,
    /// Rechnet die Steps der Engine in die Position im Song um, solange `exact` nicht gilt.
    /// Hält auch den Schleifenbereich für beide Wege.
    song: SongPosition,
    /// Die Engine hat mindestens einmal [`Event::Position`] gemeldet. Dann gilt nur noch diese,
    /// Steps bewegen den Kopf nicht mehr und Stop lässt ihn stehen (ADR 0019).
    exact: bool,
    /// Die Wiedergabe läuft, die Position steht aber noch (Vorzähler).
    held: bool,
}

impl PlayheadClock {
    /// Gestoppte Uhr am Songanfang mit [`DEFAULT_BPM`], `now` ist der Zeitpunkt der Erzeugung.
    pub fn new(now: Instant) -> Self {
        Self {
            playing: false,
            bpm: DEFAULT_BPM,
            anchor: 0.0,
            at: now,
            offset: 0.0,
            smooth_s: SMOOTH_MIN_S,
            ceiling: 0.0,
            confirmed: 0.0,
            song: SongPosition::new(),
            exact: false,
            held: false,
        }
    }

    /// Ob die Wiedergabe läuft, also ob sich der Kopf von allein bewegt.
    pub fn is_running(&self) -> bool {
        self.playing
    }

    /// Ticks pro Sekunde beim aktuellen Tempo.
    fn rate(&self) -> f64 {
        self.bpm * PPQ as f64 / 60.0
    }

    /// Gültiges Tempo oder `None` für NaN, unendlich, 0 und negative Werte. Alles andere wird
    /// auf den Bereich des Modells geklemmt.
    fn sane_bpm(bpm: f32) -> Option<f64> {
        let bpm = f64::from(bpm);
        (bpm.is_finite() && bpm > 0.0).then(|| bpm.clamp(MIN_BPM, MAX_BPM))
    }

    /// Der Kopf zum Zeitpunkt `now` in Ticks, ohne Rundung.
    fn ticks_at(&self, now: Instant) -> f64 {
        if !self.playing || self.held {
            return self.anchor;
        }
        // Eine Zeit vor dem Ankerpunkt zählt als der Ankerpunkt selbst.
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        let fade = (1.0 - dt / self.smooth_s).max(0.0);
        let head = (self.anchor + self.rate() * dt + self.offset * fade).min(self.ceiling);
        self.wrap_head(head)
    }

    /// Springt der Kopf über das Ende der Schleife, steht er hinter ihrem Beginn. Das gilt nur,
    /// wenn die Linie noch vor dem Ende anfing, ein Kopf hinter der Schleife läuft weiter.
    fn wrap_head(&self, head: f64) -> f64 {
        match self.song.loop_range() {
            Some((start, end)) if self.anchor < end.0 as f64 && head >= end.0 as f64 => {
                let (start, end) = (start.0 as f64, end.0 as f64);
                start + (head - end) % (end - start)
            }
            _ => head,
        }
    }

    /// Setzt Linie und Kopf hart auf `tick`.
    fn jump(&mut self, tick: f64, now: Instant) {
        self.anchor = tick;
        self.at = now;
        self.offset = 0.0;
        self.smooth_s = SMOOTH_MIN_S;
        self.ceiling = tick + MAX_AHEAD_TICKS;
        self.confirmed = tick;
    }

    /// Hält den Kopf an, solange die Engine spielt, ihre Position aber noch steht (Vorzähler):
    /// ohne das liefe er bis zum nächsten Sechzehntel vor. Stehend wie losgehend gilt ab `now`
    /// die zuletzt bestätigte Stelle. `true`, wenn sich daran etwas geändert hat.
    pub fn set_held(&mut self, held: bool, now: Instant) -> bool {
        let changed = self.held != held;
        if changed {
            self.held = held;
            self.jump(self.confirmed, now);
        }
        changed
    }

    /// Setzt die Songlänge, nach der die Wiedergabe wieder bei 0 beginnt.
    pub fn set_song_len(&mut self, len: Tick) {
        self.song.set_len(len);
    }

    /// Setzt den Schleifenbereich `[start, end)` oder hebt ihn auf (`None`). Ist er gesetzt,
    /// springt der Kopf am Ende hart zurück auf den Beginn, und Play startet außerhalb des
    /// Bereichs am Beginn.
    pub fn set_loop(&mut self, range: Option<(Tick, Tick)>) {
        self.song.set_loop(range);
    }

    /// Setzt den Kopf hart auf `tick`, etwa nach einem Klick ins Lineal. Läuft die Wiedergabe,
    /// rechnet die Uhr von dort weiter, bis die Engine ein Ereignis schickt.
    pub fn seek(&mut self, tick: Tick, now: Instant) {
        self.song.rebase(tick);
        self.jump(tick.0 as f64, now);
    }

    /// Übernimmt ein Ereignis der Engine: Positionen (`Position`, ohne sie `Playhead`) und
    /// Transport (Play, Stop, Tempo). Pegel haben keinen Bezug und werden ignoriert.
    pub fn apply_event(&mut self, event: &Event, now: Instant) {
        match *event {
            Event::Position { tick, .. } => {
                self.exact = true;
                self.on_position(Tick(tick), now);
            }
            // Mit Songposition gehört der Step nur noch zum Testmuster der Beat Seite.
            Event::Playhead { .. } if self.exact => {}
            Event::Playhead { step } => {
                let tick = self.song.on_step(step, self.playing);
                self.on_position(tick, now);
            }
            Event::Transport { playing, bpm } => self.on_transport(playing, bpm, now),
            Event::Level { .. } => {}
        }
    }

    /// Die Engine bestätigt, dass der Kopf jetzt bei `tick` steht: etwa 60 mal pro Sekunde mit
    /// [`Event::Position`], ohne sie einmal je Sechzehntel aus den Steps.
    pub fn on_position(&mut self, tick: Tick, now: Instant) {
        let c = tick.0 as f64;
        if !self.playing {
            self.jump(c, now);
            return;
        }
        // Dieselbe Position noch einmal sagt nichts Neues.
        if c == self.confirmed {
            return;
        }
        let head = self.ticks_at(now);
        let offset = head - c;
        if c < self.confirmed || offset.abs() >= HARD_JUMP_TICKS {
            self.jump(c, now);
            return;
        }
        // Eine Abweichung nach vorn baut sich so langsam ab, dass der Kopf höchstens auf halbe
        // Geschwindigkeit fällt und nie rückwärts läuft.
        self.smooth_s = if offset > 0.0 {
            SMOOTH_MIN_S.max(2.0 * offset / self.rate())
        } else {
            SMOOTH_MIN_S
        };
        self.anchor = c;
        self.at = now;
        self.offset = offset;
        self.ceiling = (c + MAX_AHEAD_TICKS).max(head);
        self.confirmed = c;
    }

    fn on_transport(&mut self, playing: bool, bpm: f32, now: Instant) {
        let bpm = Self::sane_bpm(bpm);
        if !playing {
            // Mit Songposition hält Stop den Kopf an, wo er ist (ADR 0019), die Engine meldet
            // die genaue Stelle gleich danach. Ohne sie setzt die Engine auf den Anfang zurück.
            let head = if self.exact { self.ticks_at(now) } else { 0.0 };
            if let Some(bpm) = bpm {
                self.bpm = bpm;
            }
            self.playing = false;
            if !self.exact {
                self.song.reset();
            }
            self.jump(head, now);
            return;
        }
        if !self.playing {
            // Play: von der aktuellen Position aus, bis das erste Ereignis kommt. Außerhalb
            // der Schleife beginnt sie an deren Anfang.
            let mut start = self.anchor;
            if let Some((loop_start, loop_end)) = self.song.loop_range()
                && !(loop_start.0 as f64..loop_end.0 as f64).contains(&start)
            {
                start = loop_start.0 as f64;
                self.song.rebase(loop_start);
            }
            if let Some(bpm) = bpm {
                self.bpm = bpm;
            }
            self.playing = true;
            self.jump(start, now);
            return;
        }
        // Tempowechsel im Lauf: neue Steigung ab der aktuellen Position, kein Sprung.
        if let Some(bpm) = bpm
            && bpm != self.bpm
        {
            let head = self.ticks_at(now);
            self.bpm = bpm;
            self.anchor = head;
            self.at = now;
            self.offset = 0.0;
            self.smooth_s = SMOOTH_MIN_S;
            self.ceiling = self.ceiling.max(head);
        }
    }

    /// Der Tick zum Zeitpunkt `now`, auf ganze Ticks abgerundet.
    pub fn now_tick(&self, now: Instant) -> Tick {
        // `as` sättigt und macht aus NaN eine 0.
        Tick(self.ticks_at(now).max(0.0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::time_display::step_to_tick;
    use rustdaw_protocol::{Level, MeterTarget};
    use std::time::Duration;

    /// Ticks pro Sekunde bei `bpm`.
    fn rate(bpm: f64) -> f64 {
        bpm * 960.0 / 60.0
    }

    fn ms(base: Instant, ms: f64) -> Instant {
        base + Duration::from_secs_f64(ms / 1000.0)
    }

    fn transport(playing: bool, bpm: f32) -> Event {
        Event::Transport { playing, bpm }
    }

    fn step(step: u16) -> Event {
        Event::Playhead { step }
    }

    /// Uhr, die bei `base` mit `bpm` zu spielen beginnt und bei Step 0 steht.
    fn playing_clock(base: Instant, bpm: f32) -> PlayheadClock {
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, bpm), base);
        clock.apply_event(&step(0), base);
        clock
    }

    /// Ein Sechzehntel in Ticks.
    const STEP: u64 = 240;

    fn looped_position(len_bars: u64, start: u64, end: u64) -> SongPosition {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(len_bars * BAR));
        pos.set_loop(Some((Tick(start), Tick(end))));
        pos
    }

    #[test]
    fn the_position_wraps_from_loop_end_to_loop_start() {
        let mut pos = looped_position(4, BAR, 2 * BAR);
        pos.rebase(Tick(BAR));
        assert_eq!(pos.on_step(0, true), Tick(BAR));
        for s in 1..16 {
            assert_eq!(pos.on_step(s, true), Tick(BAR + u64::from(s) * STEP));
        }
        // Der Wrap der Engine fällt genau auf das Ende: hart zurück auf den Beginn.
        assert_eq!(pos.on_step(0, true), Tick(BAR));
        assert_eq!(pos.on_step(1, true), Tick(BAR + STEP));
    }

    #[test]
    fn a_loop_end_inside_a_step_keeps_the_overshoot() {
        let end = 2 * BAR - 120;
        let mut pos = looped_position(4, BAR, end);
        pos.rebase(Tick(BAR));
        for s in 0..16 {
            pos.on_step(s, true);
        }
        // Der nächste Step liegt 120 Ticks hinter dem Ende.
        assert_eq!(pos.on_step(0, true), Tick(BAR + 120));
        assert_eq!(pos.on_step(1, true), Tick(BAR + 120 + STEP));
    }

    #[test]
    fn without_a_loop_the_position_wraps_at_the_song_end() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(2 * BAR));
        pos.set_loop(None);
        pos.rebase(Tick(BAR));
        for s in 0..16 {
            pos.on_step(s, true);
        }
        assert_eq!(pos.on_step(0, true), Tick(0));
    }

    #[test]
    fn a_loop_may_reach_beyond_the_song_length() {
        // Song von einem Takt, Schleife über vier Takte.
        let mut pos = looped_position(1, 0, 4 * BAR);
        pos.on_step(0, true);
        for lap in 1..4u64 {
            for s in 0..16 {
                pos.on_step(s, true);
            }
            assert_eq!(pos.on_step(0, true), Tick(lap * BAR));
        }
        // Nach dem vierten Takt wieder am Anfang der Schleife.
        for s in 1..16 {
            pos.on_step(s, true);
        }
        assert_eq!(pos.on_step(0, true), Tick(0));
    }

    #[test]
    fn starting_behind_the_loop_end_does_not_wrap() {
        let mut pos = looped_position(4, 0, BAR);
        pos.rebase(Tick(2 * BAR));
        assert_eq!(pos.on_step(0, true), Tick(2 * BAR));
        assert_eq!(pos.on_step(5, true), Tick(2 * BAR + 5 * STEP));
    }

    #[test]
    fn a_seek_behind_the_loop_end_does_not_count_as_a_wrap() {
        let mut pos = looped_position(4, BAR, 2 * BAR);
        pos.rebase(Tick(BAR));
        assert_eq!(pos.on_step(0, true), Tick(BAR));
        pos.rebase(Tick(3 * BAR));
        assert_eq!(pos.on_step(1, true), Tick(3 * BAR + STEP));
    }

    #[test]
    fn an_empty_or_reversed_loop_is_ignored() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(2 * BAR));
        pos.set_loop(Some((Tick(BAR), Tick(BAR))));
        pos.set_loop(Some((Tick(2 * BAR), Tick(BAR))));
        pos.rebase(Tick(BAR));
        for s in 0..16 {
            pos.on_step(s, true);
        }
        assert_eq!(pos.on_step(0, true), Tick(0));
    }

    /// Uhr mit Schleife `[start, end)`, Songlänge vier Takte, bei 120 bpm (1920 Ticks je
    /// Sekunde, ein Sechzehntel dauert 125 ms), noch gestoppt.
    fn looped_clock(base: Instant, start: u64, end: u64) -> PlayheadClock {
        let mut clock = PlayheadClock::new(base);
        clock.set_song_len(Tick(4 * BAR));
        clock.set_loop(Some((Tick(start), Tick(end))));
        clock
    }

    #[test]
    fn play_starts_at_the_loop_start_when_outside() {
        let base = Instant::now();
        let mut clock = looped_clock(base, BAR, 2 * BAR);
        clock.apply_event(&transport(true, 120.0), base);
        assert_eq!(clock.now_tick(base), Tick(BAR));
        clock.apply_event(&step(0), base);
        assert_eq!(clock.now_tick(base), Tick(BAR));
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(BAR + 96));
    }

    #[test]
    fn play_inside_the_loop_keeps_the_position() {
        let base = Instant::now();
        let mut clock = looped_clock(base, BAR, 2 * BAR);
        clock.seek(Tick(BAR + 1000), base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&step(0), base);
        assert_eq!(clock.now_tick(base), Tick(BAR + 960));
    }

    #[test]
    fn play_without_a_loop_starts_where_the_head_is() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        assert_eq!(clock.now_tick(base), Tick::ZERO);
    }

    #[test]
    fn the_head_jumps_back_at_the_loop_end_with_events() {
        let base = Instant::now();
        let mut clock = looped_clock(base, BAR, 2 * BAR);
        clock.apply_event(&transport(true, 120.0), base);
        for s in 0..16u32 {
            clock.apply_event(&step(s as u16), ms(base, f64::from(s) * 125.0));
        }
        let before = clock.now_tick(ms(base, 1990.0));
        assert!(before.0 < 2 * BAR, "{before:?}");
        // Das Ereignis des Wraps trifft pünktlich ein.
        clock.apply_event(&step(0), ms(base, 2000.0));
        assert_eq!(clock.now_tick(ms(base, 2000.0)), Tick(BAR));
        clock.apply_event(&step(1), ms(base, 2125.0));
        // Zwischen den Ereignissen läuft der Kopf linear, auf einen Tick genau.
        let head = clock.now_tick(ms(base, 2125.0)).0;
        assert!((BAR + STEP - 2..=BAR + STEP + 2).contains(&head), "{head}");
    }

    #[test]
    fn the_head_wraps_by_itself_when_the_event_is_late() {
        let base = Instant::now();
        let end = 2 * BAR - 120;
        let mut clock = looped_clock(base, BAR, end);
        clock.apply_event(&transport(true, 120.0), base);
        for s in 0..16u32 {
            clock.apply_event(&step(s as u16), ms(base, f64::from(s) * 125.0));
        }
        // Step 15 bei 1875 ms steht auf Tick BAR + 3600. Bis 1990 ms läuft der Kopf 220 Ticks
        // weiter, das sind 100 hinter dem Ende, ohne dass ein Ereignis kam.
        let head = clock.now_tick(ms(base, 1990.0)).0;
        assert!((BAR + 98..=BAR + 102).contains(&head), "{head}");
    }

    #[test]
    fn without_a_loop_the_head_runs_to_the_ceiling() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.set_song_len(Tick(4 * BAR));
        clock.apply_event(&transport(true, 120.0), base);
        for s in 0..16u32 {
            clock.apply_event(&step(s as u16), ms(base, f64::from(s) * 125.0));
        }
        assert_eq!(
            clock.now_tick(ms(base, 2100.0)),
            Tick(15 * STEP + HARD_JUMP_TICKS as u64 - 1)
        );
    }

    #[test]
    fn clearing_the_loop_restores_the_song_end() {
        let base = Instant::now();
        let mut clock = looped_clock(base, BAR, 2 * BAR);
        clock.set_loop(None);
        clock.apply_event(&transport(true, 120.0), base);
        assert_eq!(clock.now_tick(base), Tick::ZERO);
    }

    #[test]
    fn a_new_clock_is_stopped_at_the_start() {
        let base = Instant::now();
        let clock = PlayheadClock::new(base);
        assert!(!clock.is_running());
        assert_eq!(clock.now_tick(base), Tick::ZERO);
        assert_eq!(clock.now_tick(ms(base, 5000.0)), Tick::ZERO);
    }

    #[test]
    fn extrapolates_linearly_at_120_bpm() {
        let base = Instant::now();
        let clock = playing_clock(base, 120.0);
        assert!(clock.is_running());
        // 1920 Ticks pro Sekunde: 62,5 ms sind 120 Ticks, 100 ms sind 192.
        assert_eq!(clock.now_tick(ms(base, 62.5)), Tick(120));
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(192));
    }

    #[test]
    fn extrapolates_linearly_at_124_bpm() {
        let base = Instant::now();
        let clock = playing_clock(base, 124.0);
        // 1984 Ticks pro Sekunde: 50 ms sind 99,2 und 100 ms sind 198,4 Ticks.
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(99));
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(198));
    }

    #[test]
    fn extrapolation_starts_at_the_confirmed_step() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 125.0);
        clock.apply_event(&step(1), t);
        // Der Kopf wartete schon bei 239 auf das Ereignis und holt die eine Tick Lücke auf.
        assert_eq!(clock.now_tick(t), Tick(239));
        assert_eq!(clock.now_tick(ms(base, 125.0 + 62.5)), Tick(240 + 120));
    }

    #[test]
    fn extrapolation_waits_at_the_end_of_a_step_when_the_engine_is_late() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(3), base);
        // Zehn Sekunden ohne Ereignis: der Kopf läuft nicht über das Sechzehntel hinaus.
        assert_eq!(clock.now_tick(ms(base, 10_000.0)), Tick(3 * 240 + 239));
    }

    #[test]
    fn a_slightly_late_event_does_not_step_back() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // Step 1 sollte bei 125 ms kommen, kommt bei 140 ms. Dort hält der Kopf bei 239.
        let late = ms(base, 140.0);
        let before = clock.now_tick(late);
        clock.apply_event(&step(1), late);
        let after = clock.now_tick(late);
        assert!(after >= before, "{after:?} < {before:?}");
        assert!(after.0 - before.0 <= 1, "kein Sprung: {before:?} {after:?}");
    }

    #[test]
    fn an_early_event_is_followed_smoothly_without_a_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // 15 ms zu früh: der Kopf steht bei 211 und liegt 29 Ticks hinter dem Ereignis.
        let early = ms(base, 110.0);
        let before = clock.now_tick(early);
        clock.apply_event(&step(1), early);
        let after = clock.now_tick(early);
        assert!(after >= before);
        assert!(after.0 - before.0 <= 1, "kein Sprung: {before:?} {after:?}");
        // Nach der Nachführzeit liegt er auf der Linie des Ereignisses.
        let line = 240.0 + rate(120.0) * 0.060;
        let got = clock.now_tick(ms(base, 110.0 + 60.0)).0 as f64;
        assert!((got - line).abs() <= 1.0, "{got} statt {line}");
    }

    #[test]
    fn a_position_behind_the_head_slows_it_down_but_never_reverses() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // Eine genaue Meldung der Engine: bei 1000 (hart, weit weg), dann nach 100 ms
        // bei 1100, während der Kopf schon bei 1192 steht.
        clock.on_position(Tick(1000), base);
        let t0 = ms(base, 100.0);
        assert_eq!(clock.now_tick(t0), Tick(1192));
        clock.on_position(Tick(1100), t0);
        let mut last = clock.now_tick(t0);
        assert_eq!(last, Tick(1192));
        for i in 1..=400 {
            let now = clock.now_tick(ms(base, 100.0 + f64::from(i)));
            assert!(now >= last, "rückwärts bei {i} ms: {now:?} < {last:?}");
            last = now;
        }
        // Ohne weitere Meldung wartet er am Ende des Sechzehntels der Meldung.
        assert_eq!(last, Tick(1100 + 239));
    }

    #[test]
    fn the_same_position_twice_changes_nothing() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(2), base);
        let t = ms(base, 60.0);
        let before = clock.now_tick(t);
        clock.apply_event(&step(2), t);
        assert_eq!(clock.now_tick(t), before);
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(480 + 192));
    }

    #[test]
    fn a_large_jump_forward_is_hard() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(9), ms(base, 10.0));
        assert_eq!(clock.now_tick(ms(base, 10.0)), step_to_tick(9));
    }

    #[test]
    fn stop_resets_to_zero_and_stops() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(7), base);
        let t = ms(base, 50.0);
        clock.apply_event(&transport(false, 120.0), t);
        assert!(!clock.is_running());
        assert_eq!(clock.now_tick(t), Tick::ZERO);
        assert_eq!(clock.now_tick(ms(base, 9000.0)), Tick::ZERO);
    }

    #[test]
    fn seek_sets_the_head_and_a_running_clock_goes_on_from_there() {
        let base = Instant::now();
        let mut stopped = PlayheadClock::new(base);
        stopped.seek(Tick(9600), base);
        assert_eq!(stopped.now_tick(ms(base, 1000.0)), Tick(9600));

        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 30.0);
        clock.seek(Tick(9600), t);
        assert_eq!(clock.now_tick(t), Tick(9600));
        assert_eq!(clock.now_tick(ms(base, 30.0 + 50.0)), Tick(9600 + 96));
    }

    #[test]
    fn invalid_tempo_keeps_the_previous_one() {
        let base = Instant::now();
        for bad in [f32::NAN, 0.0, -50.0, f32::INFINITY, f32::NEG_INFINITY] {
            let mut clock = playing_clock(base, 120.0);
            clock.apply_event(&transport(true, bad), base);
            let got = clock.now_tick(ms(base, 62.5));
            assert_eq!(got, Tick(120), "bpm {bad}");
        }
    }

    #[test]
    fn invalid_tempo_when_starting_stays_finite_and_sane() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, f32::NAN), base);
        let got = clock.now_tick(ms(base, 62.5));
        assert!(got.0 <= 239, "{got:?}");
    }

    #[test]
    fn extreme_tempo_is_clamped() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 1.0e9), base);
        // 400 bpm sind 6400 Ticks pro Sekunde: 10 ms sind 64 Ticks.
        assert_eq!(clock.now_tick(ms(base, 10.0)), Tick(64));
    }

    #[test]
    fn a_tempo_change_while_playing_does_not_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 80.0);
        let before = clock.now_tick(t);
        clock.apply_event(&transport(true, 90.0), t);
        assert_eq!(clock.now_tick(t), before);
        // Danach läuft er mit 90 bpm: 1440 Ticks pro Sekunde, 50 ms sind 72 Ticks.
        let after = clock.now_tick(ms(base, 80.0 + 50.0));
        assert_eq!(after.0, before.0 + 72);
    }

    #[test]
    fn repeating_the_same_transport_changes_nothing() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 50.0);
        let before = clock.now_tick(t);
        clock.apply_event(&transport(true, 120.0), t);
        assert_eq!(clock.now_tick(t), before);
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(192));
    }

    #[test]
    fn play_after_stop_continues_from_the_current_position() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.seek(Tick(480), base);
        clock.apply_event(&transport(true, 120.0), base);
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(480 + 96));
    }

    #[test]
    fn level_events_are_ignored() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let ev = Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: 0.5,
                peak_r: 0.5,
                rms_l: 0.2,
                rms_r: 0.2,
            },
        };
        clock.apply_event(&ev, ms(base, 20.0));
        assert_eq!(clock.now_tick(ms(base, 62.5)), Tick(120));
    }

    #[test]
    fn a_time_before_the_anchor_does_not_panic_or_go_back() {
        let base = ms(Instant::now(), 1000.0);
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(2), base);
        let earlier = base - Duration::from_millis(500);
        assert_eq!(clock.now_tick(earlier), step_to_tick(2));
    }

    // --- SongPosition ---

    /// Ein Takt in 4/4 in Ticks.
    const BAR: u64 = 3840;

    fn run(pos: &mut SongPosition, steps: impl IntoIterator<Item = u16>) -> Vec<u64> {
        steps.into_iter().map(|s| pos.on_step(s, true).0).collect()
    }

    #[test]
    fn one_bar_song_repeats_the_engine_bar() {
        let mut pos = SongPosition::new();
        assert_eq!(pos.len(), Tick(BAR));
        let got = run(&mut pos, [0, 1, 15, 0, 1]);
        assert_eq!(got, [0, 240, 3600, 0, 240]);
    }

    #[test]
    fn counts_wraps_and_loops_at_the_song_end() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(2 * BAR));
        let got = run(&mut pos, [14, 15, 0, 1, 15, 0, 1]);
        // Steps 14, 15 | Runde 2: 0, 1, 15 | Songende, zurück auf 0
        assert_eq!(got, [3360, 3600, 3840, 4080, 7440, 0, 240]);
    }

    #[test]
    fn the_same_step_twice_is_no_wrap() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(4 * BAR));
        assert_eq!(run(&mut pos, [5, 5, 6]), [1200, 1200, 1440]);
    }

    #[test]
    fn a_wrap_from_any_higher_step_counts() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(4 * BAR));
        assert_eq!(run(&mut pos, [9, 2]), [2160, 3840 + 480]);
    }

    #[test]
    fn no_wraps_are_counted_while_stopped() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(4 * BAR));
        assert_eq!(pos.on_step(15, false), Tick(3600));
        assert_eq!(pos.on_step(0, false), Tick(0));
        assert_eq!(pos.on_step(0, true), Tick(0));
    }

    #[test]
    fn reset_starts_over() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(4 * BAR));
        run(&mut pos, [0, 15, 0, 15, 0]);
        pos.reset();
        assert_eq!(run(&mut pos, [0, 1]), [0, 240]);
    }

    #[test]
    fn rebase_while_playing_continues_from_the_seek_target() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(8 * BAR));
        run(&mut pos, [0, 1, 2]);
        pos.rebase(Tick(9600));
        assert_eq!(run(&mut pos, [3, 4]), [9840, 10080]);
        // Auch über den Wrap der Engine hinweg.
        assert_eq!(run(&mut pos, [15, 0]), [9600 + 13 * 240, 9600 + 14 * 240]);
    }

    #[test]
    fn rebase_while_stopped_sets_the_start_of_the_next_play() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(8 * BAR));
        pos.rebase(Tick(9600));
        assert_eq!(run(&mut pos, [0, 1]), [9600, 9840]);
        pos.reset();
        assert_eq!(run(&mut pos, [0]), [0]);
    }

    #[test]
    fn a_zero_length_is_ignored() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick::ZERO);
        assert_eq!(pos.len(), Tick(BAR));
    }

    #[test]
    fn a_shorter_song_takes_effect_on_the_next_step() {
        let mut pos = SongPosition::new();
        pos.set_len(Tick(4 * BAR));
        run(&mut pos, [0, 15, 0, 15, 0]);
        pos.set_len(Tick(BAR));
        assert_eq!(pos.on_step(1, true), Tick(240));
    }

    // --- song_length ---

    use rustdaw_model::{AssetId, Clip, ClipContent, Rgb, TimeSig, Track, TrackKind};

    fn project_with_clips(ends: &[(u64, u64)]) -> Project {
        let mut p = Project::new("t");
        for (i, &(start, length)) in ends.iter().enumerate() {
            let id = p.next_track_id();
            let clip_id = p.next_clip_id();
            let mut track = Track::new(id, format!("T{i}"), Rgb(1, 2, 3), TrackKind::Audio);
            track.clips.push(Clip {
                comp_of: None,
                id: clip_id,
                start: Tick(start),
                length: Tick(length),
                offset: Tick::ZERO,
                name: String::new(),
                color: None,
                content: ClipContent::Audio {
                    warp: None,
                    asset: AssetId(clip_id.0),
                    gain_db: 0.0,
                    fades: rustdaw_model::Fades::NONE,
                },
            });
            p.tracks.push(track);
        }
        p
    }

    #[test]
    fn an_empty_project_is_one_bar_long() {
        assert_eq!(song_length(&Project::new("leer")), Tick(BAR));
        assert_eq!(song_length(&project_with_clips(&[])), Tick(BAR));
    }

    #[test]
    fn the_song_ends_at_the_last_clip_rounded_up_to_a_bar() {
        // Ende bei 3840 + 1 -> zwei Takte, genau bei 2 Takten bleibt es bei 2.
        let p = project_with_clips(&[(0, BAR + 1)]);
        assert_eq!(song_length(&p), Tick(2 * BAR));
        let p = project_with_clips(&[(BAR, BAR)]);
        assert_eq!(song_length(&p), Tick(2 * BAR));
        let p = project_with_clips(&[(0, 100)]);
        assert_eq!(song_length(&p), Tick(BAR));
    }

    #[test]
    fn the_last_clip_over_all_tracks_counts() {
        let p = project_with_clips(&[(0, BAR), (5 * BAR, 100), (BAR, BAR)]);
        assert_eq!(song_length(&p), Tick(6 * BAR));
    }

    #[test]
    fn song_bars_follow_the_time_signature() {
        let mut p = project_with_clips(&[(0, 3000)]);
        p.tempo_map
            .set_time_sig(1, TimeSig::new(3, 4).expect("3/4 ist gültig"));
        // Ein 3/4 Takt hat 2880 Ticks, 3000 liegt im zweiten.
        assert_eq!(song_length(&p), Tick(5760));
    }

    // --- PlayheadClock mit Song Position ---

    #[test]
    fn a_mere_engine_wrap_is_no_jump_in_a_longer_song() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.set_song_len(Tick(4 * BAR));
        clock.apply_event(&step(15), base);
        let t = ms(base, 120.0);
        let before = clock.now_tick(t);
        assert!(before >= Tick(15 * 240));
        clock.apply_event(&step(0), t);
        let after = clock.now_tick(t);
        assert!(after >= before, "{after:?} < {before:?}");
        assert!(after.0 - before.0 <= 2, "kein Sprung: {before:?} {after:?}");
        // Danach läuft er im zweiten Takt weiter.
        assert!(clock.now_tick(ms(base, 120.0 + 62.5)) >= Tick(BAR + 100));
    }

    #[test]
    fn the_song_loop_is_a_hard_jump_to_zero() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.set_song_len(Tick(2 * BAR));
        for s in [15, 0, 15] {
            clock.apply_event(&step(s), base);
        }
        let t = ms(base, 100.0);
        assert!(clock.now_tick(t) > Tick(BAR + 15 * 240));
        clock.apply_event(&step(0), t);
        assert_eq!(clock.now_tick(t), Tick::ZERO);
    }

    #[test]
    fn a_one_bar_song_still_jumps_back_each_bar() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(15), base);
        let t = ms(base, 100.0);
        clock.apply_event(&step(0), t);
        assert_eq!(clock.now_tick(t), Tick::ZERO);
    }

    #[test]
    fn stop_and_play_start_the_song_from_zero_again() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.set_song_len(Tick(4 * BAR));
        for s in [15, 0, 5] {
            clock.apply_event(&step(s), base);
        }
        let t = ms(base, 50.0);
        clock.apply_event(&transport(false, 120.0), t);
        assert_eq!(clock.now_tick(t), Tick::ZERO);
        clock.apply_event(&transport(true, 120.0), t);
        clock.apply_event(&step(0), t);
        assert_eq!(clock.now_tick(t), Tick::ZERO);
        clock.apply_event(&step(1), ms(base, 175.0));
        assert!(clock.now_tick(ms(base, 175.0)).0 < BAR);
    }

    #[test]
    fn a_seek_while_playing_moves_the_song_position_not_only_the_head() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.set_song_len(Tick(8 * BAR));
        clock.apply_event(&step(2), base);
        let t = ms(base, 30.0);
        clock.seek(Tick(9600), t);
        assert_eq!(clock.now_tick(t), Tick(9600));
        // Das nächste Engine Ereignis führt von dort weiter statt zurück zum alten Takt.
        let t2 = ms(base, 125.0);
        clock.apply_event(&step(3), t2);
        let got = clock.now_tick(t2).0;
        assert!((9600..=9600 + 240).contains(&got), "{got}");
    }

    // --- PlayheadClock mit Event::Position (ADR 0019) ---

    fn position(tick: u64) -> Event {
        Event::Position { tick, plan: 0 }
    }

    #[test]
    fn a_position_moves_the_head_beyond_the_first_bar() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(5 * BAR + 100), base);
        assert_eq!(clock.now_tick(base), Tick(5 * BAR + 100));
        // Zwischen den Meldungen rechnet die Uhr weiter: 50 ms sind 96 Ticks.
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(5 * BAR + 196));
    }

    #[test]
    fn a_position_is_not_wrapped_at_the_song_length() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.set_song_len(Tick(BAR));
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(3 * BAR), base);
        assert_eq!(clock.now_tick(base), Tick(3 * BAR));
    }

    #[test]
    fn after_a_position_the_steps_no_longer_move_the_head() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(5 * BAR), base);
        // Das Testmuster läuft weiter und meldet Step 0, die Songposition gilt.
        clock.apply_event(&step(0), ms(base, 10.0));
        let head = clock.now_tick(ms(base, 10.0)).0;
        assert!((5 * BAR..=5 * BAR + 20).contains(&head), "{head}");
    }

    #[test]
    fn a_position_while_stopped_sets_the_head() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&position(9600), base);
        assert!(!clock.is_running());
        assert_eq!(clock.now_tick(ms(base, 5000.0)), Tick(9600));
    }

    #[test]
    fn with_positions_stop_keeps_the_head_where_it_is() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(2 * BAR), base);
        let t = ms(base, 100.0);
        clock.apply_event(&transport(false, 120.0), t);
        assert!(!clock.is_running());
        // Kein Rücksprung auf 0: der Kopf bleibt, wo er war, bis die Engine ihn bestätigt.
        assert_eq!(clock.now_tick(t), Tick(2 * BAR + 192));
        clock.apply_event(&position(2 * BAR + 190), t);
        assert_eq!(clock.now_tick(ms(base, 9000.0)), Tick(2 * BAR + 190));
        // Play setzt dort fort.
        clock.apply_event(&transport(true, 120.0), t);
        assert_eq!(clock.now_tick(ms(base, 150.0)), Tick(2 * BAR + 190 + 96));
    }

    #[test]
    fn a_position_at_the_loop_start_after_its_end_is_a_hard_jump() {
        let base = Instant::now();
        let mut clock = looped_clock(base, BAR, 2 * BAR);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(2 * BAR - 30), base);
        let t = ms(base, 16.0);
        clock.apply_event(&position(BAR + 1), t);
        assert_eq!(clock.now_tick(t), Tick(BAR + 1));
    }

    #[test]
    fn a_position_at_the_song_start_after_the_song_end_is_a_hard_jump() {
        // Ohne Schleife springt die Engine am Songende an den Anfang (ADR 0019, Nachtrag
        // Songende). Der Kopf läuft höchstens bis kurz vor das nächste Sechzehntel über das Ende
        // hinaus und springt dann ohne Umweg auf die gemeldete Stelle.
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.set_song_len(Tick(4 * BAR));
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(3 * BAR - 30), base);
        let late = clock.now_tick(ms(base, 200.0)).0;
        assert!(late < 3 * BAR - 30 + STEP, "{late}");
        let t = ms(base, 16.0);
        clock.apply_event(&position(2), t);
        assert_eq!(clock.now_tick(t), Tick(2));
        // Danach läuft er vom Anfang weiter (16 ms sind rund 31 Ticks), ohne Rest der alten Linie.
        clock.apply_event(&position(33), ms(base, 32.0));
        let head = clock.now_tick(ms(base, 32.0)).0;
        assert!((32..=33).contains(&head), "{head}");
        let head = clock.now_tick(ms(base, 48.0)).0;
        assert!((63..=65).contains(&head), "{head}");
    }

    #[test]
    fn a_seek_answered_by_a_position_lands_there() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(480), base);
        let t = ms(base, 30.0);
        clock.seek(Tick(7 * BAR), t);
        clock.apply_event(&position(7 * BAR), t);
        assert_eq!(clock.now_tick(t), Tick(7 * BAR));
        clock.apply_event(&position(7 * BAR + 30), ms(base, 46.0));
        let head = clock.now_tick(ms(base, 46.0)).0;
        assert!((7 * BAR + 29..=7 * BAR + 31).contains(&head), "{head}");
    }

    /// Spielt `secs` Sekunden mit einer Position alle 16 ms (mit Jitter der Ankunft) ab und
    /// tastet im Millisekundentakt ab.
    fn simulate_positions(bpm: f32, jitter_ms: f64, secs: f64, seed: u64) -> Vec<Tick> {
        let base = Instant::now();
        let rate = f64::from(bpm) * 960.0 / 60.0;
        let mut rng = Lcg(seed);
        let count = (secs * 1000.0 / 16.0) as usize;
        let mut events: Vec<(f64, u64)> = (0..count)
            .map(|i| {
                let nominal = i as f64 * 16.0;
                let j = if i == 0 { 0.0 } else { rng.next() * jitter_ms };
                (nominal + j, (nominal / 1000.0 * rate) as u64)
            })
            .collect();
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, bpm), base);
        let mut out = Vec::new();
        let mut next = 0;
        let mut t = 0.0;
        while t < secs * 1000.0 {
            while next < events.len() && events[next].0 <= t {
                clock.apply_event(&position(events[next].1), ms(base, events[next].0));
                next += 1;
            }
            out.push(clock.now_tick(ms(base, t)));
            t += 1.0;
        }
        out
    }

    #[test]
    fn positions_are_smoothed_and_run_over_the_whole_song() {
        for (bpm, seed) in [(120.0, 11), (174.0, 12), (60.0, 13)] {
            let samples = simulate_positions(bpm, 4.0, 6.0, seed);
            // Nie rückwärts, in kleinen Schritten.
            for pair in samples.windows(2) {
                assert!(
                    pair[1] >= pair[0],
                    "bpm {bpm}: {:?} -> {:?}",
                    pair[0],
                    pair[1]
                );
                assert!(pair[1].0 - pair[0].0 <= 12, "bpm {bpm}: Sprung {pair:?}");
            }
            // Sechs Sekunden sind bei 120 bpm drei Takte, weit über den ersten hinaus.
            let last = samples.last().map_or(0, |t| t.0) as f64;
            let line = 5.99 * f64::from(bpm) * 16.0;
            assert!(
                (last - line).abs() <= 40.0,
                "bpm {bpm}: {last} statt {line}"
            );
        }
    }

    #[test]
    fn the_time_display_counts_bars_from_the_position() {
        use crate::chrome::time_display::format_position;
        use rustdaw_model::TempoMap;
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 120.0), base);
        clock.apply_event(&position(4 * BAR + 960 + 240), base);
        let map = TempoMap::default();
        assert_eq!(format_position(clock.now_tick(base), &map), "005.2.02");
        clock.apply_event(&position(41 * BAR), ms(base, 16.0));
        assert_eq!(
            format_position(clock.now_tick(ms(base, 16.0)), &map),
            "042.1.01"
        );
    }

    /// Kleiner deterministischer Zufallsgenerator für das Jitter, Wert in -1,0 bis 1,0.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0
        }
    }

    /// Spielt `loops` Durchläufe zu 16 Steps mit Jitter der Ereigniszeit ab und tastet im
    /// Millisekundentakt ab. Gibt Abtastwerte mit der Info zurück, ob dort ein Wrap lag.
    fn simulate(bpm: f32, jitter_ms: f64, loops: usize, seed: u64) -> Vec<(Tick, bool)> {
        let base = Instant::now();
        let step_ms = 60_000.0 / f64::from(bpm) / 4.0;
        let mut rng = Lcg(seed);
        let mut events: Vec<(f64, u16)> = (0..loops * 16)
            .map(|i| {
                let nominal = i as f64 * step_ms;
                // Das erste Ereignis kommt pünktlich, sonst nur Jitter nach hinten und vorn.
                let j = if i == 0 { 0.0 } else { rng.next() * jitter_ms };
                (nominal + j, (i % 16) as u16)
            })
            .collect();
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, bpm), base);
        let total_ms = loops as f64 * 16.0 * step_ms;
        let mut out = Vec::new();
        let mut next = 0;
        let mut t = 0.0;
        while t < total_ms {
            let mut wrapped = false;
            while next < events.len() && events[next].0 <= t {
                let s = events[next].1;
                clock.apply_event(&step(s), ms(base, events[next].0));
                wrapped |= s == 0 && next > 0;
                next += 1;
            }
            out.push((clock.now_tick(ms(base, t)), wrapped));
            t += 1.0;
        }
        out
    }

    #[test]
    fn stays_monotone_with_jittered_events_except_at_the_wrap() {
        for (bpm, seed) in [(120.0, 1), (124.0, 2), (90.0, 3), (174.0, 4), (60.0, 5)] {
            let samples = simulate(bpm, 12.0, 6, seed);
            let mut wraps = 0;
            for pair in samples.windows(2) {
                let ((a, _), (b, wrapped)) = (pair[0], pair[1]);
                if wrapped {
                    wraps += 1;
                    continue;
                }
                assert!(b >= a, "bpm {bpm}: rückwärts {a:?} -> {b:?}");
            }
            assert!(wraps >= 5, "bpm {bpm}: zu wenige Wraps ({wraps})");
        }
    }

    #[test]
    fn moves_in_small_steps_with_jittered_events() {
        let samples = simulate(124.0, 12.0, 6, 7);
        let mut biggest = 0;
        for pair in samples.windows(2) {
            let ((a, _), (b, wrapped)) = (pair[0], pair[1]);
            if !wrapped {
                biggest = biggest.max(b.0 - a.0);
            }
        }
        // Linie 2 Ticks pro ms, Aufholen höchstens 240 Ticks in 50 ms, also unter 8 pro ms.
        assert!(biggest <= 8, "größter Schritt {biggest} Ticks in 1 ms");
    }

    #[test]
    fn steady_events_give_the_exact_line() {
        let samples = simulate(120.0, 0.0, 3, 9);
        // 125 ms je Step, 1920 Ticks pro Sekunde: nach 62 ms 119 Ticks.
        assert_eq!(samples[62].0, Tick(119));
        assert_eq!(samples[124].0, Tick(238));
    }
}
