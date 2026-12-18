//! Aufnahme von Automation (ADR 0040, Aufnahme von Automation): Touch, Latch und Write.
//!
//! Der Audio Thread schreibt nichts ins Projekt. Die Oberfläche sammelt, solange der Transport
//! läuft, `(Tick, Wert)` Paare der Regler und schreibt sie am Ende der Geste als **ein**
//! [`LaneEdit`] in die Lane. Dieses Modul ist die Logik ohne gpui: der [`Recorder`] bekommt
//! Reglerwerte, den Zeiger und je Bild die Position und gibt zurück, was die Shell tun muss
//! ([`Step`]: Override Befehle und fertige Edits).
//!
//! * **Touch:** der erste Wert beim Greifen schaltet den Override der Lane an, die Strecke
//!   läuft bis zum Loslassen (Zeiger oben oder [`IDLE_RELEASE`] ohne neuen Wert bei Mausrad und
//!   Tasten), dann geht der Override aus und die Strecke wird geschrieben.
//! * **Latch:** wie Touch, aber der Override und das Schreiben des letzten Werts laufen bis zum
//!   Stopp. Loslassen ändert nichts.
//! * **Write:** ab Play schreibt die Lane durchgehend den aktuellen Reglerwert, der Override
//!   bleibt bis zum Stopp an.
//!
//! Reihenfolge der Befehle, wie `docs/decisions/0040-automation.md` sie verlangt: erst Override
//! an (im Schritt der ersten [`Recorder::control`], also **vor** dem Wert, den die Shell danach
//! weitergibt), zuletzt aus. Die Strecke wird beim Abschluss mit [`simplify`] vereinfacht und mit
//! [`punch`] in die Lane gesetzt.

mod punch;
mod simplify;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rustdaw_model::{AutoLane, AutoMode, AutoTarget, LaneId, PPQ, Project, Tick};
use rustdaw_protocol::Command;

pub use punch::punch;
pub use simplify::{RDP_BAR_TICKS, RDP_EPSILON, simplify, simplify_with};

use super::autolane_edit::LaneEdit;
use super::lane_target::{LaneOwner, describe, lanes_of, normalize_steps, owner_of};

/// Ruhe ohne neuen Wert, nach der ein Touch ohne gehaltenen Zeiger endet (Mausrad, Tasten).
pub const IDLE_RELEASE: Duration = Duration::from_millis(300);

/// Ab so vielen Messpunkten einer Strecke vereinfacht der Recorder sie zwischendurch, damit eine
/// lange Aufnahme nicht ohne Grenze wächst. Danach gilt die doppelte Zahl der Reste.
pub const COMPACT_AT: usize = 2048;

/// Ein Rücksprung der Position um mehr als das ist eine Schleife oder ein Seek und beginnt eine
/// neue Strecke (eine Viertelnote, die Interpolation der Anzeige springt nie so weit).
pub const BACK_JUMP: u64 = PPQ;

/// Zeit und Zustand eines Bildes: die Position der Oberfläche, ob der Transport läuft, und die
/// Uhr (für die Ruhe bei [`IDLE_RELEASE`]).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Position der Wiedergabe, dieselbe wie der Abspielkopf.
    pub tick: Tick,
    /// Ob der Transport läuft.
    pub playing: bool,
    /// Jetzt.
    pub now: Instant,
}

/// Was die Shell nach einem Aufruf des [`Recorder`] tun muss: erst die Befehle, dann die Edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// Override Befehle für die Engine, in der Reihenfolge, in der sie gehen müssen.
    pub commands: Vec<Command>,
    /// Fertige Strecken: je ein Undo Schritt. Die Shell wendet sie an und zeichnet sie auf.
    pub edits: Vec<LaneEdit>,
}

