//! Logik des Fensters "Tune" (Tonhöhen Korrektur, ADR 0070), ohne gpui.
//!
//! [`TuneMap`] findet die Regler über ihren Namen in der Tabelle der Oberfläche. Fehlt einer,
//! lässt das Fenster ihn weg, ein unbekannter landet unter "Weitere". [`Live`] hält die Messwerte
//! der Engine: den Ton von jetzt, den Verlauf der letzten Sekunden und die erkannte Tonart.

use std::collections::VecDeque;

use rustdaw_analysis::theory::ScaleKind;
use rustdaw_model::KeyMode;

use crate::fx_params::{Control, FxKind, FxParam};
use crate::link::{PitchFrame, ToneFrame};
use crate::tune_melody::SOURCE;

/// Namen der zwölf Noten ab C, wie die Regler des Effekts sie nennen.
pub const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
];
/// Alle zwölf Noten als Bits, Bit 0 ist C.
const ALL_NOTES: u16 = 0xfff;
/// Beschriftung der festen Tonart im Regler "Tonart".
const FIXED: &str = "Fest";

/// Steht in der einfachen Ansicht statt des Grundtons, solange der Effekt die Tonart sucht.
const AUTO_TEXT: &str = "Auto (Erweitert)";

/// Der Regler für den Betrieb ohne Verzögerung und sein Eintrag, bei dem er gilt.
pub const LIVE: &str = "Live";
const ON: &str = "An";

/// Eine Verzögerung als kurzer Text, unter 10 ms mit einer Nachkommastelle.
pub fn delay_text(ms: f32) -> String {
    let tenths = (ms * 10.0).round() / 10.0;
    if tenths == 0.0 {
        "0 ms".to_owned()
    } else if tenths < 10.0 {
        format!("{tenths:.1} ms").replace('.', ",")
    } else {
        format!("{ms:.0} ms")
    }
}

/// Ob die Art die Tonhöhen Korrektur ist.
pub fn is_tune(kind: FxKind) -> bool {
    FxKind::from_name("Tune") == Some(kind)
}

/// Regler von Tune, die keine Lane bekommen: "Live" schaltet die Latenz (ADR 0074), "Quelle" nennt
/// eine Spur.
pub fn stays_put(kind: FxKind, index: usize) -> bool {
    is_tune(kind)
        && kind
            .param(index)
            .is_some_and(|p| [LIVE, SOURCE].contains(&p.name))
}

/// Name einer Tonart, etwa "A Moll".
pub fn key_name(tonic: u8, mode: KeyMode) -> String {
    let mode = match mode {
        KeyMode::Major => "Dur",
        KeyMode::Minor => "Moll",
    };
    format!("{} {mode}", NOTE_NAMES[usize::from(tonic % 12)])
}

/// Name einer Tonhöhe mit Oktave, 60 ist "C4".
pub fn note_name(note: i32) -> String {
    let name = NOTE_NAMES
        .get(note.rem_euclid(12) as usize)
        .copied()
        .unwrap_or("?");
    format!("{name}{}", note.div_euclid(12) - 1)
}

/// Eintrag der Tonleiter, bei dem die Schalter der Noten gelten.
const OWN: &str = "Eigene";

/// Die Tonleiter zu einer Beschriftung, die Reihenfolge der Wörter ist egal ("Moll harmonisch"
/// wie "Harmonisch Moll"). `None` bei einem unbekannten Namen.
fn scale_kind(label: &str) -> Option<ScaleKind> {
    let words = |text: &str| {
        let mut words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        words.sort();
        words
    };
    let label = words(label);
    match label.as_slice() {
        [one] if one == "moll" => return Some(ScaleKind::NaturalMinor),
        [one] if one == "pentatonisch" => return Some(ScaleKind::MajorPentatonic),
        _ => {}
    }
    ScaleKind::ALL
        .into_iter()
        .find(|kind| words(kind.name()) == label)
}

/// Die Noten einer Tonleiter ab `root` als Bits.
fn scale_bits(kind: ScaleKind, root: u8) -> u16 {
    kind.intervals()
        .iter()
        .fold(0, |bits, step| bits | 1 << ((root % 12 + step) % 12))
}

fn mode_kind(mode: KeyMode) -> ScaleKind {
    match mode {
        KeyMode::Major => ScaleKind::Major,
        KeyMode::Minor => ScaleKind::NaturalMinor,
    }
}

