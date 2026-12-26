//! Zustand der Titel- und Transportleiste ohne gpui.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rustdaw_model::{TempoMap, TimeSig};
use rustdaw_protocol::Command;

use super::audio_info::AudioInfo;
use super::menu::Menu;
use super::popup::{TransportPopup, toggle_snap};
use super::time_display::TimeFormat;
use super::volume::{MAX_DB, MIN_DB, db_to_gain, pos_to_db, snap_db, wheel_db, x_to_pos};
use crate::link::MASTER_VOLUME;
use crate::settings::Settings;
use crate::song::publish::ClickSettings;
use crate::timeline::viewport::Snap;

/// Wie lange eine Meldung (etwa nach einem Drop) in der Titelleiste stehen bleibt.
pub const STATUS_TTL: Duration = Duration::from_secs(6);

/// Name in der Titelleiste, solange das Projekt nie gespeichert wurde.
pub const PLACEHOLDER_PROJECT_NAME: &str = "Unbenannt";

/// Ob eine Meldung nach `age` noch sichtbar ist.
pub fn status_visible(age: Duration) -> bool {
    age < STATUS_TTL
}

/// Ab diesem Pegel in dB färbt sich die Pegelanzeige gelb.
const WARN_DB: f32 = -6.0;
/// Ab diesem Pegel in dB färbt sich die Pegelanzeige rot.
const CLIP_DB: f32 = -0.1;

/// Farbklasse der kleinen Pegelanzeige.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelZone {
    /// Normaler Pegel.
    Ok,
    /// Nahe an der Übersteuerung.
    Warn,
    /// Übersteuert.
    Clip,
}

/// Ordnet einen Pegel in dB einer Farbklasse zu. Nicht endliche Werte gelten als normal.
pub fn level_zone(db: f32) -> LevelZone {
    if !db.is_finite() {
        LevelZone::Ok
    } else if db >= CLIP_DB {
        LevelZone::Clip
    } else if db >= WARN_DB {
        LevelZone::Warn
    } else {
        LevelZone::Ok
    }
}

/// Was die Leisten über sich selbst wissen: offenes Menü, Knöpfe ohne Engine Wirkung, Projekt
/// und Audio Gerät.
#[derive(Clone, Debug)]
pub struct ChromeState {
    /// Das aufgeklappte Menü, `None` wenn alle zu sind.
    pub open_menu: Option<Menu>,
    /// Das offene Menü ging beim Überfahren auf. Der Klick, der darauf folgt, lässt es offen.
    menu_hovered: bool,
    /// Projektname in der Titelleiste.
    pub project_name: String,
    /// Ob es ungespeicherte Änderungen gibt, der Titel zeigt dann einen Punkt.
    pub unsaved: bool,
    /// Die zuletzt benutzten Projekte für das Menü "Datei", die neuesten zuerst.
    pub recent: Vec<std::path::PathBuf>,
    /// Angaben zum Audio Gerät.
    pub audio: AudioInfo,
    /// Tempo und Taktart des Songs, hier nur für Zeitanzeige und Taktart.
    pub tempo_map: TempoMap,
    /// Aufnahme scharf. Nur Anzeige, das Protokoll kennt noch keine Aufnahme.
    pub recording: bool,
    /// Schleife an. Nur Anzeige, das Protokoll kennt noch keine Schleife.
    pub looping: bool,
    /// Punch In und Out an: die Aufnahme wird auf den Schleifenbereich gekürzt. Zustand der
    /// Oberfläche, nicht im Projekt.
    pub punch: bool,
    /// Metronom an. Nur Anzeige, das Protokoll kennt noch kein Metronom.
    pub metronome: bool,
    /// Lautstärke und Akzent des Metronoms, gemerkt in den Einstellungen.
    pub click: ClickSettings,
    /// Master Lautstärke in dB, `f32::NEG_INFINITY` für stumm. Bedienung, kein Projekt Edit.
    pub master_db: f32,
    /// Ob der Regler gerade mit der Maus gezogen wird.
    pub volume_dragging: bool,
    /// Linke Kante und Breite der Reglerbahn in Fenster Pixeln, vom letzten Zeichnen.
    pub volume_track: Rc<Cell<(f32, f32)>>,
    /// Format der Zeitanzeige, ein Klick darauf schaltet weiter.
    pub time_format: TimeFormat,
    /// Auto BPM an (Vorgabe). Bei "an" fragt die Shell nach einem Audio Import, ob das Tempo erkannt
    /// werden soll (siehe `bpm_ask`), außer der Nutzer hat sein Tempo selbst gewählt.
    pub auto_bpm: bool,
    /// Offenes Popup der Transportleiste.
    pub popup: Option<TransportPopup>,
    /// Zuletzt benutztes Raster, damit Einrasten nach dem Ausschalten es wiederherstellt.
    pub last_grid: Snap,
}

