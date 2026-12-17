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

/// Arpeggiator mit fester Groesse, ohne Allokation nach `new`.
#[derive(Clone, Debug)]
pub struct Arpeggiator;

impl Arpeggiator {
    /// Neuer Arpeggiator mit Standardwerten.
    pub fn new(_sample_rate: f32) -> Self {
        Self
    }

    /// Setzt die Einstellungen.
    pub fn set_params(&mut self, _params: &ArpParams) {}

    /// Setzt den Seed des Zufallsgenerators.
    pub fn set_seed(&mut self, _seed: u32) {}

    /// Verlorene Ausgangsereignisse.
    pub fn dropped(&self) -> usize {
        0
    }

    /// Gehaltene Tasten.
    pub fn held_count(&self) -> usize {
        0
    }

    /// Klingende Ausgangsnoten.
    pub fn sounding_count(&self) -> usize {
        0
    }

    /// Stopp.
    pub fn stop(&mut self, _out: &mut [ArpEvent]) -> usize {
        0
    }

    /// Verarbeitet einen Block.
    pub fn process(
        &mut self,
        _input: &[ArpEvent],
        _block_len: usize,
        _bpm: f64,
        _pos_beats: f64,
        _out: &mut [ArpEvent],
    ) -> usize {
        0
    }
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
            let mut p = ArpParams::default();
            p.gate_pct = gate;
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
        let mut p = ArpParams::default();
        p.gate_pct = 100.0;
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
        let mut p = ArpParams::default();
        p.swing_pct = 50.0;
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
        let mut p = ArpParams::default();
        p.swing_pct = 66.0;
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
            let mut p = ArpParams::default();
            p.latch = latch;
            p.octaves = 3;
            p.swing_pct = 40.0;
            p.gate_pct = 90.0;
            let mut s = Sim::new(p);
            let mut down = [false; 128];
            for _ in 0..600 {
                let len = 1 + (next() % 3000) as usize;
                let mut ev = Vec::new();
                for _ in 0..(next() % 4) {
                    let note = 48 + (next() % 24) as u8;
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