/// Wo die Regler des Effekts in der Tabelle stehen.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneMap {
    params: Vec<FxParam>,
    /// Tonart automatisch oder fest.
    pub key_mode: Option<usize>,
    /// Grundton.
    pub root: Option<usize>,
    /// Tonleiter.
    pub scale: Option<usize>,
    /// Schalter je Note, ab C.
    pub notes: [Option<usize>; 12],
    /// Betrieb ohne Verzögerung, "Aus" und "An".
    pub live: Option<usize>,
    /// Woher die Noten kommen: Tonart oder Melodie (ADR 0075).
    pub goal: Option<usize>,
    /// Oktave der Melodie.
    pub octave: Option<usize>,
    /// Spur der Melodie.
    pub source: Option<usize>,
}

impl TuneMap {
    /// Sucht die Regler in der Tabelle der Art.
    pub fn of(kind: FxKind) -> Self {
        let params = (0..kind.param_count()).filter_map(|i| kind.param(i));
        Self::new(params.collect())
    }

    /// Sucht die Regler in `params`.
    pub fn new(params: Vec<FxParam>) -> Self {
        let choice = |name: &str| {
            params
                .iter()
                .position(|p| p.name == name && matches!(p.control, Control::Choice { .. }))
        };
        let note = |name: &str| {
            params.iter().position(|p| {
                p.name.strip_prefix("Note ").unwrap_or(p.name) == name
                    && matches!(p.control, Control::Toggle { .. })
            })
        };
        let mut map = Self {
            key_mode: choice("Tonart"),
            root: choice("Grundton"),
            scale: choice("Tonleiter"),
            notes: NOTE_NAMES.map(note),
            live: choice(LIVE),
            goal: choice("Ziel"),
            octave: choice("Oktave"),
            source: params.iter().position(|p| p.name == SOURCE),
            params: Vec::new(),
        };
        map.params = params;
        map
    }

    /// Ob die Ansicht von Tune den Regler `index` selbst bedient, außerhalb der Karten.
    pub fn claims(&self, index: usize) -> bool {
        [self.key_mode, self.root, self.scale, self.live]
            .into_iter()
            .chain([self.goal, self.octave, self.source])
            .chain(self.notes)
            .any(|i| i == Some(index))
    }