impl ChromeState {
    /// Zustand mit geschlossenen Menüs, 4/4, Auto BPM an und allen übrigen Knöpfen aus.
    pub fn new(audio: AudioInfo) -> Self {
        Self {
            open_menu: None,
            menu_hovered: false,
            project_name: PLACEHOLDER_PROJECT_NAME.to_owned(),
            unsaved: false,
            recent: Vec::new(),
            audio,
            tempo_map: TempoMap::default(),
            recording: false,
            looping: false,
            punch: false,
            metronome: false,
            click: ClickSettings::default(),
            master_db: 0.0,
            volume_dragging: false,
            volume_track: Rc::new(Cell::new((0.0, 0.0))),
            time_format: TimeFormat::default(),
            auto_bpm: true,
            popup: None,
            last_grid: Snap::DEFAULT,
        }
    }

    /// Schaltet Auto BPM an oder aus (Rechtsklick auf die BPM Zahl oder Klick auf das Feld).
    pub fn toggle_auto_bpm(&mut self) {
        self.auto_bpm = !self.auto_bpm;
    }

    /// Übernimmt die Vorgaben aus den Einstellungen: Auto BPM und das gemerkte Raster. Das
    /// Raster der Zeitleiste setzt die Shell selbst (siehe [`Settings::startup_snap`]).
    pub fn apply_settings(&mut self, settings: &Settings) {
        self.auto_bpm = settings.auto_bpm;
        self.last_grid = settings.grid;
    }

    /// Öffnet ein Popup der Transportleiste (ein offenes anderes wird ersetzt).
    pub fn open_popup(&mut self, popup: TransportPopup) {
        self.popup = Some(popup);
    }

    /// Stellt die Lautstärke des Metronoms ein. Werte außerhalb der Stufen gelten nicht.
    pub fn set_click_volume(&mut self, db: i8) -> bool {
        let known = ClickSettings::VOLUMES.contains(&db);
        if known {
            self.click.volume_db = db;
        }
        known
    }

    /// Stellt den Vorzähler in Takten ein (0, 1 oder 2). Andere Werte gelten nicht.
    pub fn set_click_count_in(&mut self, bars: u8) -> bool {
        let known = ClickSettings::COUNT_INS.contains(&bars);
        if known {
            self.click.count_in = bars;
        }
        known
    }

    /// Schaltet den Akzent des Metronoms um.
    pub fn toggle_click_accent(&mut self) {
        self.click.accent = !self.click.accent;
    }

    /// Schließt das Popup der Transportleiste.
    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    /// Merkt ein eingeschaltetes Raster. `Snap::Off` wird ignoriert.
    pub fn remember_grid(&mut self, snap: Snap) {
        if snap != Snap::Off {
            self.last_grid = snap;
        }
    }

    /// Schaltet das Einrasten um und gibt das neue Snap zurück, siehe [`super::popup::toggle_snap`].
    pub fn toggle_snap(&mut self, current: Snap) -> Snap {
        let (snap, last) = toggle_snap(current, self.last_grid);
        self.last_grid = last;
        snap
    }

    /// Wählt einen Rasterwert, merkt ihn und gibt ihn zurück. Schaltet Einrasten ein.
    pub fn pick_grid(&mut self, snap: Snap) -> Snap {
        self.remember_grid(snap);
        snap
    }

