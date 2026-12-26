//! Logik der Effektfenster: welche Fenster offen sind, ihre Reihenfolge, Position und Titel.
//!
//! Reine Logik ohne gpui. Ein Effektfenster gehört zu einem belegten Insert Platz, also zu
//! Spur und Platz ([`Key`]), und zieht mit, wenn sein Effekt den Platz wechselt. Die Ansicht in [`crate::popup::effect`] zeichnet nur, was hier
//! entschieden wird.

use crate::fx_look::{Plan, Width};
use crate::fx_params::FxKind;
use crate::popup::effect_cables::Wiring;
use std::collections::HashMap;

use rustdaw_model::{Project, Slot, Track, TrackId};

use crate::instrument::{self, is_instrument};

use crate::mixer::full::insert_move::SlotOrder;

/// Wem eine Insert Kette gehört: einer Spur oder dem Master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsertOwner {
    /// Eine Spur.
    Track(TrackId),
    /// Der Master.
    Master,
}

impl InsertOwner {
    /// Die Spur, `None` beim Master.
    pub fn track(self) -> Option<TrackId> {
        match self {
            Self::Track(id) => Some(id),
            Self::Master => None,
        }
    }
}

impl std::fmt::Display for InsertOwner {
    /// Für Element Ids: die Spurnummer oder "m".
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Track(id) => write!(f, "{}", id.0),
            Self::Master => f.write_str("m"),
        }
    }
}

/// Ein Effektfenster gehört zu Besitzer und Insert Platz (0 bis 9). Dahinter liegt das eingebaute
/// Instrument der Spur ([`instrument::INSTRUMENT_SLOT`]).
pub type Key = (InsertOwner, usize);

/// Versatz neuer Fenster gegeneinander in Pixeln.
const CASCADE: f32 = 28.0;
/// Obere Kante des ersten neuen Fensters in Pixeln.
const DEFAULT_Y: f32 = 120.0;
/// Breite eines Effektfensters in Pixeln: Platz für den Titel neben Bypass, Presets und
/// Zurücksetzen.
pub const EFFECT_W: f32 = 460.0;
/// Höhe der Titelleiste in Pixeln.
pub const EFFECT_TITLE_H: f32 = 30.0;
/// Breite des EQ Fensters in Pixeln: Platz für Kurve, Spektrum und Beschriftung (ADR 0050).
pub const EQ_WINDOW_W: f32 = Width::Large.window();
/// Höhe des EQ Fensters in Pixeln, geschätzt, damit es ganz auf den Bildschirm passt.
pub const EQ_WINDOW_H: f32 = 650.0;

/// Breite und Höhe des Fensters für die Art `kind`, bei eingebauten nach ihrem Aufbau
/// ([`Plan`]). Andere Fenster zählen nur mit ihrer Titelleiste, ihr Rumpf darf unten herausragen.
pub fn window_size(kind: Option<FxKind>) -> (f32, f32) {
    match kind {
        Some(FxKind::Eq) => (EQ_WINDOW_W, EQ_WINDOW_H),
        Some(kind) => Plan::of(kind).size(),
        None => (EFFECT_W, EFFECT_TITLE_H),
    }
}

/// Was die Ansicht über den Effekt eines Platzes wissen muss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectInfo {
    /// Titel samt Spur und Platz, siehe [`effect_title`].
    pub title: String,
    /// Spur und Platz, in der Titelleiste blass hinter dem Namen, siehe [`effect_place`].
    pub place: String,
    /// Name des Effekts, etwa "EQ".
    pub effect: String,
    /// Ob der Effekt umgangen wird.
    pub bypass: bool,
    /// Die Instanz, wenn es ein Plugin des Systems ist.
    pub instance: Option<u64>,
    /// Art mit eigener Reglertabelle, `None` bei Plugins und unbekannten Namen.
    pub kind: Option<FxKind>,
    /// Seine Kabel. [`info`] lässt sie leer, die Shell füllt sie zum Zeichnen.
    pub wiring: Option<Wiring>,
}

/// Titel des Fensters: "Bass · Insert C · EQ". Der Buchstabe folgt dem Platz (0 ist A, 9 ist J),
/// darüber hinaus steht "?".
pub fn effect_title(track_name: &str, slot: usize, effect: &str) -> String {
    format!("{} \u{b7} {effect}", effect_place(track_name, slot))
}