    /// Beschriftungen einer Wahl, leer bei anderen Reglern.
    pub fn labels(&self, index: usize) -> &'static [&'static str] {
        match self.params.get(index).map(|p| p.control) {
            Some(Control::Choice { labels, .. }) => labels,
            _ => &[],
        }
    }

    /// Welcher Eintrag einer Wahl bei `values` gilt.
    pub fn chosen(&self, index: usize, values: &[f32]) -> usize {
        match (self.params.get(index), values.get(index)) {
            (Some(param), Some(&value)) => param.control.choice_index(value),
            _ => 0,
        }
    }

    /// Wert, den die Engine für den Eintrag `at` einer Wahl erwartet.
    pub fn choice_value(&self, index: usize, at: usize) -> Option<f32> {
        match self.params.get(index)?.control {
            Control::Choice { values, .. } => values.get(at).copied(),
            _ => None,
        }
    }

    /// Ob der Betrieb ohne Verzögerung an ist.
    pub fn live_on(&self, values: &[f32]) -> bool {
        self.live
            .is_some_and(|i| self.labels(i).get(self.chosen(i, values)) == Some(&ON))
    }

    /// Schaltet den Betrieb ohne Verzögerung um, `None` ohne den Regler.
    pub fn flip_live(&self, values: &[f32]) -> Option<(usize, f32)> {
        let index = self.live?;
        let on = self.live_on(values);
        let at = self.labels(index).iter().position(|l| (*l == ON) != on)?;
        Some((index, self.choice_value(index, at)?))
    }

    /// Ob der Effekt seine Tonart selbst sucht. Ohne den Regler "Tonart" gilt immer die feste.
    pub fn automatic(&self, values: &[f32]) -> bool {
        self.key_mode.is_some_and(|i| {
            let labels = self.labels(i);
            labels.contains(&FIXED) && labels.get(self.chosen(i, values)) != Some(&FIXED)
        })
    }

    /// Ob der Schalter der Note `note` (0 ist C) an ist. Ohne Schalter gilt sie als an.
    pub fn note_on(&self, note: usize, values: &[f32]) -> bool {
        let index = self.notes.get(note).copied().flatten();
        index
            .and_then(|i| values.get(i))
            .is_none_or(|&value| value >= 0.5)
    }

    /// Ob eigene Noten gelten und mindestens eine davon aus ist.
    pub fn own_notes(&self, values: &[f32]) -> bool {
        let label = self
            .scale
            .and_then(|i| self.labels(i).get(self.chosen(i, values)));
        !self.automatic(values)
            && label == Some(&OWN)
            && (0..12).any(|note| !self.note_on(note, values))
    }

    /// Was die Liste zu Grundton oder Tonleiter zeigt: den Eintrag, oder bei automatischer Tonart
    /// nur einen Text. Dann stellt auch die Wahl desselben Eintrags die Tonart fest ein.
    pub fn shown(&self, index: usize, simple: bool, values: &[f32]) -> Result<usize, &'static str> {
        let at = self.chosen(index, values);
        if !self.automatic(values) {
            Ok(at)
        } else if simple && self.root == Some(index) {
            Err(AUTO_TEXT)
        } else {
            Err(self.labels(index).get(at).copied().unwrap_or_default())
        }
    }

    /// Die erlaubten Noten nach den Reglern: die der Tonleiter, bei "Eigene" die Schalter. Bei
    /// automatischer Tonart zählt `detected`, bis dahin jede Note.
    pub fn allowed(&self, values: &[f32], detected: Option<(u8, KeyMode)>) -> u16 {
        if self.automatic(values) {
            return detected.map_or(ALL_NOTES, |(tonic, mode)| {
                scale_bits(mode_kind(mode), tonic)
            });
        }
        let label = self
            .scale
            .and_then(|i| self.labels(i).get(self.chosen(i, values)));
        let root = self.root.map_or(0, |r| self.chosen(r, values));
        match (label.and_then(|l| scale_kind(l)), u8::try_from(root)) {
            (Some(kind), Ok(root)) => scale_bits(kind, root),
            _ => (0..12)
                .filter(|&note| self.note_on(note, values))
                .fold(0, |bits, note| bits | 1 << note),
        }
    }

    /// Die Regler, die sich ändern, wenn die Note `note` an- oder ausgeht. Gilt noch eine
    /// Tonleiter oder die Automatik, wird aus ihren Noten die Tonleiter "Eigene".
    pub fn toggle_note(
        &self,
        values: &[f32],
        detected: Option<(u8, KeyMode)>,
        note: usize,
    ) -> Vec<(usize, f32)> {
        let own = self.scale.and_then(|i| {
            let at = self.labels(i).iter().position(|l| *l == OWN)?;
            Some((i, self.choice_value(i, at)?))
        });
        let wanted = self.allowed(values, detected) ^ 1 << (note % 12);
        let switches = self.notes.iter().enumerate();
        switches
            .filter_map(|(n, index)| Some(((*index)?, f32::from(wanted >> n & 1))))
            .chain(own)
            .chain(self.fix(values))
            .filter(|&(i, value)| values.get(i) != Some(&value))
            .collect()
    }

    /// Was "Fest" einstellt, `None`, wenn es schon gilt oder der Regler fehlt.
    pub fn fix(&self, values: &[f32]) -> Option<(usize, f32)> {
        if !self.automatic(values) {
            return None;
        }
        let index = self.key_mode?;
        let at = self.labels(index).iter().position(|l| *l == FIXED)?;
        Some((index, self.choice_value(index, at)?))
    }

    /// Die Regler, die sich ändern, wenn die Tonart fest übernommen wird. Leer, wenn alles schon
    /// so steht.
    pub fn adopt(&self, values: &[f32], tonic: u8, mode: KeyMode) -> Vec<(usize, f32)> {
        let root = self.root.and_then(|i| {
            let name = NOTE_NAMES[usize::from(tonic % 12)];
            let at = self.labels(i).iter().position(|l| *l == name)?;
            Some((i, self.choice_value(i, at)?))
        });
        let scale = self.scale.and_then(|i| {
            let wanted = Some(mode_kind(mode));
            let at = self
                .labels(i)
                .iter()
                .position(|l| scale_kind(l) == wanted)?;
            Some((i, self.choice_value(i, at)?))
        });
        [root, scale, self.fix(values)]
            .into_iter()
            .flatten()
            .filter(|&(i, value)| values.get(i) != Some(&value))
            .collect()
    }
}

/// So viele Sekunden zeigt der Verlauf.
pub const SPAN: f32 = 4.0;
/// So viele Halbtöne zeigt der Verlauf übereinander.
pub const ROWS: f32 = 13.0;
/// So lange bleibt der letzte Ton stehen, damit Zischlaute nicht flackern.
const HOLD: f32 = 0.15;
/// Zeitkonstante, mit der Zeiger und Zahl der Abweichung folgen.
const NEEDLE: f32 = 0.06;
/// Zeitkonstante, mit der der Verlauf einer Stimme nach oben oder unten nachrückt.
const FOLLOW: f32 = 0.2;
/// So nah am Rand (Halbtöne) rückt der Verlauf nach.
const EDGE: f32 = 2.0;
/// Größter Sprung in Halbtönen, über den die Linie noch durchgezogen wird.
const LEAP: f32 = 5.0;
/// Vollausschlag des Zeigers in Cent.
pub const NEEDLE_CENTS: f32 = 100.0;
/// Mitte des Verlaufs, bevor jemand gesungen hat.
const MIDDLE: f32 = 57.0;
/// Mehr Punkte hält der Verlauf nie, auch wenn die Zeit steht.
const MAX_POINTS: usize = 1_024;

