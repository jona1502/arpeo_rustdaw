//! Zeitbasis des Songs: Ticks, Taktarten und die Tempo Karte.
//!
//! Die Zeit im Projekt läuft in ganzzahligen [`Tick`]s mit [`PPQ`] = 960 Ticks pro
//! Viertelnote. Sekunden und Takt/Zählzeit sind daraus abgeleitet und werden von der
//! [`TempoMap`] umgerechnet. Das Tempo ist zwischen zwei Punkten konstant, Rampen gibt es in
//! v1 nicht. Alle Funktionen sind panikfrei: ungültige Eingaben werden geklemmt, große Werte
//! sättigen statt zu überlaufen.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Ticks pro Viertelnote.
pub const PPQ: u64 = 960;

/// Kleinstes erlaubtes Tempo in Schlägen pro Minute.
pub const MIN_BPM: f64 = 20.0;

/// Größtes erlaubtes Tempo in Schlägen pro Minute.
pub const MAX_BPM: f64 = 400.0;

/// Tempo, das eine neue [`TempoMap`] und ungültige (nicht endliche) Eingaben bekommen.
pub const DEFAULT_BPM: f64 = 120.0;

/// Eine Zeitposition oder Länge in Ticks ([`PPQ`] Ticks pro Viertelnote).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

impl Tick {
    /// Der Anfang des Songs.
    pub const ZERO: Tick = Tick(0);

    /// Summe, die bei `u64::MAX` sättigt.
    #[must_use]
    pub fn saturating_add(self, other: Tick) -> Tick {
        Tick(self.0.saturating_add(other.0))
    }

    /// Differenz, die bei 0 sättigt.
    #[must_use]
    pub fn saturating_sub(self, other: Tick) -> Tick {
        Tick(self.0.saturating_sub(other.0))
    }
}

/// Fehler beim Aufbau einer [`TimeSig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSigError {
    /// Der Zähler ist 0.
    ZeroNumerator,
    /// Der Nenner ist keine Zweierpotenz von 1 bis 128.
    InvalidDenominator,
}

impl fmt::Display for TimeSigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::ZeroNumerator => "Der Zähler einer Taktart muss größer als 0 sein",
            Self::InvalidDenominator => {
                "Der Nenner einer Taktart muss eine Zweierpotenz von 1 bis 128 sein"
            }
        };
        f.write_str(text)
    }
}

impl std::error::Error for TimeSigError {}

/// Taktart, zum Beispiel 4/4 oder 7/8.
///
/// Die Felder sind privat, damit jede Taktart gültig ist: Zähler größer als 0, Nenner eine
/// Zweierpotenz von 1 bis 128. Die Zählzeit ist die Note des Nenners (in 7/8 ein Achtel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "TimeSigData")]
pub struct TimeSig {
    num: u8,
    den: u8,
}

/// Ungeprüfte Taktart aus einer Datei.
#[derive(Deserialize)]
struct TimeSigData {
    num: u8,
    den: u8,
}

impl TryFrom<TimeSigData> for TimeSig {
    type Error = TimeSigError;

    fn try_from(data: TimeSigData) -> Result<Self, TimeSigError> {
        Self::new(data.num, data.den)
    }
}

impl TimeSig {
    /// 4/4.
    pub const COMMON: TimeSig = TimeSig { num: 4, den: 4 };

    /// Legt eine Taktart an.
    ///
    /// # Errors
    ///
    /// [`TimeSigError::ZeroNumerator`] bei Zähler 0, [`TimeSigError::InvalidDenominator`],
    /// wenn der Nenner keine Zweierpotenz von 1 bis 128 ist.
    pub fn new(num: u8, den: u8) -> Result<Self, TimeSigError> {
        if num == 0 {
            return Err(TimeSigError::ZeroNumerator);
        }
        // Eine Zweierpotenz in u8 ist höchstens 128, 0 ist keine.
        if !den.is_power_of_two() {
            return Err(TimeSigError::InvalidDenominator);
        }
        Ok(Self { num, den })
    }

    /// Der Zähler: Zählzeiten pro Takt.
    #[must_use]
    pub fn num(self) -> u8 {
        self.num
    }

    /// Der Nenner: die Notenlänge einer Zählzeit (4 steht für ein Viertel).
    #[must_use]
    pub fn den(self) -> u8 {
        self.den
    }

    /// Ticks pro Zählzeit.
    #[must_use]
    pub fn ticks_per_beat(self) -> u64 {
        // Der Nenner ist 2^k, ein Viertel hat PPQ Ticks, ein ganzer Takt Schlag 4 * PPQ.
        (4 * PPQ) >> self.den.trailing_zeros()
    }

    /// Ticks pro Takt.
    #[must_use]
    pub fn ticks_per_bar(self) -> u64 {
        u64::from(self.num) * self.ticks_per_beat()
    }
}

impl Default for TimeSig {
    fn default() -> Self {
        Self::COMMON
    }
}

/// Position in Takt und Zählzeit, wie sie die Anzeige zeigt.
///
/// `bar` und `beat` zählen ab 1, `tick` ab 0 innerhalb der Zählzeit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BarBeat {
    /// Takt, ab 1.
    pub bar: u32,
    /// Zählzeit im Takt, ab 1.
    pub beat: u32,
    /// Ticks seit dem Beginn der Zählzeit, ab 0.
    pub tick: u32,
}

/// Verlauf des Tempos von einem [`TempoPoint`] zum nächsten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TempoCurve {
    /// Das Tempo bleibt bis zum nächsten Punkt konstant und springt dort.
    #[default]
    Step,
    /// Das Tempo ändert sich über die Ticks linear zum Tempo des nächsten Punkts. Beim letzten
    /// Punkt gibt es kein Ziel, dort gilt das Tempo konstant weiter.
    Linear,
}

