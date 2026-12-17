//! Arpeggiator: wandelt gehaltene Noten in eine Folge einzelner Noten im Tempo des Hosts.
//!
//! Der Baustein arbeitet auf Ereignissen mit Sample Versatz im Block, wie die Instrumente
//! (`events`, `synth`). Eingang sind Note An und Aus Ereignisse der gespielten Tasten,
//! Ausgang sind die arpeggierten Noten. Takt kommt aus BPM und Songposition in Schlaegen,
//! die der Aufrufer je Block uebergibt. Nach `new` allokiert nichts, nichts sperrt, nichts
//! gibt aus, nichts paniken kann. Nicht an Engine Routing oder Oberflaeche angeschlossen.
//!
//! Die Schritte liegen auf einem festen Raster ab Schlag 0 (Schritt `n` bei `n * Laenge`),
//! nicht ab dem Tastendruck. Eine neue Note beginnt deshalb auf dem naechsten Rasterpunkt.
//! Swing verzoegert jeden zweiten Schritt um `Swing * 0,5 * Schrittlaenge`.

/// Hoechstzahl gleichzeitig gehaltener Tasten. Weitere Tasten werden ignoriert.
pub const MAX_HELD: usize = 16;
/// Groesste Oktavenzahl.
pub const MAX_OCTAVES: u8 = 4;
/// Platz fuer das Muster: alle Tasten in allen Oktaven.
const MAX_PATTERN: usize = MAX_HELD * MAX_OCTAVES as usize;
/// Begrenzung der Songposition in Schlaegen, haelt die Rechnung im sicheren Bereich.
const MAX_POS_BEATS: f64 = 1.0e9;
/// Seed des Zufallsgenerators nach `new` und `reset`.
const DEFAULT_SEED: u32 = 0x9E37_79B9;

/// Notenwert eines Schritts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpRate {
    /// 1/4.
    Quarter,
    /// 1/8.
    Eighth,
    /// 1/16.
    Sixteenth,
    /// 1/32.
    ThirtySecond,
    /// 1/4 Triole.
    QuarterTriplet,
    /// 1/8 Triole.
    EighthTriplet,
    /// 1/16 Triole.
    SixteenthTriplet,
    /// 1/32 Triole.
    ThirtySecondTriplet,
    /// Punktierte 1/4.
    QuarterDotted,
    /// Punktierte 1/8.
    EighthDotted,
    /// Punktierte 1/16.
    SixteenthDotted,
    /// Punktierte 1/32.
    ThirtySecondDotted,
}

impl ArpRate {
    /// Laenge eines Schritts in Schlaegen (Viertelnoten).
    pub fn beats(self) -> f64 {
        match self {
            Self::Quarter => 1.0,
            Self::Eighth => 0.5,
            Self::Sixteenth => 0.25,
            Self::ThirtySecond => 0.125,
            Self::QuarterTriplet => 2.0 / 3.0,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::SixteenthTriplet => 1.0 / 6.0,
            Self::ThirtySecondTriplet => 1.0 / 12.0,
            Self::QuarterDotted => 1.5,
            Self::EighthDotted => 0.75,
            Self::SixteenthDotted => 0.375,
            Self::ThirtySecondDotted => 0.1875,
        }
    }
}

/// Reihenfolge der Noten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpMode {
    /// Aufsteigend, dann von vorn.
    Up,
    /// Absteigend, dann von vorn.
    Down,
    /// Auf und ab, Endnoten nicht doppelt.
    UpDown,
    /// Ab und auf, Endnoten nicht doppelt.
    DownUp,
    /// Zufaellig, mit festem Seed reproduzierbar.
    Random,
    /// In der Reihenfolge des Anschlags.
    AsPlayed,
    /// Alle gehaltenen Noten zugleich in jedem Schritt.
    Chord,
}

/// Einstellungen des Arpeggiators.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArpParams {
    pub mode: ArpMode,
    pub rate: ArpRate,
    /// Oktaven 1 bis 4, darueber oder darunter wird begrenzt.
    pub octaves: u8,
    /// Tonlaenge in Prozent des Schritts, 1 bis 100.
    pub gate_pct: f32,
    /// Swing in Prozent, 0 bis 100.
    pub swing_pct: f32,
    /// Gehaltene Noten bleiben nach dem Loslassen, bis die naechste Taste kommt.
    pub latch: bool,
}

impl Default for ArpParams {
    fn default() -> Self {
        Self {
            mode: ArpMode::Up,
            rate: ArpRate::Sixteenth,
            octaves: 1,
            gate_pct: 50.0,
            swing_pct: 0.0,
            latch: false,
        }
    }
}

/// Art eines Ereignisses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArpKind {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
}

/// Ereignis mit Versatz in Samples ab Blockanfang, am Eingang wie am Ausgang.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArpEvent {
    pub offset: usize,
    pub kind: ArpKind,
}

/// Gehaltene Taste.
#[derive(Clone, Copy, Debug)]
struct Held {
    note: u8,
    velocity: f32,
    /// Taste ist gedrueckt (bei Latch kann sie schon losgelassen sein).
    down: bool,
}

/// Eintrag des berechneten Musters.
#[derive(Clone, Copy, Debug)]
struct PatNote {
    note: u8,
    key: u8,
    velocity: f32,
    /// Oktave ueber der gehaltenen Taste.
    oct: u8,
}

/// Schreibt Ausgangsereignisse in den Puffer des Aufrufers, zaehlt Verluste bei vollem Puffer.
struct Emit<'a> {
    out: &'a mut [ArpEvent],
    n: usize,
    dropped: usize,
}

impl Emit<'_> {
    fn push(&mut self, offset: i64, kind: ArpKind) {
        let offset = usize::try_from(offset).unwrap_or(0);
        match self.out.get_mut(self.n) {
            Some(slot) => {
                *slot = ArpEvent { offset, kind };
                self.n += 1;
            }
            None => self.dropped += 1,
        }
    }
}

