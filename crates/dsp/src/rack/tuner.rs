//! Tonhoehen Korrektur fuer eine einstimmige Stimme.
//!
//! Die Erkennung steht im Modul `track`. Verschoben wird im Zeitbereich periodensynchron (PSOLA nach
//! Lent): jede Periode wird als zwei Perioden breites Stueck unveraendert kopiert und im Abstand
//! der neuen Periode wieder abgelegt. Weil der Inhalt eines Stuecks gleich bleibt, bleiben die
//! Formanten stehen, nur der Takt der Stimmbaender aendert sich.
//!
//! Die Stuecke werden Sample fuer Sample gelesen statt am Stueck gerechnet. Das haelt die Last
//! gleichmaessig und braucht nur eine halbe Periode Vorlauf. Die Latenz von 20 ms gleicht zugleich
//! die Verspaetung der Erkennung aus.
//!
//! Mit "Live" meldet der Effekt 0 Samples Latenz und liest nur Vergangenes. Stimmloses und richtig
//! begonnene Toene laufen ohne Verzoegerung durch. Solange korrigiert wird, liegt die Stimme aber
//! im Mittel etwa eine Periode zurueck, bei 110 Hz also 8 bis 10 ms. Naeher am Jetzt gibt es den
//! Puls noch nicht, der wiederholt werden muss. Ohne Vorausschau sitzen Marken weniger genau, der
//! Klang ist etwas rauer als ohne "Live".
//!
//! Singt jemand alle Toene gleich weit daneben, zieht die Notenwahl diesen Versatz ab, sobald die
//! feste Tonleiter ihn eindeutig macht. Wer langsam wegrutscht, behaelt seine Note eine Weile.
//!
//! Zwei Arten: "Hart" legt den Ausgang genau auf die Note, auch Vibrato verschwindet, und springt
//! mit der naechsten Periode. "Natuerlich" verschiebt die Stimme nur um das, was der Mitte des Tons
//! fehlt, getrennt schnell im Ton und beim Wechsel. Was unter "Toleranz" liegt, bleibt stehen, und
//! lange Toene behalten ihren Ausdruck.
//!
//! Die Noten kommen aus Grundton und Tonleiter oder, mit "Tonart" auf Auto, aus dem Gesang selbst
//! (Modul `key`). Der erkannte Vorrat wechselt nur zwischen zwei Toenen. Mit "Ziel" auf Melodie
//! gibt eine andere Spur sie vor (Modul `guide`).
//!
//! Mit "Mix" unter 100 % rueckt eine Stimme, die hoechstens 3 Cent neben der Note liegt, in etwa
//! einer halben Sekunde zeitgleich auf das Original, damit kein Kammfilter entsteht. Solange
//! korrigiert wird, schweben beide Signale beim Mischen gegeneinander.
//!
//! Stimmlose Laute und Stille laufen unveraendert durch, nur um die Latenz verzoegert. Der Wechsel
//! passiert in der Flanke eines Stuecks und ist dort phasengleich.
//!
//! Alle Puffer entstehen im Konstruktor, `process` allokiert, sperrt und paniert nicht.

#[cfg(test)]
mod bench;
mod guide;
#[cfg(test)]
mod guided;
mod key;
#[cfg(test)]
mod live;
mod melody;
#[cfg(test)]
pub(super) mod probe;
pub(super) mod track;

use super::cue::Cue;
use super::{Param, PitchKey, PitchReading, PitchTone, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};
use guide::Guide;
pub use key::Key;
use key::{KeyFinder, Whole};
use melody::{Melody, Patience};
use track::{Line, Sinc, TAPS, Tracker, hann};

pub(super) const NOTES: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
];
const SCALES: &[&str] = &[
    "Chromatic",
    "Major",
    "Minor",
    "Major Pentatonic",
    "Harmonic Minor",
    "Minor Pentatonic",
    "Blues",
    "Dorian",
    "Mixolydian",
    "Eigene",
];
/// Halbtoene je Tonleiter als Bits ab dem Grundton, "Eigene" steht in den Schaltern.
const SCALE_BITS: [u16; 9] = [
    0b1111_1111_1111,
    0b1010_1011_0101,
    0b0101_1010_1101,
    0b0010_1001_0101,
    0b1001_1010_1101,
    0b0100_1010_1001,
    0b0100_1110_1001,
    0b0110_1010_1101,
    0b0110_1011_0101,
];
/// Tonhoehe je Stimmlage in Hz.
const RANGES: [(f32, f32); 5] = [
    (62.0, 400.0),
    (62.0, 1_100.0),
    (150.0, 1_100.0),
    (90.0, 600.0),
    (130.0, 800.0),
];

/// Regler des Effekts. Projekte und Automation speichern die Nummer, neue kommen deshalb ans Ende
/// und 0 bis 6 bleiben, wie sie zuerst waren. Dasselbe gilt fuer die Eintraege einer Wahl. Ab 16
/// stehen die zwoelf Noten der Tonleiter "Eigene". "Quelle" ist die Kennung der Spur plus 1, 0 ist
/// keine.
pub const PARAMS: [Param; 34] = [
    Param::choice("Grundton", NOTES, 0),
    Param::choice("Tonleiter", SCALES, 0),
    Param::linear("Tempo", (0.0, 400.0), 25.0, Unit::Ms),
    Param::percent("Natürlich", 0.3),
    // In Cent um 440 Hz.
    Param::linear("Feinstimmung", (-100.0, 100.0), 0.0, Unit::None),
    Param::choice("Stimmlage", &["Bass", "Auto", "Sopran", "Tenor", "Alt"], 1),
    Param::percent("Mix", 1.0),
    Param::choice("Modus", &["Natürlich", "Hart"], 0),
    Param::choice("Tonart", &["Auto", "Fest"], 1),
    Param::linear("Übergang", (0.0, 400.0), 60.0, Unit::Ms),
    Param::linear("Toleranz", (0.0, 50.0), 0.0, Unit::None),
    Param::linear("Vib. Tiefe", (0.0, 100.0), 0.0, Unit::None),
    Param::linear("Vib. Rate", (3.0, 9.0), 5.5, Unit::Hz),
    Param::linear("Vib. Start", (0.0, 1_000.0), 300.0, Unit::Ms),
    Param::linear("Formant", (-12.0, 12.0), 0.0, Unit::None),
    Param::linear("Transponieren", (-12.0, 12.0), 0.0, Unit::None),
    Param::toggle("C", true),
    Param::toggle("C#", true),
    Param::toggle("D", true),
    Param::toggle("D#", true),
    Param::toggle("E", true),
    Param::toggle("F", true),
    Param::toggle("F#", true),
    Param::toggle("G", true),
    Param::toggle("G#", true),
    Param::toggle("A", true),
    Param::toggle("A#", true),
    Param::toggle("H", true),
    Param::percent("Flex", 0.0),
    Param::linear("Vibrato", (-12.0, 12.0), 0.0, Unit::None),
    Param::choice("Live", &["Aus", "An"], 0).with_latency(),
    Param::choice("Ziel", &["Tonart", "Melodie"], 0),
    Param::choice("Oktave", &["Nächste", "Genau"], 0),
    Param::track("Quelle"),
];
const ROOT: usize = 0;
const SCALE: usize = 1;
const TEMPO: usize = 2;
const NATURAL: usize = 3;
/// Feinstimmung in Cent.
const FINE: usize = 4;
const RANGE: usize = 5;
const MIX: usize = 6;
const MODE: usize = 7;
const KEY: usize = 8;
const CHANGE: usize = 9;
const TOLERANCE: usize = 10;
const DEPTH: usize = 11;
const RATE: usize = 12;
const DELAY: usize = 13;
const FORMANT: usize = 14;
const TRANSPOSE: usize = 15;
const OWN: usize = 16;
const FLEX: usize = 28;
/// Gesungenes Vibrato, das erzeugte steht bei `DEPTH`.
const SUNG: usize = 29;
const LIVE: usize = 30;
const GOAL: usize = 31;
const OCTAVE: usize = 32;
const SOURCE: usize = 33;

const LATENCY_SECS: f32 = 0.02;
/// So viele Halbtoene darf der Ausgang bei "Natuerlich" vom Weg zur Note der Melodie abweichen.
/// Vibrato passt hinein, ein Sprung der Stimme neben der Melodie nicht.
const ROAM: f32 = 0.45;
/// So lange blendet "Live" zwischen verzoegertem und sofortigem Signal.
const SWITCH_SECS: f32 = 0.01;
/// Abtastrate, fuer die alle Puffer mindestens reichen.
const ROOM_SR: f32 = 192_000.0;
const MIN_SR: f32 = 8_000.0;
/// Groesster Betrag eines Eingangswerts.
const MAX_INPUT: f32 = 1.0e4;
/// Geduld bei der Wahl der Note in den beiden Arten.
const NATURAL_PATIENCE: Patience = Patience {
    step: 0.03,
    sway: 0.1,
    most: 0.14,
};
const HARD_PATIENCE: Patience = Patience {
    step: 0.012,
    sway: 0.1,
    most: 0.12,
};
/// Die Mitte eines Tons bildet sich zweimal hintereinander ueber diese Zeit.
const CENTRE_SECS: f32 = 0.1;
/// So viel langsamer wird ein gehaltener Ton bei "Natuerlich" 100 % hoechstens korrigiert.
const HOLD: f32 = 9.0;
/// Der Wechsel dauert hoechstens so viele Male "Tempo". Tempo 0 springt also auch dort.
const CHANGE_LIMIT: f32 = 4.0;
/// "Flex" laesst frei, was weiter von der Note weg ist. Gemessen in Teilen des halben Wegs zur
/// Nachbarnote der Leiter: Beginn bei 0 % (bei 100 % ist er 0) und Breite des Uebergangs. Die
/// Entfernung wird ueber diese Zeit geglaettet.
const CATCH: (f32, f32) = (1.0, 0.85);
/// So lange nach dem Beginn darf ein Ton wegen eines neu erkannten Versatzes noch springen.
const EARLY_SECS: f32 = 0.35;
const FLEX_SECS: f32 = 0.03;
/// Zwischen diesen Altern wird ein Ton vom Lauf zum gehaltenen Ton.
const RELAX: (f32, f32) = (0.1, 0.4);
/// Bis zu so vielen Halbtoenen gilt eine Verstimmung der Stimme als eindeutig.
const LEAN: f32 = 0.35;
/// Einschwingen des eigenen Vibratos.
const SWELL_SECS: f32 = 0.25;
/// Bis zur ersten Zahl (Cent) gilt eine Stimme als richtig, ab der zweiten wird voll korrigiert.
const IN_TUNE: (f32, f32) = (3.0, 6.0);
/// So lange muss die Korrektur klein bleiben, damit Vibrato nicht als richtig gilt.
const CALM_SECS: f32 = 0.08;
/// Groesste Aenderung der Periode, mit der ein Versatz zum Original abgebaut wird (10 Cent).
const CATCH_UP: f64 = 0.006;
/// So viele Perioden darf bei "Live" die Marke einer richtigen Stimme nach der Mitte des Stuecks
/// liegen, gelesen wird jetzt. Der zweite Wert gilt beim Mischen mit dem Original.
const NEAR: (f64, f64) = (0.03, 0.1);
/// "Live" mit kleiner Korrektur: die Stuecke wechseln in diesem Teil einer Periode vor dem Puls,
/// statt sich ganz zu ueberlappen. So ist weniger vorauszusagen. Gilt bis zu dieser Aenderung der
/// Periode und dauert mindestens so viele Sekunden, sonst knickt es.
const SHORT: (f64, f64) = (0.5, 0.2);
const SHORT_SECS: f64 = 0.002;
/// Dann liegt eine Marke mindestens so viele Perioden zurueck. Naeher am Jetzt waere sie nur
/// geschaetzt.
const BEHIND: f64 = 0.5;
/// Mehr als das zaehlen die Stuecke in der Mitte eines Pulses zusammen nicht. So wird keiner viel
/// lauter als der Eingang, auch wenn sich beim Umschalten oder Transponieren mehrere ueberlagern.
/// Begrenzt wird jedes Stueck fuer sich: eine Grenze je Sample knickt und zerrt.
const MOST: f32 = 1.15;
/// So viele Halbtoene hebt eine Melodie die Stimme hoechstens, darueber gilt ihre Note eine Oktave
/// tiefer. Bei 28 liegen elf Stuecke zugleich uebereinander.
const HIGHEST: f32 = 28.0;
/// Platz dafuer und fuer Vibrato, Stimmung und den Wechsel der Periode.
const GRAINS: usize = 16;