/// Ein Tempo ab einem Tick, gültig bis zum nächsten Punkt (oder als Rampe zu ihm).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempoPoint {
    /// Ab wann das Tempo gilt.
    pub tick: Tick,
    /// Viertelnoten pro Minute, zwischen [`MIN_BPM`] und [`MAX_BPM`].
    pub bpm: f64,
    /// Verlauf zum nächsten Punkt, Standard [`TempoCurve::Step`].
    pub curve: TempoCurve,
}

/// Eine Taktart ab einem Takt, gültig bis zum nächsten Wechsel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSigChange {
    /// Ab welchem Takt (ab 1) die Taktart gilt.
    pub bar: u32,
    /// Die Taktart.
    pub sig: TimeSig,
}

/// Ein Abschnitt gleicher Taktart, abgeleitet aus [`TempoMap::time_sigs`].
struct SigSegment {
    /// Erster Takt des Abschnitts.
    bar: u32,
    /// Tick, an dem der erste Takt beginnt.
    start: u64,
    sig: TimeSig,
    /// Erster Takt des nächsten Abschnitts, `None` beim letzten.
    end_bar: Option<u32>,
    /// Tick, an dem der nächste Abschnitt beginnt, `None` beim letzten.
    end_tick: Option<u64>,
}

/// Begrenzt ein Tempo auf den erlaubten Bereich. Nicht endliche Werte werden zu
/// [`DEFAULT_BPM`].
fn sanitize_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() {
        bpm.clamp(MIN_BPM, MAX_BPM)
    } else {
        DEFAULT_BPM
    }
}

/// Sekunden pro Tick bei `bpm`, das zwischen [`MIN_BPM`] und [`MAX_BPM`] liegt.
fn seconds_per_tick(bpm: f64) -> f64 {
    60.0 / (bpm * PPQ as f64)
}

/// Sekunden für `x` Ticks eines Abschnitts mit linearem Tempo von `b0` bis `b1` über `span`
/// Ticks (`0 <= x <= span`).
///
/// Mit `bpm(t) = b0 + s t`, `s = (b1 - b0) / span` und `k = 60 / PPQ` ist
/// `sekunden(x) = k * ln(bpm(x) / b0) / s = k * x / b0 * ln(1 + u) / u` mit `u = s x / b0`.
/// Für `u -> 0` (gleiche Tempi) geht der Faktor gegen 1, dann ist es die konstante Rechnung.
fn ramp_seconds(b0: f64, b1: f64, span: f64, x: f64) -> f64 {
    let k = 60.0 / PPQ as f64;
    let u = (b1 - b0) / span * x / b0;
    k * x / b0 * ln1p_over(u)
}

/// `ln(1 + u) / u`, stetig fortgesetzt mit 1 bei `u = 0`.
fn ln1p_over(u: f64) -> f64 {
    if u.abs() < 1e-9 {
        1.0 - u / 2.0
    } else {
        u.ln_1p() / u
    }
}

/// `expm1(w) / w`, stetig fortgesetzt mit 1 bei `w = 0`.
fn expm1_over(w: f64) -> f64 {
    if w.abs() < 1e-9 {
        1.0 + w / 2.0
    } else {
        w.exp_m1() / w
    }
}

/// Umkehrung von [`ramp_seconds`]: Ticks nach `secs` Sekunden im Abschnitt.
///
/// `x = secs / k * b0 * expm1(w) / w` mit `w = s secs / k`.
fn ramp_ticks(b0: f64, b1: f64, span: f64, secs: f64) -> f64 {
    let k = 60.0 / PPQ as f64;
    let w = (b1 - b0) / span * secs / k;
    secs / k * b0 * expm1_over(w)
}

/// Tempo und Taktart über den Song.
///
/// Immer vorhanden sind ein Tempo bei Tick 0 und eine Taktart ab Takt 1, beide Listen sind
/// aufsteigend sortiert. Das Tempo ist zwischen zwei Punkten konstant ([`TempoCurve::Step`])
/// oder ändert sich linear ([`TempoCurve::Linear`]). Tempo Werte werden auf
/// [`MIN_BPM`] bis [`MAX_BPM`] geklemmt, nicht endliche Werte werden zu [`DEFAULT_BPM`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "TempoMapData")]
pub struct TempoMap {
    tempos: Vec<TempoPoint>,
    sigs: Vec<TimeSigChange>,
}

impl Default for TempoPoint {
    fn default() -> Self {
        Self {
            tick: Tick::ZERO,
            bpm: DEFAULT_BPM,
            curve: TempoCurve::Step,
        }
    }
}

/// Ungeprüfte Tempo Karte aus einer Datei.
#[derive(Deserialize, Default)]
#[serde(default)]
struct TempoMapData {
    tempos: Vec<TempoPoint>,
    sigs: Vec<TimeSigChange>,
}

impl From<TempoMapData> for TempoMap {
    /// Stellt die Regeln der Karte her: sortiert, je Stelle gilt der letzte Eintrag, Tempi im
    /// erlaubten Bereich, immer ein Tempo bei Tick 0 und eine Taktart ab Takt 1. Sortiert
    /// einmal, statt Punkt für Punkt einzufügen, damit große Dateien nicht quadratisch kosten.
    fn from(data: TempoMapData) -> Self {
        let mut tempos = data.tempos;
        for point in &mut tempos {
            point.bpm = sanitize_bpm(point.bpm);
        }
        tempos.insert(0, TempoPoint::default());
        tempos.sort_by_key(|p| p.tick);
        keep_last(&mut tempos, |p| p.tick);
        let mut sigs = data.sigs;
        for change in &mut sigs {
            change.bar = change.bar.max(1);
        }
        sigs.insert(
            0,
            TimeSigChange {
                bar: 1,
                sig: TimeSig::COMMON,
            },
        );
        sigs.sort_by_key(|c| c.bar);
        keep_last(&mut sigs, |c| c.bar);
        Self { tempos, sigs }
    }
}