/// Spur und Platz: "Bass · Insert C".
pub fn effect_place(track_name: &str, slot: usize) -> String {
    let letter = u8::try_from(slot)
        .ok()
        .filter(|&i| i < 10)
        .map_or('?', |i| char::from(b'A' + i));
    format!("{track_name} \u{b7} Insert {letter}")
}

/// Beschriftungen der Regler Attrappen für den Effekt `effect`. Unbekannte Effekte bekommen
/// drei allgemeine. Werte gibt es nicht, sie liefert erst die Engine (Spur A).
pub fn param_labels(effect: &str) -> &'static [&'static str] {
    match effect {
        "EQ" => &["Low", "Mid", "High"],
        "Comp" => &["Threshold", "Ratio", "Attack", "Release"],
        "Sat" => &["Drive", "Tone", "Mix"],
        "DeEss" => &["Freq", "Amount"],
        "Reverb" => &["Size", "Decay", "Mix"],
        "Delay" => &["Time", "Feedback", "Mix"],
        "Gate" => &["Threshold", "Hold", "Release"],
        "Limiter" => &["Ceiling", "Release"],
        _ => &["Regler 1", "Regler 2", "Regler 3"],
    }
}

/// Setzt die linke obere Ecke so, dass die Titelleiste ganz im Fenster `view` (Breite, Höhe)
/// liegt. Der Rumpf darf unten herausragen. Ungültige Werte (NaN) landen bei 0.
pub fn clamp_position(pos: (f32, f32), view: (f32, f32)) -> (f32, f32) {
    clamp_position_for(pos, view, (EFFECT_W, EFFECT_TITLE_H))
}

/// Wie [`clamp_position`] für ein Fenster der Größe `size` (Breite, Höhe): es liegt ganz im
/// Hauptfenster, soweit es hineinpasst, sonst bleibt seine linke obere Ecke bei 0.
pub fn clamp_position_for(pos: (f32, f32), view: (f32, f32), size: (f32, f32)) -> (f32, f32) {
    let fix = |v: f32| if v.is_nan() { 0.0 } else { v };
    let max_x = fix((view.0 - size.0).max(0.0));
    let max_y = fix((view.1 - size.1).max(0.0));
    (fix(pos.0).clamp(0.0, max_x), fix(pos.1).clamp(0.0, max_y))
}

/// Die Angaben zum Effekt am Platz `key`, `None` bei fehlender Spur oder freiem Platz.
pub fn info(project: &Project, key: Key) -> Option<EffectInfo> {
    let (owner_name, slots) = match key.0 {
        InsertOwner::Track(id) => {
            let track = project.track(id)?;
            if is_instrument(key) {
                return instrument_info(track);
            }
            (track.name.as_str(), &track.inserts)
        }
        InsertOwner::Master => ("Master", &project.master_inserts),
    };
    let Slot::Plugin {
        name,
        bypass,
        external,
    } = slots.get(key.1)?
    else {
        return None;
    };
    Some(EffectInfo {
        title: effect_title(owner_name, key.1, name),
        place: effect_place(owner_name, key.1),
        effect: name.clone(),
        bypass: *bypass,
        instance: external.as_ref().map(|p| p.instance),
        kind: FxKind::from_name(name),
        wiring: None,
    })
}

/// Die Angaben zum eingebauten Instrument der Spur, `None`, wenn sie keines spielt.
fn instrument_info(track: &Track) -> Option<EffectInfo> {
    let kind = instrument::builtin(track)?;
    let effect = kind.name()?.to_owned();
    let place = format!("{} \u{b7} Instrument", track.name);
    Some(EffectInfo {
        title: format!("{place} \u{b7} {effect}"),
        place,
        effect,
        bypass: false,
        instance: None,
        kind: Some(kind),
        wiring: None,
    })
}

/// Zieht die Einträge je Platz mit ihren Effekten um.
pub fn moved_keys<T>(map: HashMap<Key, T>, order: &SlotOrder) -> HashMap<Key, T> {
    let moved = map.into_iter().map(|(key, v)| (order.moved(key), v));
    moved.collect()
}

