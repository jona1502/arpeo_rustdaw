//! Gemeinsamer Vertrag der Studio Effekte: jeder beschreibt seine Regler in einer Tabelle.
//!
//! Die Engine baut sie ausserhalb des Audio Threads, `app` leitet die Automation aus der Tabelle
//! ab und die Oberflaeche ihre Regler. Ein neuer Effekt braucht nur seine Datei und einen
//! Eintrag in der Liste der Arten.
//!
//! **Latenz (ADR 0074).** Sie ist fest oder folgt einem Regler, dem mit `Param::latency`:
//!
//! * `latency_samples` meldet den neuen Wert direkt nach `set_param`, nie mehr als
//!   `max_latency_samples`. `process` und `reset` aendern ihn nicht.
//! * Wird die Latenz kleiner, stimmt der Ausgang ab dem naechsten Sample.
//! * Wird sie groesser, stimmt er spaetestens, wenn so viele Samples gelaufen sind, wie dazukamen.
//! * Der Ausgang darf beim Umschalten springen: die Engine blendet den Effekt vorher aus und
//!   danach wieder ein.
//!
//! Einen solchen Regler hat ein Effekt hoechstens einmal, und er laesst sich nicht automatisieren.

use crate::effect::Effect;

#[cfg(test)]
pub(crate) mod checks;
/// Leitmelodie aus einer anderen Spur.
pub mod cue;
mod oversample;
mod util;

/// Verstaerker und Lautsprecher fuer Gitarre und Bass.
pub mod amp;
/// Filter mit LFO und Huellkurve.
pub mod auto_filter;
/// Bass durch Obertoene auf kleinen Lautsprechern hoerbar machen.
pub mod bass_enhancer;
/// Atemgeraeusche zwischen den Worten einer Stimme senken.
pub mod breath;
/// Hochpass, Gate, EQ und Kompressor in einem.
pub mod channel_strip;
/// Waerme und Uebersprechen eines Mischpults.
pub mod console;
/// Knackser entfernen.
pub mod declick;
/// Zusaetzliche Stimmen mit kleiner Verstimmung und Verzoegerung.
pub mod doubler;
/// Equalizer, dessen Baender auf den Pegel reagieren.
pub mod dynamic_eq;
/// Obertoene fuer die Hoehen.
pub mod exciter;
/// Netzbrummen und seine Obertoene entfernen.
pub mod hum_remover;
/// Breite des Stereobilds, getrennt fuer Tiefen und Hoehen.
pub mod imager;
/// Leises anheben und Lautes senken mit zwei Reglern.
pub mod level_lift;
/// Equalizer ohne Phasendrehung.
pub mod linear_eq;
/// Lautheit mit fester Obergrenze.
pub mod maximizer;
/// Kompressor mit vier Baendern.
pub mod multiband;
/// Rauschen einer Stimme mit einem Regler senken, ohne Verzoegerung.
pub mod noise_fader;
/// Sanfter EQ, der im selben Bereich zugleich hebt und senkt.
pub mod passive_eq;
/// Verzerrer nach Art von Bodenpedalen.
pub mod pedal;
/// Tonhoehe und Formanten verschieben.
pub mod pitch_shifter;
/// Hallplatte.
pub mod plate;
/// Vorverstaerker mit drei EQ Baendern nach Art der Konsolen aus den Siebzigern.
pub mod preamp73;
/// Fuenf Baender mit Obertoenen und Breite auffrischen.
pub mod refresher;
/// Haelt eine Stimme auf gleichem Pegel.
pub mod rider;
/// Raumhall durch Faltung mit berechneten Raeumen.
pub mod room;
/// Spitzen weich abfangen, mit fester Decke bei 0 dBFS.
pub mod soft_clip;
/// Aus Mono ein breites Stereosignal machen, das in Mono unveraendert bleibt.
pub mod stereo_maker;
/// Klang einer Bandmaschine.
pub mod tape;
/// Echo mit Bandklang.
pub mod tape_echo;
/// Einschwingen und Ausklang getrennt formen.
pub mod transient_shaper;
/// Lautstaerke oder Panorama im Takt bewegen.
pub mod tremolo;
/// Tonhoehe einer Stimme auf eine Tonleiter ziehen.
pub mod tuner;
/// Kompressor mit den Kennlinien alter Studiogeraete.
pub mod vintage_comp;
/// Kompressor fuer Stimmen mit einem Regler.
pub mod vocal_comp;
/// Stimme auf einen eingebauten Klang legen.
pub mod vocoder;