/// Lässt von benachbarten Einträgen mit gleichem Schlüssel nur den letzten stehen.
fn keep_last<T, K: PartialEq>(items: &mut Vec<T>, key: impl Fn(&T) -> K) {
    items.reverse();
    items.dedup_by_key(|i| key(i));
    items.reverse();
}

impl Default for TempoMap {
    fn default() -> Self {
        Self::new(DEFAULT_BPM, TimeSig::COMMON)
    }
}

impl TempoMap {
    /// Legt eine Karte mit einem Tempo und einer Taktart für den ganzen Song an.
    #[must_use]
    pub fn new(bpm: f64, sig: TimeSig) -> Self {
        Self {
            tempos: vec![TempoPoint {
                tick: Tick::ZERO,
                bpm: sanitize_bpm(bpm),
                curve: TempoCurve::Step,
            }],
            sigs: vec![TimeSigChange { bar: 1, sig }],
        }
    }

    /// Die Tempo Punkte, aufsteigend, der erste liegt bei Tick 0.
    #[must_use]
    pub fn tempo_points(&self) -> &[TempoPoint] {
        &self.tempos
    }

    /// Die Taktart Wechsel, aufsteigend, der erste liegt bei Takt 1.
    #[must_use]
    pub fn time_sigs(&self) -> &[TimeSigChange] {
        &self.sigs
    }

    /// Setzt das Tempo ab `tick`. Liegt dort schon ein Punkt, wird sein Tempo ersetzt und sein
    /// Verlauf bleibt, ein neuer Punkt bekommt [`TempoCurve::Step`].
    pub fn set_tempo(&mut self, tick: Tick, bpm: f64) {
        let bpm = sanitize_bpm(bpm);
        match self.tempos.binary_search_by_key(&tick, |p| p.tick) {
            Ok(i) => self.tempos[i].bpm = bpm,
            Err(i) => self.tempos.insert(
                i,
                TempoPoint {
                    tick,
                    bpm,
                    curve: TempoCurve::Step,
                },
            ),
        }
    }

    /// Entfernt den Tempo Punkt bei `tick`. Gibt `false` zurück, wenn dort keiner liegt oder
    /// `tick` 0 ist (der erste Punkt bleibt immer).
    pub fn remove_tempo(&mut self, tick: Tick) -> bool {
        if tick == Tick::ZERO {
            return false;
        }
        match self.tempos.binary_search_by_key(&tick, |p| p.tick) {
            Ok(i) => {
                self.tempos.remove(i);
                true
            }
            Err(_) => false,
        }
    }

    /// Verschiebt den Tempo Punkt von `from` nach `to`, Tempo und Verlauf bleiben. Der Punkt darf
    /// an anderen Punkten vorbei wandern, die Liste bleibt sortiert.
    ///
    /// Gibt `false` zurück und ändert nichts, wenn bei `from` kein Punkt liegt, `from` der
    /// erste Punkt (Tick 0) ist oder `to` schon von einem anderen Punkt belegt ist (das
    /// schließt `to == 0` ein). `from == to` bei einem verschiebbaren Punkt ist ein Erfolg ohne
    /// Wirkung (`true`).
    pub fn move_tempo(&mut self, from: Tick, to: Tick) -> bool {
        if from == Tick::ZERO {
            return false;
        }
        let Ok(i) = self.tempos.binary_search_by_key(&from, |p| p.tick) else {
            return false;
        };
        if from == to {
            return true;
        }
        if self.tempos.binary_search_by_key(&to, |p| p.tick).is_ok() {
            return false;
        }
        let mut point = self.tempos.remove(i);
        point.tick = to;
        let at = self
            .tempos
            .binary_search_by_key(&to, |p| p.tick)
            .unwrap_or_else(|e| e);
        self.tempos.insert(at, point);
        true
    }

    /// Setzt den Verlauf des Punkts bei `tick`. Liegt dort kein Punkt, passiert nichts.
    pub fn set_curve(&mut self, tick: Tick, curve: TempoCurve) {
        if let Ok(i) = self.tempos.binary_search_by_key(&tick, |p| p.tick) {
            self.tempos[i].curve = curve;
        }
    }

    /// Entfernt den Taktart Wechsel bei `bar`. Gibt `false` zurück, wenn dort keiner liegt oder
    /// `bar` 1 (oder 0) ist (die erste Taktart bleibt immer).
    pub fn remove_time_sig(&mut self, bar: u32) -> bool {
        if bar <= 1 {
            return false;
        }
        match self.sigs.binary_search_by_key(&bar, |c| c.bar) {
            Ok(i) => {
                self.sigs.remove(i);
                true
            }
            Err(_) => false,
        }
    }

    /// Ziel Tempo einer Rampe ab Punkt `i`: das Tempo des nächsten Punkts bei `Linear`, sonst
    /// `None` (konstant).
    fn ramp_target(&self, i: usize) -> Option<f64> {
        let p = self.tempos.get(i)?;
        match (p.curve, self.tempos.get(i + 1)) {
            (TempoCurve::Linear, Some(next)) => Some(next.bpm),
            _ => None,
        }
    }

    /// Setzt die Taktart ab `bar` (ab 1, 0 zählt als 1). Liegt dort schon ein Wechsel, wird er
    /// ersetzt.
    pub fn set_time_sig(&mut self, bar: u32, sig: TimeSig) {
        let change = TimeSigChange {
            bar: bar.max(1),
            sig,
        };
        match self.sigs.binary_search_by_key(&change.bar, |c| c.bar) {
            Ok(i) => self.sigs[i] = change,
            Err(i) => self.sigs.insert(i, change),
        }
    }

    /// Das Tempo, das bei `tick` gilt. In einer Rampe ist es linear zwischen den Punkten
    /// interpoliert.
    #[must_use]
    pub fn tempo_at(&self, tick: Tick) -> f64 {
        let Some(i) = self.tempos.iter().rposition(|p| p.tick <= tick) else {
            return DEFAULT_BPM;
        };
        let p = self.tempos[i];
        match (self.ramp_target(i), self.tempos.get(i + 1)) {
            (Some(b1), Some(next)) => {
                let span = next.tick.saturating_sub(p.tick).0 as f64;
                let x = tick.saturating_sub(p.tick).0 as f64;
                p.bpm + (b1 - p.bpm) * (x / span)
            }
            _ => p.bpm,
        }
    }