/// Die offenen Effektfenster, ihre Stapelreihenfolge und die gemerkten Positionen.
#[derive(Debug, Default)]
pub struct EffectWindows {
    /// Offene Fenster von hinten nach vorn, das letzte liegt oben.
    order: Vec<Key>,
    /// Zuletzt gewählte Position je Platz, auch von geschlossenen Fenstern.
    remembered: HashMap<Key, (f32, f32)>,
    /// Größe der Fenster, die von der Standardgröße abweichen.
    sizes: HashMap<Key, (f32, f32)>,
}

impl EffectWindows {
    /// Öffnet das Fenster für `key` oder holt es nach vorn, wenn es schon offen ist. Ein
    /// neues Fenster erscheint an seiner gemerkten Position, sonst versetzt zu den offenen.
    /// `view` ist die Größe des Hauptfensters.
    pub fn open(&mut self, key: Key, view: (f32, f32)) {
        let n = self.order.len() as f32;
        let default = (
            view.0 / 2.0 - EFFECT_W / 2.0 + CASCADE * n,
            DEFAULT_Y + CASCADE * n,
        );
        self.order.retain(|k| *k != key);
        self.order.push(key);
        self.remembered
            .entry(key)
            .or_insert_with(|| clamp_position(default, view));
    }

    /// Teilt dem Fenster seine Größe mit (siehe [`window_size`]), damit die Position es ganz auf
    /// den Bildschirm hält.
    pub fn set_size(&mut self, key: Key, size: (f32, f32)) {
        if size == (EFFECT_W, EFFECT_TITLE_H) {
            self.sizes.remove(&key);
        } else {
            self.sizes.insert(key, size);
        }
    }

    /// Die Größe des Fensters, ohne Angabe die Standardgröße.
    pub fn size(&self, key: Key) -> (f32, f32) {
        self.sizes
            .get(&key)
            .copied()
            .unwrap_or((EFFECT_W, EFFECT_TITLE_H))
    }

    /// Holt ein offenes Fenster nach vorn. `false`, wenn es nicht offen ist.
    pub fn focus(&mut self, key: Key) -> bool {
        let Some(ix) = self.order.iter().position(|k| *k == key) else {
            return false;
        };
        let k = self.order.remove(ix);
        self.order.push(k);
        true
    }

    /// Schließt das Fenster, die Position bleibt gemerkt. `false`, wenn es nicht offen war.
    pub fn close(&mut self, key: Key) -> bool {
        let before = self.order.len();
        self.order.retain(|k| *k != key);
        self.order.len() != before
    }

    /// Ob das Fenster offen ist.
    pub fn is_open(&self, key: Key) -> bool {
        self.order.contains(&key)
    }

    /// Das oberste Fenster.
    pub fn top(&self) -> Option<Key> {
        self.order.last().copied()
    }

    /// Die offenen Fenster von hinten nach vorn, so wie sie gezeichnet werden.
    pub fn keys(&self) -> &[Key] {
        &self.order
    }

    /// Die Position des Fensters im Hauptfenster `view`, `None` ohne Fenster. Sie ist
    /// geklemmt, auch wenn das Hauptfenster seit dem Verschieben kleiner wurde.
    pub fn position(&self, key: Key, view: (f32, f32)) -> Option<(f32, f32)> {
        if !self.is_open(key) {
            return None;
        }
        self.remembered
            .get(&key)
            .map(|&p| clamp_position_for(p, view, self.size(key)))
    }

    /// Verschiebt das Fenster, die Position wird geklemmt und gemerkt.
    pub fn move_to(&mut self, key: Key, pos: (f32, f32), view: (f32, f32)) {
        if self.is_open(key) {
            let size = self.size(key);
            self.remembered
                .insert(key, clamp_position_for(pos, view, size));
        }
    }

    /// Zieht Fenster und gemerkte Positionen mit ihren Effekten um.
    pub fn reorder(&mut self, order: &SlotOrder) {
        for key in &mut self.order {
            *key = order.moved(*key);
        }
        self.remembered = moved_keys(std::mem::take(&mut self.remembered), order);
        self.sizes = moved_keys(std::mem::take(&mut self.sizes), order);
    }

    /// Schließt alle Fenster, deren Platz leer oder deren Spur weg ist (Entfernen, Undo,
    /// Spur gelöscht). Gibt die geschlossenen zurück.
    pub fn sync(&mut self, project: &Project) -> Vec<Key> {
        let closed: Vec<Key> = self
            .order
            .iter()
            .copied()
            .filter(|&k| info(project, k).is_none())
            .collect();
        self.order.retain(|k| !closed.contains(k));
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track, TrackKind};

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const A: Key = (InsertOwner::Track(TrackId(0)), 2);
    const B: Key = (InsertOwner::Track(TrackId(1)), 0);