/// Kennlinie eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Map {
    /// Gleichmaessig.
    Linear,
    /// Logarithmisch, das Minimum liegt ueber 0.
    Log,
    /// Schalter, 0 aus und 1 an.
    Toggle,
    /// Wahl, die Werte sind 0, 1, 2 und so weiter. Die Namen stehen im Fenster des Effekts.
    Choice(&'static [&'static str]),
}

/// Einheit der Anzeige.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    Hz,
    Db,
    Ms,
    /// Anteil, 1 ist 100 Prozent.
    Percent,
}

/// Ein Regler: Name im Fenster (deutsch, kurz), Bereich, Vorgabe, Kennlinie und Einheit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub map: Map,
    pub unit: Unit,
    /// Ob der Regler die Latenz des Effekts aendert, siehe Moduldoku.
    pub latency: bool,
    /// Ob der Regler eine Spur nennt, siehe [`Param::track`].
    pub track: bool,
}

/// Groesster Wert eines Reglers, der eine Spur nennt. Bis hierher ist jede ganze Zahl genau.
const MAX_TRACK: f32 = 16_777_215.0;

impl Param {
    #[must_use]
    pub const fn linear(name: &'static str, range: (f32, f32), default: f32, unit: Unit) -> Self {
        let (min, max) = range;
        Self {
            name,
            min,
            max,
            default,
            map: Map::Linear,
            unit,
            latency: false,
            track: false,
        }
    }

    /// Nennt eine Spur: ihre Kennung plus 1, 0 ist keine. Die Kennung bleibt beim Umsortieren und
    /// Umbenennen gleich und wird nie neu vergeben. Kein Klang, also weder Automation noch Preset.
    #[must_use]
    pub const fn track(name: &'static str) -> Self {
        Self {
            track: true,
            ..Self::linear(name, (0.0, MAX_TRACK), 0.0, Unit::None)
        }
    }

    #[must_use]
    pub const fn log(name: &'static str, range: (f32, f32), default: f32, unit: Unit) -> Self {
        Self {
            map: Map::Log,
            ..Self::linear(name, range, default, unit)
        }
    }

    /// Anteil von 0 bis 1.
    #[must_use]
    pub const fn percent(name: &'static str, default: f32) -> Self {
        Self::linear(name, (0.0, 1.0), default, Unit::Percent)
    }

    #[must_use]
    pub const fn toggle(name: &'static str, on: bool) -> Self {
        Self {
            map: Map::Toggle,
            ..Self::linear(name, (0.0, 1.0), if on { 1.0 } else { 0.0 }, Unit::None)
        }
    }

    #[must_use]
    pub const fn choice(
        name: &'static str,
        labels: &'static [&'static str],
        default: usize,
    ) -> Self {
        let max = labels.len().saturating_sub(1) as f32;
        Self {
            map: Map::Choice(labels),
            ..Self::linear(name, (0.0, max), default as f32, Unit::None)
        }
    }

    /// Derselbe Regler, er aendert aber die Latenz des Effekts.
    #[must_use]
    pub const fn with_latency(self) -> Self {
        Self {
            latency: true,
            ..self
        }
    }

    /// `value` im Bereich, bei einer Wahl auf eine Stufe gerundet. Nicht endlich ergibt `None`.
    #[must_use]
    pub fn accept(&self, value: f32) -> Option<f32> {
        let value = value.is_finite().then(|| value.clamp(self.min, self.max))?;
        Some(match self.map {
            _ if self.track => value.round(),
            Map::Linear | Map::Log => value,
            Map::Toggle | Map::Choice(_) => value.round(),
        })
    }
}