    /// Die Taktart, die im Takt `bar` gilt (0 zählt als 1).
    #[must_use]
    pub fn time_sig_at_bar(&self, bar: u32) -> TimeSig {
        let bar = bar.max(1);
        self.sigs
            .iter()
            .rev()
            .find(|c| c.bar <= bar)
            .map_or(TimeSig::COMMON, |c| c.sig)
    }

    /// Rechnet eine Position in Sekunden seit Songbeginn um. Rampen werden geschlossen
    /// gerechnet (Logarithmus), nicht abgetastet.
    #[must_use]
    pub fn tick_to_seconds(&self, tick: Tick) -> f64 {
        let mut seconds = 0.0;
        for (i, point) in self.tempos.iter().enumerate() {
            let per_tick = seconds_per_tick(point.bpm);
            let ramp = self.ramp_target(i);
            match self.tempos.get(i + 1) {
                Some(next) if tick >= next.tick => {
                    let span = next.tick.saturating_sub(point.tick).0 as f64;
                    seconds += match ramp {
                        Some(b1) => ramp_seconds(point.bpm, b1, span, span),
                        None => span * per_tick,
                    };
                }
                Some(next) => {
                    let span = next.tick.saturating_sub(point.tick).0 as f64;
                    let x = tick.saturating_sub(point.tick).0 as f64;
                    return seconds
                        + match ramp {
                            Some(b1) => ramp_seconds(point.bpm, b1, span, x),
                            None => x * per_tick,
                        };
                }
                None => return seconds + tick.saturating_sub(point.tick).0 as f64 * per_tick,
            }
        }
        seconds
    }

    /// Rechnet Sekunden seit Songbeginn in den nächsten Tick um. Negative und nicht endliche
    /// Werte ergeben Tick 0 (NaN, negativ) oder `u64::MAX` (unendlich).
    #[must_use]
    pub fn seconds_to_tick(&self, seconds: f64) -> Tick {
        if seconds.is_nan() || seconds <= 0.0 {
            return Tick::ZERO;
        }
        let mut rest = seconds;
        for (i, point) in self.tempos.iter().enumerate() {
            let per_tick = seconds_per_tick(point.bpm);
            let ramp = self.ramp_target(i);
            match self.tempos.get(i + 1) {
                Some(next) => {
                    let span = next.tick.saturating_sub(point.tick).0 as f64;
                    let seg_secs = match ramp {
                        Some(b1) => ramp_seconds(point.bpm, b1, span, span),
                        None => span * per_tick,
                    };
                    let ticks_here = match ramp {
                        Some(b1) if rest < seg_secs => {
                            ramp_ticks(point.bpm, b1, span, rest).round()
                        }
                        _ => (rest / per_tick).round(),
                    };
                    if rest < seg_secs && ticks_here < span {
                        return point.tick.saturating_add(Tick(ticks_here as u64));
                    }
                    rest -= seg_secs;
                }
                // Die Umwandlung von f64 nach u64 sättigt (unendlich wird u64::MAX).
                None => {
                    let ticks_here = (rest / per_tick).round();
                    return point.tick.saturating_add(Tick(ticks_here as u64));
                }
            }
        }
        Tick::ZERO
    }

    /// Rechnet einen Tick in Takt und Zählzeit um. Der Takt sättigt bei `u32::MAX`.
    #[must_use]
    pub fn tick_to_barbeat(&self, tick: Tick) -> BarBeat {
        let Some(seg) = self
            .sig_segments()
            .find(|s| s.end_tick.is_none_or(|end| tick.0 < end))
        else {
            return BarBeat {
                bar: 1,
                beat: 1,
                tick: 0,
            };
        };
        let per_bar = seg.sig.ticks_per_bar();
        let per_beat = seg.sig.ticks_per_beat();
        let rel = tick.0.saturating_sub(seg.start);
        // Beide Teiler sind durch die Taktart größer als 0, `unwrap_or` greift nie.
        let bars = rel.checked_div(per_bar).unwrap_or(0);
        let in_bar = rel.checked_rem(per_bar).unwrap_or(0);
        BarBeat {
            bar: seg
                .bar
                .saturating_add(u32::try_from(bars).unwrap_or(u32::MAX)),
            beat: u32::try_from(in_bar.checked_div(per_beat).unwrap_or(0)).unwrap_or(0) + 1,
            tick: u32::try_from(in_bar.checked_rem(per_beat).unwrap_or(0)).unwrap_or(0),
        }
    }

    /// Rechnet Takt und Zählzeit in einen Tick um. Der Takt (ab 1) und die Zählzeit (ab 1)
    /// werden auf den gültigen Bereich geklemmt, ebenso die Ticks auf die Zählzeit.
    #[must_use]
    pub fn barbeat_to_tick(&self, pos: BarBeat) -> Tick {
        let bar = pos.bar.max(1);
        let sig = self.time_sig_at_bar(bar);
        let per_beat = sig.ticks_per_beat();
        let beat = pos.beat.clamp(1, u32::from(sig.num()));
        let tick = u64::from(pos.tick).min(per_beat.saturating_sub(1));
        self.bar_start_tick(bar)
            .saturating_add(Tick(u64::from(beat - 1) * per_beat))
            .saturating_add(Tick(tick))
    }

    /// Der Tick, an dem der Takt `bar` beginnt (ab 1, 0 zählt als 1).
    #[must_use]
    pub fn bar_start_tick(&self, bar: u32) -> Tick {
        let bar = bar.max(1);
        self.sig_segments()
            .find(|s| s.end_bar.is_none_or(|end| bar < end))
            .map_or(Tick::ZERO, |seg| {
                let bars = u64::from(bar.saturating_sub(seg.bar));
                Tick(
                    seg.start
                        .saturating_add(bars.saturating_mul(seg.sig.ticks_per_bar())),
                )
            })
    }