/// Was der Effekt gerade hoert und tut, fuer die Anzeige.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Der laufende Ton, `None` bei stimmlosen Lauten und Stille.
    pub tone: Option<Tone>,
    /// Erkannte Tonart, `None` solange sie nicht sicher ist. Sie steht auch bei "Fest" bereit.
    pub key: Option<Key>,
    /// Sicherheit des erkannten Vorrats von 0 bis 1.
    pub sure: f32,
    /// Noten, auf die gerade gezogen wird, Bit 0 ist C.
    pub notes: u16,
}

/// Ein erkannter Ton.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    /// Gesungene Tonhoehe in Halbtoenen (69 ist A bei der eingestellten Stimmung).
    pub pitch: f32,
    /// Zielnote ohne Transponieren, `None` ohne erlaubte Note.
    pub note: Option<i32>,
    /// Wirkende Korrektur in Cent, ohne Transponieren.
    pub cents: f32,
}

/// Weicher Schritt von 0 nach 1.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

pub(super) fn to_hz(semis: f32) -> f32 {
    440.0 * ((semis - 69.0) / 12.0).exp2()
}

/// Ein laufendes Stueck: zwei Perioden um eine Marke, abgelegt um `centre`.
#[derive(Clone, Copy)]
struct Grain {
    centre: f64,
    /// Breite der steigenden Flanke vor der Mitte.
    left: f64,
    /// Beginn und Breite der fallenden Flanke.
    fall: (f64, f64),
    /// Ganzzahliger Abstand, um den gelesen wird, der Bruchteil steckt in `kernel`.
    back: u64,
    /// Derselbe Abstand mit Bruchteil.
    lag: f64,
    kernel: [f32; TAPS],
    /// Lesegeschwindigkeit, 1 laesst die Formanten stehen, und die Tabelle dazu.
    speed: f64,
    table: usize,
    gain: f32,
    /// Verstaerkung, bevor [`MOST`] sie begrenzt.
    wanted: f32,
    on: bool,
}

impl Grain {
    /// Verlauf der beiden Flanken zur Zeit `at`, 1 dazwischen.
    fn weight(&self, at: f64) -> f64 {
        let (away, gone) = (at - self.centre, at - self.fall.0);
        if away <= -self.left || gone >= self.fall.1 {
            return 0.0;
        }
        let rise = if away < 0.0 {
            hann(-away / self.left)
        } else {
            1.0
        };
        let fall = if gone > 0.0 {
            hann(gone / self.fall.1)
        } else {
            1.0
        };
        rise * fall
    }
}

/// Anteil des unveraenderten Signals.
#[derive(Clone, Copy)]
enum Dry {
    On,
    Off,
    /// Klingt bis zur Zeit aus oder ein, die zweite Zahl ist die Dauer.
    Out(f64, f64),
    In(f64, f64),
}

/// Tonhoehen Korrektur mit Tonleiter.
pub struct Tuner {
    sr: f32,
    max_sr: f32,
    /// Latenz ohne "Live".
    latency: usize,
    /// Anteil des Signals ohne Verzoegerung, 1 bei "Live".
    live: f32,
    live_step: f32,
    values: [f32; PARAMS.len()],
    mix: Smoothed,
    mix_coef: f32,
    /// Stimmung in Halbtoenen gegen 440 Hz, Formant in Halbtoenen, Tiefe des Vibratos.
    pitch: Smoothed,
    formant: Smoothed,
    depth: Smoothed,
    primed: bool,
    tracker: Tracker,
    sinc: Sinc,
    lines: [Line; 2],
    /// Aelteste lesbare Stelle in Samples vor jetzt.
    reach: f64,
    /// Zeit in Samples ab 0.
    now: u64,
    grains: [Grain; GRAINS],
    /// Note der Melodie und um wie viele Oktaven sie tiefer gilt.
    lowered: (i32, i32),
    /// Mitte des naechsten Stuecks.
    next: f64,
    /// Breite der naechsten steigenden Flanke in Perioden, `None` solange sich die Stuecke ganz
    /// ueberlappen.
    flank: Option<f64>,
    /// Periode beim letzten Stueck.
    width: f64,
    dry: Dry,
    finder: KeyFinder,
    melody: Melody,
    guide: Guide,
    /// Weg der Mitte zur Note der Melodie, `None` ohne.
    path: Option<f32>,
    /// Noten in Benutzung, Bit 0 ist C.
    notes: u16,
    /// Die letzten Tonhoehen, der mittlere Wert zaehlt.
    heard: Option<[f32; 3]>,
    /// Mitte des korrigierten Tons nach der ersten und zweiten Glaettung.
    centre: (f32, f32),
    /// Geglaetteter Abstand zur Note fuer "Flex".
    apart: f32,
    /// Dauerhafte Verstimmung der Stimme in Halbtoenen.
    lean: f32,
    /// Aus der ganzen Aufnahme vorab bestimmt, siehe [`miss`]. Gilt, bis das Gehoerte klar
    /// widerspricht.
    given: Option<f32>,
    /// Zusatz fuer das gesungene Vibrato.
    sung: f32,
    turn: f32,
    shift: f32,
    /// Groesste Korrektur der letzten Zeit in Halbtoenen.
    effort: f32,
    /// Ziel in Hz, solange ein Ton erkannt ist.
    target: Option<f32>,
    tone: Option<Tone>,
}