/// Was eine Tonhoehen Korrektur gerade hoert und tut, nur fuer die Anzeige.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchReading {
    /// Der laufende Ton, `None` in Pausen und bei stimmlosen Lauten.
    pub tone: Option<PitchTone>,
    /// Erkannte Tonart, `None`, solange keine feststeht. Sie bleibt in Pausen stehen.
    pub key: Option<PitchKey>,
    /// Sicherheit der erkannten Tonart, 0 bis 1.
    pub certainty: f32,
    /// Erlaubte Noten, Bit 0 ist C, Bit 11 ist H.
    pub notes: u16,
}

/// Ein gesungener Ton und seine Korrektur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchTone {
    /// Gesungene Tonhoehe in Halbtoenen (MIDI, 69 ist A mit 440 Hz).
    pub pitch: f32,
    /// Zielnote in Halbtoenen.
    pub target: f32,
    /// Was die Korrektur gerade hinzugibt, in Cent. Gesungen plus Korrektur ist der Ausgang.
    pub cents: f32,
}

/// Eine Tonart in Dur oder Moll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitchKey {
    /// Grundton, 0 ist C.
    pub tonic: u8,
    pub minor: bool,
}

/// Ein Effekt mit Reglertabelle.
pub trait RackEffect: Effect + Send {
    /// Die Regler, der Index gilt in [`RackEffect::set_param`]. Aendert sich nie, denn Projekte
    /// speichern den Index.
    fn params(&self) -> &'static [Param];

    /// Setzt einen Regler im Audio Thread, ohne Allokation. Geklemmt wird mit [`Param::accept`],
    /// ein fremder Index oder ein nicht endlicher Wert aendert nichts. Stetige Werte gleiten.
    fn set_param(&mut self, index: usize, value: f32);

    /// Verzoegerung in Samples. Aendert sich nur mit einem Regler mit [`Param::latency`].
    fn latency_samples(&self) -> usize {
        0
    }

    /// Groesste Verzoegerung in jeder Stellung der Regler, fest nach dem Bau. Danach bemisst die
    /// Engine den Puffer fuer das Trockensignal.
    fn max_latency_samples(&self) -> usize {
        self.latency_samples()
    }

    /// Spur, deren Noten der Effekt gerade als Leitmelodie braucht, siehe [`Param::track`].
    fn cue_source(&self) -> Option<u32> {
        None
    }

    /// Wie `process`, dazu die Noten der Spur aus [`RackEffect::cue_source`]. Das erste Sample
    /// der Puffer liegt bei 0 in `cue`. Allokiert nicht.
    fn process_cued(&mut self, left: &mut [f32], right: &mut [f32], _cue: &cue::Cue) {
        self.process(left, right);
    }

    /// Wie `process`, der Detektor hoert auf den Schluessel `key`. Zaehlt nur bei
    /// [`RackKind::takes_key`]. Allokiert nicht.
    fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], _key: (&[f32], &[f32])) {
        self.process(left, right);
    }

    /// Laengste Stille in ms, nach der noch etwas herauskommen kann.
    fn silent_gap_ms(&self) -> f32 {
        0.0
    }

    /// Aktuelle Absenkung in dB als positive Zahl, nur fuer die Anzeige. `None`, wenn die Art
    /// nichts absenkt. Laeuft im Audio Thread nach jedem Stueck. Bei mehreren Baendern zaehlt
    /// das am staerksten gesenkte, Regler wie Ausgleich, Ausgang und Mix zaehlen nicht.
    fn reduction_db(&self) -> Option<f32> {
        None
    }

    /// Was der Effekt gerade hoert, nur fuer die Anzeige. `None` nur bei Arten, die keine
    /// Tonhoehe messen, ohne Ton ist allein `tone` leer. Laeuft im Audio Thread nach jedem Stueck.
    fn pitch_reading(&self) -> Option<PitchReading> {
        None
    }
}

