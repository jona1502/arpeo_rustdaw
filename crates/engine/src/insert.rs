//! Insert Ketten fuer Spuren und Master.
//!
//! Jede Spur und der Master haben eine Kette mit `INSERT_SLOTS` Plaetzen. Jeder Platz haelt
//! von jeder Effektart eine fertig gebaute Instanz (`ParametricEq`, `Delay`, `Reverb`,
//! `Limiter`) und merkt sich nur, welche davon klingt (`kind`). Das Umschalten der Art ist
//! deshalb ein Index Wechsel plus `reset` der neuen Instanz (Puffer mit Nullen fuellen), im
//! Audio Thread wird weder allokiert noch ein `Box<dyn Effect>` gebaut. Der Preis ist
//! Speicher: ein Delay mit 2 s Puffer und ein Hall liegen in jedem Platz bereit, bei der
//! Demo (3 Spuren plus Master, je 4 Plaetze) rund 12 MB bei 48 kHz. Das ist beim Start
//! einmalig und fuer eine DAW unkritisch.
//!
//! Die Reihenfolge der Plaetze ist die Reihenfolge der Bearbeitung, leere Plaetze und
//! uebersprungene (Bypass) Plaetze kosten nichts und lassen das Signal bitgleich.
//!
//! Parametertabelle (`param` in `set_param`, Werte wie in `rustdaw_dsp`, dort geklemmt):
//!
//! | Art     | param   | Bedeutung                                              |
//! |---------|---------|--------------------------------------------------------|
//! | Eq      | 0..=14  | Band `param / 3`, Feld `param % 3`: 0 Frequenz in Hz,  |
//! |         |         | 1 Guete Q, 2 Gain in dB (Baender 0 bis 4)              |
//! | Eq      | 15..=19 | Band `param - 15` ein (Wert ab 0.5) oder aus           |
//! | Delay   | 0       | Zeit in ms (0 bis 2000)                                |
//! | Delay   | 1       | Rueckkopplung (0 bis 0.95)                             |
//! | Delay   | 2       | Mischung (0 trocken bis 1 nur Effekt)                  |
//! | Delay   | 3       | Ping Pong ein (Wert ab 0.5) oder aus                   |
//! | Delay   | 4       | Daempfung in Hz (100 bis 20000)                        |
//! | Reverb  | 0       | Raumgroesse (0 bis 1)                                  |
//! | Reverb  | 1       | Daempfung (0 bis 1)                                    |
//! | Reverb  | 2       | Breite (0 bis 1)                                       |
//! | Reverb  | 3       | Mischung (0 trocken bis 1 nur Hall)                    |
//! | Reverb  | 4       | Vorverzoegerung in ms (0 bis 200)                      |
//! | Limiter | 0       | Obergrenze in dBFS (-60 bis 0)                         |
//! | Limiter | 1       | Rueckstellzeit in ms (1 bis 2000)                      |
//!
//! Ein `param` jenseits der Tabelle, ein Platz ausserhalb der Kette, ein leerer Platz und
//! ein nicht endlicher Wert werden ignoriert. Parameter gelten fuer die gerade gewaehlte Art,
//! die anderen Instanzen im Platz behalten ihre Werte fuer den Fall, dass man zurueckschaltet.
//! Der Limiter als Insert hat seine Vorausschau Latenz (1 ms), sie wird nicht ausgeglichen.

use rustdaw_dsp::delay::Delay;
use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::eq::{NUM_BANDS, ParametricEq};
use rustdaw_dsp::limiter::Limiter;
use rustdaw_dsp::reverb::Reverb;

/// Plaetze je Kette.
pub const INSERT_SLOTS: usize = 4;
/// Laengster Delay Puffer in Millisekunden.
const DELAY_MAX_MS: f32 = 2000.0;
/// Vorausschau des Insert Limiters in Millisekunden.
const LIMITER_LOOKAHEAD_MS: f32 = 1.0;

/// Art eines Effekts in einem Insert Platz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertKind {
    Eq,
    Delay,
    Reverb,
    Limiter,
}

impl InsertKind {
    /// Anzahl gueltiger `param` Werte dieser Art (0 bis `param_count() - 1`).
    pub fn param_count(self) -> u8 {
        match self {
            Self::Eq => (NUM_BANDS * 4) as u8,
            Self::Delay | Self::Reverb => 5,
            Self::Limiter => 2,
        }
    }
}

/// Wohin ein Insert Befehl zielt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertTarget {
    Track(usize),
    Master,
}