impl Tuner {
    /// Baut die Korrektur, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, 768_000.0)
        } else {
            48_000.0
        };
        let max_sr = sr.max(ROOM_SR);
        // Latenz und drei laengste Perioden: Rueckstand bei "Live", tiefer Formant und Rand.
        let room = (max_sr * (LATENCY_SECS + 3.0 / track::MIN_HZ)) as usize + 64;
        let mut t = Self {
            sr,
            max_sr,
            latency: 0,
            live: 0.0,
            live_step: 1.0,
            values: PARAMS.map(|p| p.default),
            mix: Smoothed::new(1.0),
            mix_coef: 1.0,
            pitch: Smoothed::new(0.0),
            formant: Smoothed::new(0.0),
            depth: Smoothed::new(0.0),
            primed: false,
            tracker: Tracker::new(sr, max_sr),
            sinc: Sinc::new(),
            reach: 0.0,
            lines: [Line::new(room), Line::new(room)],
            now: 0,
            grains: [Grain {
                centre: 0.0,
                left: 1.0,
                fall: (0.0, 1.0),
                back: 0,
                lag: 0.0,
                kernel: [0.0; TAPS],
                speed: 1.0,
                table: 0,
                gain: 0.0,
                wanted: 0.0,
                on: false,
            }; GRAINS],
            lowered: (0, 0),
            next: 0.0,
            flank: None,
            width: 1.0,
            dry: Dry::On,
            finder: KeyFinder::new(),
            melody: Melody::default(),
            guide: Guide::default(),
            path: None,
            notes: SCALE_BITS[0],
            heard: None,
            centre: (0.0, 0.0),
            apart: 0.0,
            lean: 0.0,
            given: None,
            sung: 0.0,
            turn: 0.0,
            shift: 0.0,
            effort: 0.0,
            target: None,
            tone: None,
        };
        t.reach = (t.lines[0].len() - TAPS) as f64;
        t.set_sample_rate(sr);
        t
    }

    /// Was gerade erkannt und korrigiert wird. Billig und ohne Allokation, auch im Audio Thread.
    #[must_use]
    pub fn reading(&self) -> Reading {
        Reading {
            tone: self.tone,
            key: self.finder.key(),
            sure: self.finder.sure(),
            notes: self.notes,
        }
    }

    fn choice(&self, index: usize) -> usize {
        self.values[index] as usize
    }

    fn apply_range(&mut self) {
        let (low, high) = RANGES[self.choice(RANGE).min(RANGES.len() - 1)];
        self.tracker.set_range(low, high);
    }

    fn auto(&self) -> bool {
        self.choice(KEY) == 0
    }

    /// Noten nach Grundton und Tonleiter oder den Schaltern, Bit 0 ist C.
    fn chosen_notes(&self) -> u16 {
        match SCALE_BITS.get(self.choice(SCALE)) {
            Some(&bits) => {
                let root = self.choice(ROOT) % 12;
                (bits << root | bits >> (12 - root)) & SCALE_BITS[0]
            }
            None => (self.values[OWN..OWN + 12].iter().rev())
                .fold(0, |bits, &on| bits << 1 | u16::from(on > 0.5)),
        }
    }

    /// Gibt der Erkennung ein Sample, `true` bei einer neuen Auswertung.
    fn hear(&mut self, x: [f32; 2]) -> bool {
        // Leicht ungleich, damit gegenphasige Seiten sich nicht ausloeschen.
        self.tracker.push(0.55 * x[0] + 0.45 * x[1])
    }

    /// Tonhoehe in Halbtoenen als mittlere von drei Auswertungen, `None` ohne Ton. Tonart und
    /// Versatz hoeren mit.
    fn follow(&mut self, tuning: f32) -> Option<f32> {
        let hop = self.tracker.hop_secs();
        let Some(period) = self.tracker.period() else {
            self.finder.hear(None, hop);
            self.heard = None;
            return None;
        };
        let raw = 69.0 + 12.0 * (self.sr / period / 440.0).log2() - tuning;
        let [_, a, b] = self.heard.unwrap_or([raw; 3]);
        self.heard = Some([a, b, raw]);
        let pitch = a.min(b).max(a.max(b).min(raw));
        self.finder.hear(Some(pitch), hop);
        Some(pitch)
    }

    /// Neue Auswertung der Erkennung: Zielnote und Korrektur nachfuehren. `cue` ist die
    /// Leitmelodie und die Stelle des neuesten Samples darin.
    fn retune(&mut self, cue: Option<(&Cue, i64)>) {
        let hop = self.tracker.hop_secs();
        let slow = coef(0.02, 1.0 / hop);
        let tuning = self.pitch.next(slow);
        let depth = self.depth.next(slow) / 100.0;
        self.formant.next(slow);
        let new = self.target.is_none();
        let Some(pitch) = self.follow(tuning) else {
            self.melody.clear();
            (self.target, self.tone, self.path) = (None, None, None);
            (self.shift, self.effort) = (0.0, 0.0);
            return;
        };
        // Der erkannte Vorrat wechselt nie mitten in einem Ton.
        if !self.auto() {
            self.notes = self.chosen_notes();
        } else if new || self.melody.wavers() {
            self.notes = self.finder.notes();
        }
        let hard = self.choice(MODE) == 1;
        // Wer durchweg zu hoch oder zu tief singt, meint trotzdem die Noten. Auch das wechselt nie
        // mitten in einem Ton.
        let early = self.melody.age() < EARLY_SECS;
        if new || early || self.melody.wavers() {
            let was = self.lean;
            self.lean = if self.auto() {
                let small = Some(self.finder.offset()).filter(|o| o.abs() < LEAN);
                small.unwrap_or(0.0)
            } else {
                let given = self.given.filter(|&g| !self.finder.disputes(g, self.notes));
                given.unwrap_or_else(|| self.finder.lean(self.notes))
            };
            // Gerade begonnen, aber mit falschem Versatz: neu waehlen. Eine Melodie gibt die Noten
            // selbst vor.
            let moved = !new && early && (self.lean - was).abs() > LEAN;
            if moved && self.path.is_none() && self.melody.correct(pitch - self.lean, self.notes) {
                self.centre = (pitch + self.shift, pitch + self.shift);
            }
        }
        let lean = self.lean;
        let patience = if hard {
            HARD_PATIENCE
        } else {
            NATURAL_PATIENCE
        };
        let sounding = pitch + self.shift;
        let guided = cue.and_then(|(cue, at)| {
            // Was jetzt entschieden wird, kommt erst um die Latenz spaeter heraus.
            let latency = self.latency_samples();
            let at = at - latency as i64;
            // Ohne Latenz faellt ein Einsatz erst auf, wenn er schon klingt.
            let late = if latency == 0 { LATENCY_SECS } else { 0.0 };
            let exact = self.choice(OCTAVE) == 1;
            (self.guide).follow((cue, at, self.sr), pitch, (new, late), exact, hop)
        });
        let guided = guided.map(|note| self.within_reach(note, pitch, new));
        // Ein neuer Ton beginnt gleich auf der Note, ein laufender gleitet hin.
        self.path = guided.map(|note| match self.path {
            _ if new => note as f32,
            path => path.unwrap_or(sounding),
        });
        let fresh = match guided {
            Some(note) => self.melody.lead(note, hop),
            None => (self.melody).follow(pitch - lean, self.notes, patience, hop),
        };
        if fresh {
            self.centre = (pitch + self.shift, pitch + self.shift);
        }
        if new {
            (self.turn, self.apart) = (0.0, 0.0);
        }
        self.sung = 0.0;
        let Some(note) = self.melody.note() else {
            // Ohne erlaubte Note bleibt die Stimme, wie sie ist.
            self.shift = 0.0;
            self.finish(pitch, None, 0.0, tuning, hop);
            return;
        };
        if hard {
            self.shift = note as f32 - pitch;
        } else {
            self.lean_towards(note as f32, pitch, hop);
        }
        self.turn = (self.turn + self.values[RATE] * hop).fract();
        let delay = self.values[DELAY] / 1_000.0;
        let swell = ease((self.melody.age() - delay) / SWELL_SECS);
        let sway = depth * swell * (std::f32::consts::TAU * self.turn).sin();
        self.finish(pitch, Some(note), sway + self.sung, tuning, hop);
    }

    /// Die Note der Melodie, um Oktaven tiefer, wenn sie zu weit ueber der Stimme liegt. Im selben
    /// Ton kommt sie nicht wieder hoch.
    fn within_reach(&mut self, note: i32, pitch: f32, new: bool) -> i32 {
        let far = note as f32 + self.values[TRANSPOSE].round() - pitch - HIGHEST;
        let least = (far / 12.0).ceil().max(0.0) as i32;
        self.lowered = match self.lowered {
            (held, octaves) if held == note && !new => (note, octaves.max(least)),
            _ => (note, least),
        };
        note - 12 * self.lowered.1
    }

    /// Fuehrt `shift` im Modus "Natuerlich" nach.
    fn lean_towards(&mut self, note: f32, pitch: f32, hop: f32) {
        // Noch offen, ob ein neuer Ton beginnt: nicht zur alten Note zurueckziehen.
        if self.melody.wavers() {
            return;
        }
        let age = self.melody.age();
        let held = ease((age - RELAX.0) / (RELAX.1 - RELAX.0));
        let miss = note - pitch;
        let tolerance = self.values[TOLERANCE] / 100.0;
        let mut part = if tolerance > 0.0 {
            ease((miss.abs() - tolerance) / tolerance)
        } else {
            1.0
        };
        self.apart += (miss.abs() - self.apart) * coef(FLEX_SECS, 1.0 / hop);
        let flex = self.values[FLEX];
        // Neben der Melodie ist auch ein weiter Fehler keine Absicht.
        if flex > 0.0 && self.path.is_none() {
            let side = if pitch < note { -1 } else { 1 };
            let next = (1..=6).find(|k| melody::allowed(note as i32 + side * k, self.notes));
            let reach = 0.5 * next.unwrap_or(1) as f32;
            let far = ease((self.apart / reach - CATCH.0 * (1.0 - flex)) / CATCH.1);
            // Knapp ueber 0 % blendet der Regler ein.
            part *= 1.0 - far * (10.0 * flex).min(1.0);
        }
        let tempo = self.values[TEMPO];
        let change = self.values[CHANGE].min(CHANGE_LIMIT * tempo);
        let settled = ease(1_000.0 * age / (2.0 * change).max(1.0));
        let slower = 1.0 + HOLD * self.values[NATURAL] * held;
        let glide = (change + (tempo - change) * settled) * slower / 1_000.0;
        let k = if glide < hop {
            1.0
        } else {
            coef(glide, 1.0 / hop)
        };
        self.shift += (miss * part - self.shift) * k;
        if let Some(path) = &mut self.path {
            // Der Weg haengt nur an der Melodie. Springt die Stimme, kommt die Korrektur mit.
            // Nach dreimal dieser Zeit ist er zu 95 % da.
            let glide = change / 3_000.0;
            let k = if glide < hop {
                1.0
            } else {
                coef(glide, 1.0 / hop)
            };
            let free = ROAM + tolerance;
            *path += (note - *path) * k;
            self.shift = self.shift.clamp(*path - free - pitch, *path + free - pitch);
        }
        // Ausschlag um die Mitte des korrigierten Tons.
        let sounding = pitch + self.shift;
        let k = coef(CENTRE_SECS, 1.0 / hop);
        self.centre.0 += (sounding - self.centre.0) * k;
        self.centre.1 += (self.centre.0 - self.centre.1) * k;
        self.sung = self.values[SUNG] / 12.0 * held * (sounding - self.centre.1);
    }

    /// Ziel in Hz und Anzeige aus der Korrektur.
    fn finish(&mut self, pitch: f32, note: Option<i32>, sway: f32, tuning: f32, hop: f32) {
        let calm = self.effort * (1.0 - coef(CALM_SECS, 1.0 / hop));
        let moved = self.shift.abs() + sway.abs() + self.formant.get().abs();
        self.effort = calm.max(moved + self.values[TRANSPOSE].round().abs());
        self.tone = Some(Tone {
            pitch,
            note,
            cents: 100.0 * (self.shift + sway),
        });
        let goal = pitch + self.shift + sway + self.values[TRANSPOSE].round();
        self.target = Some(to_hz(goal + tuning));
    }

    /// Legt faellige Stuecke an oder wechselt zwischen Kopie und Korrektur.
    fn schedule(&mut self) {
        let now = self.now as f64;
        let voice = self.tracker.period().zip(self.target);
        if let Dry::Out(end, _) | Dry::In(end, _) = self.dry
            && now >= end
        {
            self.dry = match self.dry {
                Dry::Out(..) => Dry::Off,
                _ => Dry::On,
            };
        }
        match (self.dry, voice) {
            (Dry::On, Some((period, target))) => {
                // Das erste Stueck liegt genau auf der Kopie, der Einstieg ist phasengleich.
                let period = f64::from(period);
                let latency = self.latency_samples() as f64;
                let mut mark = self.tracker.mark_near(now + period - latency);
                if mark + latency <= now + 0.5 * period {
                    mark += period;
                }
                let centre = mark + latency;
                // Verschobene Formanten lesen auch hinter der Marke, bei "Live" fehlt das noch.
                let speed = self.speed();
                if self.is_live() && speed != 1.0 {
                    mark -= (Self::span(speed, period) / period).ceil() * period;
                }
                self.launch(mark, centre, period, target);
                self.dry = Dry::Out(centre, period.min(centre - now));
            }
            (Dry::Off | Dry::Out(..), Some((period, target))) => {
                let period = f64::from(period);
                if now >= self.next - self.flank.unwrap_or(1.0) * period {
                    let centre = self.next;
                    let mark = if self.is_live() {
                        self.past_mark(centre, period)
                    } else {
                        self.tracker.mark_near(centre - self.latency as f64)
                    };
                    self.launch(mark, centre, period, target);
                }
            }
            (Dry::Off, None) if now >= self.next - self.flank.unwrap_or(1.0) * self.width => {
                // Die Kopie uebernimmt die Stelle des naechsten Stuecks.
                let end = self.next.max(now + 0.25 * self.width);
                self.dry = Dry::In(end, end - now);
                self.release(now, end - now);
            }
            _ => {}
        }
    }

    /// Abstand zum naechsten Stueck. Ist die Stimme schon richtig, folgt er ihrer eigenen Periode
    /// und zieht den Versatz zum Original langsam auf 0. Sonst loeschen sich beide beim Mischen
    /// teilweise aus.
    fn spacing(&self, back: f64, period: f64, wanted: f64) -> f64 {
        let (still, full) = IN_TUNE;
        if self.mix.get() >= 1.0 {
            return wanted;
        }
        let ease = ((full - 100.0 * self.effort) / (full - still)).clamp(0.0, 1.0);
        let ahead = back - self.latency_samples() as f64;
        let ahead = ahead - (ahead / period).round() * period;
        let most = CATCH_UP * period;
        let follow = period - (0.1 * ahead).clamp(-most, most);
        wanted + (follow - wanted) * f64::from(ease)
    }

    fn is_live(&self) -> bool {
        self.choice(LIVE) == 1
    }

    /// Lesegeschwindigkeit der Stuecke, 1 laesst die Formanten stehen.
    fn speed(&self) -> f64 {
        f64::from((self.formant.get() / 12.0).exp2())
    }

    /// So weit liest ein Stueck mit dieser Geschwindigkeit naeher am Jetzt als an seiner Marke.
    fn span(speed: f64, period: f64) -> f64 {
        (1.0 - speed.min(1.0 / speed)) * period + TAPS as f64
    }

    /// Juengste Marke, deren Stueck um `centre` nie in die Zukunft liest. Der Rueckstand liegt
    /// zwischen 0 und einer Periode, mit verschobenen Formanten bis zu einer halben mehr.
    fn past_mark(&mut self, centre: f64, period: f64) -> f64 {
        let speed = self.speed();
        let least = if speed == 1.0 {
            // Eine Stimme, die schon richtig ist, soll nicht um eine Periode kippen.
            let near = if self.mix.get() < 1.0 { NEAR.1 } else { NEAR.0 };
            let steady = 100.0 * self.effort < IN_TUNE.1;
            (if steady { -near } else { BEHIND }) * period
        } else {
            Self::span(speed, period)
        };
        let last = centre - least;
        let mark = self.tracker.mark_near(last);
        if mark > last { mark - period } else { mark }
    }

    /// Laesst Stuecke, die darauf warten, ab `from` in der Zeit `len` ausklingen.
    fn release(&mut self, from: f64, len: f64) {
        for g in self.grains.iter_mut().filter(|g| g.on && g.fall.0 > from) {
            g.fall = (from, len);
        }
    }

    fn launch(&mut self, mark: f64, centre: f64, period: f64, target: f32) {
        let spacing = self.spacing(centre - mark, period, f64::from(self.sr / target));
        self.next = centre + spacing;
        self.width = period;
        let now = self.now as f64;
        // Lesestelle = Zeit - (Mitte - Marke), nie aus der Zukunft. Ganz nah am Jetzt fehlen die
        // Werte zum gebrochenen Lesen, dort reicht das naechste Sample.
        let mut back = (centre - mark).clamp(0.0, (self.lines[0].len() - TAPS) as f64);
        if back < TAPS as f64 / 2.0 {
            back = back.round();
        }
        let whole = back.ceil();
        // Hoehere Formanten: schneller lesen und im selben Mass kuerzer, sonst laegen vier Perioden
        // im Stueck.
        let speed = self.speed();
        let reach = period / speed.max(1.0);
        let ratio = spacing / period;
        let left = period.min(centre - now).max(1.0).min(reach);
        if self.flank.is_some() {
            self.release(now, left);
        }
        let near = self.is_live() && speed == 1.0 && (ratio - 1.0).abs() < SHORT.1;
        self.flank = near.then(|| {
            SHORT
                .0
                .max(SHORT_SECS * f64::from(self.sr) / period)
                .min(1.0)
        });
        // Wurzel, damit eine hoehere Stimme mit weniger Teiltoenen gleich laut bleibt.
        let wanted = if self.flank.is_some() {
            1.0
        } else {
            (ratio * speed.max(1.0)).sqrt() as f32
        };
        // Was die Stuecke davor in der Mitte noch beitragen, bringt danach das naechste noch einmal.
        let before: f64 = (self.grains.iter().filter(|g| g.on))
            .map(|g| f64::from(g.wanted) * g.weight(centre))
            .sum();
        let sides = if self.flank.is_some() { 1.0 } else { 2.0 };
        let total = wanted + (sides * before) as f32;
        let grain = Grain {
            centre,
            left,
            // Ein Stueck mit kurzer Flanke haelt, bis das naechste beginnt.
            fall: match self.flank {
                Some(flank) => (centre + 2.0 * period, flank * period),
                None => (centre, reach),
            },
            speed,
            table: Sinc::table(speed),
            back: whole as u64,
            lag: back,
            kernel: self.sinc.kernel((whole - back) as f32),
            gain: wanted * MOST / total.max(MOST),
            wanted,
            on: true,
        };
        if let Some(slot) = self.grains.iter_mut().find(|g| !g.on) {
            *slot = grain;
        }
    }

    /// Ein Ausgangswert je Kanal aus Kopie und Stuecken.
    fn render(&mut self) -> ([f32; 2], [f32; 2]) {
        let now = self.now as f64;
        let goal = f32::from(self.is_live());
        self.live += (goal - self.live).clamp(-self.live_step, self.live_step);
        let copy = self.now.wrapping_sub(self.latency as u64);
        let dry = [0, 1].map(|i| {
            let line = &self.lines[i];
            // An den Enden genau das Original.
            match self.live {
                0.0 => line.get(copy),
                1.0 => line.get(self.now),
                part => line.get(copy) + (line.get(self.now) - line.get(copy)) * ease(part),
            }
        });
        let level = match self.dry {
            Dry::On => 1.0,
            Dry::Off => 0.0,
            Dry::Out(end, len) => 1.0 - hann((end - now) / len),
            Dry::In(end, len) => hann((end - now) / len),
        } as f32;
        let mut wet = dry.map(|v| v * level);
        for g in self.grains.iter_mut().filter(|g| g.on) {
            let away = now - g.centre;
            let gone = now - g.fall.0;
            if gone >= g.fall.1 {
                g.on = false;
                continue;
            }
            if away < -g.left {
                continue;
            }
            let w = g.gain * g.weight(now) as f32;
            if g.speed == 1.0 {
                let at = self.now.wrapping_sub(g.back);
                for (out, line) in wet.iter_mut().zip(&self.lines) {
                    *out += w * line.read(at, &g.kernel);
                }
                continue;
            }
            // Zeit der Marke plus Weg im Stueck, in Samples vor jetzt.
            let back = (g.lag + away * (1.0 - g.speed)).clamp(TAPS as f64, self.reach);
            let whole = back.ceil();
            let kernel = self.sinc.kernel_from(g.table, (whole - back) as f32);
            let at = self.now.wrapping_sub(whole as u64);
            for (out, line) in wet.iter_mut().zip(&self.lines) {
                *out += w * line.read(at, &kernel);
            }
        }
        (dry, wet)
    }
}