/// Arpeggiator mit fester Groesse, ohne Allokation nach `new`.
#[derive(Clone, Debug)]
pub struct Arpeggiator {
    sample_rate: f64,
    params: ArpParams,
    held: [Held; MAX_HELD],
    held_n: usize,
    /// Klingende Noten als (Taste, Ausgangsnote).
    sounding: [(u8, u8); MAX_HELD],
    sounding_n: usize,
    /// Schlagposition des Note Aus der klingenden Noten.
    pending_off: Option<f64>,
    /// Nummer des naechsten Rasterschritts.
    next_n: i64,
    /// Zaehler der gespielten Schritte, bestimmt die Stelle im Muster.
    seq: u64,
    rng: u32,
    seed: u32,
    /// Erwartete Songposition des naechsten Blocks, zur Erkennung von Spruengen.
    expected_pos: Option<f64>,
    /// Beim naechsten Block klingende Noten beenden (Moduswechsel).
    flush: bool,
    /// Beim naechsten Block Raster neu suchen.
    resync: bool,
    /// Latch wurde ausgeschaltet, losgelassene Tasten verwerfen.
    drop_latched: bool,
    dropped: usize,
}

impl Arpeggiator {
    /// Neuer Arpeggiator mit Standardwerten.
    pub fn new(sample_rate: f32) -> Self {
        let sr = f64::from(sample_rate);
        Self {
            sample_rate: if sr.is_finite() && sr > 0.0 {
                sr
            } else {
                48_000.0
            },
            params: ArpParams::default(),
            held: [Held {
                note: 0,
                velocity: 0.0,
                down: false,
            }; MAX_HELD],
            held_n: 0,
            sounding: [(0, 0); MAX_HELD],
            sounding_n: 0,
            pending_off: None,
            next_n: 0,
            seq: 0,
            rng: DEFAULT_SEED,
            seed: DEFAULT_SEED,
            expected_pos: None,
            flush: false,
            resync: true,
            drop_latched: false,
            dropped: 0,
        }
    }

    /// Setzt die Einstellungen. Bei Wechsel von Modus, Rate oder Oktaven werden klingende
    /// Noten im naechsten Block bei Versatz 0 beendet, Latch aus verwirft losgelassene Tasten.
    pub fn set_params(&mut self, params: &ArpParams) {
        let mut p = *params;
        p.octaves = p.octaves.clamp(1, MAX_OCTAVES);
        p.gate_pct = clean(p.gate_pct, 50.0, 1.0, 100.0);
        p.swing_pct = clean(p.swing_pct, 0.0, 0.0, 100.0);
        if p.mode != self.params.mode
            || p.rate != self.params.rate
            || p.octaves != self.params.octaves
        {
            self.flush = true;
            self.resync = true;
        }
        if self.params.latch && !p.latch {
            self.drop_latched = true;
        }
        self.params = p;
    }

    /// Setzt den Zufallsgenerator auf einen Seed, `0` waehlt den Standard.
    pub fn set_seed(&mut self, seed: u32) {
        self.seed = if seed == 0 { DEFAULT_SEED } else { seed };
        self.rng = self.seed;
    }

    /// Anzahl der Ausgangsereignisse, die wegen vollem Puffer verloren gingen.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// Anzahl gehaltener Tasten (bei Latch auch losgelassene).
    pub fn held_count(&self) -> usize {
        self.held_n
    }

    /// Anzahl klingender Ausgangsnoten.
    pub fn sounding_count(&self) -> usize {
        self.sounding_n
    }

    /// Stopp: beendet klingende Noten bei Versatz 0, vergisst alle Tasten und das Raster.
    /// Gibt die Zahl der geschriebenen Ereignisse zurueck.
    pub fn stop(&mut self, out: &mut [ArpEvent]) -> usize {
        let mut em = Emit {
            out,
            n: 0,
            dropped: 0,
        };
        self.release_all(0, &mut em);
        self.held_n = 0;
        self.seq = 0;
        self.rng = self.seed;
        self.expected_pos = None;
        self.resync = true;
        self.flush = false;
        self.drop_latched = false;
        self.dropped += em.dropped;
        em.n
    }

    /// Verarbeitet einen Block von `block_len` Samples.
    ///
    /// `input` sind die gespielten Tasten, nach Versatz geordnet. `bpm` und `pos_beats`
    /// (Schlagposition am Blockanfang) kommen vom Host. Ausgang geht in `out`, die Zahl der
    /// geschriebenen Ereignisse kommt zurueck. Ist `out` zu klein, gehen Ereignisse verloren
    /// (siehe [`Arpeggiator::dropped`]), `input.len() + 2 * Schritte pro Block + 16` reicht.
    pub fn process(
        &mut self,
        input: &[ArpEvent],
        block_len: usize,
        bpm: f64,
        pos_beats: f64,
        out: &mut [ArpEvent],
    ) -> usize {
        let mut em = Emit {
            out,
            n: 0,
            dropped: 0,
        };
        let bpm = if bpm.is_finite() {
            bpm.clamp(1.0, 999.0)
        } else {
            120.0
        };
        let pos = if pos_beats.is_finite() {
            pos_beats.clamp(-MAX_POS_BEATS, MAX_POS_BEATS)
        } else {
            0.0
        };
        let spb = self.sample_rate * 60.0 / bpm;
        let len = i64::try_from(block_len).unwrap_or(i64::MAX);
        let step_len = self.params.rate.beats();

        // Sprung der Position: klingende Noten beenden, Raster neu suchen.
        let jumped = match self.expected_pos {
            Some(e) => ((pos - e) * spb).abs() > 2.0,
            None => true,
        };
        if jumped && self.sounding_n > 0 {
            self.release_all(0, &mut em);
        }
        if self.flush {
            self.release_all(0, &mut em);
            self.seq = 0;
            self.flush = false;
        }
        if self.drop_latched {
            self.drop_latched = false;
            self.drop_up_keys();
            if self.held_n == 0 {
                self.release_all(0, &mut em);
                self.seq = 0;
            }
        }
        if jumped || self.resync {
            self.resync_grid(pos, spb, step_len);
            self.resync = false;
        }

        let mut cursor = 0i64;
        let mut i = 0usize;
        if len > 0 {
            loop {
                let off_t = self
                    .pending_off
                    .map(|b| beat_to_off(b, pos, spb).max(cursor));
                let in_t = input.get(i).map(|e| {
                    i64::try_from(e.offset)
                        .unwrap_or(i64::MAX)
                        .min(len - 1)
                        .max(cursor)
                });
                let step_t = if self.held_n > 0 {
                    Some(beat_to_off(self.step_beat(self.next_n, step_len), pos, spb).max(cursor))
                } else {
                    None
                };
                // Gleicher Zeitpunkt: erst Note Aus, dann Eingang, dann Schritt.
                let mut pick: Option<(i64, u8)> = None;
                for (prio, t) in [(0u8, off_t), (1, in_t), (2, step_t)] {
                    if let Some(t) = t
                        && t < len
                        && pick.is_none_or(|(pt, _)| t < pt)
                    {
                        pick = Some((t, prio));
                    }
                }
                let Some((t, prio)) = pick else { break };
                cursor = t;
                match prio {
                    0 => self.release_all(t, &mut em),
                    1 => {
                        if let Some(e) = input.get(i) {
                            self.handle_input(e.kind, t, pos, spb, step_len, &mut em);
                        }
                        i += 1;
                    }
                    _ => self.play_step(t, step_len, &mut em),
                }
            }
        }

        self.expected_pos = Some(pos + len as f64 / spb);
        self.dropped += em.dropped;
        em.n
    }