/// Der Ton von jetzt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    /// Gesungene Note, gerundet.
    pub sung: i32,
    /// Zielnote.
    pub target: i32,
    /// Abweichung der Stimme von der Zielnote in Cent, geglättet.
    pub off: f32,
    /// Was die Korrektur hinzugibt, in Cent, geglättet.
    pub fix: f32,
    /// Erlaubte Noten als Bits.
    pub notes: u16,
}

/// Die erkannte Tonart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detected {
    /// Grundton, 0 ist C.
    pub tonic: u8,
    /// Dur oder Moll.
    pub mode: KeyMode,
    /// Sicherheit in Prozent.
    pub percent: u8,
}

/// Ein Punkt im Verlauf, `None` ist eine Lücke.
#[derive(Clone, Copy, Debug)]
struct Point {
    age: f32,
    /// Gesungen und korrigiert in Halbtönen.
    voice: Option<(f32, f32)>,
}

/// Eine Linie des Verlaufs: Alter in Sekunden, gesungen und korrigiert in Halbtönen.
pub type Stroke = Vec<(f32, f32, f32)>;

/// Die Messwerte eines offenen Fensters.
#[derive(Clone, Debug)]
pub struct Live {
    points: VecDeque<Point>,
    voice: Option<Voice>,
    /// Sekunden seit dem letzten Ton.
    quiet: f32,
    centre: f32,
    detected: Option<Detected>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            points: VecDeque::new(),
            voice: None,
            quiet: 0.0,
            centre: MIDDLE,
            detected: None,
        }
    }
}

impl Live {
    /// Der Ton von jetzt, `None` in der Stille.
    pub fn voice(&self) -> Option<Voice> {
        self.voice
    }

    /// Die zuletzt erkannte Tonart, sie bleibt auch in der Stille.
    pub fn detected(&self) -> Option<Detected> {
        self.detected
    }

    /// Halbton in der Mitte des Verlaufs.
    pub fn centre(&self) -> f32 {
        self.centre
    }

    /// Vergisst Ton und Verlauf, die Tonart bleibt.
    pub fn clear(&mut self) {
        self.points.clear();
        self.voice = None;
    }

    /// Nimmt nach `dt` Sekunden den Messwert der Engine auf. `true`, wenn sich die Anzeige ändert.
    pub fn tick(&mut self, frame: Option<PitchFrame>, dt: f32) -> bool {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let before = (self.voice, self.detected);
        // Ohne Messwert ruht der Effekt nur, dann bleibt die Tonart. Meldet er keine, ist sie weg.
        if let Some(frame) = &frame {
            self.detected = frame.key.map(|(tonic, mode)| Detected {
                tonic: tonic % 12,
                mode,
                // `as` macht aus NaN 0.
                percent: (frame.certainty.clamp(0.0, 1.0) * 100.0).round() as u8,
            });
        }
        let tone = frame
            .and_then(|f| Some((f.tone?, f.notes)))
            .filter(|(t, _)| t.pitch.is_finite() && t.target.is_finite() && t.cents.is_finite());
        let moved = !self.points.is_empty() || tone.is_some();
        for point in &mut self.points {
            point.age += dt;
        }
        // Ein Punkt jenseits des Rands bleibt, damit die Linie bis an ihn reicht.
        while self.points.get(1).is_some_and(|p| p.age > SPAN) || self.points.len() >= MAX_POINTS {
            self.points.pop_front();
        }
        match tone {
            Some((tone, notes)) => self.hear(tone, notes, dt),
            None => {
                self.quiet += dt;
                if self.quiet >= HOLD {
                    self.voice = None;
                }
                if self.points.back().is_some_and(|p| p.voice.is_some()) {
                    self.points.push_back(Point {
                        age: 0.0,
                        voice: None,
                    });
                }
                if self.points.iter().all(|p| p.voice.is_none()) {
                    self.points.clear();
                }
            }
        }
        moved || before != (self.voice, self.detected)
    }