    /// Ob das Projekt noch keinen eigenen Namen hat, also nie gespeichert wurde.
    pub fn is_untitled(&self) -> bool {
        self.project_name == PLACEHOLDER_PROJECT_NAME
    }

    /// Übernimmt die Tempo Karte des Projekts, nur bei Änderung. `true`, wenn sie sich geändert hat.
    pub fn sync_tempo_map(&mut self, project: &TempoMap) -> bool {
        if self.tempo_map == *project {
            return false;
        }
        self.tempo_map = project.clone();
        true
    }

    /// Die Taktart zu Beginn des Songs.
    pub fn time_sig(&self) -> TimeSig {
        self.tempo_map.time_sig_at_bar(1)
    }

    /// Klick auf einen Menünamen: öffnet das Menü oder schließt es, wenn es schon offen ist. Wer
    /// von einem offenen Menü kommt, hat das neue schon beim Überfahren geöffnet, dann bleibt es.
    pub fn toggle_menu(&mut self, menu: Menu) {
        let hovered = std::mem::take(&mut self.menu_hovered);
        self.open_menu = if self.open_menu == Some(menu) && !hovered {
            None
        } else {
            Some(menu)
        };
    }

    /// Maus über einem Menünamen: wechselt nur dann das Menü, wenn schon eines offen ist.
    pub fn hover_menu(&mut self, menu: Menu) {
        if self.open_menu.is_some_and(|open| open != menu) {
            self.open_menu = Some(menu);
            self.menu_hovered = true;
        }
    }

    /// Setzt die Master Lautstärke. Gibt den Befehl für die Engine zurück, wenn sich der Pegel
    /// geändert hat, sonst `None`. Kein Projekt Edit, also nichts für die Undo Historie.
    pub fn set_master_db(&mut self, db: f32) -> Option<Command> {
        let db = if db.is_nan() { 0.0 } else { db.min(MAX_DB) };
        let db = if db <= MIN_DB { f32::NEG_INFINITY } else { db };
        if db == self.master_db {
            return None;
        }
        self.master_db = db;
        Some(Command::SetParam {
            param: MASTER_VOLUME,
            value: db_to_gain(db),
        })
    }

    /// Setzt die Lautstärke aus der Mausposition `x` (Fenster Pixel) mit der zuletzt
    /// gezeichneten Bahn, siehe [`ChromeState::set_master_db`].
    pub fn set_master_db_at(&mut self, x: f32) -> Option<Command> {
        let (left, width) = self.volume_track.get();
        self.set_master_db(snap_db(pos_to_db(x_to_pos(x, left, width))))
    }

    /// Ein Mausrad Schritt, siehe [`ChromeState::set_master_db`].
    pub fn nudge_master_db(&mut self, up: bool) -> Option<Command> {
        self.set_master_db(wheel_db(self.master_db, up))
    }