/// Eine fertig gebaute Effekt Instanz fuer einen Insert Platz (Stub, Umsetzung im naechsten Commit).
pub struct InsertFx {
    _private: (),
}

impl InsertFx {
    /// Baut eine Instanz der Art, hier wird allokiert (nicht im Audio Thread).
    pub fn new(_kind: InsertKind, _sample_rate: f32) -> Self {
        todo!("implemented in next commit")
    }

    /// Art der Instanz.
    pub fn kind(&self) -> InsertKind {
        todo!("implemented in next commit")
    }
}

/// Ein Platz: je eine Instanz jeder Art, `kind` waehlt die klingende.
struct InsertSlot {
    kind: Option<InsertKind>,
    bypass: bool,
    eq: ParametricEq,
    delay: Delay,
    reverb: Reverb,
    limiter: Limiter,
}

impl InsertSlot {
    fn new(sample_rate: f32) -> Self {
        Self {
            kind: None,
            bypass: false,
            eq: ParametricEq::new(sample_rate),
            delay: Delay::new(sample_rate, sample_rate, DELAY_MAX_MS),
            reverb: Reverb::new(sample_rate, sample_rate),
            limiter: Limiter::new(sample_rate, sample_rate, LIMITER_LOOKAHEAD_MS),
        }
    }

    /// Loescht den Zustand der klingenden Instanz (Fahnen, Filterspeicher).
    fn reset_active(&mut self) {
        match self.kind {
            Some(InsertKind::Eq) => self.eq.reset(),
            Some(InsertKind::Delay) => self.delay.reset(),
            Some(InsertKind::Reverb) => self.reverb.reset(),
            Some(InsertKind::Limiter) => self.limiter.reset(),
            None => {}
        }
    }
}

/// Feste Kette von `INSERT_SLOTS` Plaetzen, komplett im Konstruktor angelegt.
pub struct InsertChain {
    slots: [InsertSlot; INSERT_SLOTS],
}

impl InsertChain {
    /// Baut die Kette, hier wird allokiert (nicht im Audio Thread).
    pub fn new(sample_rate: f32) -> Self {
        Self {
            slots: std::array::from_fn(|_| InsertSlot::new(sample_rate)),
        }
    }

    /// Art des Platzes, `None` bei leerem Platz oder Index ausserhalb.
    pub fn kind(&self, slot: usize) -> Option<InsertKind> {
        self.slots.get(slot).and_then(|s| s.kind)
    }

    /// Ob der Platz im Bypass steht.
    pub fn bypassed(&self, slot: usize) -> bool {
        self.slots.get(slot).is_some_and(|s| s.bypass)
    }

    /// Setzt eine fertig gebaute Instanz in den Platz (Stub). Gibt zurueck, was nicht mehr
    /// gebraucht wird: die alte Instanz, oder die neue bei unbekanntem Platz und gleicher Art.
    #[allow(clippy::boxed_local)] // Stub, wird im naechsten Commit umgesetzt
    pub fn install(&mut self, _slot: usize, _fx: Box<InsertFx>) -> Option<Box<InsertFx>> {
        todo!("implemented in next commit")
    }

    /// Leert den Platz (Stub) und gibt die alte Instanz zurueck.
    pub fn clear(&mut self, _slot: usize) -> Option<Box<InsertFx>> {
        todo!("implemented in next commit")
    }

    /// Waehlt die Art des Platzes, `None` leert ihn. Eine neue Art startet mit leerem
    /// Zustand, dieselbe Art noch einmal aendert nichts. Der Bypass bleibt erhalten.
    pub fn set_kind(&mut self, slot: usize, kind: Option<InsertKind>) {
        if let Some(s) = self.slots.get_mut(slot).filter(|s| s.kind != kind) {
            s.kind = kind;
            s.reset_active();
        }
    }

    /// Schaltet den Bypass. Beim Zurueckschalten startet der Effekt mit leerem Zustand,
    /// damit keine alte Fahne wieder auftaucht.
    pub fn set_bypass(&mut self, slot: usize, bypass: bool) {
        if let Some(s) = self.slots.get_mut(slot) {
            if s.bypass && !bypass {
                s.reset_active();
            }
            s.bypass = bypass;
        }
    }