    fn hear(&mut self, tone: ToneFrame, notes: u16, dt: f32) {
        self.quiet = 0.0;
        let pitch = tone.pitch.clamp(0.0, 200.0);
        let fixed = pitch + tone.cents / 100.0;
        if self.points.is_empty() {
            self.centre = pitch.round();
        }
        let room = ROWS / 2.0 - EDGE;
        let wanted = self.centre.clamp(pitch - room, pitch + room);
        self.centre += (wanted - self.centre) * (1.0 - (-dt / FOLLOW).exp());
        self.points.push_back(Point {
            age: 0.0,
            voice: Some((pitch, fixed)),
        });
        // `as` sättigt, beide Werte sind endlich.
        let target = tone.target.round() as i32;
        let (off, fix) = ((pitch - tone.target) * 100.0, tone.cents);
        let glide = 1.0 - (-dt / NEEDLE).exp();
        let (off, fix) = match self.voice {
            Some(v) if v.target == target => {
                (v.off + (off - v.off) * glide, v.fix + (fix - v.fix) * glide)
            }
            _ => (off, fix),
        };
        self.voice = Some(Voice {
            sung: pitch.round() as i32,
            target,
            off,
            fix,
            notes: notes & ALL_NOTES,
        });
    }

    /// Die Linien des Verlaufs, an Pausen und weiten Sprüngen getrennt, ältester Punkt zuerst.
    pub fn strokes(&self) -> Vec<Stroke> {
        let mut out: Vec<Stroke> = Vec::new();
        let mut open = false;
        for point in &self.points {
            let Some((sung, fixed)) = point.voice else {
                open = false;
                continue;
            };
            match out.last_mut().filter(|_| open) {
                Some(line) if line.last().is_some_and(|l| (l.1 - sung).abs() <= LEAP) => {
                    line.push((point.age, sung, fixed));
                }
                _ => out.push(vec![(point.age, sung, fixed)]),
            }
            open = true;
        }
        out
    }
}

/// Gesungene Note und Zielnote als kurze Zeile, leer ohne Ton.
pub fn note_line(voice: Option<Voice>) -> String {
    voice.map_or_else(String::new, |v| {
        format!("{} → {}", note_name(v.sung), note_name(v.target))
    })
}

/// Cent mit Vorzeichen als Text, etwa "+12 Cent".
pub fn cents_text(cents: f32) -> String {
    // `as` sättigt.
    let cents = cents.round() as i32;
    if cents > 0 {
        format!("+{cents} Cent")
    } else {
        format!("{cents} Cent")
    }
}

/// Waagerechte Stelle im Verlauf der Breite `w`, das Neueste steht rechts.
pub fn x_of_age(age: f32, w: f32) -> f32 {
    w * (1.0 - age / SPAN)
}

/// Senkrechte Stelle eines Halbtons im Verlauf der Höhe `h`.
pub fn y_of_pitch(pitch: f32, centre: f32, h: f32) -> f32 {
    h * (0.5 - (pitch - centre) / ROWS)
}