    /// Beginn von Schritt `n` in Schlaegen, ungerade Schritte mit Swing verzoegert.
    fn step_beat(&self, n: i64, step_len: f64) -> f64 {
        let swing = if n.rem_euclid(2) == 1 {
            f64::from(self.params.swing_pct) / 100.0 * 0.5 * step_len
        } else {
            0.0
        };
        n as f64 * step_len + swing
    }

    /// Setzt `next_n` auf den ersten Schritt ab Schlagposition `cur`.
    fn resync_grid(&mut self, cur: f64, spb: f64, step_len: f64) {
        let tol = 0.5 / spb;
        let mut n = ((cur / step_len).floor() as i64).saturating_sub(1);
        while self.step_beat(n, step_len) < cur - tol {
            n += 1;
        }
        self.next_n = n;
    }

    fn handle_input(
        &mut self,
        kind: ArpKind,
        t: i64,
        pos: f64,
        spb: f64,
        step_len: f64,
        em: &mut Emit<'_>,
    ) {
        match kind {
            ArpKind::NoteOn { note, velocity } => {
                let velocity = if velocity.is_finite() {
                    velocity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if self.params.latch && self.held_n > 0 && !self.held_slice().iter().any(|h| h.down)
                {
                    // Neuer Griff ersetzt den gehaltenen.
                    self.held_n = 0;
                }
                let was_empty = self.held_n == 0;
                if let Some(h) = self
                    .held
                    .iter_mut()
                    .take(self.held_n)
                    .find(|h| h.note == note)
                {
                    h.velocity = velocity;
                    h.down = true;
                } else if let Some(slot) = self.held.get_mut(self.held_n) {
                    *slot = Held {
                        note,
                        velocity,
                        down: true,
                    };
                    self.held_n += 1;
                }
                if was_empty && self.held_n > 0 {
                    self.seq = 0;
                    self.resync_grid(pos + t as f64 / spb, spb, step_len);
                }
            }
            ArpKind::NoteOff { note } => {
                let Some(idx) = self
                    .held
                    .iter()
                    .take(self.held_n)
                    .position(|h| h.note == note)
                else {
                    return;
                };
                if self.params.latch {
                    if let Some(h) = self.held.get_mut(idx) {
                        h.down = false;
                    }
                    return;
                }
                self.held.copy_within(idx + 1..self.held_n, idx);
                self.held_n -= 1;
                if self.held_n == 0 {
                    self.release_all(t, em);
                } else {
                    self.release_key(note, t, em);
                }
            }
        }
    }

    fn held_slice(&self) -> &[Held] {
        self.held.get(..self.held_n).unwrap_or(&[])
    }

    /// Verwirft losgelassene Tasten (nach Latch aus).
    fn drop_up_keys(&mut self) {
        let mut w = 0;
        for r in 0..self.held_n {
            let h = self.held[r];
            if h.down {
                self.held[w] = h;
                w += 1;
            }
        }
        self.held_n = w;
    }

    /// Beendet alle klingenden Noten bei Versatz `t`.
    fn release_all(&mut self, t: i64, em: &mut Emit<'_>) {
        for &(_, note) in self.sounding.iter().take(self.sounding_n) {
            em.push(t, ArpKind::NoteOff { note });
        }
        self.sounding_n = 0;
        self.pending_off = None;
    }

    /// Beendet die klingenden Noten einer Taste.
    fn release_key(&mut self, key: u8, t: i64, em: &mut Emit<'_>) {
        let mut w = 0;
        for r in 0..self.sounding_n {
            let s = self.sounding[r];
            if s.0 == key {
                em.push(t, ArpKind::NoteOff { note: s.1 });
            } else {
                self.sounding[w] = s;
                w += 1;
            }
        }
        self.sounding_n = w;
        if w == 0 {
            self.pending_off = None;
        }
    }

    /// Spielt Schritt `next_n` bei Versatz `t` und plant das Note Aus.
    fn play_step(&mut self, t: i64, step_len: f64, em: &mut Emit<'_>) {
        let n = self.next_n;
        self.next_n += 1;
        // Reste, falls das Note Aus noch aussteht.
        self.release_all(t, em);
        let mut pat = [PatNote {
            note: 0,
            key: 0,
            velocity: 0.0,
            oct: 0,
        }; MAX_PATTERN];
        let len = self.build_pattern(&mut pat);
        let Some(list) = pat.get(..len).filter(|l| !l.is_empty()) else {
            return;
        };
        let seq = self.seq;
        self.seq += 1;
        if self.params.mode == ArpMode::Chord {
            // Jeder Schritt spielt alle Tasten, die Oktave wechselt je Schritt.
            let oct = (seq % u64::from(self.params.octaves)) as usize;
            for p in list.iter().filter(|p| usize::from(p.oct) == oct) {
                self.start_note(*p, t, em);
            }
        } else {
            let l = list.len() as u64;
            let idx = match self.params.mode {
                ArpMode::Up | ArpMode::AsPlayed | ArpMode::Chord => seq % l,
                ArpMode::Down => l - 1 - seq % l,
                ArpMode::UpDown | ArpMode::DownUp => {
                    let p = if l == 1 {
                        0
                    } else {
                        let c = 2 * l - 2;
                        let q = seq % c;
                        if q < l { q } else { c - q }
                    };
                    if self.params.mode == ArpMode::UpDown {
                        p
                    } else {
                        l - 1 - p
                    }
                }
                ArpMode::Random => u64::from(self.next_random()) % l,
            };
            if let Some(p) = list.get(idx as usize) {
                self.start_note(*p, t, em);
            }
        }
        if self.sounding_n > 0 {
            let start = self.step_beat(n, step_len);
            let gate = f64::from(self.params.gate_pct) / 100.0 * step_len;
            let next = self.step_beat(n + 1, step_len);
            self.pending_off = Some((start + gate).min(next));
        }
    }

    /// Baut das Muster: Tasten nach Tonhoehe (AsPlayed: nach Anschlag), je Oktave, ohne Noten
    /// ueber 127. Gibt die Zahl der Eintraege zurueck.
    fn build_pattern(&self, pat: &mut [PatNote; MAX_PATTERN]) -> usize {
        let n = self.held_n.min(MAX_HELD);
        let mut order = [0usize; MAX_HELD];
        for (i, o) in order.iter_mut().enumerate() {
            *o = i;
        }
        if self.params.mode != ArpMode::AsPlayed {
            for i in 1..n {
                let mut j = i;
                while j > 0 && self.held[order[j - 1]].note > self.held[order[j]].note {
                    order.swap(j - 1, j);
                    j -= 1;
                }
            }
        }
        let mut k = 0;
        for oct in 0..self.params.octaves {
            for &o in order.iter().take(n) {
                let h = self.held[o];
                let note = u16::from(h.note) + 12 * u16::from(oct);
                if let (Ok(note), Some(slot)) = (u8::try_from(note), pat.get_mut(k))
                    && note <= 127
                {
                    *slot = PatNote {
                        note,
                        key: h.note,
                        velocity: h.velocity,
                        oct,
                    };
                    k += 1;
                }
            }
        }
        k
    }

    fn start_note(&mut self, p: PatNote, t: i64, em: &mut Emit<'_>) {
        if let Some(slot) = self.sounding.get_mut(self.sounding_n) {
            *slot = (p.key, p.note);
            self.sounding_n += 1;
            em.push(
                t,
                ArpKind::NoteOn {
                    note: p.note,
                    velocity: p.velocity,
                },
            );
        }
    }

    fn next_random(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }
}

/// Versatz in Samples ab Blockanfang, kleinere Werte als 0 werden nicht geklemmt.
fn beat_to_off(beat: f64, pos: f64, spb: f64) -> i64 {
    ((beat - pos) * spb).round() as i64
}

/// Ersetzt NaN durch einen Standardwert und begrenzt auf den Bereich.
fn clean(x: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { default } else { x.clamp(lo, hi) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// Bei 120 BPM und 48 kHz: 24000 Samples je Schlag, 6000 je Sechzehntel.
    const BPM: f64 = 120.0;
    const SPB: f64 = 24_000.0;

    /// Treiber, der Blocke fortlaufend rechnet und Ereignisse mit absoluter Samplezeit sammelt.
    struct Sim {
        arp: Arpeggiator,
        sample: u64,
        bpm: f64,
        log: Vec<(u64, ArpKind)>,
    }

    impl Sim {
        fn new(params: ArpParams) -> Self {
            let mut arp = Arpeggiator::new(SR);
            arp.set_params(&params);
            Self {
                arp,
                sample: 0,
                bpm: BPM,
                log: Vec::new(),
            }
        }

        fn spb(&self) -> f64 {
            f64::from(SR) * 60.0 / self.bpm
        }

        /// Ein Block mit Eingang (Versatz im Block).
        fn block(&mut self, len: usize, input: &[ArpEvent]) {
            let pos = self.sample as f64 / self.spb();
            let mut out = [ArpEvent {
                offset: 0,
                kind: ArpKind::NoteOff { note: 0 },
            }; 256];
            let n = self.arp.process(input, len, self.bpm, pos, &mut out);
            for e in &out[..n] {
                assert!(e.offset < len, "Versatz {} im Block {len}", e.offset);
                self.log.push((self.sample + e.offset as u64, e.kind));
            }
            assert_eq!(self.arp.dropped(), 0);
            self.sample += len as u64;
        }

        /// Rechnet bis zur Samplezeit `until` in Bloecken der Groesse `len`.
        fn run_until(&mut self, until: u64, len: usize) {
            while self.sample < until {
                let l = len.min((until - self.sample) as usize);
                self.block(l, &[]);
            }
        }

        fn ons(&self) -> Vec<(u64, u8)> {
            self.log
                .iter()
                .filter_map(|(t, k)| match k {
                    ArpKind::NoteOn { note, .. } => Some((*t, *note)),
                    ArpKind::NoteOff { .. } => None,
                })
                .collect()
        }

        fn offs(&self) -> Vec<(u64, u8)> {
            self.log
                .iter()
                .filter_map(|(t, k)| match k {
                    ArpKind::NoteOff { note } => Some((*t, *note)),
                    ArpKind::NoteOn { .. } => None,
                })
                .collect()
        }

        fn notes(&self) -> Vec<u8> {
            self.ons().into_iter().map(|(_, n)| n).collect()
        }
    }

    fn on(offset: usize, note: u8) -> ArpEvent {
        ArpEvent {
            offset,
            kind: ArpKind::NoteOn {
                note,
                velocity: 0.8,
            },
        }
    }

    fn off(offset: usize, note: u8) -> ArpEvent {
        ArpEvent {
            offset,
            kind: ArpKind::NoteOff { note },
        }
    }

    fn params(mode: ArpMode) -> ArpParams {
        ArpParams {
            mode,
            ..ArpParams::default()
        }
    }

    /// Akkord C E G (60 64 67) im ersten Block halten und bis `until` laufen lassen.
    fn run_chord(p: ArpParams, until: u64) -> Sim {
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 60), on(0, 64), on(0, 67)]);
        s.run_until(until, 512);
        s
    }

    #[test]
    fn up_plays_ascending_on_the_sixteenth_grid() {
        let s = run_chord(params(ArpMode::Up), 60_000);
        let ons = s.ons();
        let times: Vec<u64> = ons.iter().map(|o| o.0).collect();
        assert_eq!(times, (0..10).map(|k| k * 6000).collect::<Vec<_>>());
        assert_eq!(s.notes(), [60, 64, 67, 60, 64, 67, 60, 64, 67, 60]);
    }

    #[test]
    fn onsets_are_exact_for_any_block_size() {
        for len in [1usize, 7, 64, 480, 509, 512, 1000, 6000, 6001, 20_000] {
            let mut s = Sim::new(params(ArpMode::Up));
            s.block(len.min(1), &[on(0, 60), on(0, 64), on(0, 67)]);
            s.run_until(120_000, len);
            let times: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
            let want: Vec<u64> = (0..20).map(|k| k * 6000).collect();
            assert_eq!(times, want, "Blockgroesse {len}");
            assert_eq!(s.notes()[..4], [60, 64, 67, 60], "Blockgroesse {len}");
        }
    }

    #[test]
    fn step_on_the_last_sample_of_a_block_is_not_lost_or_doubled() {
        // Blockgrenze genau vor, auf und nach dem Rasterpunkt 6000.
        for boundary in [5999u64, 6000, 6001] {
            let mut s = Sim::new(params(ArpMode::Up));
            s.block(1, &[on(0, 60)]);
            s.run_until(boundary, 1000);
            s.run_until(7000, 1000);
            let times: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
            assert_eq!(times, [0, 6000], "Grenze {boundary}");
        }
    }

    #[test]
    fn all_rates_have_the_right_spacing() {
        let cases = [
            (ArpRate::Quarter, 24_000.0),
            (ArpRate::Eighth, 12_000.0),
            (ArpRate::Sixteenth, 6000.0),
            (ArpRate::ThirtySecond, 3000.0),
            (ArpRate::QuarterTriplet, 16_000.0),
            (ArpRate::EighthTriplet, 8000.0),
            (ArpRate::SixteenthTriplet, 4000.0),
            (ArpRate::ThirtySecondTriplet, 2000.0),
            (ArpRate::QuarterDotted, 36_000.0),
            (ArpRate::EighthDotted, 18_000.0),
            (ArpRate::SixteenthDotted, 9000.0),
            (ArpRate::ThirtySecondDotted, 4500.0),
        ];
        for (rate, spacing) in cases {
            let mut s = Sim::new(ArpParams {
                rate,
                ..ArpParams::default()
            });
            s.block(100, &[on(0, 60)]);
            s.run_until(200_000, 333);
            let times: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
            assert!(times.len() >= 4, "{rate:?}");
            for (k, t) in times.iter().enumerate() {
                assert_eq!(
                    *t,
                    (k as f64 * spacing).round() as u64,
                    "{rate:?} Schritt {k}"
                );
            }
        }
    }

    #[test]
    fn tempo_follows_the_host_bpm() {
        let mut s = Sim::new(ArpParams::default());
        s.bpm = 90.0;
        s.block(100, &[on(0, 60)]);
        s.run_until(40_000, 256);
        let spacing = (48_000.0 * 60.0 / 90.0 * 0.25_f64).round() as u64;
        let times: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
        assert_eq!(times[1] - times[0], spacing);
        assert_eq!(times[2] - times[1], spacing);
    }

    #[test]
    fn grid_is_locked_to_the_song_position() {
        // Block beginnt bei Schlag 0,1, der naechste Rasterpunkt ist Schlag 0,25.
        let mut arp = Arpeggiator::new(SR);
        arp.set_params(&ArpParams::default());
        let mut out = [off(0, 0); 64];
        let n = arp.process(&[on(0, 60)], 24_000, BPM, 0.1, &mut out);
        let first = out[..n]
            .iter()
            .find(|e| matches!(e.kind, ArpKind::NoteOn { .. }))
            .map(|e| e.offset);
        assert_eq!(first, Some((0.15 * SPB).round() as usize));
    }

    #[test]
    fn key_pressed_mid_block_waits_for_the_next_grid_point() {
        let mut s = Sim::new(params(ArpMode::Up));
        s.block(2000, &[]);
        s.block(8000, &[on(1000, 60)]);
        // Taste bei 3000, naechster Rasterpunkt 6000.
        assert_eq!(s.ons()[0], (6000, 60));
    }

    #[test]
    fn down_updown_downup_asplayed_chord() {
        let up_down = run_chord(params(ArpMode::UpDown), 60_000).notes();
        assert_eq!(up_down[..8], [60, 64, 67, 64, 60, 64, 67, 64]);
        let down = run_chord(params(ArpMode::Down), 60_000).notes();
        assert_eq!(down[..4], [67, 64, 60, 67]);
        let down_up = run_chord(params(ArpMode::DownUp), 60_000).notes();
        assert_eq!(down_up[..8], [67, 64, 60, 64, 67, 64, 60, 64]);

        let mut s = Sim::new(params(ArpMode::AsPlayed));
        s.block(512, &[on(0, 67), on(10, 60), on(20, 64)]);
        s.run_until(30_000, 512);
        assert_eq!(s.notes()[..4], [67, 60, 64, 67]);

        let chord = run_chord(params(ArpMode::Chord), 20_000);
        let ons = chord.ons();
        assert_eq!(&ons[..3], &[(0, 60), (0, 64), (0, 67)]);
        assert_eq!(&ons[3..6], &[(6000, 60), (6000, 64), (6000, 67)]);
        assert_eq!(chord.offs().len(), 9);
    }

    #[test]
    fn single_note_updown_and_two_notes() {
        let mut s = Sim::new(params(ArpMode::UpDown));
        s.block(512, &[on(0, 60)]);
        s.run_until(30_000, 512);
        assert!(s.notes().iter().all(|n| *n == 60));
        let mut s = Sim::new(params(ArpMode::UpDown));
        s.block(512, &[on(0, 60), on(0, 64)]);
        s.run_until(40_000, 512);
        assert_eq!(s.notes()[..6], [60, 64, 60, 64, 60, 64]);
    }

    #[test]
    fn octave_range_extends_the_pattern() {
        let mut p = params(ArpMode::Up);
        p.octaves = 2;
        let s = run_chord(p, 40_000);
        assert_eq!(s.notes()[..7], [60, 64, 67, 72, 76, 79, 60]);
        p.octaves = 4;
        let s = run_chord(p, 80_000);
        assert_eq!(s.notes()[9], 60 + 36);
        assert_eq!(s.notes()[11], 67 + 36);
        assert_eq!(s.notes()[12], 60);
    }

    #[test]
    fn notes_above_127_are_skipped() {
        let mut p = params(ArpMode::Up);
        p.octaves = 4;
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 120), on(0, 100)]);
        s.run_until(150_000, 512);
        let notes = s.notes();
        assert!(notes.iter().all(|n| *n <= 127));
        // 100, 120, 112, dann 124 (100+24), 132 faellt weg.
        assert_eq!(notes[..5], [100, 120, 112, 124, 100]);
    }

    #[test]
    fn octave_param_is_clamped() {
        let mut p = params(ArpMode::Up);
        p.octaves = 9;
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 40)]);
        s.run_until(50_000, 512);
        assert_eq!(s.notes()[..5], [40, 52, 64, 76, 40]);
        p.octaves = 0;
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 40)]);
        s.run_until(20_000, 512);
        assert_eq!(s.notes()[..2], [40, 40]);
    }

    #[test]
    fn random_is_deterministic_and_stays_in_the_held_set() {
        let a = run_chord(params(ArpMode::Random), 300_000).notes();
        let b = run_chord(params(ArpMode::Random), 300_000).notes();
        assert_eq!(a, b);
        assert!(a.iter().all(|n| [60, 64, 67].contains(n)));
        for n in [60, 64, 67] {
            assert!(a.contains(&n));
        }
        // Nicht einfach aufsteigend.
        assert_ne!(a[..6], [60, 64, 67, 60, 64, 67]);
        let mut s = Sim::new(params(ArpMode::Random));
        s.arp.set_seed(12345);
        s.block(512, &[on(0, 60), on(0, 64), on(0, 67)]);
        s.run_until(300_000, 512);
        assert_ne!(s.notes(), a);
    }

    #[test]
    fn gate_sets_the_note_length() {
        for (gate, len) in [(25.0, 1500u64), (50.0, 3000), (100.0, 6000)] {
            let p = ArpParams {
                gate_pct: gate,
                ..ArpParams::default()
            };
            let s = run_chord(p, 30_000);
            let ons = s.ons();
            let offs = s.offs();
            for k in 0..4 {
                assert_eq!(offs[k].0, ons[k].0 + len, "Gate {gate}");
                assert_eq!(offs[k].1, ons[k].1);
            }
        }
    }

    #[test]
    fn full_gate_ends_before_the_next_start_at_the_same_sample() {
        let p = ArpParams {
            gate_pct: 100.0,
            ..ArpParams::default()
        };
        let s = run_chord(p, 20_000);
        let at_6000: Vec<&ArpKind> = s
            .log
            .iter()
            .filter(|(t, _)| *t == 6000)
            .map(|(_, k)| k)
            .collect();
        assert!(matches!(at_6000[0], ArpKind::NoteOff { note: 60 }));
        assert!(matches!(at_6000[1], ArpKind::NoteOn { note: 64, .. }));
    }

    #[test]
    fn swing_delays_every_second_step() {
        let mut p = ArpParams {
            swing_pct: 50.0,
            ..ArpParams::default()
        };
        let s = run_chord(p, 40_000);
        let times: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
        // Verzoegerung = 50 % * 0,5 * 6000 = 1500.
        assert_eq!(times[..5], [0, 7500, 12_000, 19_500, 24_000]);
        // Gate bleibt eine Schrittlaenge, ueberlappt nie den naechsten Schritt.
        p.gate_pct = 100.0;
        p.swing_pct = 100.0;
        let s = run_chord(p, 40_000);
        let ons = s.ons();
        let offs = s.offs();
        for k in 0..5 {
            assert!(offs[k].0 <= ons[k + 1].0);
            assert!(offs[k].0 > ons[k].0);
        }
    }

    #[test]
    fn swing_timing_is_exact_across_block_sizes() {
        let p = ArpParams {
            swing_pct: 66.0,
            ..ArpParams::default()
        };
        let mut reference = None;
        for len in [1usize, 97, 512, 6000, 8191] {
            let mut s = Sim::new(p);
            s.block(1, &[on(0, 60)]);
            s.run_until(100_000, len);
            let t: Vec<u64> = s.ons().iter().map(|o| o.0).collect();
            match &reference {
                None => reference = Some(t),
                Some(r) => assert_eq!(&t, r, "Blockgroesse {len}"),
            }
        }
    }

    #[test]
    fn velocity_comes_from_the_held_key() {
        let mut s = Sim::new(params(ArpMode::Up));
        s.block(
            512,
            &[
                ArpEvent {
                    offset: 0,
                    kind: ArpKind::NoteOn {
                        note: 60,
                        velocity: 0.25,
                    },
                },
                on(0, 64),
            ],
        );
        s.run_until(10_000, 512);
        assert!(matches!(
            s.log[0].1,
            ArpKind::NoteOn { note: 60, velocity } if (velocity - 0.25).abs() < 1e-6
        ));
    }

    #[test]
    fn releasing_the_last_key_ends_the_note_at_once() {
        let mut s = Sim::new(params(ArpMode::Up));
        s.block(512, &[on(0, 60)]);
        // Taste loslassen bei Sample 512, mitten in der Tonlaenge (0 bis 3000).
        s.block(1000, &[off(0, 60)]);
        s.run_until(30_000, 512);
        assert_eq!(s.offs()[0], (512, 60));
        assert_eq!(s.ons().len(), 1);
        assert_eq!(s.arp.sounding_count(), 0);
        assert_eq!(s.arp.held_count(), 0);
    }

    #[test]
    fn releasing_one_of_several_keys_ends_only_its_note() {
        let mut s = Sim::new(params(ArpMode::Chord));
        s.block(512, &[on(0, 60), on(0, 64)]);
        s.block(512, &[off(100, 64)]);
        assert_eq!(s.offs(), [(612, 64)]);
        s.run_until(7000, 512);
        let ons = s.ons();
        assert_eq!(ons[2], (6000, 60));
        assert_eq!(ons.len(), 3);
    }

    #[test]
    fn mode_change_ends_sounding_notes_at_offset_zero() {
        let mut s = Sim::new(params(ArpMode::Chord));
        s.block(512, &[on(0, 60), on(0, 64), on(0, 67)]);
        assert_eq!(s.arp.sounding_count(), 3);
        s.arp.set_params(&params(ArpMode::Up));
        s.block(512, &[]);
        let offs = s.offs();
        assert_eq!(offs.len(), 3);
        assert!(offs.iter().all(|o| o.0 == 512));
        assert_eq!(s.arp.sounding_count(), 0);
        // Danach geht es im neuen Modus weiter.
        s.run_until(20_000, 512);
        assert_eq!(s.notes()[3..6], [60, 64, 67]);
    }

    #[test]
    fn stop_releases_everything_and_forgets_keys() {
        let mut s = Sim::new(params(ArpMode::Chord));
        s.block(512, &[on(0, 60), on(0, 64)]);
        let mut out = [off(0, 0); 8];
        let n = s.arp.stop(&mut out);
        assert_eq!(n, 2);
        assert!(out[..n].iter().all(|e| e.offset == 0));
        assert_eq!(s.arp.held_count(), 0);
        assert_eq!(s.arp.sounding_count(), 0);
        s.run_until(30_000, 512);
        assert_eq!(s.ons().len(), 2);
    }

    #[test]
    fn position_jump_ends_notes_and_resyncs() {
        let mut arp = Arpeggiator::new(SR);
        arp.set_params(&ArpParams::default());
        let mut out = [off(0, 0); 64];
        arp.process(&[on(0, 60)], 512, BPM, 0.0, &mut out);
        assert_eq!(arp.sounding_count(), 1);
        // Sprung auf Schlag 8,05: Note Aus bei 0, naechster Schritt bei 8,25.
        let n = arp.process(&[], 20_000, BPM, 8.05, &mut out);
        assert_eq!(out[0].kind, ArpKind::NoteOff { note: 60 });
        assert_eq!(out[0].offset, 0);
        let first_on = out[..n]
            .iter()
            .find(|e| matches!(e.kind, ArpKind::NoteOn { .. }))
            .map(|e| e.offset);
        assert_eq!(first_on, Some((0.2 * SPB).round() as usize));
    }

    #[test]
    fn tempo_change_between_blocks_is_not_a_jump() {
        let mut s = Sim::new(ArpParams::default());
        s.block(512, &[on(0, 60)]);
        let mut pos = 512.0 / SPB;
        let mut out = [off(0, 0); 64];
        let mut total_offs = 0;
        // Tempo wechselt, Position laeuft musikalisch weiter.
        for bpm in [120.0, 140.0, 100.0, 100.0] {
            let n = s.arp.process(&[], 512, bpm, pos, &mut out);
            total_offs += out[..n]
                .iter()
                .filter(|e| matches!(e.kind, ArpKind::NoteOff { .. }))
                .count();
            pos += 512.0 / (f64::from(SR) * 60.0 / bpm);
        }
        // Keine Note Aus durch Sprung bei Versatz 0 ausser regulaeren Gate Enden.
        assert!(total_offs <= 1);
    }

    #[test]
    fn latch_keeps_notes_after_release_and_replaces_on_new_grip() {
        let mut p = params(ArpMode::Up);
        p.latch = true;
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 60), on(0, 64), off(100, 60), off(100, 64)]);
        s.run_until(20_000, 512);
        assert_eq!(s.notes()[..4], [60, 64, 60, 64]);
        assert_eq!(s.arp.held_count(), 2);
        // Neuer Griff nach dem Loslassen ersetzt den alten.
        s.block(512, &[on(0, 72)]);
        s.run_until(50_000, 512);
        let tail = &s.notes()[s.notes().len() - 3..];
        assert_eq!(tail, [72, 72, 72]);
        // Weitere Taste dazu, solange eine gedrueckt ist, ergaenzt.
        s.block(512, &[on(0, 76)]);
        assert_eq!(s.arp.held_count(), 2);
    }

    #[test]
    fn latch_off_releases_unheld_keys_and_ends_notes() {
        let mut p = params(ArpMode::Up);
        p.latch = true;
        let mut s = Sim::new(p);
        s.block(512, &[on(0, 60), off(10, 60)]);
        s.run_until(3000, 512);
        assert!(s.arp.sounding_count() <= 1);
        p.latch = false;
        s.arp.set_params(&p);
        s.block(512, &[]);
        assert_eq!(s.arp.held_count(), 0);
        assert_eq!(s.arp.sounding_count(), 0);
        let before = s.ons().len();
        s.run_until(40_000, 512);
        assert_eq!(s.ons().len(), before);
    }

    #[test]
    fn no_held_keys_means_silence() {
        let mut s = Sim::new(ArpParams::default());
        s.run_until(50_000, 512);
        assert!(s.log.is_empty());
        s.block(512, &[off(0, 60)]);
        assert!(s.log.is_empty());
    }

    #[test]
    fn duplicate_note_on_does_not_duplicate_key() {
        let mut s = Sim::new(params(ArpMode::Up));
        s.block(512, &[on(0, 60), on(5, 60)]);
        assert_eq!(s.arp.held_count(), 1);
    }

    #[test]
    fn more_than_max_held_keys_are_ignored() {
        let mut s = Sim::new(params(ArpMode::Chord));
        let input: Vec<ArpEvent> = (0..40).map(|k| on(0, 30 + k as u8)).collect();
        let mut out = [off(0, 0); 256];
        let n = s.arp.process(&input, 512, BPM, 0.0, &mut out);
        assert_eq!(s.arp.held_count(), MAX_HELD);
        assert_eq!(n, MAX_HELD);
    }

    #[test]
    fn small_output_buffer_drops_events_without_panic() {
        let mut arp = Arpeggiator::new(SR);
        arp.set_params(&params(ArpMode::Chord));
        let mut out = [off(0, 0); 2];
        let n = arp.process(&[on(0, 60), on(0, 64), on(0, 67)], 512, BPM, 0.0, &mut out);
        assert_eq!(n, 2);
        assert_eq!(arp.dropped(), 1);
    }

    #[test]
    fn hostile_inputs_do_not_panic() {
        let mut arp = Arpeggiator::new(f32::NAN);
        arp.set_params(&ArpParams {
            mode: ArpMode::Random,
            rate: ArpRate::ThirtySecondTriplet,
            octaves: 200,
            gate_pct: f32::NAN,
            swing_pct: f32::INFINITY,
            latch: false,
        });
        let mut out = [off(0, 0); 512];
        let ev = [
            ArpEvent {
                offset: usize::MAX,
                kind: ArpKind::NoteOn {
                    note: 255,
                    velocity: f32::NAN,
                },
            },
            off(7, 200),
        ];
        for (bpm, pos) in [
            (f64::NAN, f64::NAN),
            (0.0, -5.0),
            (1e9, 1e300),
            (-3.0, f64::INFINITY),
            (120.0, 0.0),
        ] {
            arp.process(&ev, 4096, bpm, pos, &mut out);
            arp.process(&[], 0, bpm, pos, &mut out);
        }
        arp.stop(&mut out);
    }

    /// Zufallsfolgen mit Moduswechseln: jede Note An bekommt ein Note Aus, nichts bleibt haengen.
    #[test]
    fn no_stuck_notes_under_random_play() {
        let modes = [
            ArpMode::Up,
            ArpMode::Down,
            ArpMode::UpDown,
            ArpMode::DownUp,
            ArpMode::Random,
            ArpMode::AsPlayed,
            ArpMode::Chord,
        ];
        let mut rng = 0x1234_5678u32;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng
        };
        for latch in [false, true] {
            let mut p = ArpParams {
                latch,
                octaves: 3,
                swing_pct: 40.0,
                gate_pct: 90.0,
                ..ArpParams::default()
            };
            let mut s = Sim::new(p);
            let mut down = [false; 128];
            for _ in 0..600 {
                let len = 1 + (next() % 3000) as usize;
                let mut ev: Vec<ArpEvent> = Vec::new();
                for _ in 0..(next() % 4) {
                    let note = 48 + (next() % 24) as u8;
                    // Eine Taste hoechstens einmal je Block, sonst vertauscht das Sortieren An und Aus.
                    if ev.iter().any(|e| match e.kind {
                        ArpKind::NoteOn { note: n, .. } | ArpKind::NoteOff { note: n } => n == note,
                    }) {
                        continue;
                    }
                    let at = (next() as usize) % len;
                    if down[usize::from(note)] {
                        ev.push(off(at, note));
                        down[usize::from(note)] = false;
                    } else {
                        ev.push(on(at, note));
                        down[usize::from(note)] = true;
                    }
                }
                ev.sort_by_key(|e| e.offset);
                if next() % 8 == 0 {
                    p.mode = modes[(next() % 7) as usize];
                    p.octaves = 1 + (next() % 4) as u8;
                    s.arp.set_params(&p);
                }
                s.block(len, &ev);
            }
            // Alle Tasten loslassen, Latch aus, Gate auslaufen lassen.
            let ev: Vec<ArpEvent> = (0..128u8)
                .filter(|n| down[usize::from(*n)])
                .map(|n| off(0, n))
                .collect();
            s.block(16, &ev);
            p.latch = false;
            s.arp.set_params(&p);
            s.run_until(s.sample + 200_000, 777);
            assert_eq!(s.arp.sounding_count(), 0, "latch {latch}");
            assert_eq!(s.arp.held_count(), 0, "latch {latch}");
            // Bilanz je Note: Noten An minus Noten Aus ist nie negativ und am Ende 0.
            let mut bal = [0i32; 256];
            for (_, k) in &s.log {
                match k {
                    ArpKind::NoteOn { note, .. } => bal[usize::from(*note)] += 1,
                    ArpKind::NoteOff { note } => {
                        bal[usize::from(*note)] -= 1;
                        assert!(bal[usize::from(*note)] >= 0, "Aus ohne An, Note {note}");
                    }
                }
            }
            assert!(
                bal.iter().all(|b| *b == 0),
                "haengende Noten, latch {latch}"
            );
        }
    }
}