    /// Setzt einen Parameter der klingenden Art, siehe Tabelle in der Moduldoku. Liefert
    /// `true`, wenn der Wert angenommen wurde.
    pub fn set_param(&mut self, slot: usize, param: u8, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let Some(s) = self.slots.get_mut(slot) else {
            return false;
        };
        let Some(kind) = s.kind.filter(|k| param < k.param_count()) else {
            return false;
        };
        match kind {
            InsertKind::Eq => {
                if let Some(band) = param.checked_sub(15) {
                    s.eq.set_enabled(usize::from(band), value >= 0.5);
                } else {
                    let index = usize::from(param / 3);
                    let Some(mut b) = s.eq.band(index) else {
                        return false;
                    };
                    match param % 3 {
                        0 => b.freq = value,
                        1 => b.q = value,
                        _ => b.gain_db = value,
                    }
                    s.eq.set_band(index, b);
                }
            }
            InsertKind::Delay => match param {
                0 => s.delay.set_time_ms(value),
                1 => s.delay.set_feedback(value),
                2 => s.delay.set_mix(value),
                3 => s.delay.set_ping_pong(value >= 0.5),
                _ => s.delay.set_damping_hz(value),
            },
            InsertKind::Reverb => match param {
                0 => s.reverb.set_room_size(value),
                1 => s.reverb.set_damping(value),
                2 => s.reverb.set_width(value),
                3 => s.reverb.set_mix(value),
                _ => s.reverb.set_predelay_ms(value),
            },
            InsertKind::Limiter => match param {
                0 => s.limiter.set_ceiling_db(value),
                _ => s.limiter.set_release_ms(value),
            },
        }
        true
    }

