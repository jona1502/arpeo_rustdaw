//! Speicher für Einstellungen der Oberfläche ohne gpui: das Trait [`Preferences`] und sein
//! Arbeitsspeicher Ersatz.
//!
//! Wo die Einstellungen liegen, weiß `ui` nicht (kein Dateizugriff, siehe TECHSTACK): die app setzt
//! das Trait mit einer Datei um, so wie `AudioProbe` beim Audio Import.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use crate::bpm_ask::BpmAnswer;
use crate::song::publish::ClickSettings;
use crate::song::track_view::TrackView;
use crate::theme::ThemeMode;
use crate::timeline::viewport::Snap;
use crate::window_place::WindowPlace;

/// Speicher für Einstellungen der Oberfläche. Die app setzt ihn mit einer Datei um. Der Aufruf
/// läuft im Oberflächen Thread und darf kurz blockieren, nie im Audio Thread.
pub trait Preferences {
    /// Die gemerkte Antwort, `None` heißt: immer fragen.
    fn bpm_answer(&self) -> Option<BpmAnswer>;
    /// Merkt die Antwort oder vergisst sie mit `None`.
    fn set_bpm_answer(&self, answer: Option<BpmAnswer>);
    /// Die Favoriten des Browsers in ihrer Reihenfolge.
    fn favorites(&self) -> Vec<PathBuf>;
    /// Merkt die Favoriten, ersetzt die bisherigen.
    fn set_favorites(&self, favorites: &[PathBuf]);
    /// Die zuletzt benutzten Projektdateien, die neueste zuerst.
    fn recent_projects(&self) -> Vec<PathBuf>;
    /// Merkt die zuletzt benutzten Projektdateien, ersetzt die bisherigen.
    fn set_recent_projects(&self, projects: &[PathBuf]);
    /// Eigene Plugin Ordner in ihrer Reihenfolge, ohne Angabe keine. Sie werden nach den
    /// Standardordnern nach Plugins durchsucht.
    fn plugin_dirs(&self) -> Vec<PathBuf>;
    /// Merkt die eigenen Plugin Ordner, ersetzt die bisherigen.
    fn set_plugin_dirs(&self, dirs: &[PathBuf]);
    /// Das Theme beim Start, ohne Angabe das dunkle.
    fn theme_mode(&self) -> ThemeMode;
    /// Merkt das Theme.
    fn set_theme_mode(&self, mode: ThemeMode);
    /// Auto BPM beim Start, ohne Angabe an.
    fn auto_bpm(&self) -> bool;
    /// Merkt, ob Auto BPM beim Start an ist.
    fn set_auto_bpm(&self, on: bool);
    /// Ob importierte Loops ans Projekt Tempo angepasst werden, ohne Angabe an.
    fn warp_import(&self) -> bool;
    /// Merkt, ob importierte Loops ans Projekt Tempo angepasst werden.
    fn set_warp_import(&self, on: bool);
    /// Das Standard Raster neuer Sitzungen, nie [`Snap::Off`], ohne Angabe [`Snap::DEFAULT`].
    fn default_grid(&self) -> Snap;
    /// Merkt das Standard Raster. [`Snap::Off`] ist kein Raster und wird übergangen.
    fn set_default_grid(&self, grid: Snap);
    /// Ob das Einrasten in neuen Sitzungen an ist, ohne Angabe an.
    fn default_snap_on(&self) -> bool;
    /// Merkt, ob das Einrasten in neuen Sitzungen an ist.
    fn set_default_snap_on(&self, on: bool);
    /// Die Ansicht der Spurliste (Spalten Inserts und Sends, Spalten oder Seitenleiste), ohne
    /// Angabe [`TrackView::default`].
    fn track_view(&self) -> TrackView;
    /// Merkt die Ansicht der Spurliste.
    fn set_track_view(&self, view: TrackView);
    /// Ob der Inspektor im Vollbild Mixer aufgeklappt ist, ohne Angabe ja.
    fn mixer_inspector(&self) -> bool;
    /// Merkt, ob der Inspektor im Vollbild Mixer aufgeklappt ist.
    fn set_mixer_inspector(&self, open: bool);
    /// Ob die Übersichtsleiste unter der Zeitleiste sichtbar ist, ohne Angabe ja.
    fn overview_strip(&self) -> bool;
    /// Merkt, ob die Übersichtsleiste sichtbar ist.
    fn set_overview_strip(&self, on: bool);
    /// Lautstärke und Akzent des Metronoms, ohne Angabe [`ClickSettings::default`].
    fn click_settings(&self) -> ClickSettings;
    /// Merkt Lautstärke und Akzent des Metronoms.
    fn set_click_settings(&self, click: ClickSettings);
    /// Minuten, die der Audio Logger vom Master mitschneidet, 0 ist aus (Vorgabe, ADR 0030).
    fn audio_log_minutes(&self) -> u32;
    /// Merkt die Länge des Audio Loggers, 0 schaltet ihn aus.
    fn set_audio_log_minutes(&self, minutes: u32);
    /// Ob Effektfenster mit einfacher Ansicht alle Regler zeigen, ohne Angabe nein (ADR 0070).
    fn advanced_effects(&self) -> bool;
    /// Merkt die Ansicht der Effektfenster.
    fn set_advanced_effects(&self, on: bool);
    /// Platz des Hauptfensters beim letzten Mal, `None` vor dem ersten.
    fn window_place(&self) -> Option<WindowPlace>;
    /// Merkt den Platz des Hauptfensters.
    fn set_window_place(&self, place: WindowPlace);
}