/// Eine laufende Aufnahme einer Lane.
#[derive(Debug)]
struct Session {
    owner: LaneOwner,
    lane: LaneId,
    target: AutoTarget,
    /// Wird gerade geschrieben (Touch: gegriffen, Latch: nach der ersten Berührung, Write: seit
    /// Play).
    override_on: bool,
    /// Der letzte Wert des Reglers, `None`, solange er unbekannt ist (Write ohne Anfangswert).
    value: Option<f32>,
    /// Fertige Strecken (Schleife, Seek).
    passes: Vec<Vec<(Tick, f32)>>,
    /// Die laufende Strecke.
    current: Vec<(Tick, f32)>,
    /// Ab dieser Länge vereinfacht `current` zwischendurch.
    compact_at: usize,
    /// Zeit des letzten Werts vom Regler, für die Ruhe bei Touch.
    last_control: Instant,
}

/// Die Aufnahme von Automation, siehe die Beschreibung des Moduls.
#[derive(Debug, Default)]
pub struct Recorder {
    sessions: Vec<Session>,
    /// Letzter bekannter Reglerwert je Ziel, normalisiert.
    last_values: HashMap<AutoTarget, f32>,
    pointer_down: bool,
    was_playing: bool,
    /// Letzte Position, die ein laufender Transport meldete (Stopp holt den Kopf zurück).
    last_tick: Tick,
    /// Nach einem Seek oder Rücksprung beginnt die nächste Messung eine neue Strecke.
    broken: bool,
    dirty: bool,
}

impl Recorder {
    /// Ein Recorder ohne laufende Aufnahme.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ein Regler hat `value` (normalisiert 0 bis 1) bekommen. Der Aufruf kommt **vor**, dass
    /// die Shell den Wert weitergibt: schaltet er den Override an, steht der Befehl im Schritt.
    pub fn control(
        &mut self,
        project: &Project,
        target: AutoTarget,
        value: f32,
        at: Frame,
    ) -> Step {
        let _ = (project, target, value, at);
        todo!("Schritt: Regler")
    }

    /// Der Zeiger (linke Maustaste) wurde gedrückt oder losgelassen. Loslassen beendet ein Touch.
    pub fn pointer(&mut self, project: &Project, down: bool, at: Frame) -> Step {
        let _ = (project, down, at);
        todo!("Schritt: Zeiger")
    }

    /// Ein Bild: Position und Transport. Startet Write Strecken mit Play, schreibt den letzten
    /// Wert weiter, beendet Sitzungen beim Stopp, bei einem Wechsel des Modus und (Touch) nach
    /// der Ruhe. `current` liefert den aktuellen Wert eines Ziels, wo die Oberfläche ihn kennt.
    pub fn frame(
        &mut self,
        project: &Project,
        at: Frame,
        current: &dyn Fn(AutoTarget) -> Option<f32>,
    ) -> Step {
        let _ = (project, at, current);
        todo!("Schritt: Bild")
    }

    /// Die Position springt (Seek): die nächste Messung beginnt eine neue Strecke, dazwischen
    /// wird nichts geschrieben.
    pub fn discontinuity(&mut self) {
        todo!("Seek")
    }