    /// Schließt das offene Menü.
    pub fn close_menu(&mut self) {
        self.menu_hovered = false;
        self.open_menu = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_project_tempo_map_is_copied_only_on_change_and_undo_restores_it() {
        let mut chrome = ChromeState::new(AudioInfo::mock());
        let mut project = TempoMap::default();
        assert!(!chrome.sync_tempo_map(&project), "gleich: keine Kopie");
        project.set_time_sig(3, TimeSig::new(3, 4).unwrap());
        assert!(chrome.sync_tempo_map(&project));
        assert_eq!(
            chrome.tempo_map.time_sig_at_bar(5),
            TimeSig::new(3, 4).unwrap()
        );
        assert!(!chrome.sync_tempo_map(&project));
        let undone = TempoMap::default();
        assert!(chrome.sync_tempo_map(&undone));
        assert_eq!(chrome.tempo_map, undone);
    }

    use super::*;

    fn state() -> ChromeState {
        ChromeState::new(AudioInfo::mock())
    }

    #[test]
    fn the_click_settings_change_only_to_known_steps() {
        let mut s = ChromeState::new(AudioInfo::mock());
        assert_eq!(s.click, ClickSettings::default());
        assert!(s.set_click_volume(-6));
        assert_eq!(s.click.volume_db, -6);
        assert!(!s.set_click_volume(3));
        assert_eq!(s.click.volume_db, -6);
        s.toggle_click_accent();
        assert!(!s.click.accent);
        assert!(s.set_click_count_in(2) && !s.set_click_count_in(3));
        assert_eq!(s.click.count_in, 2);
    }

    #[test]
    fn starts_untitled_until_the_project_has_a_name() {
        let mut s = state();
        assert_eq!(s.project_name, "Unbenannt");
        assert!(s.is_untitled());
        s.project_name = "Night Drive".to_owned();
        assert!(!s.is_untitled());
    }

    #[test]
    fn auto_bpm_starts_on_and_toggles() {
        let mut s = state();
        assert!(s.auto_bpm);
        s.toggle_auto_bpm();
        assert!(!s.auto_bpm);
        s.toggle_auto_bpm();
        assert!(s.auto_bpm);
    }

    #[test]
    fn settings_set_auto_bpm_and_the_remembered_grid() {
        use crate::prefs::MemoryPreferences;
        use crate::settings::Change;
        let prefs = MemoryPreferences::default();
        let mut settings = Settings::load(&prefs);
        settings.apply(&Change::AutoBpm(false), &prefs);
        settings.apply(&Change::Grid(Snap::Div(8)), &prefs);
        let mut s = state();
        s.apply_settings(&settings);
        assert!(!s.auto_bpm);
        assert_eq!(s.last_grid, Snap::Div(8));
        // Ein ausgeschaltetes Einrasten ändert das gemerkte Raster nicht.
        settings.apply(&Change::SnapOn(false), &prefs);
        s.apply_settings(&settings);
        assert_eq!(s.last_grid, Snap::Div(8));
    }

    #[test]
    fn popups_open_replace_and_close() {
        let mut s = state();
        assert_eq!(s.popup, None);
        s.open_popup(TransportPopup::AutoBpm);
        assert_eq!(s.popup, Some(TransportPopup::AutoBpm));
        s.open_popup(TransportPopup::Grid);
        assert_eq!(s.popup, Some(TransportPopup::Grid));
        s.close_popup();
        assert_eq!(s.popup, None);
    }

    #[test]
    fn the_snap_toggle_remembers_the_picked_grid() {
        let mut s = state();
        assert_eq!(s.last_grid, Snap::Div(16));
        assert_eq!(s.pick_grid(Snap::Triplet(8)), Snap::Triplet(8));
        assert_eq!(s.toggle_snap(Snap::Triplet(8)), Snap::Off);
        assert_eq!(s.toggle_snap(Snap::Off), Snap::Triplet(8));
        // Das Einschalten im Toolstrip auf Aus merkt sich nichts, Off wird ignoriert.
        s.remember_grid(Snap::Off);
        assert_eq!(s.last_grid, Snap::Triplet(8));
        s.remember_grid(Snap::Bar);
        assert_eq!(s.last_grid, Snap::Bar);
    }

    #[test]
    fn starts_with_closed_menus_4_4_and_the_placeholder_project() {
        let s = state();
        assert_eq!(s.open_menu, None);
        assert_eq!(s.time_sig(), TimeSig::COMMON);
        assert!(!s.recording && !s.looping && !s.punch && !s.metronome);
        assert_eq!(s.master_db, 0.0);
        assert!(!s.volume_dragging);
    }

    fn gain_of(cmd: Option<Command>) -> Option<f32> {
        match cmd {
            Some(Command::SetParam { param, value }) if param == crate::link::MASTER_VOLUME => {
                Some(value)
            }
            _ => None,
        }
    }

    #[test]
    fn setting_the_volume_sends_the_linear_gain() {
        let mut s = state();
        let gain = gain_of(s.set_master_db(-6.0)).expect("Befehl");
        assert!((gain - 0.501).abs() < 0.001);
        assert_eq!(s.master_db, -6.0);
        assert_eq!(gain_of(s.set_master_db(f32::NEG_INFINITY)), Some(0.0));
        let loud = gain_of(s.set_master_db(6.0)).expect("Befehl");
        assert!(loud > 1.9 && loud <= 2.0);
    }

    #[test]
    fn an_unchanged_volume_sends_nothing() {
        let mut s = state();
        assert_eq!(s.set_master_db(0.0), None);
        s.set_master_db(-3.0);
        assert_eq!(s.set_master_db(-3.0), None);
        s.set_master_db(f32::NEG_INFINITY);
        assert_eq!(s.set_master_db(f32::NEG_INFINITY), None);
    }

    #[test]
    fn the_volume_is_clamped_to_the_scale() {
        let mut s = state();
        s.set_master_db(40.0);
        assert_eq!(s.master_db, 6.0);
        s.set_master_db(f32::NAN);
        assert_eq!(s.master_db, 0.0);
    }

    #[test]
    fn mouse_position_sets_the_volume_through_the_track() {
        let mut s = state();
        s.volume_track.set((100.0, 140.0));
        // 0 dB sitzt bei 75 Prozent der Bahn und rastet ein.
        s.set_master_db(-10.0);
        let gain = gain_of(s.set_master_db_at(100.0 + 0.75 * 140.0)).expect("Befehl");
        assert!((gain - 1.0).abs() < 1e-6);
        assert_eq!(s.master_db, 0.0);
        // Ganz links ist stumm, weit rechts außerhalb +6 dB.
        assert_eq!(gain_of(s.set_master_db_at(10.0)), Some(0.0));
        assert_eq!(s.master_db, f32::NEG_INFINITY);
        s.set_master_db_at(900.0);
        assert_eq!(s.master_db, 6.0);
    }

    #[test]
    fn the_wheel_moves_in_half_db_steps() {
        let mut s = state();
        assert!(gain_of(s.nudge_master_db(true)).is_some());
        assert_eq!(s.master_db, 0.5);
        s.nudge_master_db(false);
        s.nudge_master_db(false);
        assert_eq!(s.master_db, -0.5);
    }

    #[test]
    fn clicking_a_menu_opens_it_and_clicking_again_closes_it() {
        let mut s = state();
        s.toggle_menu(Menu::Edit);
        assert_eq!(s.open_menu, Some(Menu::Edit));
        s.toggle_menu(Menu::Edit);
        assert_eq!(s.open_menu, None);
    }

    #[test]
    fn clicking_another_menu_switches() {
        let mut s = state();
        s.toggle_menu(Menu::Edit);
        s.toggle_menu(Menu::View);
        assert_eq!(s.open_menu, Some(Menu::View));
    }

    #[test]
    fn hovering_switches_only_while_a_menu_is_open() {
        let mut s = state();
        s.hover_menu(Menu::View);
        assert_eq!(s.open_menu, None);
        s.toggle_menu(Menu::Edit);
        s.hover_menu(Menu::View);
        assert_eq!(s.open_menu, Some(Menu::View));
    }

    #[test]
    fn close_menu_closes_and_is_idempotent() {
        let mut s = state();
        s.toggle_menu(Menu::Tools);
        s.close_menu();
        assert_eq!(s.open_menu, None);
        s.close_menu();
        assert_eq!(s.open_menu, None);
    }

    #[test]
    fn status_message_expires_after_its_time_to_live() {
        assert!(status_visible(Duration::ZERO));
        assert!(status_visible(STATUS_TTL - Duration::from_millis(1)));
        assert!(!status_visible(STATUS_TTL));
        assert!(!status_visible(STATUS_TTL * 2));
    }

    #[test]
    fn level_zones_follow_the_headroom() {
        assert_eq!(level_zone(-60.0), LevelZone::Ok);
        assert_eq!(level_zone(-12.0), LevelZone::Ok);
        assert_eq!(level_zone(-3.0), LevelZone::Warn);
        assert_eq!(level_zone(0.0), LevelZone::Clip);
        assert_eq!(level_zone(3.0), LevelZone::Clip);
        assert_eq!(level_zone(f32::NAN), LevelZone::Ok);
        assert_eq!(level_zone(f32::NEG_INFINITY), LevelZone::Ok);
    }
}