    /// Die Abschnitte gleicher Taktart mit ihrem Anfang und Ende in Takten und Ticks.
    fn sig_segments(&self) -> impl Iterator<Item = SigSegment> + '_ {
        let mut start = 0u64;
        self.sigs.iter().enumerate().map(move |(i, change)| {
            let end_bar = self.sigs.get(i + 1).map(|next| next.bar);
            let end_tick = end_bar.map(|end| {
                let bars = u64::from(end.saturating_sub(change.bar));
                start.saturating_add(bars.saturating_mul(change.sig.ticks_per_bar()))
            });
            let segment = SigSegment {
                bar: change.bar,
                start,
                sig: change.sig,
                end_bar,
                end_tick,
            };
            if let Some(end) = end_tick {
                start = end;
            }
            segment
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(num: u8, den: u8) -> TimeSig {
        TimeSig::new(num, den).expect("valid time signature")
    }

    /// 4/4 ab Takt 1, 3/4 ab Takt 3, 7/8 ab Takt 6.
    fn mixed_map() -> TempoMap {
        let mut map = TempoMap::new(120.0, sig(4, 4));
        map.set_time_sig(3, sig(3, 4));
        map.set_time_sig(6, sig(7, 8));
        map
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn ppq_is_960() {
        const { assert!(PPQ == 960) };
    }

    #[test]
    fn tick_saturates_instead_of_overflowing() {
        assert_eq!(Tick(u64::MAX).saturating_add(Tick(1)), Tick(u64::MAX));
        assert_eq!(Tick(5).saturating_sub(Tick(9)), Tick::ZERO);
        assert_eq!(Tick(9).saturating_sub(Tick(5)), Tick(4));
    }

    #[test]
    fn time_sig_rejects_zero_numerator() {
        assert_eq!(TimeSig::new(0, 4), Err(TimeSigError::ZeroNumerator));
    }

    #[test]
    fn time_sig_rejects_denominator_that_is_not_a_power_of_two() {
        for den in [0, 3, 5, 6, 7, 9, 12, 100, 129, 255] {
            assert_eq!(
                TimeSig::new(4, den),
                Err(TimeSigError::InvalidDenominator),
                "den {den}"
            );
        }
    }

    #[test]
    fn time_sig_accepts_powers_of_two_up_to_128() {
        for den in [1, 2, 4, 8, 16, 32, 64, 128] {
            let sig = TimeSig::new(3, den).expect("valid");
            assert_eq!((sig.num(), sig.den()), (3, den));
        }
    }

    #[test]
    fn time_sig_ticks_per_beat_and_bar() {
        assert_eq!(sig(4, 4).ticks_per_beat(), 960);
        assert_eq!(sig(4, 4).ticks_per_bar(), 3840);
        assert_eq!(sig(3, 4).ticks_per_bar(), 2880);
        assert_eq!(sig(7, 8).ticks_per_beat(), 480);
        assert_eq!(sig(7, 8).ticks_per_bar(), 3360);
        assert_eq!(sig(1, 128).ticks_per_bar(), 30);
        assert_eq!(sig(255, 1).ticks_per_bar(), 255 * 3840);
    }

    #[test]
    fn default_map_is_120_bpm_in_4_4() {
        let map = TempoMap::default();
        assert_eq!(map.tempo_points().len(), 1);
        assert_eq!(map.tempo_at(Tick::ZERO), 120.0);
        assert_eq!(map.time_sig_at_bar(1), TimeSig::COMMON);
    }

    #[test]
    fn tempo_is_clamped_and_never_not_finite() {
        let mut map = TempoMap::new(0.0, TimeSig::COMMON);
        assert_eq!(map.tempo_at(Tick::ZERO), MIN_BPM);
        map.set_tempo(Tick(960), 1000.0);
        assert_eq!(map.tempo_at(Tick(960)), MAX_BPM);
        map.set_tempo(Tick(1920), f64::NAN);
        assert_eq!(map.tempo_at(Tick(1920)), DEFAULT_BPM);
        map.set_tempo(Tick(2880), f64::INFINITY);
        assert_eq!(map.tempo_at(Tick(2880)), DEFAULT_BPM);
    }

    #[test]
    fn set_tempo_keeps_points_sorted_and_replaces_equal_ticks() {
        let mut map = TempoMap::default();
        map.set_tempo(Tick(7680), 90.0);
        map.set_tempo(Tick(3840), 140.0);
        map.set_tempo(Tick(3840), 150.0);
        map.set_tempo(Tick::ZERO, 100.0);
        let points: Vec<_> = map
            .tempo_points()
            .iter()
            .map(|p| (p.tick.0, p.bpm))
            .collect();
        assert_eq!(points, [(0, 100.0), (3840, 150.0), (7680, 90.0)]);
        assert_eq!(map.tempo_at(Tick(3839)), 100.0);
        assert_eq!(map.tempo_at(Tick(3840)), 150.0);
        assert_eq!(map.tempo_at(Tick(u64::MAX)), 90.0);
    }

    #[test]
    fn set_time_sig_keeps_changes_sorted_and_clamps_bar_zero() {
        let mut map = TempoMap::default();
        map.set_time_sig(6, sig(7, 8));
        map.set_time_sig(3, sig(3, 4));
        map.set_time_sig(3, sig(5, 4));
        map.set_time_sig(0, sig(2, 4));
        let changes: Vec<_> = map
            .time_sigs()
            .iter()
            .map(|c| (c.bar, c.sig.num(), c.sig.den()))
            .collect();
        assert_eq!(changes, [(1, 2, 4), (3, 5, 4), (6, 7, 8)]);
        assert_eq!(map.time_sig_at_bar(0), sig(2, 4));
        assert_eq!(map.time_sig_at_bar(2), sig(2, 4));
        assert_eq!(map.time_sig_at_bar(5), sig(5, 4));
        assert_eq!(map.time_sig_at_bar(u32::MAX), sig(7, 8));
    }

    #[test]
    fn tick_to_barbeat_in_4_4() {
        let map = TempoMap::default();
        let at = |t| map.tick_to_barbeat(Tick(t));
        assert_eq!(
            at(0),
            BarBeat {
                bar: 1,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            at(960),
            BarBeat {
                bar: 1,
                beat: 2,
                tick: 0
            }
        );
        assert_eq!(
            at(3839),
            BarBeat {
                bar: 1,
                beat: 4,
                tick: 959
            }
        );
        assert_eq!(
            at(3840),
            BarBeat {
                bar: 2,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            at(3840 + 2 * 960 + 17),
            BarBeat {
                bar: 2,
                beat: 3,
                tick: 17
            }
        );
    }

    #[test]
    fn barbeat_round_trip_in_4_4() {
        let map = TempoMap::default();
        for t in (0..40_000).step_by(7) {
            let pos = map.tick_to_barbeat(Tick(t));
            assert_eq!(map.barbeat_to_tick(pos), Tick(t), "tick {t}");
        }
    }

    #[test]
    fn bar_start_tick_follows_time_signature_changes() {
        let map = mixed_map();
        let starts: Vec<_> = (1..=7).map(|b| map.bar_start_tick(b).0).collect();
        // 4/4: 3840 Ticks, 3/4: 2880 Ticks, 7/8: 3360 Ticks.
        assert_eq!(starts, [0, 3840, 7680, 10_560, 13_440, 16_320, 19_680]);
        assert_eq!(map.bar_start_tick(0), Tick::ZERO);
    }

    #[test]
    fn tick_to_barbeat_at_time_signature_changes() {
        let map = mixed_map();
        let at = |t| map.tick_to_barbeat(Tick(t));
        assert_eq!(
            at(7679),
            BarBeat {
                bar: 2,
                beat: 4,
                tick: 959
            }
        );
        assert_eq!(
            at(7680),
            BarBeat {
                bar: 3,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            at(10_559),
            BarBeat {
                bar: 3,
                beat: 3,
                tick: 959
            }
        );
        assert_eq!(
            at(10_560),
            BarBeat {
                bar: 4,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            at(16_319),
            BarBeat {
                bar: 5,
                beat: 3,
                tick: 959
            }
        );
        assert_eq!(
            at(16_320),
            BarBeat {
                bar: 6,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            at(16_320 + 3 * 480 + 5),
            BarBeat {
                bar: 6,
                beat: 4,
                tick: 5
            }
        );
        assert_eq!(
            at(19_679),
            BarBeat {
                bar: 6,
                beat: 7,
                tick: 479
            }
        );
        assert_eq!(
            at(19_680),
            BarBeat {
                bar: 7,
                beat: 1,
                tick: 0
            }
        );
    }

    #[test]
    fn barbeat_round_trip_across_time_signature_changes() {
        let map = mixed_map();
        for t in (0..60_000).step_by(13) {
            let pos = map.tick_to_barbeat(Tick(t));
            assert_eq!(map.barbeat_to_tick(pos), Tick(t), "tick {t}");
        }
    }

    #[test]
    fn barbeat_to_tick_clamps_out_of_range_input() {
        let map = mixed_map();
        // Takt 0 und Zählzeit 0 zählen als 1.
        assert_eq!(
            map.barbeat_to_tick(BarBeat {
                bar: 0,
                beat: 0,
                tick: 0
            }),
            Tick::ZERO
        );
        // Zählzeit über dem Takt Ende und Ticks über der Zählzeit klemmen auf deren Ende.
        assert_eq!(
            map.barbeat_to_tick(BarBeat {
                bar: 3,
                beat: 99,
                tick: 99_999
            }),
            Tick(7680 + 2 * 960 + 959)
        );
        // Kein Überlauf bei größtem Takt.
        let end = map.barbeat_to_tick(BarBeat {
            bar: u32::MAX,
            beat: u32::MAX,
            tick: u32::MAX,
        });
        assert!(end > Tick(1 << 40));
    }

    #[test]
    fn tick_to_seconds_at_120_bpm() {
        let map = TempoMap::default();
        assert_close(map.tick_to_seconds(Tick::ZERO), 0.0);
        assert_close(map.tick_to_seconds(Tick(960)), 0.5);
        assert_close(map.tick_to_seconds(Tick(3840)), 2.0);
        assert_close(map.tick_to_seconds(Tick(480)), 0.25);
    }

    #[test]
    fn tick_to_seconds_after_tempo_change() {
        let mut map = TempoMap::default();
        map.set_tempo(Tick(3840), 60.0);
        // Ein Takt bei 120 bpm sind 2 s, danach dauert eine Viertelnote 1 s.
        assert_close(map.tick_to_seconds(Tick(3840)), 2.0);
        assert_close(map.tick_to_seconds(Tick(3840 + 960)), 3.0);
        assert_close(map.tick_to_seconds(Tick(3840 + 480)), 2.5);
        map.set_tempo(Tick(7680), 240.0);
        assert_close(map.tick_to_seconds(Tick(7680)), 6.0);
        assert_close(map.tick_to_seconds(Tick(7680 + 960)), 6.25);
    }

    #[test]
    fn seconds_to_tick_inverts_tick_to_seconds() {
        let mut map = TempoMap::new(133.3, TimeSig::COMMON);
        map.set_tempo(Tick(3840), 60.0);
        map.set_tempo(Tick(9000), 240.0);
        map.set_tempo(Tick(20_000), 87.5);
        for t in (0..60_000u64).step_by(37) {
            let back = map.seconds_to_tick(map.tick_to_seconds(Tick(t)));
            assert!(back.0.abs_diff(t) <= 1, "tick {t} came back as {}", back.0);
        }
    }

    #[test]
    fn seconds_to_tick_at_120_bpm_and_after_tempo_change() {
        let mut map = TempoMap::default();
        assert_eq!(map.seconds_to_tick(0.5), Tick(960));
        map.set_tempo(Tick(3840), 60.0);
        assert_eq!(map.seconds_to_tick(2.0), Tick(3840));
        assert_eq!(map.seconds_to_tick(3.0), Tick(4800));
    }

    #[test]
    fn seconds_to_tick_handles_invalid_input() {
        let map = TempoMap::default();
        assert_eq!(map.seconds_to_tick(-1.0), Tick::ZERO);
        assert_eq!(map.seconds_to_tick(f64::NAN), Tick::ZERO);
        assert_eq!(map.seconds_to_tick(f64::INFINITY), Tick(u64::MAX));
        assert_eq!(map.seconds_to_tick(f64::NEG_INFINITY), Tick::ZERO);
        assert_eq!(map.seconds_to_tick(1e300), Tick(u64::MAX));
    }

    #[test]
    fn very_large_ticks_do_not_overflow() {
        let map = mixed_map();
        let max = Tick(u64::MAX);
        assert!(map.tick_to_seconds(max).is_finite());
        assert!(map.tick_to_seconds(max) > 0.0);
        assert_eq!(map.tick_to_barbeat(max).bar, u32::MAX);
        assert!(map.bar_start_tick(u32::MAX) > Tick(1 << 40));
        let mut fast = TempoMap::default();
        fast.set_tempo(Tick(u64::MAX - 1), 400.0);
        assert!(fast.tick_to_seconds(max).is_finite());
    }

    #[test]
    fn tick_zero_is_the_start_of_everything() {
        let map = mixed_map();
        assert_eq!(map.tick_to_seconds(Tick::ZERO), 0.0);
        assert_eq!(map.seconds_to_tick(0.0), Tick::ZERO);
        assert_eq!(
            map.tick_to_barbeat(Tick::ZERO),
            BarBeat {
                bar: 1,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(map.bar_start_tick(1), Tick::ZERO);
    }

    /// 120 bpm bis Tick 3840, dann Rampe 120 -> 60 bpm bis Tick 3840 + 7680, dann 60 bpm.
    fn ramp_map() -> TempoMap {
        let mut map = TempoMap::default();
        map.set_tempo(Tick(3840), 120.0);
        map.set_tempo(Tick(11_520), 60.0);
        map.set_curve(Tick(3840), TempoCurve::Linear);
        map
    }

    /// Numerische Summe der Sekunden von `a` bis `b` Ticks in feinen Schritten (Mittelpunkt).
    fn numeric_seconds(map: &TempoMap, a: u64, b: u64) -> f64 {
        (a..b)
            .map(|t| {
                let bpm = map.tempo_at(Tick(t));
                // Mittelpunkt des Ticks: Tempo bei t + 0.5 nachbilden.
                let next = map.tempo_at(Tick(t + 1));
                let mid = (bpm + next) / 2.0;
                60.0 / (mid * PPQ as f64)
            })
            .sum()
    }

    #[test]
    fn step_is_the_default_curve() {
        let map = TempoMap::default();
        assert_eq!(map.tempo_points()[0].curve, TempoCurve::Step);
        assert_eq!(TempoCurve::default(), TempoCurve::Step);
    }

    #[test]
    fn ramp_duration_matches_numeric_sum() {
        let map = ramp_map();
        let exact = map.tick_to_seconds(Tick(11_520)) - map.tick_to_seconds(Tick(3840));
        let sum = numeric_seconds(&map, 3840, 11_520);
        assert!((exact - sum).abs() < 1e-5, "{exact} vs {sum}");
        // Abschnitt mitten in der Rampe.
        let exact = map.tick_to_seconds(Tick(7000)) - map.tick_to_seconds(Tick(4500));
        let sum = numeric_seconds(&map, 4500, 7000);
        assert!((exact - sum).abs() < 1e-5, "{exact} vs {sum}");
    }

    #[test]
    fn ramp_closed_form_value() {
        // k * span / (b1 - b0) * ln(b1 / b0), k = 60 / PPQ.
        let map = ramp_map();
        let expected = 60.0 / 960.0 * 7680.0 / (60.0 - 120.0) * (60.0f64 / 120.0).ln();
        let got = map.tick_to_seconds(Tick(11_520)) - map.tick_to_seconds(Tick(3840));
        assert_close(got, expected);
    }

    #[test]
    fn ramp_up_duration_matches_numeric_sum() {
        let mut map = TempoMap::new(60.0, TimeSig::COMMON);
        map.set_tempo(Tick(9600), 240.0);
        map.set_curve(Tick::ZERO, TempoCurve::Linear);
        let exact = map.tick_to_seconds(Tick(9600));
        let sum = numeric_seconds(&map, 0, 9600);
        assert!((exact - sum).abs() < 1e-5, "{exact} vs {sum}");
    }

    #[test]
    fn tempo_at_interpolates_in_ramp_and_holds_after() {
        let map = ramp_map();
        assert_close(map.tempo_at(Tick(3839)), 120.0);
        assert_close(map.tempo_at(Tick(3840)), 120.0);
        assert_close(map.tempo_at(Tick(7680)), 90.0);
        assert_close(map.tempo_at(Tick(11_520)), 60.0);
        assert_close(map.tempo_at(Tick(50_000)), 60.0);
    }

    #[test]
    fn last_point_holds_even_if_linear() {
        let mut map = TempoMap::default();
        map.set_curve(Tick::ZERO, TempoCurve::Linear);
        assert_close(map.tempo_at(Tick(10_000)), 120.0);
        assert_close(map.tick_to_seconds(Tick(1920)), 1.0);
        assert_eq!(map.seconds_to_tick(1.0), Tick(1920));
    }

    #[test]
    fn ramp_round_trip_tick_seconds_tick() {
        let mut map = ramp_map();
        map.set_tempo(Tick(20_000), 300.0);
        map.set_curve(Tick(11_520), TempoCurve::Linear);
        for t in (0..40_000u64).step_by(41) {
            let back = map.seconds_to_tick(map.tick_to_seconds(Tick(t)));
            assert!(back.0.abs_diff(t) <= 1, "tick {t} came back as {}", back.0);
        }
    }

    #[test]
    fn equal_bpm_ramp_equals_step() {
        let mut step = TempoMap::default();
        step.set_tempo(Tick(3840), 120.0);
        step.set_tempo(Tick(9000), 90.0);
        let mut ramp = step.clone();
        ramp.set_curve(Tick::ZERO, TempoCurve::Linear);
        for t in (0..20_000u64).step_by(97) {
            assert_close(ramp.tick_to_seconds(Tick(t)), step.tick_to_seconds(Tick(t)));
            assert_close(ramp.tempo_at(Tick(t)), step.tempo_at(Tick(t)));
        }
        assert_eq!(ramp.seconds_to_tick(1.234), step.seconds_to_tick(1.234));
    }

    #[test]
    fn nearly_equal_bpm_ramp_is_stable() {
        let mut map = TempoMap::default();
        map.set_tempo(Tick(3840), 120.0 + 1e-12);
        map.set_curve(Tick::ZERO, TempoCurve::Linear);
        assert_close(map.tick_to_seconds(Tick(3840)), 2.0);
        assert_eq!(map.seconds_to_tick(2.0), Tick(3840));
    }

    #[test]
    fn step_behaviour_is_unchanged_next_to_a_ramp() {
        let mut map = ramp_map();
        map.set_tempo(Tick(1000), 100.0);
        // Vor der Rampe konstant.
        assert_close(map.tempo_at(Tick(2000)), 100.0);
        assert_close(
            map.tick_to_seconds(Tick(1000)),
            1000.0 * 60.0 / (120.0 * 960.0),
        );
    }

    #[test]
    fn set_tempo_keeps_the_curve_of_an_existing_point() {
        let mut map = ramp_map();
        map.set_tempo(Tick(3840), 100.0);
        assert_eq!(map.tempo_points()[1].curve, TempoCurve::Linear);
        assert_close(map.tempo_points()[1].bpm, 100.0);
        map.set_tempo(Tick(5000), 80.0);
        assert_eq!(map.tempo_points()[2].curve, TempoCurve::Step);
    }

    #[test]
    fn remove_tempo_keeps_the_first_point() {
        let mut map = ramp_map();
        assert!(!map.remove_tempo(Tick::ZERO));
        assert!(!map.remove_tempo(Tick(123)));
        assert!(map.remove_tempo(Tick(3840)));
        assert_eq!(map.tempo_points().len(), 2);
        assert!(map.remove_tempo(Tick(11_520)));
        assert!(!map.remove_tempo(Tick(11_520)));
        assert_eq!(map.tempo_points().len(), 1);
    }

    #[test]
    fn move_tempo_resorts_and_refuses_bad_moves() {
        let mut map = ramp_map();
        map.set_tempo(Tick(20_000), 200.0);
        // Über den Nachbarn hinweg, Tempo und Verlauf bleiben.
        assert!(map.move_tempo(Tick(3840), Tick(15_000)));
        let ticks: Vec<u64> = map.tempo_points().iter().map(|p| p.tick.0).collect();
        assert_eq!(ticks, vec![0, 11_520, 15_000, 20_000]);
        assert_eq!(map.tempo_points()[2].curve, TempoCurve::Linear);
        assert_close(map.tempo_points()[2].bpm, 120.0);
        // Erster Punkt, fehlender Punkt, belegtes Ziel, Ziel Tick 0.
        assert!(!map.move_tempo(Tick::ZERO, Tick(5)));
        assert!(!map.move_tempo(Tick(777), Tick(5)));
        assert!(!map.move_tempo(Tick(11_520), Tick(20_000)));
        assert!(!map.move_tempo(Tick(11_520), Tick::ZERO));
        assert_eq!(map.tempo_points().len(), 4);
        // Kein Verschieben nötig.
        assert!(map.move_tempo(Tick(11_520), Tick(11_520)));
        assert!(!map.move_tempo(Tick(777), Tick(777)));
    }

    #[test]
    fn set_curve_on_missing_point_does_nothing() {
        let mut map = TempoMap::default();
        let before = map.clone();
        map.set_curve(Tick(5), TempoCurve::Linear);
        assert_eq!(map, before);
    }

    #[test]
    fn remove_time_sig_keeps_the_first_signature() {
        let mut map = mixed_map();
        assert!(!map.remove_time_sig(1));
        assert!(!map.remove_time_sig(0));
        assert!(!map.remove_time_sig(4));
        assert!(map.remove_time_sig(3));
        assert_eq!(map.time_sigs().len(), 2);
        assert_eq!(map.time_sig_at_bar(4), sig(4, 4));
        assert!(map.remove_time_sig(6));
        assert!(!map.remove_time_sig(6));
        assert_eq!(map.time_sigs().len(), 1);
    }

    #[test]
    fn extreme_ramps_do_not_panic() {
        let mut map = TempoMap::new(MIN_BPM, TimeSig::COMMON);
        map.set_tempo(Tick(1), MAX_BPM);
        map.set_tempo(Tick(u64::MAX - 1), MIN_BPM);
        map.set_curve(Tick::ZERO, TempoCurve::Linear);
        map.set_curve(Tick(1), TempoCurve::Linear);
        for t in [0, 1, 2, 1 << 20, 1 << 50, u64::MAX - 2, u64::MAX] {
            let s = map.tick_to_seconds(Tick(t));
            assert!(s.is_finite() && s >= 0.0);
            let _ = map.tempo_at(Tick(t));
            let _ = map.seconds_to_tick(s);
        }
        assert_eq!(map.seconds_to_tick(f64::INFINITY), Tick(u64::MAX));
    }
}