macro_rules! kinds {
    ($($kind:ident = $name:literal in $module:ident,)*) => {
        /// Art eines Studio Effekts.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum RackKind {
            $($kind,)*
        }

        impl RackKind {
            /// Alle Arten in der Reihenfolge der Auswahl.
            pub const ALL: &'static [Self] = &[$(Self::$kind,)*];

            /// Ob der Detektor auf eine andere Spur hoeren kann ([`RackEffect::process_keyed`]).
            #[must_use]
            pub fn takes_key(self) -> bool {
                matches!(self, Self::VintageComp)
            }

            /// Kurzname. Er steht im Projekt und aendert sich deshalb nie.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name,)*
                }
            }

            /// Die Regler der Art.
            #[must_use]
            pub fn params(self) -> &'static [Param] {
                match self {
                    $(Self::$kind => &$module::PARAMS,)*
                }
            }

            /// Baut den Effekt, hier wird allokiert (nicht im Audio Thread).
            #[must_use]
            pub fn build(self, sample_rate: f32) -> Box<dyn RackEffect> {
                match self {
                    $(Self::$kind => Box::new($module::$kind::new(sample_rate)),)*
                }
            }
        }
    };
}

kinds! {
    Preamp73 = "Pre 73" in preamp73,
    ChannelStrip = "Kanal E" in channel_strip,
    PassiveEq = "P1 EQ" in passive_eq,
    DynamicEq = "Dyn EQ" in dynamic_eq,
    VintageComp = "Vintage" in vintage_comp,
    VocalComp = "V Comp" in vocal_comp,
    Rider = "Rider" in rider,
    Multiband = "Multi 4" in multiband,
    LevelLift = "MV Lift" in level_lift,
    Maximizer = "Maxi" in maximizer,
    TransientShaper = "Trans" in transient_shaper,
    NoiseFader = "NS Eins" in noise_fader,
    HumRemover = "X Brumm" in hum_remover,
    Declick = "X Klick" in declick,
    Tuner = "Tune" in tuner,
    PitchShifter = "Pitch" in pitch_shifter,
    Doubler = "Doubler" in doubler,
    Vocoder = "Vocoder" in vocoder,
    Tape = "Band" in tape,
    Console = "Konsole" in console,
    Amp = "Amp" in amp,
    Exciter = "Exciter" in exciter,
    BassEnhancer = "R Bass" in bass_enhancer,
    Imager = "S Breite" in imager,
    Tremolo = "Tremolo" in tremolo,
    AutoFilter = "Filter" in auto_filter,
    TapeEcho = "Bandecho" in tape_echo,
    Plate = "Plate" in plate,
    LinearEq = "Lin EQ" in linear_eq,
    Room = "Raum" in room,
    StereoMaker = "Stereo M" in stereo_maker,
    Pedal = "Pedal" in pedal,
    Refresher = "Frische" in refresher,
    Breath = "Atem" in breath,
    SoftClip = "Soft Clip" in soft_clip,
}