impl Effect for Tuner {
    fn reset(&mut self) {
        self.tracker.reset();
        for line in &mut self.lines {
            line.clear();
        }
        for g in &mut self.grains {
            g.on = false;
        }
        self.now = 0;
        self.live = f32::from(self.is_live());
        self.dry = Dry::On;
        self.heard = None;
        // Wie weit die Stimme danebenliegt, bleibt bekannt.
        if self.auto() {
            self.finder.reset();
        } else {
            self.finder.rest();
        }
        self.melody.clear();
        self.guide.clear();
        (self.target, self.tone, self.path) = (None, None, None);
        (self.shift, self.effort, self.lean) = (0.0, 0.0, 0.0);
        self.lowered = (0, 0);
        self.notes = if self.auto() {
            self.finder.notes()
        } else {
            self.chosen_notes()
        };
        for knob in [
            &mut self.mix,
            &mut self.pitch,
            &mut self.formant,
            &mut self.depth,
        ] {
            knob.snap();
        }
        self.primed = false;
    }

    /// Aendert auch [`RackEffect::latency_samples`], loescht den Zustand und allokiert nicht.
    fn set_sample_rate(&mut self, sr: f32) {
        if !sr.is_finite() {
            return;
        }
        self.sr = sr.clamp(MIN_SR, self.max_sr);
        self.latency = (self.sr * LATENCY_SECS).round() as usize;
        self.mix_coef = coef(0.01, self.sr);
        self.live_step = 1.0 / (SWITCH_SECS * self.sr);
        self.tracker.set_sample_rate(self.sr);
        self.apply_range();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }
}

impl Tuner {
    fn run(&mut self, left: &mut [f32], right: &mut [f32], cue: Option<&Cue>) {
        self.primed = true;
        for ((l, r), at) in left.iter_mut().zip(right.iter_mut()).zip(0..) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            for (line, v) in self.lines.iter_mut().zip(x) {
                line.put(self.now, v);
            }
            if self.hear(x) {
                self.retune(cue.map(|c| (c, at)));
            }
            self.schedule();
            let (dry, wet) = self.render();
            let mix = self.mix.next(self.mix_coef);
            *l = sanitize(dry[0] + (wet[0] - dry[0]) * mix);
            *r = sanitize(dry[1] + (wet[1] - dry[1]) * mix);
            self.now += 1;
        }
    }
}