/// Die Halbtöne, deren Zeile im Verlauf mindestens zum Teil sichtbar ist.
pub fn visible_notes(centre: f32) -> std::ops::RangeInclusive<i32> {
    let half = ROWS / 2.0 + 0.5;
    (centre - half).ceil() as i32..=(centre + half).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_is_found_by_name_and_flips_between_its_entries() {
        use crate::fx_params::{choice, toggle};
        let params = vec![
            toggle("Mix", false),
            choice(LIVE, &["Aus", "An"], &[0.0, 1.0], 0),
            choice("Tonart", &["Auto", "Fest"], &[0.0, 1.0], 1),
            choice("Grundton", &["C", "D"], &[0.0, 1.0], 0),
        ];
        let map = TuneMap::new(params);
        assert!(map.claims(1) && !map.claims(0));
        assert!(!map.live_on(&[1.0, 0.0]) && map.live_on(&[0.0, 1.0]));
        assert_eq!(map.flip_live(&[0.0, 0.0]), Some((1, 1.0)));
        assert_eq!(map.flip_live(&[0.0, 1.0]), Some((1, 0.0)));
        assert_eq!(map.shown(3, true, &[0.0; 4]), Err("Auto (Erweitert)"));
        let without = TuneMap::new(vec![toggle("Mix", false)]);
        assert!(!without.live_on(&[1.0]) && without.flip_live(&[1.0]).is_none());
    }

    #[test]
    fn a_delay_reads_short() {
        for (ms, text) in [
            (0.0, "0 ms"),
            (0.02, "0 ms"),
            (4.33, "4,3 ms"),
            (9.96, "10 ms"),
            (42.7, "43 ms"),
        ] {
            assert_eq!(delay_text(ms), text);
        }
    }
    use crate::fx_params::{choice, knob, toggle};
    use crate::widgets::knob::{KnobSpec, Mapping, Unit};

    const STEPS: [f32; 12] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0];
    const C_MAJOR: u16 = 0b1010_1011_0101;

    /// Eine Tabelle, wie der volle Effekt sie haben wird, samt einem Regler, den niemand kennt.
    fn full() -> (TuneMap, Vec<f32>) {
        let percent = |name| {
            let spec = KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent);
            knob(name, spec)
        };
        let mut params = vec![
            choice("Grundton", &NOTE_NAMES, &STEPS, 0),
            choice(
                "Tonleiter",
                &["Chromatisch", "Dur", "Moll", "Harmonisch Moll", "Eigene"],
                &[0.0, 1.0, 2.0, 3.0, 4.0],
                0,
            ),
            percent("Mix"),
            percent("Atem"),
            percent("Tempo"),
            choice("Modus", &["Natürlich", "Hart"], &[0.0, 1.0], 0),
            choice("Tonart", &["Auto", "Fest"], &[0.0, 1.0], 0),
        ];
        params.extend(NOTE_NAMES.map(|name| toggle(name, true)));
        params.push(percent("Toleranz"));
        let values = params.iter().map(FxParam::default_value).collect();
        (TuneMap::new(params), values)
    }

    fn frame(pitch: f32, target: f32) -> PitchFrame {
        PitchFrame {
            tone: Some(ToneFrame {
                pitch,
                target,
                cents: (target - pitch) * 100.0,
            }),
            key: None,
            certainty: 0.0,
            notes: ALL_NOTES,
        }
    }

    #[test]
    fn knobs_are_found_by_name_and_the_others_are_left_alone() {
        let (map, _) = full();
        assert_eq!(map.key_mode, Some(6));
        assert_eq!((map.root, map.scale), (Some(0), Some(1)));
        assert_eq!(map.notes, std::array::from_fn(|i| Some(7 + i)));
        let others: Vec<usize> = (0..20).filter(|&i| !map.claims(i)).collect();
        assert_eq!(others, [2, 3, 4, 5, 19]);
    }

    #[test]
    fn the_table_of_the_effect_has_key_and_scale() {
        let kind = FxKind::from_name("Tune").unwrap();
        assert!(is_tune(kind) && !is_tune(FxKind::Eq));
        let map = TuneMap::of(kind);
        assert!(map.root.is_some() && map.scale.is_some());
    }

    #[test]
    fn with_automatic_key_the_lists_show_no_choice() {
        let (map, mut v) = full();
        v[0] = 9.0;
        assert_eq!(map.shown(0, true, &v), Err("Auto (Erweitert)"));
        assert_eq!(map.shown(0, false, &v), Err("A"));
        assert_eq!(map.shown(1, true, &v), Err("Chromatisch"));
        v[6] = 1.0;
        assert_eq!(map.shown(0, true, &v), Ok(9));
        assert_eq!(map.shown(1, true, &v), Ok(0));
    }

    #[test]
    fn own_notes_count_only_when_they_apply_and_one_is_off() {
        let (map, mut v) = full();
        (v[1], v[6]) = (4.0, 1.0);
        assert!(!map.own_notes(&v), "alle an");
        v[8] = 0.0;
        assert!(map.own_notes(&v));
        v[6] = 0.0;
        assert!(!map.own_notes(&v), "Auto");
        (v[1], v[6]) = (1.0, 1.0);
        assert!(!map.own_notes(&v), "Dur");
    }

    #[test]
    fn the_note_line_is_empty_without_a_tone() {
        let mut live = Live::default();
        assert_eq!(note_line(live.voice()), "");
        live.tick(Some(frame(56.8, 57.0)), 0.016);
        assert_eq!(note_line(live.voice()), "A3 → A3");
    }

    /// Dieselben Noten wie die Tabelle der Engine, von C aus.
    #[test]
    fn every_scale_of_the_effect_is_known() {
        for (label, bits) in [
            ("Chromatisch", ALL_NOTES),
            ("Dur", C_MAJOR),
            ("Moll", 0b0101_1010_1101),
            ("Harmonisch Moll", 0b1001_1010_1101),
            ("Dur Pentatonik", 0b0010_1001_0101),
            ("Moll Pentatonik", 0b0100_1010_1001),
            ("Blues", 0b0100_1110_1001),
            ("Dorisch", 0b0110_1010_1101),
            ("Mixolydisch", 0b0110_1011_0101),
        ] {
            let kind = scale_kind(label).unwrap_or_else(|| panic!("{label}"));
            assert_eq!(scale_bits(kind, 0), bits, "{label}");
        }
        assert_eq!(scale_kind(OWN), None);
    }

    #[test]
    fn missing_knobs_leave_everything_allowed() {
        let map = TuneMap::new(Vec::new());
        assert_eq!(map.allowed(&[], None), ALL_NOTES);
        assert!(!map.automatic(&[]));
        assert!(map.adopt(&[], 9, KeyMode::Minor).is_empty());
    }

    #[test]
    fn allowed_notes_follow_the_scale_and_with_own_notes_the_switches() {
        let (map, mut v) = full();
        assert_eq!(map.allowed(&v, None), ALL_NOTES, "Auto ohne Tonart");
        assert_eq!(map.allowed(&v, Some((0, KeyMode::Major))), C_MAJOR);
        assert_eq!(map.allowed(&v, Some((9, KeyMode::Minor))), C_MAJOR);
        // Fest, A Moll. Die Schalter gelten nur bei "Eigene".
        (v[6], v[0], v[1]) = (1.0, 9.0, 2.0);
        assert_eq!(map.allowed(&v, Some((1, KeyMode::Major))), C_MAJOR);
        v[7 + 2] = 0.0;
        assert_eq!(map.allowed(&v, None), C_MAJOR);
        // Harmonisch Moll hat Gis statt G.
        v[1] = 3.0;
        assert_eq!(map.allowed(&v, None), C_MAJOR & !(1 << 7) | 1 << 8);
        v[1] = 4.0;
        assert_eq!(map.allowed(&v, None), ALL_NOTES & !(1 << 2));
    }

    #[test]
    fn switching_a_note_turns_a_scale_into_own_notes() {
        let (map, mut v) = full();
        // Auto hat A Moll erkannt, das H geht aus.
        let detected = Some((9, KeyMode::Minor));
        for (i, value) in map.toggle_note(&v, detected, 11) {
            v[i] = value;
        }
        assert_eq!((v[1], v[6]), (4.0, 1.0), "Eigene und Fest");
        assert_eq!(map.allowed(&v, None), C_MAJOR & !(1 << 11));
        // Danach ist jeder Klick nur noch ein Schalter.
        assert_eq!(map.toggle_note(&v, detected, 11), [(7 + 11, 1.0)]);
        assert_eq!(map.toggle_note(&v, None, 0), [(7, 0.0)]);
    }

    #[test]
    fn adopting_a_key_sets_root_scale_and_fixed_only() {
        let (map, mut v) = full();
        let changes = map.adopt(&v, 9, KeyMode::Minor);
        assert_eq!(changes, [(0, 9.0), (1, 2.0), (6, 1.0)]);
        for (i, value) in changes {
            v[i] = value;
        }
        assert!(map.adopt(&v, 9, KeyMode::Minor).is_empty(), "steht schon");
        assert_eq!(map.adopt(&v, 9, KeyMode::Major), [(1, 1.0)]);
        assert_eq!(map.fix(&v), None);
    }

    #[test]
    fn silence_is_empty_and_asks_for_no_drawing() {
        let mut live = Live::default();
        for _ in 0..100 {
            assert!(!live.tick(None, 0.016));
        }
        assert!(live.strokes().is_empty() && live.voice().is_none());
    }

    #[test]
    fn a_tone_shows_notes_and_deviation_at_once_and_glides_then() {
        let mut live = Live::default();
        assert!(live.tick(Some(frame(57.3, 57.0)), 0.016));
        let v = live.voice().unwrap();
        assert_eq!((v.sung, v.target), (57, 57));
        assert!((v.off - 30.0).abs() < 0.01 && (v.fix + 30.0).abs() < 0.01);
        assert_eq!(live.centre(), 57.0);
        live.tick(Some(frame(56.9, 57.0)), 0.016);
        let off = live.voice().unwrap().off;
        assert!(off > 0.0 && off < 30.0, "{off}");
        live.tick(Some(frame(59.1, 59.0)), 0.016);
        assert!((live.voice().unwrap().off - 10.0).abs() < 0.01, "neue Note");
    }

    #[test]
    fn the_last_tone_stays_shortly_and_the_history_runs_out() {
        let mut live = Live::default();
        for _ in 0..10 {
            live.tick(Some(frame(60.2, 60.0)), 0.02);
        }
        live.tick(None, 0.1);
        assert!(live.voice().is_some(), "Zischlaut");
        live.tick(None, 0.1);
        assert!(live.voice().is_none());
        assert_eq!(live.strokes().len(), 1);
        for _ in 0..41 {
            live.tick(None, 0.1);
        }
        assert!(live.strokes().is_empty());
        assert!(!live.tick(None, 0.1), "danach Ruhe");
    }

    #[test]
    fn the_history_keeps_four_seconds_and_splits_at_pauses_and_leaps() {
        let mut live = Live::default();
        for _ in 0..500 {
            live.tick(Some(frame(60.0, 60.0)), 0.02);
        }
        let strokes = live.strokes();
        assert_eq!(strokes.len(), 1);
        let oldest = strokes[0][0].0;
        assert!((SPAN - 0.01..SPAN + 0.03).contains(&oldest), "{oldest}");
        assert_eq!(strokes[0].last().unwrap().0, 0.0);
        live.tick(None, 0.02);
        live.tick(Some(frame(61.0, 61.0)), 0.02);
        live.tick(Some(frame(73.0, 73.0)), 0.02);
        assert_eq!(live.strokes().len(), 3);
        for _ in 0..5_000 {
            live.tick(Some(frame(60.0, 60.0)), 0.0);
        }
        assert!(live.points.len() <= MAX_POINTS);
    }

    #[test]
    fn the_view_follows_a_voice_that_leaves_it() {
        let mut live = Live::default();
        live.tick(Some(frame(50.0, 50.0)), 0.016);
        for _ in 0..100 {
            live.tick(Some(frame(51.0, 51.0)), 0.016);
        }
        assert_eq!(live.centre(), 50.0, "kleine Schritte bewegen nichts");
        for _ in 0..200 {
            live.tick(Some(frame(62.0, 62.0)), 0.016);
        }
        let y = y_of_pitch(62.0, live.centre(), 130.0);
        assert!((0.0..130.0).contains(&y), "{y}");
    }

    #[test]
    fn the_detected_key_outlives_the_voice() {
        let mut live = Live::default();
        let heard = PitchFrame {
            key: Some((9, KeyMode::Minor)),
            certainty: 0.824,
            ..frame(57.0, 57.0)
        };
        live.tick(Some(heard), 0.016);
        let pause = PitchFrame {
            tone: None,
            ..heard
        };
        for _ in 0..300 {
            live.tick(Some(pause), 0.016);
        }
        assert!(live.voice().is_none() && live.strokes().is_empty());
        assert!(!live.tick(Some(pause), 0.016), "nichts zu zeichnen");
        // Der Effekt schläft, danach geht das Fenster zu.
        live.tick(None, 0.016);
        live.clear();
        let d = live.detected().unwrap();
        assert_eq!((d.tonic, d.mode, d.percent), (9, KeyMode::Minor, 82));
        assert_eq!(key_name(d.tonic, d.mode), "A Moll");
    }

    #[test]
    fn the_key_follows_the_effect_in_a_pause() {
        let mut live = Live::default();
        let pause = |key| PitchFrame {
            tone: None,
            key,
            ..frame(0.0, 0.0)
        };
        assert!(live.tick(Some(pause(Some((0, KeyMode::Major)))), 0.016));
        assert_eq!(live.detected().map(|d| d.tonic), Some(0));
        assert!(live.tick(Some(pause(None)), 0.016), "zurückgesetzt");
        assert_eq!(live.detected(), None);
    }

    #[test]
    fn broken_values_are_silence() {
        let mut live = Live::default();
        for broken in [f32::NAN, f32::INFINITY] {
            assert!(!live.tick(Some(frame(broken, 60.0)), 0.016));
            assert!(!live.tick(Some(frame(60.0, broken)), f32::NAN));
        }
    }

    #[test]
    fn texts_and_places() {
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(59), "H3");
        assert_eq!(note_name(-1), "H-2");
        assert_eq!(cents_text(12.4), "+12 Cent");
        assert_eq!(cents_text(-0.3), "0 Cent");
        assert_eq!(cents_text(-31.0), "-31 Cent");
        assert_eq!((x_of_age(0.0, 400.0), x_of_age(SPAN, 400.0)), (400.0, 0.0));
        assert_eq!(y_of_pitch(60.0, 60.0, 130.0), 65.0);
        assert_eq!(y_of_pitch(61.0, 60.0, 130.0), 55.0);
        assert_eq!(visible_notes(60.0), 53..=67);
    }

    #[test]
    fn scale_names_match_in_any_order_of_words() {
        assert_eq!(scale_kind("Harmonisch Moll"), scale_kind("Moll harmonisch"));
        assert_eq!(scale_kind("Moll"), Some(ScaleKind::NaturalMinor));
        assert_eq!(
            scale_kind("Pentatonik Moll"),
            Some(ScaleKind::MinorPentatonic)
        );
        assert_eq!(scale_kind("Etwas anderes"), None);
    }
}