impl RackKind {
    /// Die Art zum Kurznamen.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARAMS: [Param; 3] = [
        Param::linear("Pegel", (0.0, 2.0), 1.0, Unit::None),
        Param::choice("Art", &["a", "b", "c"], 1),
        Param::log("Ton", (20.0, 20_000.0), 1_000.0, Unit::Hz),
    ];

    struct Level(f32);

    impl Effect for Level {
        fn reset(&mut self) {}
        fn set_sample_rate(&mut self, _: f32) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            for v in left.iter_mut().chain(right) {
                *v = crate::sanitize::sanitize(*v * self.0);
            }
        }
    }

    impl RackEffect for Level {
        fn params(&self) -> &'static [Param] {
            &PARAMS
        }
        fn set_param(&mut self, index: usize, value: f32) {
            if index == 0 {
                self.0 = PARAMS[0].accept(value).unwrap_or(self.0);
            }
        }
    }

    const SWITCH: [Param; 2] = [
        Param::linear("Pegel", (0.0, 2.0), 1.0, Unit::None),
        Param::choice("Live", &["Aus", "An"], 0).with_latency(),
    ];

    /// Reine Verzoegerung um 100 Samples, mit "Live" ohne.
    struct Switched {
        gain: f32,
        live: bool,
        line: [(f32, f32); 100],
        at: usize,
    }

    impl Effect for Switched {
        fn reset(&mut self) {
            self.line = [(0.0, 0.0); 100];
        }
        fn set_sample_rate(&mut self, _: f32) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            for (l, r) in left.iter_mut().zip(right) {
                let now = [*l, *r].map(|v| crate::sanitize::sanitize(v * self.gain));
                let old = std::mem::replace(&mut self.line[self.at], now.into());
                (*l, *r) = if self.live { now.into() } else { old };
                self.at = (self.at + 1) % 100;
            }
        }
    }

    impl RackEffect for Switched {
        fn params(&self) -> &'static [Param] {
            &SWITCH
        }
        fn set_param(&mut self, index: usize, value: f32) {
            match (index, SWITCH.get(index).and_then(|p| p.accept(value))) {
                (0, Some(v)) => self.gain = v,
                (1, Some(v)) => self.live = v >= 0.5,
                _ => {}
            }
        }
        fn latency_samples(&self) -> usize {
            if self.live { 0 } else { 100 }
        }
        fn max_latency_samples(&self) -> usize {
            100
        }
    }

    #[test]
    fn a_latency_that_follows_its_marked_param_passes_the_checks() {
        checks::check(|_| {
            Box::new(Switched {
                gain: 1.0,
                live: false,
                line: [(0.0, 0.0); 100],
                at: 0,
            })
        });
    }

    #[test]
    fn values_stay_in_range_and_choices_snap() {
        let [level, choice, _] = PARAMS;
        assert_eq!(level.accept(5.0), Some(2.0));
        assert_eq!(level.accept(f32::NAN), None);
        assert_eq!(
            (choice.accept(1.4), choice.accept(9.0)),
            (Some(1.0), Some(2.0))
        );
    }

    #[test]
    fn a_simple_effect_passes_the_checks() {
        checks::check(|_| Box::new(Level(1.0)));
    }

    #[test]
    fn every_kind_is_found_by_its_name_and_builds_its_table() {
        for &kind in RackKind::ALL {
            assert_eq!(RackKind::from_name(kind.name()), Some(kind));
            assert_eq!(kind.build(48_000.0).params(), kind.params(), "{kind:?}");
        }
        assert_eq!(RackKind::from_name("Fremd"), None);
    }

    #[test]
    fn dynamic_effects_report_their_reduction_and_the_others_none() {
        // Pegel des Rauschens: der Rauschminderer senkt nur leises, die anderen nur lautes.
        let level = |kind| match kind {
            RackKind::NoiseFader => Some(0.003),
            RackKind::ChannelStrip
            | RackKind::DynamicEq
            | RackKind::VintageComp
            | RackKind::VocalComp
            | RackKind::Rider
            | RackKind::Multiband
            | RackKind::LevelLift
            | RackKind::Maximizer
            | RackKind::SoftClip => Some(0.9),
            _ => None,
        };
        for &kind in RackKind::ALL {
            let mut fx = kind.build(48_000.0);
            let Some(level) = level(kind) else {
                assert_eq!(fx.reduction_db(), None, "{kind:?}");
                continue;
            };
            assert_eq!(fx.reduction_db(), Some(0.0), "{kind:?} vor dem ersten Ton");
            let mut most = 0.0f32;
            for i in 0..400u32 {
                let mut l: Vec<f32> = crate::testutil::noise(256, i * 7_919 + 1);
                l.iter_mut().for_each(|v| *v *= level);
                let mut r = l.clone();
                fx.process(&mut l, &mut r);
                let db = fx.reduction_db().unwrap();
                assert!((0.0..=100.0).contains(&db), "{kind:?}: {db}");
                most = most.max(db);
            }
            assert!(most > 1.0, "{kind:?}: {most}");
            fx.reset();
            assert_eq!(fx.reduction_db(), Some(0.0), "{kind:?} nach reset");
        }
    }

    #[test]
    fn no_knob_of_any_effect_clicks_or_bursts() {
        for kind in RackKind::ALL {
            checks::turn_every_knob(|| {
                let mut fx = kind.build(48_000.0);
                // Hinter einem Anheben um 30 dB braucht der Kompressor des Kanalzugs seinen
                // Attack, das ist kein Knacken. Seine Regler prueft `channel_strip` selbst.
                if kind.name() == "Kanal E" {
                    let ratio = kind.params().iter().position(|p| p.name == "Ratio");
                    fx.set_param(ratio.unwrap(), 1.0);
                }
                fx
            });
        }
    }
}