impl RackEffect for Tuner {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(value) = PARAMS.get(index).and_then(|p| p.accept(value)) else {
            return;
        };
        if index == FINE {
            // Die gemerkten Noten galten gegen die alte Stimmung.
            self.finder.shift((self.values[FINE] - value) / 100.0);
        }
        self.values[index] = value;
        match index {
            FINE => self.pitch.set(value / 100.0, -1.0, 1.0, !self.primed),
            FORMANT => self.formant.set(value, -12.0, 12.0, !self.primed),
            DEPTH => self.depth.set(value, 0.0, 100.0, !self.primed),
            RANGE => self.apply_range(),
            LIVE if !self.primed => self.live = value,
            MIX => self.mix.set(value, 0.0, 1.0, !self.primed),
            _ => {}
        }
    }

    /// Folgt sofort dem Schalter "Live".
    fn latency_samples(&self) -> usize {
        if self.is_live() { 0 } else { self.latency }
    }

    fn max_latency_samples(&self) -> usize {
        self.latency
    }

    fn pitch_reading(&self) -> Option<PitchReading> {
        let r = self.reading();
        let tone = r.tone.map(|t| PitchTone {
            pitch: t.pitch,
            // Ohne erlaubte Note bleibt die Stimme, wo sie ist.
            target: t.note.map_or(t.pitch, |n| n as f32),
            cents: t.cents,
        });
        let led = self.path.and(self.melody.note());
        Some(PitchReading {
            tone,
            key: r.key.map(|k| PitchKey {
                tonic: k.root,
                minor: k.minor,
            }),
            certainty: r.sure,
            // Bei einer Melodie gibt es nur die eine Note.
            notes: led.map_or(r.notes, |n| 1 << n.rem_euclid(12)),
        })
    }

    fn cue_source(&self) -> Option<u32> {
        let track = (self.values[SOURCE] as u32).checked_sub(1);
        track.filter(|_| self.choice(GOAL) == 1)
    }

    fn process_cued(&mut self, left: &mut [f32], right: &mut [f32], cue: &Cue) {
        // Ohne Quelle gilt auch eine mitgegebene Melodie nicht.
        let cue = self.cue_source().map(|_| cue);
        self.run(left, right, cue);
    }

    fn set_miss(&mut self, semis: Option<f32>) {
        self.given = semis.filter(|v| v.abs() < 1.5);
    }

    fn silent_gap_ms(&self) -> f32 {
        // Latenz und die laengste Flanke danach.
        2_000.0 * LATENCY_SECS
    }
}

/// Ob das Ergebnis von [`miss`] an diesem Regler haengt.
#[must_use]
pub fn tells(param: usize) -> bool {
    matches!(param, ROOT | SCALE | FINE | RANGE | KEY | GOAL) || (OWN..OWN + 12).contains(&param)
}