    /// Schickt das Signal der Reihe nach durch alle Plaetze, die belegt und nicht im Bypass
    /// sind. Eine leere Kette fasst die Puffer nicht an.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for s in self.slots.iter_mut().filter(|s| !s.bypass) {
            match s.kind {
                Some(InsertKind::Eq) => s.eq.process(left, right),
                Some(InsertKind::Delay) => s.delay.process(left, right),
                Some(InsertKind::Reverb) => s.reverb.process(left, right),
                Some(InsertKind::Limiter) => s.limiter.process(left, right),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / SR).sin() * 0.5)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Verarbeitet `input` in Bloecken von 256 Frames, beide Kanaele gleich.
    fn run(chain: &mut InsertChain, input: &[f32]) -> Vec<f32> {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (bl, br) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            chain.process(bl, br);
        }
        l
    }

    #[test]
    fn empty_chain_is_bit_identical() {
        let mut chain = InsertChain::new(SR);
        let input = sine(440.0, 2048);
        let out = run(&mut chain, &input);
        assert!(
            input
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn eq_slot_cuts_its_band_only() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Eq));
        // Band 2 (Peak, 1500 Hz): param 6 Frequenz, 7 Q, 8 Gain.
        assert!(chain.set_param(0, 6, 1500.0));
        assert!(chain.set_param(0, 7, 2.0));
        assert!(chain.set_param(0, 8, -18.0));
        let at = |chain: &mut InsertChain, f: f32| {
            let out = run(chain, &sine(f, 9600));
            rms(&out[4800..])
        };
        let dry = rms(&sine(1500.0, 4800));
        let cut = at(&mut chain, 1500.0);
        assert!(cut < dry * 0.3, "Band nicht abgesenkt: {cut} gegen {dry}");
        let far = at(&mut chain, 100.0);
        let dry_far = rms(&sine(100.0, 4800));
        assert!((far / dry_far - 1.0).abs() < 0.1, "{far} gegen {dry_far}");
    }

    #[test]
    fn delay_slot_echoes_at_the_set_time() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(1, Some(InsertKind::Delay));
        assert!(chain.set_param(1, 0, 100.0)); // 100 ms = 4800 Frames
        assert!(chain.set_param(1, 1, 0.0)); // keine Rueckkopplung
        assert!(chain.set_param(1, 2, 1.0)); // nur Effekt
        let mut input = vec![0.0f32; 12_000];
        input[0] = 1.0;
        let out = run(&mut chain, &input);
        let peak =
            out.iter().enumerate().fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            );
        assert!(peak.0.abs_diff(4800) <= 2, "Echo bei {}", peak.0);
        assert!(peak.1 > 0.4, "Echo zu leise: {}", peak.1);
        assert!(
            out[..4790].iter().all(|v| v.abs() < 1e-3),
            "Direktsignal bei Mischung 1"
        );
    }

    #[test]
    fn bypass_is_dry_and_resumes() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        chain.set_param(0, 2, 1.0);
        chain.set_bypass(0, true);
        assert!(chain.bypassed(0));
        let input = sine(300.0, 1024);
        let out = run(&mut chain, &input);
        assert!(
            input
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        chain.set_bypass(0, false);
        let out = run(&mut chain, &input);
        assert!(
            input.iter().zip(&out).any(|(a, b)| a != b),
            "wirkt nach Bypass nicht"
        );
    }

    #[test]
    fn unknown_slots_params_and_values_are_ignored() {
        let mut chain = InsertChain::new(SR);
        // Leerer Platz nimmt nichts an.
        assert!(!chain.set_param(0, 0, 1.0));
        for kind in [
            InsertKind::Eq,
            InsertKind::Delay,
            InsertKind::Reverb,
            InsertKind::Limiter,
        ] {
            chain.set_kind(0, Some(kind));
            let n = kind.param_count();
            assert!(chain.set_param(0, n - 1, 0.5), "{kind:?} letzter Parameter");
            assert!(!chain.set_param(0, n, 0.5), "{kind:?} jenseits der Tabelle");
            assert!(!chain.set_param(0, u8::MAX, 0.5));
            assert!(!chain.set_param(0, 0, f32::NAN));
            assert!(!chain.set_param(0, 0, f32::INFINITY));
        }
        assert!(!chain.set_param(INSERT_SLOTS, 0, 0.5));
        chain.set_kind(INSERT_SLOTS, Some(InsertKind::Eq));
        chain.set_bypass(INSERT_SLOTS, true);
        assert_eq!(chain.kind(INSERT_SLOTS), None);
        assert!(!chain.bypassed(INSERT_SLOTS));
    }

    #[test]
    fn param_table_sizes() {
        assert_eq!(InsertKind::Eq.param_count(), 20);
        assert_eq!(InsertKind::Delay.param_count(), 5);
        assert_eq!(InsertKind::Reverb.param_count(), 5);
        assert_eq!(InsertKind::Limiter.param_count(), 2);
    }

    #[test]
    fn switching_kind_clears_state_and_keeps_bypass() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        chain.set_param(0, 0, 50.0);
        chain.set_param(0, 2, 1.0);
        let mut burst = vec![0.0f32; 4800];
        burst[0] = 1.0;
        run(&mut chain, &burst);
        // Weg und zurueck: das Delay beginnt leer, die alte Fahne ist weg.
        chain.set_kind(0, Some(InsertKind::Eq));
        chain.set_kind(0, Some(InsertKind::Delay));
        let out = run(&mut chain, &vec![0.0f32; 4800]);
        assert!(out.iter().all(|v| v.abs() < 1e-6));
        chain.set_bypass(0, true);
        chain.set_kind(0, None);
        assert!(chain.bypassed(0));
        assert_eq!(chain.kind(0), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn install_returns_the_replaced_instance() {
        let mut chain = InsertChain::new(SR);
        let delay = Box::new(InsertFx::new(InsertKind::Delay, SR));
        assert!(chain.install(0, delay).is_none());
        assert_eq!(chain.kind(0), Some(InsertKind::Delay));
        let old = chain.install(0, Box::new(InsertFx::new(InsertKind::Eq, SR)));
        assert_eq!(old.map(|b| b.kind()), Some(InsertKind::Delay));
        assert_eq!(chain.kind(0), Some(InsertKind::Eq));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn install_of_same_kind_keeps_the_old_instance() {
        let mut chain = InsertChain::new(SR);
        chain.install(0, Box::new(InsertFx::new(InsertKind::Delay, SR)));
        chain.set_param(0, 2, 1.0);
        let spare = chain.install(0, Box::new(InsertFx::new(InsertKind::Delay, SR)));
        assert_eq!(spare.map(|b| b.kind()), Some(InsertKind::Delay));
        // Die alte Instanz klingt weiter, ihr Parameter (Mischung 1) ist noch da.
        let mut burst = vec![0.0f32; 4800];
        burst[0] = 1.0;
        let out = run(&mut chain, &burst);
        assert!(out[0].abs() < 1e-3, "Direktsignal bei Mischung 1");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn install_into_unknown_slot_hands_the_instance_back() {
        let mut chain = InsertChain::new(SR);
        let back = chain.install(INSERT_SLOTS, Box::new(InsertFx::new(InsertKind::Eq, SR)));
        assert_eq!(back.map(|b| b.kind()), Some(InsertKind::Eq));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clear_empties_the_slot_and_returns_the_instance() {
        let mut chain = InsertChain::new(SR);
        assert!(chain.clear(0).is_none());
        chain.install(0, Box::new(InsertFx::new(InsertKind::Reverb, SR)));
        let old = chain.clear(0);
        assert_eq!(old.map(|b| b.kind()), Some(InsertKind::Reverb));
        assert_eq!(chain.kind(0), None);
        assert!(chain.clear(INSERT_SLOTS).is_none());
    }
}