    /// Ob irgendeine Lane gerade aufnimmt.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        todo!("is_recording")
    }

    /// Ob sich die Vorschau seit dem letzten Aufruf geändert hat (auch beim Ende), einmalig.
    pub fn take_dirty(&mut self) -> bool {
        todo!("dirty")
    }

    /// Die Lanes mit der laufenden Aufnahme darin, zur Vorschau in der Zeitleiste. Das Projekt
    /// ändert sich nicht. Leer ohne Aufnahme.
    #[must_use]
    pub fn previews(&self, project: &Project) -> Vec<AutoLane> {
        let _ = project;
        todo!("previews")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Edit, History};
    use crate::timeline::autolane_edit::add_lane_edit;
    use rustdaw_model::{AutoPoint, PointCurve, Rgb, Track, TrackId, TrackKind};

    const T: TrackId = TrackId(1);

    /// Eine Spur mit einer Pegel Lane im gegebenen Modus, Punkte linear.
    fn project(mode: AutoMode, points: &[(u64, f32)]) -> Project {
        let mut p = Project::new("t");
        p.tracks
            .push(Track::new(T, "Spur", Rgb(1, 2, 3), TrackKind::Audio));
        let add = add_lane_edit(&mut p, LaneOwner::Track(T), AutoTarget::TrackVolume(T)).unwrap();
        add.apply_project(&mut p);
        let lane = &mut p.tracks[0].lanes[0];
        lane.mode = mode;
        for &(tick, value) in points {
            lane.insert_point(AutoPoint {
                tick: Tick(tick),
                value,
                curve: PointCurve::Linear,
            });
        }
        p
    }

    fn lane(p: &Project) -> &AutoLane {
        &p.tracks[0].lanes[0]
    }

    const VOL: AutoTarget = AutoTarget::TrackVolume(T);

    /// Zeit und Position der Simulation: 2 Ticks je Millisekunde.
    struct Clock {
        base: Instant,
    }

    impl Clock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
            }
        }

        fn at(&self, ms: u64, playing: bool) -> Frame {
            Frame {
                tick: Tick(ms * 2),
                playing,
                now: self.base + Duration::from_millis(ms),
            }
        }
    }

    fn nothing(_: AutoTarget) -> Option<f32> {
        None
    }

    fn on(lane: &AutoLane) -> Command {
        Command::SetLaneOverride {
            lane: lane.id.0,
            on: true,
        }
    }

    fn off(lane: &AutoLane) -> Command {
        Command::SetLaneOverride {
            lane: lane.id.0,
            on: false,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0e-3
    }

    fn value(l: &AutoLane, tick: u64) -> f32 {
        l.value_at(Tick(tick)).expect("nicht leer")
    }

    /// Wendet die Edits eines Schritts auf das Projekt an.
    fn apply(p: &mut Project, step: &Step) {
        for edit in &step.edits {
            edit.apply_project(p);
        }
    }

    // --- Touch -------------------------------------------------------------------------------

    #[test]
    fn touch_overrides_while_held_and_writes_the_range_on_release() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        let mut all = Vec::new();

        let grab = rec.control(&p, VOL, 0.5, clock.at(1000, true));
        all.extend(grab.commands.clone());
        assert!(grab.edits.is_empty());
        rec.pointer(&p, true, clock.at(1000, true));
        for (ms, v) in [(1100, 0.6), (1200, 0.7), (1300, 0.8)] {
            all.extend(rec.control(&p, VOL, v, clock.at(ms, true)).commands);
            all.extend(rec.frame(&p, clock.at(ms, true), &nothing).commands);
        }
        let release = rec.pointer(&p, false, clock.at(1400, true));
        all.extend(release.commands.clone());

        assert_eq!(
            all,
            vec![on(lane(&p)), off(lane(&p))],
            "an, dann aus, je einmal"
        );
        assert_eq!(release.edits.len(), 1, "ein Schritt je Geste");
        let edit = &release.edits[0];
        assert_eq!(edit.owner, LaneOwner::Track(T));
        assert_eq!(edit.before, *lane(&p));
        apply(&mut p, &release);
        let l = lane(&p);
        // Im Bereich steht, was aufgenommen wurde, davor und danach die alte Kurve.
        assert!(close(value(l, 2000), 0.5), "{}", value(l, 2000));
        assert!(close(value(l, 2400), 0.7), "{}", value(l, 2400));
        assert!(close(value(l, 2800), 0.8), "{}", value(l, 2800));
        for tick in [0, 500, 1990, 2802, 3000, 9000] {
            assert!(close(value(l, tick), 0.2), "bei {tick}: {}", value(l, tick));
        }
    }

    #[test]
    fn the_override_goes_out_before_the_first_value_is_applied() {
        // `control` kommt vor dem Wert: der erste Schritt trägt schon den Befehl.
        let clock = Clock::new();
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        let first = rec.control(&p, VOL, 0.5, clock.at(1000, true));
        assert_eq!(first.commands, vec![on(lane(&p))]);
        let second = rec.control(&p, VOL, 0.6, clock.at(1050, true));
        assert!(
            second.commands.is_empty(),
            "der Override geht nur einmal an"
        );
    }

    #[test]
    fn nothing_is_written_while_the_transport_stands() {
        let clock = Clock::new();
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        let step = rec.control(&p, VOL, 0.9, clock.at(1000, false));
        assert_eq!(step, Step::default());
        assert_eq!(
            rec.frame(&p, clock.at(1100, false), &nothing),
            Step::default()
        );
        assert_eq!(
            rec.pointer(&p, false, clock.at(1200, false)),
            Step::default()
        );
        assert!(!rec.is_recording());
        assert!(rec.previews(&p).is_empty());
    }

    #[test]
    fn a_touch_that_never_moves_still_covers_the_time_it_was_held() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.9)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.4, clock.at(1000, true));
        rec.pointer(&p, true, clock.at(1000, true));
        for ms in (1016..=2000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &nothing);
        }
        let release = rec.pointer(&p, false, clock.at(2000, true));
        apply(&mut p, &release);
        let l = lane(&p);
        assert!(close(value(l, 2000), 0.4));
        assert!(close(value(l, 3000), 0.4));
        assert!(close(value(l, 3990), 0.4));
        assert!(close(value(l, 6000), 0.2 + 0.7 * 0.6), "alte Kurve danach");
    }

    #[test]
    fn a_held_touch_without_the_pointer_ends_after_a_pause_in_the_values() {
        // Mausrad oder Taste: kein Loslassen, das Ende ist die Ruhe.
        let clock = Clock::new();
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.5, clock.at(1000, true));
        assert!(
            rec.frame(&p, clock.at(1200, true), &nothing)
                .edits
                .is_empty()
        );
        let end = rec.frame(&p, clock.at(1000 + 400, true), &nothing);
        assert_eq!(end.commands, vec![off(lane(&p))]);
        assert_eq!(end.edits.len(), 1);
    }

    #[test]
    fn a_held_pointer_keeps_touch_alive_without_new_values() {
        let clock = Clock::new();
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.5, clock.at(1000, true));
        rec.pointer(&p, true, clock.at(1000, true));
        for ms in (1100..=3000).step_by(100) {
            let step = rec.frame(&p, clock.at(ms, true), &nothing);
            assert_eq!(step, Step::default(), "bei {ms} ms");
        }
        assert!(rec.is_recording());
    }

    #[test]
    fn every_touch_gesture_is_one_edit_and_one_undo_step() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let original = lane(&p).clone();
        let mut rec = Recorder::new();
        let mut history = History::new();
        for (start, level) in [(1000_u64, 0.8_f32), (3000, 0.4)] {
            rec.control(&p, VOL, level, clock.at(start, true));
            rec.pointer(&p, true, clock.at(start, true));
            rec.control(&p, VOL, level, clock.at(start + 100, true));
            let step = rec.pointer(&p, false, clock.at(start + 300, true));
            assert_eq!(step.edits.len(), 1);
            for edit in step.edits {
                edit.apply_project(&mut p);
                history.push(edit);
            }
        }
        assert_eq!(history.undo_len(), 2);
        assert!(close(value(lane(&p), 2200), 0.8));
        assert!(close(value(lane(&p), 6200), 0.4));
        history.undo_in(&mut p);
        assert!(
            close(value(lane(&p), 6200), 0.2),
            "die zweite Geste ist weg"
        );
        assert!(close(value(lane(&p), 2200), 0.8), "die erste bleibt");
        history.undo_in(&mut p);
        assert_eq!(*lane(&p), original);
    }

    #[test]
    fn a_stop_ends_a_touch_that_is_still_held() {
        let clock = Clock::new();
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.5, clock.at(1000, true));
        rec.pointer(&p, true, clock.at(1000, true));
        rec.frame(&p, clock.at(1500, true), &nothing);
        // Stop holt den Kopf zurück: die Position ist nicht mehr die letzte gespielte.
        let stop = rec.frame(
            &p,
            Frame {
                tick: Tick(0),
                playing: false,
                now: clock.at(1520, false).now,
            },
            &nothing,
        );
        assert_eq!(stop.commands, vec![off(lane(&p))]);
        let edit = &stop.edits[0];
        // Ende bei der letzten gespielten Position (Tick 3000), nicht bei der zurückgeholten.
        assert!(close(value(&edit.after, 3000), 0.5));
        assert!(close(value(&edit.after, 3100), 0.2));
        assert!(!rec.is_recording());
    }

    // --- Latch -------------------------------------------------------------------------------

    #[test]
    fn latch_keeps_the_override_and_the_last_value_until_the_stop() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        let mut all = Vec::new();
        // Vor der ersten Berührung geschieht nichts.
        assert_eq!(
            rec.frame(&p, clock.at(500, true), &nothing),
            Step::default()
        );
        let grab = rec.control(&p, VOL, 0.7, clock.at(1000, true));
        all.extend(grab.commands);
        rec.pointer(&p, true, clock.at(1000, true));
        let release = rec.pointer(&p, false, clock.at(1200, true));
        assert_eq!(
            release,
            Step::default(),
            "Loslassen ändert bei Latch nichts"
        );
        for ms in (1216..=3000).step_by(16) {
            let step = rec.frame(&p, clock.at(ms, true), &nothing);
            assert_eq!(step, Step::default());
        }
        assert!(rec.is_recording());
        let stop = rec.frame(&p, clock.at(3016, false), &nothing);
        all.extend(stop.commands.clone());
        assert_eq!(all, vec![on(lane(&p)), off(lane(&p))]);
        assert_eq!(stop.edits.len(), 1);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(close(value(l, 2000), 0.7));
        assert!(
            close(value(l, 4000), 0.7),
            "schreibt den letzten Wert weiter"
        );
        assert!(close(value(l, 5900), 0.7));
        assert!(close(value(l, 1000), 0.2), "davor unverändert");
        assert!(close(value(l, 12_000), 0.2), "danach unverändert");
    }

    #[test]
    fn latch_follows_every_later_move() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.3, clock.at(1000, true));
        rec.pointer(&p, false, clock.at(1100, true));
        rec.frame(&p, clock.at(1500, true), &nothing);
        rec.control(&p, VOL, 0.9, clock.at(2000, true));
        rec.frame(&p, clock.at(2500, true), &nothing);
        let stop = rec.frame(&p, clock.at(2600, false), &nothing);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(close(value(l, 3000), 0.3), "{}", value(l, 3000));
        assert!(close(value(l, 4900), 0.9), "{}", value(l, 4900));
    }

    // --- Write -------------------------------------------------------------------------------

    #[test]
    fn write_starts_with_play_and_writes_the_current_value() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Write, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        let current = |t: AutoTarget| (t == VOL).then_some(0.35);
        let start = rec.frame(&p, clock.at(1000, true), &current);
        assert_eq!(start.commands, vec![on(lane(&p))]);
        assert!(start.edits.is_empty());
        assert!(rec.is_recording());
        for ms in (1016..=2000).step_by(16) {
            let step = rec.frame(&p, clock.at(ms, true), &current);
            assert_eq!(step, Step::default());
        }
        // Mitten im Lauf bewegt der Nutzer den Regler.
        rec.control(&p, VOL, 0.8, clock.at(2000, true));
        for ms in (2016..=3000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &current);
        }
        let stop = rec.frame(&p, clock.at(3010, false), &current);
        assert_eq!(stop.commands, vec![off(lane(&p))]);
        assert_eq!(stop.edits.len(), 1, "ein Schritt für den ganzen Lauf");
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(close(value(l, 2100), 0.35), "{}", value(l, 2100));
        assert!(close(value(l, 3900), 0.35), "{}", value(l, 3900));
        assert!(close(value(l, 4100), 0.8), "{}", value(l, 4100));
        assert!(close(value(l, 5900), 0.8), "{}", value(l, 5900));
        assert!(close(value(l, 1000), 0.2));
        assert!(close(value(l, 10_000), 0.2));
    }

    #[test]
    fn write_without_a_known_value_waits_for_the_first_move() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Write, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        let start = rec.frame(&p, clock.at(1000, true), &nothing);
        assert_eq!(start.commands, vec![on(lane(&p))]);
        for ms in (1016..=1500).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &nothing);
        }
        rec.control(&p, VOL, 0.9, clock.at(1600, true));
        for ms in (1616..=2000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &nothing);
        }
        let stop = rec.frame(&p, clock.at(2010, false), &nothing);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(
            close(value(l, 2200), 0.2),
            "vor dem ersten Wert nichts geschrieben"
        );
        assert!(close(value(l, 3600), 0.9));
    }

    #[test]
    fn a_stop_right_after_play_writes_nothing() {
        let clock = Clock::new();
        let p = project(AutoMode::Write, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        let current = |_: AutoTarget| Some(0.5);
        let start = rec.frame(&p, clock.at(1000, true), &current);
        assert_eq!(start.commands, vec![on(lane(&p))]);
        let stop = rec.frame(&p, clock.at(1010, false), &current);
        assert_eq!(stop.commands, vec![off(lane(&p))]);
        assert!(stop.edits.is_empty(), "kein Bereich, keine Änderung");
    }

    #[test]
    fn a_write_pass_on_an_empty_lane_creates_the_curve() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Write, &[]);
        let mut rec = Recorder::new();
        let current = |_: AutoTarget| Some(0.6);
        rec.frame(&p, clock.at(1000, true), &current);
        for ms in (1016..=2000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &current);
        }
        let stop = rec.frame(&p, clock.at(2010, false), &current);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(l.points.len() >= 2);
        assert!(close(value(l, 3000), 0.6));
        assert_eq!(l.mode, AutoMode::Write, "der Modus bleibt");
    }

    // --- Gemeinsames -------------------------------------------------------------------------

    #[test]
    fn read_and_off_lanes_and_other_targets_are_not_touched() {
        let clock = Clock::new();
        for mode in [AutoMode::Read, AutoMode::Off] {
            let p = project(mode, &[(0, 0.2), (10_000, 0.2)]);
            let mut rec = Recorder::new();
            assert_eq!(
                rec.control(&p, VOL, 0.9, clock.at(1000, true)),
                Step::default()
            );
            assert_eq!(
                rec.frame(&p, clock.at(1100, true), &nothing),
                Step::default()
            );
            assert_eq!(
                rec.pointer(&p, false, clock.at(1200, true)),
                Step::default()
            );
        }
        let p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        let pan = AutoTarget::TrackPan(T);
        assert_eq!(
            rec.control(&p, pan, 0.9, clock.at(1000, true)),
            Step::default()
        );
        let other = AutoTarget::TrackVolume(TrackId(9));
        assert_eq!(
            rec.control(&p, other, 0.9, clock.at(1000, true)),
            Step::default()
        );
        assert!(!rec.is_recording());
    }

    #[test]
    fn a_loop_wrap_starts_a_new_pass_and_the_later_one_wins() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Write, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        let first = |_: AutoTarget| Some(0.3);
        rec.frame(&p, clock.at(0, true), &first);
        for ms in (16..=2000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &first);
        }
        // Die Schleife springt zurück auf 500 ms (1000 Ticks), der Regler steht nun höher.
        rec.control(&p, VOL, 0.8, clock.at(500, true));
        for ms in (516..=1000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &first);
        }
        let stop = rec.frame(&p, clock.at(1010, false), &first);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(
            close(value(l, 1500), 0.8),
            "zweiter Lauf überschreibt: {}",
            value(l, 1500)
        );
        assert!(
            close(value(l, 3500), 0.3),
            "vom ersten Lauf bleibt der Rest: {}",
            value(l, 3500)
        );
    }

    #[test]
    fn a_seek_breaks_the_pass_so_no_line_runs_across_the_gap() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Write, &[(0, 0.2), (40_000, 0.2)]);
        let mut rec = Recorder::new();
        let current = |_: AutoTarget| Some(0.7);
        rec.frame(&p, clock.at(0, true), &current);
        rec.frame(&p, clock.at(500, true), &current);
        rec.discontinuity();
        // Sprung nach vorn auf 10 000 ms: dazwischen wird nichts geschrieben.
        rec.control(&p, VOL, 0.4, clock.at(10_000, true));
        rec.frame(&p, clock.at(10_500, true), &current);
        let stop = rec.frame(&p, clock.at(10_510, false), &current);
        apply(&mut p, &stop);
        let l = lane(&p);
        assert!(close(value(l, 500), 0.7));
        assert!(
            close(value(l, 5000), 0.2),
            "Lücke bleibt alt: {}",
            value(l, 5000)
        );
        assert!(close(value(l, 20_500), 0.4));
    }

    #[test]
    fn leaving_the_recording_mode_during_a_run_ends_the_session() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.6, clock.at(1000, true));
        rec.frame(&p, clock.at(1500, true), &nothing);
        p.tracks[0].lanes[0].mode = AutoMode::Read;
        let end = rec.frame(&p, clock.at(1516, true), &nothing);
        assert_eq!(end.commands, vec![off(lane(&p))]);
        assert_eq!(end.edits.len(), 1);
        assert!(!rec.is_recording());
    }

    #[test]
    fn a_removed_lane_drops_the_session_without_an_edit() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]);
        let lane_id = lane(&p).id;
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.6, clock.at(1000, true));
        p.tracks[0].lanes.clear();
        let end = rec.frame(&p, clock.at(1500, false), &nothing);
        assert!(end.edits.is_empty());
        assert_eq!(
            end.commands,
            vec![Command::SetLaneOverride {
                lane: lane_id.0,
                on: false
            }]
        );
    }

    #[test]
    fn the_preview_shows_the_open_pass_and_goes_with_the_stop() {
        let clock = Clock::new();
        let p = project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.9, clock.at(1000, true));
        rec.frame(&p, clock.at(1500, true), &nothing);
        assert!(rec.take_dirty());
        let previews = rec.previews(&p);
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].id, lane(&p).id);
        assert!(close(value(&previews[0], 2500), 0.9));
        assert!(close(value(&previews[0], 10_000), 0.2));
        assert_eq!(
            *lane(&p),
            project(AutoMode::Latch, &[(0, 0.2), (20_000, 0.2)]).tracks[0].lanes[0],
            "das Projekt bleibt"
        );
        rec.frame(&p, clock.at(1600, false), &nothing);
        assert!(rec.take_dirty(), "das Ende meldet die leere Vorschau");
        assert!(rec.previews(&p).is_empty());
        assert!(!rec.take_dirty());
    }

    #[test]
    fn a_long_hold_does_not_pile_up_points() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Latch, &[(0, 0.2), (2_000_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 0.9, clock.at(1000, true));
        for ms in (1016..=600_000).step_by(16) {
            rec.frame(&p, clock.at(ms, true), &nothing);
        }
        let stop = rec.frame(&p, clock.at(600_100, false), &nothing);
        apply(&mut p, &stop);
        assert!(
            lane(&p).points.len() <= 6,
            "{} Punkte",
            lane(&p).points.len()
        );
    }

    #[test]
    fn stepped_targets_write_steps() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Touch, &[]);
        let mute = AutoTarget::TrackMute(T);
        let add = add_lane_edit(&mut p, LaneOwner::Track(T), mute).unwrap();
        add.apply_project(&mut p);
        p.tracks[0].lanes[1].mode = AutoMode::Touch;
        let mut rec = Recorder::new();
        rec.control(&p, mute, 1.0, clock.at(1000, true));
        rec.pointer(&p, true, clock.at(1000, true));
        let release = rec.pointer(&p, false, clock.at(1600, true));
        apply(&mut p, &release);
        let l = &p.tracks[0].lanes[1];
        assert!(!l.points.is_empty());
        for point in &l.points {
            assert!(point.value == 0.0 || point.value == 1.0, "{point:?}");
            assert_eq!(point.curve, PointCurve::Hold);
        }
    }

    #[test]
    fn values_are_clamped_and_nan_is_harmless() {
        let clock = Clock::new();
        let mut p = project(AutoMode::Touch, &[(0, 0.2), (10_000, 0.2)]);
        let mut rec = Recorder::new();
        rec.control(&p, VOL, 7.0, clock.at(1000, true));
        rec.control(&p, VOL, f32::NAN, clock.at(1100, true));
        let release = rec.pointer(&p, false, clock.at(1300, true));
        apply(&mut p, &release);
        for point in &lane(&p).points {
            assert!((0.0..=1.0).contains(&point.value));
        }
    }
}