/// Wie weit eine ganze Aufnahme durchweg neben den Noten der festen Tonart liegt, in Halbtoenen
/// und auf ein Cent gerundet. Mit [`RackEffect::set_miss`] stimmt dann schon der erste Ton, egal
/// wo die Wiedergabe beginnt. `None` bei "Auto", bei einer Melodie als Ziel und ohne klares
/// Ergebnis. `values` sind alle Regler. Alloziert, nicht fuer den Audio Thread.
#[must_use]
pub fn miss(left: &[f32], right: &[f32], sample_rate: f32, values: &[f32]) -> Option<f32> {
    let mut fx = Tuner::new(sample_rate);
    for (index, &v) in values.iter().enumerate() {
        fx.set_param(index, v);
    }
    if fx.auto() || fx.choice(GOAL) == 1 {
        return None;
    }
    let tuning = fx.values[FINE] / 100.0;
    let mut whole = Whole::default();
    // Stille am Ende schliesst den letzten Ton ab.
    let rest = std::iter::repeat_n((&0.0, &0.0), (0.1 * sample_rate) as usize);
    for (l, r) in left.iter().zip(right).chain(rest) {
        let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
        if fx.hear(x) {
            fx.follow(tuning);
            whole.note_down(&fx.finder);
        }
    }
    let miss = whole.lean(fx.chosen_notes())?;
    Some((miss * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::bench::{Score, Style, cases, judge, phrase, sing};
    use super::probe::*;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Tuner::new(sr)));
    }

    #[test]
    fn no_knob_jumps_when_turned() {
        checks::turn_every_knob(|| Box::new(Tuner::new(SR)));
    }

    #[test]
    fn unvoiced_sound_passes_bit_exact_after_the_latency() {
        let mut t = Tuner::new(48_000.0);
        t.set_param(MODE, 1.0);
        let x: Vec<f32> = noise(24_000, 5).iter().map(|v| v * 0.3).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        t.process(&mut l, &mut r);
        let d = t.latency_samples();
        assert!(d as f32 <= 0.025 * 48_000.0);
        assert_eq!(l[d..], x[..x.len() - d]);
        assert_eq!(r[d..], x[..x.len() - d]);
    }

    /// Groesster Fehler in Cent, wenn jede Note der drei Stimmlagen um `wrong` daneben liegt.
    fn worst_cents(sr: f32, wrong: f64) -> f64 {
        let ranges = [[41, 48, 55], [48, 57, 69], [60, 69, 79]];
        let mut worst = 0.0f64;
        for (range, notes) in ranges.iter().enumerate() {
            for &note in notes {
                let mut fx = Tuner::new(sr);
                for (i, v) in [(MODE, 1.0), (RANGE, [0.0, 3.0, 2.0][range])] {
                    fx.set_param(i, v);
                }
                let x = voice(sr, 0.5, |_| note_hz(f64::from(note) + wrong / 100.0));
                let (l, _) = run(&mut fx, &x);
                let off = cents_off(&l[l.len() / 2..], sr, note_hz(f64::from(note)));
                worst = worst.max(off.abs());
            }
        }
        println!("{sr} Hz, {wrong:+} Cent gesungen: hoechstens {worst:.2} Cent Fehler");
        worst
    }

    #[test]
    fn hard_tuning_lifts_a_flat_voice_to_the_note() {
        assert!(worst_cents(SR, -40.0) < 1.0);
    }

    #[test]
    fn hard_tuning_lowers_a_sharp_voice_to_the_note() {
        assert!(worst_cents(SR, 45.0) < 1.0);
    }

    #[test]
    fn hard_tuning_works_at_another_rate() {
        assert!(worst_cents(44_100.0, -20.0) < 1.0);
    }

    #[test]
    fn tuning_holds_with_a_breathy_voice() {
        let mut seed = 1u32;
        for note in [45.0, 57.0, 69.0] {
            let mut x = voice(SR, 1.0, |_| note_hz(note + 0.3));
            let loud = rms(&x) as f32;
            for v in &mut x {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v += (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * loud * 0.087;
            }
            let mut fx = Tuner::new(SR);
            fx.set_param(MODE, 1.0);
            let (l, _) = run(&mut fx, &x);
            let off = cents_off(&l[24_000..], SR, note_hz(note));
            let dirt = off_grid_db(&l[24_000..], SR, note_hz(note));
            println!("Hauchig {note}: {off:.2} Cent, Reste {dirt:.1} dB");
            assert!(off.abs() < 5.0 && dirt < -25.0, "{note}: {off} {dirt}");
        }
    }

    /// Projekte speichern Nummern. Was es zuerst gab, behaelt seine Nummer und Bedeutung.
    #[test]
    fn the_first_seven_knobs_keep_their_numbers() {
        use crate::rack::Map;
        let names = PARAMS.map(|p| p.name);
        let first = [
            "Grundton",
            "Tonleiter",
            "Tempo",
            "Natürlich",
            "Feinstimmung",
            "Stimmlage",
            "Mix",
        ];
        assert_eq!(names[..7], first);
        let ranges = [2, 3, 4, 6].map(|i| (PARAMS[i].min, PARAMS[i].max));
        assert_eq!(
            ranges,
            [(0.0, 400.0), (0.0, 1.0), (-100.0, 100.0), (0.0, 1.0)]
        );
        // Chromatisch, Dur, Moll, Pentatonisch.
        let old = [
            0b1111_1111_1111,
            0b1010_1011_0101,
            0b0101_1010_1101,
            0b0010_1001_0101,
        ];
        assert_eq!(SCALE_BITS[..4], old);
        // Tief, Mittel, Hoch.
        let Map::Choice(voices) = PARAMS[RANGE].map else {
            panic!("keine Wahl");
        };
        assert_eq!(voices[..3], ["Bass", "Auto", "Sopran"]);
        assert_eq!(PARAMS[RANGE].default, 1.0);
        assert_eq!(names[31..], ["Ziel", "Oktave", "Quelle"]);
    }

    /// Tief, Mittel und Hoch reichten zuerst von 62 bis 400, 90 bis 700 und 150 bis 1100 Hz.
    #[test]
    fn the_first_three_voices_still_reach_their_old_ends() {
        for (range, hz) in [
            (0, 65.0),
            (0, 390.0),
            (1, 95.0),
            (1, 680.0),
            (2, 155.0),
            (2, 1_050.0),
        ] {
            let mut fx = Tuner::new(SR);
            fx.set_param(MODE, 1.0);
            fx.set_param(RANGE, range as f32);
            let note = (69.0 + 12.0 * (hz / 440.0f64).log2()).round();
            let x = voice(SR, 1.0, |_| note_hz(note + 0.3));
            let (l, _) = run(&mut fx, &x);
            let off = cents_off(&l[24_000..], SR, note_hz(note));
            assert!(off.abs() < 3.0, "Lage {range}, {hz} Hz: {off:.1} Cent");
        }
    }

    #[test]
    fn tuning_follows_the_scale_and_fine_tune() {
        let mut fx = Tuner::new(SR);
        // C Dur, Cis gesungen mit Zug nach oben: es muss D werden, 20 Cent hoeher.
        for (i, v) in [(MODE, 1.0), (SCALE, 1.0), (FINE, 20.0)] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 1.0, |_| note_hz(61.4));
        let (l, _) = run(&mut fx, &x);
        let off = cents_off(&l[24_000..], SR, note_hz(62.2));
        assert!(off.abs() < 3.0, "{off}");
    }

    #[test]
    fn tuning_keeps_the_formants_and_the_level() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [(MODE, 1.0), (SCALE, 3.0)] {
            fx.set_param(i, v);
        }
        // Pentatonik in C kennt kein F, das zu hohe F geht 1.3 Halbtoene hinauf zu G.
        let sung = 53.7;
        let x = voice(SR, 1.2, |_| note_hz(sung));
        let (l, _) = run(&mut fx, &x);
        let (tail, dry) = (&l[28_800..], &x[28_800..]);
        let target = note_hz(55.0);
        assert!(cents_off(tail, SR, target).abs() < 3.0);
        // Vergleich mit derselben Stimme, die gleich richtig gesungen haette.
        let ideal = voice(SR, 1.2, |_| target);
        let worst = (1..=14)
            .map(|k| target * f64::from(k))
            .map(|f| db(level_at(tail, SR, f) / level_at(&ideal[28_800..], SR, f)).abs())
            .fold(0.0, f64::max);
        println!(
            "Tuner Teiltoene gegen die Stimme auf der Zielnote: hoechstens {worst:.1} dB daneben"
        );
        assert!(worst < 3.0, "{worst}");
        let gain = db(rms(tail) / rms(dry));
        assert!(gain.abs() < 2.0, "{gain} dB");
        let dirt = off_grid_db(tail, SR, target);
        println!("Tuner Reste zwischen den Teiltoenen: {dirt:.1} dB");
        assert!(dirt < -40.0, "{dirt}");
    }

    /// Groesste Abweichung der Tonhoehe von ihrem Mittel in Cent, in Fenstern von 40 ms.
    fn vibrato_depth(x: &[f32], f0: f64) -> f64 {
        let pitches: Vec<f64> = x
            .windows(1_920)
            .step_by(960)
            .map(|w| {
                // Grobe Fenster: Schwerpunkt der Spitze ueber 200 Cent.
                let at = |c: i32| level_at(w, SR, f0 * (f64::from(c) / 1_200.0).exp2());
                let best = (-20..=20)
                    .map(|c| c * 10)
                    .max_by(|&a, &b| at(a).total_cmp(&at(b)));
                f64::from(best.unwrap_or(0))
            })
            .collect();
        let mean = pitches.iter().sum::<f64>() / pitches.len() as f64;
        pitches.iter().map(|p| (p - mean).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn natural_lets_vibrato_through_and_hard_removes_it() {
        let sung = |t: f64| note_hz(69.15 + 0.35 * (TAU * 5.5 * t).sin());
        let x = voice(SR, 2.0, sung);
        let depth = |natural: f32| {
            let mut fx = Tuner::new(SR);
            for (i, v) in [(MODE, f32::from(natural == 0.0)), (NATURAL, natural)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            vibrato_depth(&l[48_000..], 440.0)
        };
        let (hard, natural) = (depth(0.0), depth(1.0));
        println!("Vibrato hart {hard:.0} Cent, natuerlich {natural:.0} Cent");
        assert!(hard <= 12.0, "{hard}");
        assert!((25.0..=50.0).contains(&natural), "{natural}");
    }

    /// Eine Stimme genau auf der Note braucht keine Korrektur, das Trockensignal darf sich mit
    /// dem Effekt nicht ausloeschen.
    #[test]
    fn half_mix_of_a_voice_in_tune_does_not_comb() {
        let mut worst = (0.0f64, f64::MIN);
        for (note, off) in [
            (40.0, 0.0),
            (45.0, 0.01),
            (57.0, 0.0),
            (57.0, 0.01),
            (60.0, -0.01),
            (64.0, 0.0),
            (69.0, 0.0),
        ] {
            let x = voice(SR, 1.0, |_| note_hz(note + off));
            let mut fx = Tuner::new(SR);
            // Die Stimmlagen von damals: Tief und Mittel.
            let range = if note < 45.0 { 0.0 } else { 1.0 };
            for (i, v) in [(MODE, 1.0), (RANGE, range), (MIX, 0.5)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            let dry = &x[24_000 - fx.latency_samples()..];
            let rest: Vec<f32> = l[24_000..].iter().zip(dry).map(|(a, b)| a - b).collect();
            let gain = db(rms(&l[24_000..]) / rms(&x[24_000..]));
            let rest = db(rms(&rest) / rms(&x));
            println!("Mix 50 % auf Note {note}: {gain:.2} dB, Abweichung {rest:.1} dB");
            worst = (worst.0.max(gain.abs()), worst.1.max(rest));
        }
        assert!(worst.0 < 0.5 && worst.1 < -15.0, "{worst:.1?}");
    }

    #[test]
    fn after_reset_it_sounds_like_a_fresh_one() {
        check_reset(|| {
            let mut fx = Tuner::new(SR);
            fx.set_param(SCALE, 1.0);
            fx.set_param(FINE, 20.0);
            fx
        });
    }

    #[test]
    fn slow_tempo_glides_to_the_note() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [
            (TEMPO, 300.0),
            (CHANGE, 300.0),
            (NATURAL, 0.0),
            (TOLERANCE, 0.0),
        ] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 3.0, |_| note_hz(69.4));
        let (l, _) = run(&mut fx, &x);
        let early = cents_off(&l[4_800..14_400], SR, 440.0);
        let late = cents_off(&l[110_000..], SR, 440.0);
        assert!(early > 15.0 && late.abs() < 3.0, "{early} {late}");
    }

    /// Uebergaenge zwischen Rauschen, Ton und Stille duerfen nicht knacken.
    #[test]
    fn tuner_switches_between_voice_and_noise_without_jumps() {
        let mut fx = Tuner::new(SR);
        fx.set_param(MODE, 1.0);
        let tone = voice(SR, 0.2, |_| note_hz(57.4));
        let mut x = Vec::new();
        for _ in 0..8 {
            // Weiche Raender, damit nur der Effekt knacken kann.
            x.extend(tone.iter().enumerate().map(|(i, v)| {
                let edge = i.min(tone.len() - 1 - i) as f32 / 480.0;
                v * edge.min(1.0)
            }));
            x.extend([0.0; 2_400]);
        }
        let (l, _) = run(&mut fx, &x);
        let step = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(step(&l) < 1.4 * step(&x), "{} {}", step(&l), step(&x));
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Tuner::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = Tuner::new(SR);
        fx.set_param(MIX, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Tuner::new(sr)));
        // Teuerste Stellung: eine Oktave hoeher und eigene Formanten.
        probe::block_load(|sr| {
            let mut fx = Tuner::new(sr);
            for (i, v) in [HARD, (TRANSPOSE, 12.0), (FORMANT, -12.0)] {
                fx.set_param(i, v);
            }
            Box::new(fx)
        });
    }

    fn build(knobs: &[(usize, f32)]) -> Tuner {
        let mut fx = Tuner::new(SR);
        for &(i, v) in knobs {
            fx.set_param(i, v);
        }
        fx
    }

    const HARD: (usize, f32) = (MODE, 1.0);
    const AUTO: (usize, f32) = (KEY, 0.0);

    /// Eine Phrase je Grundton, die grosse Tabelle singt sie ganz.
    fn judged(style: Style, knobs: &[(usize, f32)], roots: &[f64]) -> Vec<Score> {
        roots
            .iter()
            .zip(77..)
            .map(|(&root, seed)| {
                let notes = &phrase(root)[..if roots.len() > 5 { 10 } else { 6 }];
                judge(&mut build(knobs), &sing(notes, style, seed)).0
            })
            .collect()
    }

    fn style(name: &str) -> Style {
        let found = cases().into_iter().find(|c| c.0 == name);
        found.map_or(bench::CLEAN, |c| c.1)
    }

    #[test]
    fn a_real_sounding_voice_lands_on_its_notes() {
        for s in judged(style("echt"), &[HARD], &[41.0, 62.0]) {
            assert!(s.octave < 0.3 && s.gross < 0.3 && s.missed < 4.0, "{s:?}");
            assert!(s.wrong_note < 0.5 && s.flips == 0, "{s:?}");
            assert!(s.onset.1 < 90.0 && s.cents.1 < 3.0, "{s:?}");
            assert!(s.clicks == 0 && s.unvoiced < -150.0, "{s:?}");
        }
    }

    #[test]
    fn breath_and_a_quiet_backing_do_not_confuse_the_octave() {
        for (name, root) in [("hauchig", 48.0), ("Playback -25 dB", 62.0)] {
            for s in judged(style(name), &[HARD], &[root]) {
                assert!(s.octave < 0.5 && s.wrong_note < 0.5, "{name} {s:?}");
                assert!(s.cents.1 < 3.0 && s.clicks == 0, "{name} {s:?}");
            }
        }
    }

    #[test]
    fn a_faint_high_tail_after_a_low_tone_is_not_a_note() {
        let mut worst = 0.0f32;
        for buzz in [74.0, 76.0, 78.0] {
            let mut fx = build(&[HARD]);
            let mut x = voice(SR, 1.5, |_| note_hz(50.0));
            // Kurzer Rest ganz oben, wie beim Ausklingen eines Wortes.
            x.extend(voice(SR, 0.04, |_| note_hz(buzz)).iter().map(|v| 0.02 * v));
            x.extend([0.0; 4_800]);
            for c in x.chunks_mut(96) {
                fx.process(c, &mut c.to_vec());
                worst = worst.max(fx.reading().tone.map_or(0.0, |t| t.pitch));
            }
        }
        println!("Hoechste gemeldete Tonhoehe: {worst:.1}");
        assert!(worst < 70.0, "{worst}");
    }

    #[test]
    fn a_breathy_low_voice_is_followed_without_gaps() {
        for s in judged(style("hauchig"), &[HARD], &[38.0]) {
            println!("Tief und hauchig: {s:.2?}");
            assert!(s.missed < 3.2 && s.octave < 0.1 && s.flips == 0, "{s:?}");
        }
    }

    #[test]
    fn wide_vibrato_does_not_flutter_between_notes() {
        for s in judged(style("Vibrato weit"), &[], &[41.0, 55.0]) {
            assert!(s.wrong_note < 1.0 && s.flutter <= 1, "{s:?}");
        }
    }

    /// Ohne Vorausschau ist eine tiefe Stimme ungenauer: je laenger die Periode, desto weiter muss
    /// die naechste vorausgesagt werden. Die Grenzen liegen knapp ueber der Messung.
    #[test]
    fn live_lands_on_the_notes_without_lookahead() {
        for (root, most) in [(41.0, 3.0), (62.0, 4.2)] {
            for s in judged(style("echt"), &[HARD, (LIVE, 1.0)], &[root]) {
                println!("Live {root}: {s:.2?}");
                assert!(
                    s.octave < 0.1 && s.wrong_note < 0.5 && s.flips == 0,
                    "{s:?}"
                );
                assert!(s.cents.0 < 1.5 && s.cents.1 < most, "{s:?}");
                assert!(s.clicks == 0 && s.unvoiced < -150.0, "{s:?}");
            }
        }
    }

    /// Wer nicht trifft, soll in "Hart" trotzdem auf der gemeinten Note landen.
    #[test]
    fn untrained_voices_land_on_the_meant_notes() {
        for (name, most, flutter) in [
            ("-30 Cent", 1.0, 1),
            // Bis der Versatz bekannt ist, sind die ersten Toene falsch.
            ("-80 Cent", 10.0, 2),
            ("-120 Cent", 16.0, 2),
            ("rutscht 100", 4.0, 2),
            ("zittert 40", 5.0, 6),
        ] {
            let style = bench::untrained().iter().find(|s| s.0 == name).unwrap().1;
            let take = bench::sing(&bench::tune(57.0), style, 4);
            let mut fx = Tuner::new(SR);
            for (index, v) in [HARD, (ROOT, 9.0), (SCALE, 1.0)] {
                fx.set_param(index, v);
            }
            let s = bench::judge(&mut fx, &take).0;
            println!("{name}: {s:.2?}");
            assert!(s.wrong_note < most && s.flutter <= flutter, "{name}: {s:?}");
        }
    }

    /// Anteil falscher Noten beim ersten Durchlauf und beim zweiten nach `reset`.
    fn twice(name: &str) -> [f64; 2] {
        let style = bench::untrained().iter().find(|s| s.0 == name).unwrap().1;
        let take = bench::sing(&bench::tune(57.0), style, 4);
        let mut fx = build(&[HARD, (ROOT, 9.0), (SCALE, 1.0)]);
        let first = bench::judge(&mut fx, &take).0.wrong_note;
        fx.reset();
        [first, bench::judge(&mut fx, &take).0.wrong_note]
    }

    /// Stop und Neustart: der Versatz der Stimme muss nicht neu gelernt werden.
    #[test]
    fn a_second_pass_knows_how_far_off_the_voice_is() {
        for name in ["-50 Cent", "-80 Cent", "-120 Cent"] {
            let [first, second] = twice(name);
            println!("{name}: falsche Note {first:.2} %, danach {second:.2} %");
            assert!(second < 1.0, "{name}: {second}");
        }
    }

    /// Singt nacheinander Phrasen aus je `notes` Toenen, jede mit eigenem Versatz in Cent, und
    /// liefert je Phrase den Anteil falscher Noten. Dazwischen schlaeft die Kette ein und die
    /// Engine setzt zurueck.
    fn phrases(notes: usize, offs: &[f64]) -> Vec<f64> {
        let tune = bench::tune(57.0);
        let mut fx = build(&[HARD, (ROOT, 9.0), (SCALE, 1.0)]);
        let wrong = (offs.iter().enumerate()).map(|(n, &off)| {
            let from = n * notes % (tune.len() - notes);
            let plain = bench::untrained()[0].1;
            let style = Style { off, ..plain };
            let take = bench::sing(&tune[from..from + notes], style, n as u32 + 1);
            let wrong = bench::judge(&mut fx, &take).0.wrong_note;
            fx.reset();
            wrong
        });
        let wrong: Vec<f64> = wrong.collect();
        println!("je {notes} Toene, {offs:?} Cent: falsch {wrong:.0?} %");
        wrong
    }

    /// Kurze Phrasen mit Pausen sagen zusammen, wie weit die Stimme danebenliegt.
    #[test]
    fn short_phrases_add_up_to_how_far_off_the_voice_is() {
        for (notes, off) in [(2, -80.0), (3, 80.0)] {
            let wrong = phrases(notes, &[off; 5]);
            assert!(wrong[1..].iter().all(|w| *w < 3.0), "{off}: {wrong:.0?}");
        }
        // Weit daneben, der Weg darf auch ueber viele Phrasen nicht weiterwandern.
        let wrong = phrases(3, &[-120.0; 10]);
        assert!(wrong[1..].iter().all(|w| *w < 3.0), "{wrong:.0?}");
    }

    /// Wer trifft, wird nach einer anderen Stimme spaetestens ab der zweiten Phrase in Ruhe
    /// gelassen. Umgekehrt dauert es laenger, neun Toene: richtige Saenger gehen vor.
    #[test]
    fn another_voice_is_heard_afresh() {
        for (notes, before) in [(2, -120.0), (3, -80.0), (4, 80.0)] {
            let mut offs = vec![before; 3];
            offs.extend([0.0; 3]);
            let wrong = phrases(notes, &offs);
            assert!(wrong[4..].iter().all(|w| *w < 3.0), "{before}: {wrong:.0?}");
        }
        let wrong = phrases(3, &[0.0, 0.0, 0.0, -80.0, -80.0, -80.0, -80.0]);
        assert!(wrong[6..].iter().all(|w| *w < 3.0), "{wrong:.0?}");
    }

    /// Wer trifft, trifft auch in noch so kurzen Phrasen.
    #[test]
    fn a_voice_in_tune_is_never_moved() {
        for notes in [1, 3] {
            let wrong = phrases(notes, &[0.0; 6]);
            assert!(wrong.iter().all(|w| *w < 3.0), "{notes}: {wrong:.0?}");
        }
    }

    /// Fester Vorrat, alle Regler: so bekommt [`miss`] sie.
    const FIXED: [(usize, f32); 3] = [HARD, (ROOT, 9.0), (SCALE, 1.0)];

    fn off_by(off: f64, seed: u32) -> bench::Take {
        let plain = bench::untrained()[0].1;
        bench::sing(&bench::tune(57.0), Style { off, ..plain }, seed)
    }

    /// Mit dem Wert aus der ganzen Aufnahme stimmt der erste Ton, auch mitten im Lied.
    #[test]
    fn what_the_whole_take_tells_holds_from_the_first_note() {
        for off in [-120.0, -80.0, -50.0, 0.0, 80.0] {
            let take = off_by(off, 4);
            let mut fx = build(&FIXED);
            let found = miss(&take.x, &take.x, SR, &fx.values.to_vec());
            println!("{off} Cent: gefunden {found:?}");
            assert!(found.is_some_and(|m| (f64::from(m) - off / 100.0).abs() < 0.06));
            fx.set_miss(found);
            for from in [0, 3 * 48_000] {
                let part = bench::Take {
                    x: take.x[from..].to_vec(),
                    pitch: take.pitch[from..].to_vec(),
                    want: take.want[from..].to_vec(),
                };
                let wrong = bench::judge(&mut fx, &part).0.wrong_note;
                assert!(wrong < 1.0, "{off} ab {from}: {wrong}");
                fx.reset();
            }
        }
    }

    /// Auf einer Spur koennen mehrere singen. Dann gewinnt, was gerade zu hoeren ist.
    #[test]
    fn a_clear_contradiction_beats_what_was_given() {
        for (given, off) in [(-0.8, 0.0), (0.8, 0.0), (-1.2, 0.0), (0.0, -80.0)] {
            let mut fx = build(&FIXED);
            fx.set_miss(Some(given));
            let first = bench::judge(&mut fx, &off_by(off, 4)).0.wrong_note;
            fx.reset();
            let then = bench::judge(&mut fx, &off_by(off, 5)).0.wrong_note;
            println!("{given} gegeben, {off} Cent gesungen: falsch {first:.0} %, dann {then:.0} %");
            assert!(first < 40.0 && then < 3.0, "{given}: {first} {then}");
        }
    }

    #[test]
    fn nothing_is_told_without_a_fixed_scale_or_a_clear_voice() {
        let take = off_by(-80.0, 4);
        let told =
            |knobs: &[(usize, f32)], x: &[f32]| miss(x, x, SR, &build(knobs).values.to_vec());
        assert_eq!(told(&[AUTO], &take.x), None);
        assert_eq!(told(&[(GOAL, 1.0)], &take.x), None);
        assert_eq!(told(&FIXED, &noise(48_000, 3)), None);
        assert_eq!(told(&FIXED, &[]), None);
    }

    #[test]
    #[ignore = "Messung"]
    fn bench_table() {
        for (mode, knobs) in [
            ("Hart", &[HARD][..]),
            ("Hart, Live", &[HARD, (LIVE, 1.0)]),
            ("Vorgabe", &[]),
            ("Vorgabe, Live", &[(LIVE, 1.0)]),
        ] {
            println!("== {mode}");
            for (name, style) in cases() {
                let roots: Vec<f64> = [41.0, 48.0, 55.0, 62.0, 68.0].repeat(3);
                let all = judged(style, knobs, &roots);
                let sum = |f: fn(&Score) -> f64| all.iter().map(f).sum::<f64>();
                let mean = |f: fn(&Score) -> f64| sum(f) / all.len() as f64;
                let top = |f: fn(&Score) -> f64| all.iter().map(f).fold(-200.0, f64::max);
                println!(
                    "{name:16} Oktave {:5.2} grob {:5.2} fehlt {:5.2} falsche Note {:5.2} kippt {:3} flattert {:3} Einsatz {:3.0}/{:3.0} ms Cent {:4.1}/{:4.1} Knackser {} stimmlos {:.0} dB",
                    mean(|s| s.octave),
                    mean(|s| s.gross),
                    mean(|s| s.missed),
                    mean(|s| s.wrong_note),
                    sum(|s| s.flips as f64),
                    sum(|s| s.flutter as f64),
                    mean(|s| s.onset.0),
                    top(|s| s.onset.1),
                    mean(|s| s.cents.0),
                    mean(|s| s.cents.1),
                    sum(|s| s.clicks as f64),
                    top(|s| s.unvoiced)
                );
            }
        }
    }

    /// Rest an Vibrato in Cent bei einem Ton mit 35 Cent Ausschlag, zweite Haelfte von 2 s.
    fn leftover(knobs: &[(usize, f32)]) -> f64 {
        let x = voice(SR, 2.0, |t| note_hz(69.15 + 0.35 * (TAU * 5.5 * t).sin()));
        let (l, _) = run(&mut build(knobs), &x);
        fine_depth(&l[48_000..], 440.0)
    }

    /// Mitte und groesster Ausschlag der Tonhoehe in Cent um `f0`.
    fn swing(x: &[f32], f0: f64) -> (f64, f64) {
        let cents = |w: &[f32]| cents_off(w, SR, f0);
        let all: Vec<f64> = x.windows(2_400).step_by(960).map(cents).collect();
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        (
            mean,
            all.iter().map(|c| (c - mean).abs()).fold(0.0, f64::max),
        )
    }

    fn fine_depth(x: &[f32], f0: f64) -> f64 {
        swing(x, f0).1
    }

    #[test]
    fn hard_leaves_no_vibrato_and_ignores_the_gentle_knobs() {
        let rest = leftover(&[HARD, (TOLERANCE, 50.0), (NATURAL, 1.0), (TEMPO, 400.0)]);
        println!("Hart: {rest:.2} Cent Rest");
        assert!(rest < 3.0, "{rest}");
    }

    #[test]
    fn tempo_goes_from_hard_to_barely_there() {
        let rest = [0.0, 25.0, 100.0].map(|ms| leftover(&[(TEMPO, ms), (NATURAL, 0.0)]));
        println!("Vibrato 35 Cent bei Tempo 0, 25 und 100 ms: {rest:.1?} Cent");
        assert!(rest[0] < 3.0, "{rest:?}");
        assert!(
            (12.0..28.0).contains(&rest[1]) && rest[2] > 28.0,
            "{rest:?}"
        );
        // Auch mit "Natuerlich" bleibt 0 ms hart.
        assert!(leftover(&[(TEMPO, 0.0), (NATURAL, 1.0)]) < 3.0);
    }

    /// Rest einer falschen Tonhoehe in Cent, in den 60 ms ab `at` Sekunden nach dem Einsatz eines
    /// 40 Cent zu hohen Tons.
    fn miss_after(at: f32, knobs: &[(usize, f32)]) -> f64 {
        let mut fx = build(knobs);
        let x = voice(SR, 1.0, |t| {
            // Ab 0.45 s sinkt der Ton um 40 Cent, vorher sitzt er zu hoch.
            note_hz(if t < 0.45 { 57.4 } else { 57.0 })
        });
        let (l, _) = run(&mut fx, &x);
        let from = (at * SR) as usize + fx.latency_samples();
        cents_off(&l[from..from + 2_880], SR, note_hz(57.0))
    }

    #[test]
    fn natural_slows_held_tones_and_leaves_short_ones_at_the_set_tempo() {
        let strict = [(TEMPO, 25.0), (CHANGE, 25.0), (NATURAL, 0.0)];
        let loose = [(TEMPO, 25.0), (CHANGE, 25.0), (NATURAL, 1.0)];
        // Kurz nach dem Einsatz gleich schnell, auf dem gehaltenen Ton deutlich langsamer.
        let early = (miss_after(0.06, &strict), miss_after(0.06, &loose));
        let late = (miss_after(0.55, &strict), miss_after(0.55, &loose));
        println!("Einsatz {early:.1?}, gehalten {late:.1?} Cent (streng, locker)");
        assert!((early.0 - early.1).abs() < 3.0, "{early:?}");
        assert!(late.0.abs() < 4.0 && late.1 < -12.0, "{late:?}");
    }

    #[test]
    fn flex_only_catches_what_is_close_to_a_note() {
        let flex = |sung: f64, amount: f32| held(sung, &[(FLEX, amount), (TOLERANCE, 0.0)]);
        // Nahe an der Note immer korrigiert, weit weg nur ohne Flex.
        assert!(flex(57.08, 1.0).abs() < 1.5);
        assert!(flex(57.42, 0.0).abs() < 1.5);
        assert!((flex(57.42, 1.0) - 42.0).abs() < 1.5);
        // Der Regler wirkt ueber den ganzen Weg, ohne Sprung und immer in eine Richtung.
        let steps: Vec<f64> = (0..=10).map(|i| flex(57.42, i as f32 * 0.1)).collect();
        println!("Flex 0 bis 100 % bei 42 Cent: {steps:.1?}");
        assert!(
            steps
                .windows(2)
                .all(|w| (-1.0..10.0).contains(&(w[1] - w[0]))),
            "{steps:?}"
        );
        assert!((14.0..30.0).contains(&steps[6]), "{steps:?}");
        assert!((held(57.42, &[HARD, (FLEX, 1.0)])).abs() < 1.5);
    }

    #[test]
    fn vibrato_scales_what_is_sung_and_keeps_the_middle() {
        // Langes Tempo, damit die Korrektur selbst das Vibrato stehen laesst.
        let sung = |amount: f32, wave: f64| {
            let x = voice(SR, 2.5, |t| note_hz(69.0 + wave * (TAU * 5.5 * t).sin()));
            let (l, _) = run(&mut build(&[(TEMPO, 200.0), (SUNG, amount)]), &x);
            let (middle, depth) = swing(&l[48_000..], 440.0);
            (depth, middle)
        };
        let [gone, same, double] = [-12.0, 0.0, 12.0].map(|v| sung(v, 0.35));
        println!("Vibrato -12, 0, +12: {gone:.1?} {same:.1?} {double:.1?}");
        assert!(gone.0 < 6.0 && double.0 > 1.7 * same.0 && double.0 < 2.3 * same.0);
        assert!([gone, same, double].iter().all(|v| v.1.abs() < 4.0));
        let still = sung(12.0, 0.0);
        assert!(still.0 < 1.0 && still.1.abs() < 1.0, "{still:?}");
        assert!(leftover(&[HARD, (SUNG, 12.0)]) < 3.0);
    }

    /// Verstimmung eines gehaltenen Tons nach der Korrektur.
    fn held(sung: f64, knobs: &[(usize, f32)]) -> f64 {
        let x = voice(SR, 1.0, |_| note_hz(sung));
        let (l, _) = run(&mut build(knobs), &x);
        cents_off(&l[24_000..], SR, note_hz(sung.round()))
    }

    #[test]
    fn tolerance_lets_small_errors_stand_and_fixes_large_ones() {
        assert!((held(57.10, &[(TOLERANCE, 20.0)]) - 10.0).abs() < 1.0);
        assert!(held(57.10, &[(TOLERANCE, 0.0)]).abs() < 1.0);
        assert!(held(57.45, &[(TOLERANCE, 20.0)]).abs() < 1.0);
    }

    #[test]
    fn scale_follows_root_and_own_notes() {
        let fx = build(&[(ROOT, 9.0), (SCALE, 2.0)]);
        // A Moll hat dieselben Noten wie C Dur.
        assert_eq!(fx.chosen_notes(), SCALE_BITS[1]);
        let mut own = build(&[(ROOT, 9.0), (SCALE, 9.0)]);
        assert_eq!(own.chosen_notes(), SCALE_BITS[0]);
        for class in 0..12 {
            own.set_param(OWN + class, f32::from(class == 4 || class == 7));
        }
        assert_eq!(own.chosen_notes(), 1 << 4 | 1 << 7);
    }

    #[test]
    fn without_any_note_nothing_is_corrected() {
        let knobs: Vec<_> = (0..12).map(|i| (OWN + i, 0.0)).collect();
        let knobs = [&[HARD, (SCALE, 9.0)][..], &knobs].concat();
        assert!((held(57.3, &knobs) - 30.0).abs() < 1.0);
    }

    #[test]
    fn own_vibrato_starts_late_and_has_its_depth() {
        let x = voice(SR, 2.0, |_| note_hz(69.2));
        let knobs = [HARD, (DEPTH, 40.0), (DELAY, 500.0)];
        let (l, _) = run(&mut build(&knobs), &x);
        let (early, late) = (
            fine_depth(&l[9_600..24_000], 440.0),
            fine_depth(&l[57_600..], 440.0),
        );
        println!("Eigenes Vibrato: {early:.1} dann {late:.1} Cent");
        assert!(
            early < 3.0 && (25.0..=45.0).contains(&late),
            "{early} {late}"
        );
    }

    #[test]
    fn transpose_moves_whole_steps_and_keeps_level_and_formants() {
        let x = voice(SR, 1.0, |_| note_hz(53.2));
        for steps in [-12.0, -5.0, 7.0, 12.0] {
            let (l, _) = run(&mut build(&[HARD, (TRANSPOSE, steps)]), &x);
            let hz = note_hz(53.0 + f64::from(steps));
            let off = cents_off(&l[24_000..], SR, hz);
            let gain = db(rms(&l[24_000..]) / rms(&x[24_000..]));
            println!("Transponieren {steps:+}: {off:.2} Cent, {gain:+.1} dB");
            assert!(off.abs() < 1.5 && gain.abs() < 4.0, "{steps} {off} {gain}");
        }
    }

    #[test]
    fn formant_moves_the_colour_but_not_the_pitch() {
        let x = voice(SR, 1.0, |_| note_hz(45.0));
        let hz = note_hz(45.0);
        let colour = |steps: f32| {
            let (l, _) = run(&mut build(&[HARD, (FORMANT, steps)]), &x);
            let tail = &l[24_000..];
            assert!(cents_off(tail, SR, hz).abs() < 1.5, "{steps}");
            let gain = db(rms(tail) / rms(&x[24_000..]));
            let share = 2.0f64.powf(f64::from(steps) / 12.0);
            let peak = first_formant(tail, SR, hz, (500.0 * share, 950.0 * share));
            println!("Formant {steps:+}: Schwerpunkt {peak:.0} Hz, {gain:+.1} dB");
            assert!(gain.abs() < 4.0, "{steps} {gain}");
            peak
        };
        let (low, mid, high) = (colour(-5.0), colour(0.0), colour(5.0));
        assert!((low / mid - 0.75).abs() < 0.08, "{low} {mid}");
        assert!((high / mid - 1.33).abs() < 0.12, "{high} {mid}");
    }

    #[test]
    fn reading_shows_pitch_note_and_correction() {
        let mut fx = build(&[HARD]);
        assert_eq!(fx.reading().tone, None);
        run(&mut fx, &voice(SR, 0.5, |_| note_hz(57.3)));
        let Reading {
            tone, key, notes, ..
        } = fx.reading();
        let Some(tone) = tone else {
            panic!("kein Ton");
        };
        assert!((tone.pitch - 57.3).abs() < 0.02 && (tone.cents + 30.0).abs() < 2.0);
        assert_eq!((tone.note, key, notes), (Some(57), None, SCALE_BITS[0]));
        run(&mut fx, &[0.0; 9_600]);
        assert_eq!(fx.reading().tone, None);
    }

    /// Singt eine Melodie in E Dur. Ein schiefer Ton zwischen zwei Halbtoenen landet danach auf
    /// der Leiter, vorher nicht unbedingt.
    #[test]
    fn auto_finds_the_key_from_the_voice_and_keeps_it_through_silence() {
        let steps = [
            0, 2, 4, 5, 7, 4, 9, 7, 5, 4, 2, 0, -1, 0, 4, 7, 11, 12, 7, 4, 2, 0,
        ];
        let hz = |t: f64| {
            let i = (t / 0.25) as usize % steps.len();
            note_hz(52.0 + f64::from(steps[i]) + 0.12)
        };
        let mut fx = build(&[HARD, AUTO]);
        run(&mut fx, &voice(SR, 5.5, hz));
        run(&mut fx, &[0.0; 24_000]);
        let r = fx.reading();
        assert_eq!(
            r.key,
            Some(Key {
                root: 4,
                minor: false
            }),
            "{r:?}"
        );
        assert_eq!(
            r.notes,
            SCALE_BITS[1] << 4 & SCALE_BITS[0] | SCALE_BITS[1] >> 8
        );
        run(&mut fx, &[0.0; 14_400]);
        assert_eq!(fx.reading().key, r.key);
        // F liegt nicht in E Dur.
        let (l, _) = run(&mut fx, &voice(SR, 0.6, |_| note_hz(53.2)));
        assert!(cents_off(&l[14_400..], SR, note_hz(54.0)).abs() < 2.0);
    }
}
