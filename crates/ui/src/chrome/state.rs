//! Zustand der Titel- und Transportleiste ohne gpui.

use std::time::Duration;

use rustdaw_model::{TempoMap, TimeSig};

use super::audio_info::AudioInfo;
use super::menu::Menu;

/// Wie lange eine Meldung (etwa nach einem Drop) in der Titelleiste stehen bleibt.
pub const STATUS_TTL: Duration = Duration::from_secs(6);

/// Name des Projekts, bis es echte Projekte gibt.
pub const PLACEHOLDER_PROJECT_NAME: &str = "Night Passage";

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
    /// Projektname in der Titelleiste.
    pub project_name: String,
    /// Angaben zum Audio Gerät.
    pub audio: AudioInfo,
    /// Tempo und Taktart des Songs, hier nur für Zeitanzeige und Taktart.
    pub tempo_map: TempoMap,
    /// Aufnahme scharf. Nur Anzeige, das Protokoll kennt noch keine Aufnahme.
    pub recording: bool,
    /// Schleife an. Nur Anzeige, das Protokoll kennt noch keine Schleife.
    pub looping: bool,
    /// Metronom an. Nur Anzeige, das Protokoll kennt noch kein Metronom.
    pub metronome: bool,
}

impl ChromeState {
    /// Zustand mit geschlossenen Menüs, 4/4 und allen Knöpfen aus.
    pub fn new(audio: AudioInfo) -> Self {
        Self {
            open_menu: None,
            project_name: PLACEHOLDER_PROJECT_NAME.to_owned(),
            audio,
            tempo_map: TempoMap::default(),
            recording: false,
            looping: false,
            metronome: false,
        }
    }

    /// Die Taktart zu Beginn des Songs.
    pub fn time_sig(&self) -> TimeSig {
        self.tempo_map.time_sig_at_bar(1)
    }

    /// Klick auf einen Menünamen: öffnet das Menü oder schließt es, wenn es schon offen ist.
    pub fn toggle_menu(&mut self, menu: Menu) {
        self.open_menu = if self.open_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
    }

    /// Maus über einem Menünamen: wechselt nur dann das Menü, wenn schon eines offen ist.
    pub fn hover_menu(&mut self, menu: Menu) {
        if self.open_menu.is_some() {
            self.open_menu = Some(menu);
        }
    }

    /// Schließt das offene Menü.
    pub fn close_menu(&mut self) {
        self.open_menu = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> ChromeState {
        ChromeState::new(AudioInfo::mock())
    }

    #[test]
    fn starts_with_closed_menus_4_4_and_the_placeholder_project() {
        let s = state();
        assert_eq!(s.open_menu, None);
        assert_eq!(s.time_sig(), TimeSig::COMMON);
        assert_eq!(s.project_name, "Night Passage");
        assert!(!s.recording && !s.looping && !s.metronome);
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