    fn project() -> Project {
        let mut p = Project::new("T");
        for name in ["Bass", "Drums"] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, name, Rgb(1, 2, 3), TrackKind::Audio));
        }
        p.tracks[0].inserts[2] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        p.tracks[1].inserts[0] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
            external: None,
        };
        p
    }

    #[test]
    fn title_names_track_slot_and_effect() {
        assert_eq!(
            effect_title("Bass", 2, "EQ"),
            "Bass \u{b7} Insert C \u{b7} EQ"
        );
        assert_eq!(
            effect_title("Drums", 9, "Gate"),
            "Drums \u{b7} Insert J \u{b7} Gate"
        );
        assert_eq!(effect_title("X", 10, "EQ"), "X \u{b7} Insert ? \u{b7} EQ");
    }

    #[test]
    fn eq_mock_has_low_mid_high_and_unknown_gets_generic() {
        assert_eq!(param_labels("EQ"), ["Low", "Mid", "High"]);
        assert!(!param_labels("Comp").is_empty());
        assert!(!param_labels("Reverb").is_empty());
        assert_eq!(param_labels("Irgendwas").len(), 3);
    }

    #[test]
    fn clamp_keeps_the_title_bar_inside() {
        assert_eq!(clamp_position((100.0, 100.0), VIEW), (100.0, 100.0));
        assert_eq!(clamp_position((-50.0, -10.0), VIEW), (0.0, 0.0));
        assert_eq!(
            clamp_position((5000.0, 5000.0), VIEW),
            (VIEW.0 - EFFECT_W, VIEW.1 - EFFECT_TITLE_H)
        );
    }

    #[test]
    fn clamp_survives_tiny_windows_and_nan() {
        assert_eq!(clamp_position((10.0, 10.0), (100.0, 10.0)), (0.0, 0.0));
        assert_eq!(clamp_position((f32::NAN, f32::NAN), VIEW), (0.0, 0.0));
    }

    #[test]
    fn info_reads_effect_and_bypass_from_the_project() {
        let p = project();
        let i = info(&p, A).expect("belegt");
        assert_eq!(i.title, "Bass \u{b7} Insert C \u{b7} EQ");
        assert_eq!(i.place, "Bass \u{b7} Insert C");
        assert_eq!(i.effect, "EQ");
        assert!(!i.bypass);
        assert!(info(&p, B).expect("belegt").bypass);
        assert_eq!(info(&p, (InsertOwner::Track(TrackId(0)), 3)), None);
        assert_eq!(info(&p, (InsertOwner::Track(TrackId(9)), 0)), None);
        assert_eq!(info(&p, (InsertOwner::Track(TrackId(0)), 99)), None);
    }

    #[test]
    fn master_slots_open_as_master_windows() {
        let mut p = project();
        p.master_inserts[3] = Slot::Plugin {
            name: "Limiter".into(),
            bypass: true,
            external: None,
        };
        let m: Key = (InsertOwner::Master, 3);
        let i = info(&p, m).expect("belegt");
        assert_eq!(i.title, "Master \u{b7} Insert D \u{b7} Limiter");
        assert!(i.bypass);
        assert_eq!(info(&p, (InsertOwner::Master, 4)), None);
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.open(m, VIEW);
        assert_eq!(w.keys(), [A, m]);
        p.master_inserts[3] = Slot::Empty;
        assert_eq!(w.sync(&p), [m]);
    }

    #[test]
    fn open_adds_on_top_and_reopening_brings_to_front() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert_eq!(w.keys(), [A, B]);
        assert_eq!(w.top(), Some(B));
        w.open(A, VIEW);
        assert_eq!(w.keys(), [B, A]);
        assert_eq!(w.top(), Some(A));
    }

    #[test]
    fn focus_and_close() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert!(w.focus(A));
        assert_eq!(w.top(), Some(A));
        assert!(!w.focus((InsertOwner::Track(TrackId(5)), 5)));
        assert!(w.close(A));
        assert!(!w.close(A));
        assert!(!w.is_open(A));
        assert!(w.is_open(B));
        assert_eq!(w.top(), Some(B));
    }

    #[test]
    fn new_windows_do_not_cover_each_other_exactly() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert_ne!(w.position(A, VIEW), w.position(B, VIEW));
    }

    #[test]
    fn moved_position_is_clamped_and_remembered_after_close() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.move_to(A, (400.0, 300.0), VIEW);
        assert_eq!(w.position(A, VIEW), Some((400.0, 300.0)));
        w.move_to(A, (-80.0, 9999.0), VIEW);
        assert_eq!(w.position(A, VIEW), Some((0.0, VIEW.1 - EFFECT_TITLE_H)));
        w.move_to(A, (400.0, 300.0), VIEW);
        w.close(A);
        assert_eq!(w.position(A, VIEW), None);
        w.open(A, VIEW);
        assert_eq!(w.position(A, VIEW), Some((400.0, 300.0)));
    }

    #[test]
    fn position_follows_a_shrunk_main_window() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.move_to(A, (900.0, 700.0), VIEW);
        let small = (800.0, 500.0);
        assert_eq!(
            w.position(A, small),
            Some((small.0 - EFFECT_W, small.1 - EFFECT_TITLE_H))
        );
    }

    #[test]
    fn move_of_a_closed_window_is_ignored() {
        let mut w = EffectWindows::default();
        w.move_to(A, (10.0, 10.0), VIEW);
        assert_eq!(w.position(A, VIEW), None);
        assert!(w.keys().is_empty());
    }

    #[test]
    fn sync_closes_windows_of_emptied_slots_and_deleted_tracks() {
        let mut p = project();
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert!(w.sync(&p).is_empty());
        p.tracks[0].inserts[2] = Slot::Empty;
        assert_eq!(w.sync(&p), [A]);
        assert_eq!(w.keys(), [B]);
        p.tracks.remove(1);
        assert_eq!(w.sync(&p), [B]);
        assert!(w.keys().is_empty());
    }

    #[test]
    fn built_in_effects_follow_their_plan_and_the_others_keep_the_small_size() {
        assert_eq!(
            window_size(FxKind::from_name("Fremd")),
            (EFFECT_W, EFFECT_TITLE_H)
        );
        let comp = Plan::of(FxKind::Compressor);
        assert_eq!(window_size(FxKind::from_name("Comp")), comp.size());
        let (w, h) = window_size(Some(FxKind::Eq));
        assert!(
            w >= 640.0 + 40.0,
            "Platz fuer die Kurve und ihre Beschriftung: {w}"
        );
        assert!(h >= 600.0);
    }

    #[test]
    fn a_sized_window_stays_wholly_inside_the_view_when_it_fits() {
        let size = window_size(Some(FxKind::Eq));
        let at = clamp_position_for((9999.0, 9999.0), VIEW, size);
        assert_eq!(at, (VIEW.0 - size.0, VIEW.1 - size.1));
        assert_eq!(clamp_position_for((-5.0, -5.0), VIEW, size), (0.0, 0.0));
        // Ist die Ansicht kleiner als das Fenster, bleibt die Titelleiste erreichbar.
        let tiny = (500.0, 400.0);
        assert_eq!(clamp_position_for((300.0, 300.0), tiny, size), (0.0, 0.0));
        assert_eq!(
            clamp_position_for((f32::NAN, f32::NAN), VIEW, size),
            (0.0, 0.0)
        );
    }

    #[test]
    fn windows_remember_their_size_for_the_position() {
        let mut w = EffectWindows::default();
        w.open(A, VIEW);
        w.move_to(A, (800.0, 300.0), VIEW);
        assert_eq!(w.position(A, VIEW), Some((800.0, 300.0)));
        w.set_size(A, window_size(Some(FxKind::Eq)));
        let (ew, eh) = window_size(Some(FxKind::Eq));
        assert_eq!(
            w.position(A, VIEW),
            Some((VIEW.0 - ew, 300.0f32.min(VIEW.1 - eh)))
        );
        assert_eq!(w.size(A), window_size(Some(FxKind::Eq)));
        assert_eq!(w.size(B), (EFFECT_W, EFFECT_TITLE_H));
        w.move_to(A, (0.0, 9999.0), VIEW);
        assert_eq!(w.position(A, VIEW), Some((0.0, VIEW.1 - eh)));
    }
}