/// Speicher nur im Arbeitsspeicher: Vorgabe ohne app, Mock Engine und Tests.
#[derive(Debug)]
pub struct MemoryPreferences {
    bpm: Cell<Option<BpmAnswer>>,
    favorites: RefCell<Vec<PathBuf>>,
    recent: RefCell<Vec<PathBuf>>,
    plugin_dirs: RefCell<Vec<PathBuf>>,
    theme: Cell<ThemeMode>,
    auto_bpm: Cell<bool>,
    warp_import: Cell<bool>,
    grid: Cell<Snap>,
    snap_on: Cell<bool>,
    track_view: Cell<TrackView>,
    inspector: Cell<bool>,
    overview: Cell<bool>,
    click: Cell<ClickSettings>,
    audio_log: Cell<u32>,
    advanced_effects: Cell<bool>,
    window: Cell<Option<WindowPlace>>,
}

impl Default for MemoryPreferences {
    fn default() -> Self {
        Self {
            bpm: Cell::new(None),
            favorites: RefCell::new(Vec::new()),
            recent: RefCell::new(Vec::new()),
            plugin_dirs: RefCell::new(Vec::new()),
            theme: Cell::new(ThemeMode::default()),
            auto_bpm: Cell::new(true),
            warp_import: Cell::new(true),
            grid: Cell::new(Snap::DEFAULT),
            snap_on: Cell::new(true),
            track_view: Cell::new(TrackView::default()),
            inspector: Cell::new(true),
            click: Cell::new(ClickSettings::default()),
            overview: Cell::new(true),
            audio_log: Cell::new(0),
            advanced_effects: Cell::new(false),
            window: Cell::new(None),
        }
    }
}

impl Preferences for MemoryPreferences {
    fn window_place(&self) -> Option<WindowPlace> {
        self.window.get()
    }

    fn set_window_place(&self, place: WindowPlace) {
        self.window.set(Some(place));
    }

    fn bpm_answer(&self) -> Option<BpmAnswer> {
        self.bpm.get()
    }

    fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
        self.bpm.set(answer);
    }

    fn favorites(&self) -> Vec<PathBuf> {
        self.favorites.borrow().clone()
    }

    fn set_favorites(&self, favorites: &[PathBuf]) {
        *self.favorites.borrow_mut() = favorites.to_vec();
    }

    fn recent_projects(&self) -> Vec<PathBuf> {
        self.recent.borrow().clone()
    }

    fn set_recent_projects(&self, projects: &[PathBuf]) {
        *self.recent.borrow_mut() = projects.to_vec();
    }

    fn plugin_dirs(&self) -> Vec<PathBuf> {
        self.plugin_dirs.borrow().clone()
    }

    fn set_plugin_dirs(&self, dirs: &[PathBuf]) {
        *self.plugin_dirs.borrow_mut() = dirs.to_vec();
    }

    fn theme_mode(&self) -> ThemeMode {
        self.theme.get()
    }

    fn set_theme_mode(&self, mode: ThemeMode) {
        self.theme.set(mode);
    }

    fn auto_bpm(&self) -> bool {
        self.auto_bpm.get()
    }

    fn set_auto_bpm(&self, on: bool) {
        self.auto_bpm.set(on);
    }

    fn warp_import(&self) -> bool {
        self.warp_import.get()
    }

    fn set_warp_import(&self, on: bool) {
        self.warp_import.set(on);
    }

    fn default_grid(&self) -> Snap {
        self.grid.get()
    }

    fn set_default_grid(&self, grid: Snap) {
        if grid != Snap::Off {
            self.grid.set(grid);
        }
    }

    fn default_snap_on(&self) -> bool {
        self.snap_on.get()
    }

    fn set_default_snap_on(&self, on: bool) {
        self.snap_on.set(on);
    }

    fn track_view(&self) -> TrackView {
        self.track_view.get()
    }

    fn set_track_view(&self, view: TrackView) {
        self.track_view.set(view);
    }

    fn mixer_inspector(&self) -> bool {
        self.inspector.get()
    }

    fn set_mixer_inspector(&self, open: bool) {
        self.inspector.set(open);
    }

    fn click_settings(&self) -> ClickSettings {
        self.click.get()
    }

    fn set_click_settings(&self, click: ClickSettings) {
        self.click.set(click);
    }

    fn overview_strip(&self) -> bool {
        self.overview.get()
    }

    fn set_overview_strip(&self, on: bool) {
        self.overview.set(on);
    }

    fn advanced_effects(&self) -> bool {
        self.advanced_effects.get()
    }

    fn set_advanced_effects(&self, on: bool) {
        self.advanced_effects.set(on);
    }

    fn audio_log_minutes(&self) -> u32 {
        self.audio_log.get()
    }

    fn set_audio_log_minutes(&self, minutes: u32) {
        self.audio_log.set(minutes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_preferences_start_with_the_defaults() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.theme_mode(), ThemeMode::Dark);
        assert!(prefs.auto_bpm());
        assert_eq!(prefs.default_grid(), Snap::DEFAULT);
        assert!(prefs.default_snap_on());
    }

    #[test]
    fn memory_preferences_keep_every_setting_apart() {
        let prefs = MemoryPreferences::default();
        prefs.set_theme_mode(ThemeMode::Light);
        prefs.set_auto_bpm(false);
        prefs.set_default_grid(Snap::Triplet(8));
        prefs.set_default_snap_on(false);
        prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        assert_eq!(prefs.theme_mode(), ThemeMode::Light);
        assert!(!prefs.auto_bpm());
        assert_eq!(prefs.default_grid(), Snap::Triplet(8));
        assert!(!prefs.default_snap_on());
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Detect));
    }

    #[test]
    fn memory_preferences_keep_the_track_view() {
        use crate::song::track_view::TrackViewMode;
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.track_view(), TrackView::default());
        let view = TrackView {
            inserts: false,
            sends: true,
            mode: TrackViewMode::Sidebar,
        };
        prefs.set_track_view(view);
        prefs.set_auto_bpm(false);
        assert_eq!(prefs.track_view(), view);
    }

    #[test]
    fn memory_preferences_keep_the_click_settings() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.click_settings(), ClickSettings::default());
        let quiet = ClickSettings {
            volume_db: -6,
            accent: false,
            count_in: 0,
        };
        prefs.set_click_settings(quiet);
        assert_eq!(prefs.click_settings(), quiet);
    }

    #[test]
    fn memory_preferences_keep_the_mixer_inspector() {
        let prefs = MemoryPreferences::default();
        assert!(prefs.mixer_inspector());
        prefs.set_mixer_inspector(false);
        prefs.set_auto_bpm(false);
        assert!(!prefs.mixer_inspector());
        prefs.set_mixer_inspector(true);
        assert!(prefs.mixer_inspector());
    }

    #[test]
    fn memory_preferences_ignore_snap_off_as_default_grid() {
        let prefs = MemoryPreferences::default();
        prefs.set_default_grid(Snap::Bar);
        prefs.set_default_grid(Snap::Off);
        assert_eq!(prefs.default_grid(), Snap::Bar);
    }

    #[test]
    fn memory_preferences_store_and_forget() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.bpm_answer(), None);
        prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        prefs.set_bpm_answer(None);
        assert_eq!(prefs.bpm_answer(), None);
    }

    #[test]
    fn memory_preferences_keep_plugin_dirs_apart_from_favorites() {
        let prefs = MemoryPreferences::default();
        assert!(prefs.plugin_dirs().is_empty());
        prefs.set_plugin_dirs(&[PathBuf::from("/p"), PathBuf::from("/q")]);
        prefs.set_favorites(&[PathBuf::from("/f")]);
        assert_eq!(
            prefs.plugin_dirs(),
            [PathBuf::from("/p"), PathBuf::from("/q")]
        );
        assert_eq!(prefs.favorites(), [PathBuf::from("/f")]);
        prefs.set_plugin_dirs(&[]);
        assert!(prefs.plugin_dirs().is_empty());
    }

    #[test]
    fn memory_preferences_keep_favorites_apart_from_the_answer() {
        let prefs = MemoryPreferences::default();
        assert!(prefs.favorites().is_empty());
        prefs.set_favorites(&[PathBuf::from("/a"), PathBuf::from("/b")]);
        prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        assert_eq!(
            prefs.favorites(),
            [PathBuf::from("/a"), PathBuf::from("/b")]
        );
        prefs.set_favorites(&[]);
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        assert!(prefs.favorites().is_empty());
    }
}
