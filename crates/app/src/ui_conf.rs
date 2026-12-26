//! Gemerkte Einstellungen der Oberfläche in `$XDG_CONFIG_HOME/arpeo/ui.conf`.
//!
//! Eine einfache Schlüssel=Wert Datei nur mit `std`, wie `audio.conf` (siehe [`crate::audio_conf`]):
//! `bpm_answer` (`detect`, `skip` oder leer für "immer fragen"), `favorite=<Pfad>` (eine Zeile
//! je Favorit des Browsers in ihrer Reihenfolge), `recent=<Pfad>` (eine Zeile je zuletzt
//! benutztem Projekt, das neueste zuerst), `plugin_dir=<Pfad>` (eine Zeile je eigenem
//! Plugin Ordner, nach den Standardordnern durchsucht) und die Einstellungen `theme` (`dark`, `light`),
//! `auto_bpm`, `warp_import` (Loops beim Import ans Projekt Tempo anpassen) und `snap_on` (`on`, `off`) und `default_grid` (`bar`, `beat`, `1/16`, `1/8t`), dazu
//! die Ansicht der Spurliste mit `track_inserts` und `track_sends` (`on`, `off`) und `track_view`
//! (`columns`, `sidebar`), sowie `mixer_inspector` (`on`, `off`) für den Inspektor im Vollbild Mixer und `audio_log`
//! (Minuten des Audio Loggers, `0` oder leer ist aus) und `advanced_effects` (`on`, `off`) für alle Regler in Effektfenstern,
//! und `window` für das Hauptfenster (`normal`, `maximized` oder `fullscreen`, dann Breite, Höhe, x und y).
//! Fehlt ein Schlüssel oder ist er leer, gilt der Standard. Zeilen unbekannter Schlüssel bleiben
//! beim Schreiben erhalten. Pfade mit Zeilenumbruch, relative und solche mit
//! Leerraum am Rand lassen sich in einer Zeile nicht sicher ablegen und werden nicht geschrieben.
//! Eine kaputte Datei ergibt die Voreinstellung und eine Warnung, nie einen Fehler.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Die Stufen von `click_db=` (wie `ClickSettings::VOLUMES` in `rustdaw_ui`, das hier ohne Feature
/// `gui` fehlt).
const CLICK_DB_STEPS: [i8; 4] = [-12, -6, 0, 6];
/// Die Stufen von `click_count_in=` (wie `ClickSettings::COUNT_INS`).
const CLICK_COUNT_INS: [u8; 3] = [0, 1, 2];

/// Die gemerkte Antwort in der Datei. Die Oberfläche kennt dafür `BpmAnswer`, das Modul ist ohne
/// Feature `gui` baubar und testbar, deshalb steht hier ein eigener Typ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `detect`: immer erkennen.
    Detect,
    /// `skip`: nie erkennen.
    Skip,
}

/// Theme in der Datei (`theme=dark` oder `theme=light`). Die Oberfläche kennt `ThemeMode`, hier steht
/// aus demselben Grund wie bei [`Answer`] ein eigener Typ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSetting {
    /// `dark`: dunkles Theme.
    Dark,
    /// `light`: helles Theme.
    Light,
}

/// Standard Raster in der Datei (`default_grid=`): `bar`, `beat`, `1/N` oder `1/NT` für Triolen.
/// Gültig sind die Teiler, die die Oberfläche anbietet (siehe [`GridSetting::parse`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridSetting {
    /// `bar`: auf Taktgrenzen.
    Bar,
    /// `beat`: auf Schläge.
    Beat,
    /// `1/N`: Teiler einer Ganzen Note.
    Div(u32),
    /// `1/NT`: Triole zu `1/N`.
    Triplet(u32),
}

impl GridSetting {
    /// Teiler für `1/N`.
    const DIVS: [u32; 5] = [2, 4, 8, 16, 32];
    /// Teiler für `1/NT`.
    const TRIPLETS: [u32; 4] = [4, 8, 16, 32];

    /// Liest `bar`, `beat`, `1/16` oder `1/8t`. Alles andere ist `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "bar" => return Some(Self::Bar),
            "beat" => return Some(Self::Beat),
            _ => {}
        }
        let rest = text.strip_prefix("1/")?;
        let (digits, triplet) = match rest.strip_suffix(['t', 'T']) {
            Some(digits) => (digits, true),
            None => (rest, false),
        };
        // `parse` ließe auch ein führendes `+` zu, das gehört nicht in die Datei.
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u32 = digits.parse().ok()?;
        if triplet {
            Self::TRIPLETS.contains(&n).then_some(Self::Triplet(n))
        } else {
            Self::DIVS.contains(&n).then_some(Self::Div(n))
        }
    }

    /// Der Text in der Datei, [`GridSetting::parse`] liest ihn zurück.
    pub fn render(self) -> String {
        match self {
            Self::Bar => "bar".to_owned(),
            Self::Beat => "beat".to_owned(),
            Self::Div(n) => format!("1/{n}"),
            Self::Triplet(n) => format!("1/{n}t"),
        }
    }
}

/// Art der Spurliste in der Datei (`track_view=columns` oder `track_view=sidebar`). Die
/// Oberfläche kennt `TrackViewMode`, hier steht aus demselben Grund wie bei [`Answer`] ein eigener
/// Typ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackModeSetting {
    /// `columns`: Inserts und Sends als Spalten der Spurliste.
    Columns,
    /// `sidebar`: Inserts und Sends in der Seitenleiste.
    Sidebar,
}

/// Zustand des Hauptfensters in der Datei. Die Oberfläche kennt `WindowShape`, hier steht aus
/// demselben Grund wie bei [`Answer`] ein eigener Typ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowShapeSetting {
    /// `normal`: frei auf dem Bildschirm.
    Normal,
    /// `maximized`: maximiert.
    Maximized,
    /// `fullscreen`: Vollbild.
    Fullscreen,
}

/// Platz des Hauptfensters in der Datei, etwa `window=normal 1600 900 40 20`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSetting {
    /// Zustand.
    pub shape: WindowShapeSetting,
    /// Breite und Höhe des freien Fensters.
    pub size: (i32, i32),
    /// Linke und obere Kante des freien Fensters.
    pub origin: (i32, i32),
}

impl WindowSetting {
    /// Liest Zustand und vier ganze Zahlen, alles andere ist `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let shape = match words.next()? {
            "normal" => WindowShapeSetting::Normal,
            "maximized" => WindowShapeSetting::Maximized,
            "fullscreen" => WindowShapeSetting::Fullscreen,
            _ => return None,
        };
        // Größer wird kein Bildschirm, und so lassen sich die Zahlen gefahrlos addieren.
        let mut number = || -> Option<i32> {
            let n = words.next()?.parse().ok()?;
            (-100_000..=100_000).contains(&n).then_some(n)
        };
        let size = (number()?, number()?);
        let origin = (number()?, number()?);
        (size.0 > 0 && size.1 > 0 && words.next().is_none()).then_some(Self {
            shape,
            size,
            origin,
        })
    }

    /// Der Text in der Datei, [`WindowSetting::parse`] liest ihn zurück.
    pub fn render(self) -> String {
        let shape = match self.shape {
            WindowShapeSetting::Normal => "normal",
            WindowShapeSetting::Maximized => "maximized",
            WindowShapeSetting::Fullscreen => "fullscreen",
        };
        let ((w, h), (x, y)) = (self.size, self.origin);
        format!("{shape} {w} {h} {x} {y}")
    }
}

/// Die gemerkten Einstellungen. Leer heißt Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiConf {
    /// Antwort auf "BPM automatisch erkennen?", `None` heißt immer fragen.
    pub bpm_answer: Option<Answer>,
    /// Favoriten des Browsers (`favorite=<Pfad>`, eine Zeile je Eintrag), in ihrer Reihenfolge.
    pub favorites: Vec<PathBuf>,
    /// Zuletzt geöffnete Projekte (`recent=<Pfad>`, eine Zeile je Eintrag), neuestes zuerst.
    pub recent: Vec<PathBuf>,
    /// Eigene Plugin Ordner (`plugin_dir=<Pfad>`, eine Zeile je Eintrag), in ihrer Reihenfolge.
    pub plugin_dirs: Vec<PathBuf>,
    /// Theme beim Start (`theme=`), `None` heißt dunkel.
    pub theme: Option<ThemeSetting>,
    /// Auto BPM beim Start (`auto_bpm=on` oder `off`), `None` heißt an.
    pub auto_bpm: Option<bool>,
    /// Loops beim Import ans Projekt Tempo anpassen (`warp_import=on` oder `off`), `None` heißt an.
    pub warp_import: Option<bool>,
    /// Standard Raster (`default_grid=`), `None` heißt 1/16.
    pub grid: Option<GridSetting>,
    /// Einrasten beim Start (`snap_on=on` oder `off`), `None` heißt an.
    pub snap_on: Option<bool>,
    /// Spalte INSERTS der Spurliste (`track_inserts=on` oder `off`), `None` heißt an.
    pub track_inserts: Option<bool>,
    /// Spalte SENDS der Spurliste (`track_sends=on` oder `off`), `None` heißt an.
    pub track_sends: Option<bool>,
    /// Art der Spurliste (`track_view=`), `None` heißt Spalten.
    pub track_mode: Option<TrackModeSetting>,
    /// Inspektor im Vollbild Mixer aufgeklappt (`mixer_inspector=on` oder `off`), `None` heißt an.
    pub mixer_inspector: Option<bool>,
    /// Lautstärke des Metronoms in dB (`click_db=`, eine Stufe von `ClickSettings::VOLUMES`), `None` heißt 0.
    pub click_db: Option<i8>,
    /// Akzent des Metronoms (`click_accent=on` oder `off`), `None` heißt an.
    pub click_accent: Option<bool>,
    /// Vorzähler in Takten (`click_count_in=`, 0, 1 oder 2), `None` heißt 0.
    pub click_count_in: Option<u8>,
    /// Übersichtsleiste unter der Zeitleiste (`overview_strip=on` oder `off`), `None` heißt an.
    pub overview_strip: Option<bool>,
    /// Minuten des Audio Loggers (`audio_log=5`), `None` und 0 heißen aus.
    pub audio_log: Option<u32>,
    /// Effektfenster zeigen alle Regler (`advanced_effects=on` oder `off`), `None` heißt nein.
    pub advanced_effects: Option<bool>,
    /// Platz des Hauptfensters (`window=`), `None` heißt maximiert.
    pub window: Option<WindowSetting>,
    /// Zeilen mit Schlüsseln, die diese Version nicht kennt. Sie bleiben beim Schreiben erhalten,
    /// damit eine ältere Version Einstellungen einer neueren nicht löscht.
    pub extra: Vec<String>,
}

/// Eine gelesene Konfiguration samt Warnungen über unbrauchbare Zeilen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Was sich lesen ließ.
    pub conf: UiConf,
    /// Eine Warnung je unbrauchbare Zeile oder für die ganze Datei.
    pub warnings: Vec<String>,
}

/// Liest den Inhalt einer Datei. Kommentare (`#`) werden übergangen, Zeilen mit unbekanntem
/// Schlüssel landen in [`UiConf::extra`], unbrauchbare Zeilen ergeben eine Warnung. Der letzte von
/// mehreren gleichen Schlüsseln gilt.
pub fn parse(text: &str) -> Loaded {
    let mut loaded = Loaded::default();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            loaded.warnings.push(format!(
                "ui.conf Zeile {}: kein Schlüssel=Wert, übergangen",
                number + 1
            ));
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let line_no = number + 1;
        match key {
            "bpm_answer" => match value {
                "" => loaded.conf.bpm_answer = None,
                "detect" => loaded.conf.bpm_answer = Some(Answer::Detect),
                "skip" => loaded.conf.bpm_answer = Some(Answer::Skip),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"bpm_answer\" ist detect, skip oder leer, übergangen"
                )),
            },
            "favorite" => {
                let mut list = std::mem::take(&mut loaded.conf.favorites);
                parse_path_line(&mut loaded.warnings, &mut list, "favorite", number, value);
                loaded.conf.favorites = list;
            }
            "recent" => {
                let mut list = std::mem::take(&mut loaded.conf.recent);
                parse_path_line(&mut loaded.warnings, &mut list, "recent", number, value);
                loaded.conf.recent = list;
            }
            "plugin_dir" => {
                let mut list = std::mem::take(&mut loaded.conf.plugin_dirs);
                parse_path_line(&mut loaded.warnings, &mut list, "plugin_dir", number, value);
                loaded.conf.plugin_dirs = list;
            }
            "theme" => match value {
                "" => loaded.conf.theme = None,
                "dark" => loaded.conf.theme = Some(ThemeSetting::Dark),
                "light" => loaded.conf.theme = Some(ThemeSetting::Light),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"theme\" ist dark, light oder leer, übergangen"
                )),
            },
            "auto_bpm" => parse_switch(&mut loaded, line_no, key, value, |c| &mut c.auto_bpm),
            "warp_import" => parse_switch(&mut loaded, line_no, key, value, |c| &mut c.warp_import),
            "snap_on" => parse_switch(&mut loaded, line_no, key, value, |c| &mut c.snap_on),
            "track_inserts" => {
                parse_switch(&mut loaded, line_no, key, value, |c| &mut c.track_inserts);
            }
            "track_sends" => {
                parse_switch(&mut loaded, line_no, key, value, |c| &mut c.track_sends);
            }
            "mixer_inspector" => {
                parse_switch(&mut loaded, line_no, key, value, |c| {
                    &mut c.mixer_inspector
                });
            }
            "advanced_effects" => {
                parse_switch(&mut loaded, line_no, key, value, |c| {
                    &mut c.advanced_effects
                });
            }
            "overview_strip" => {
                parse_switch(&mut loaded, line_no, key, value, |c| &mut c.overview_strip);
            }
            "click_accent" => {
                parse_switch(&mut loaded, line_no, key, value, |c| &mut c.click_accent);
            }
            "click_count_in" => match (value, value.parse::<u8>()) {
                ("", _) => loaded.conf.click_count_in = None,
                (_, Ok(bars)) if CLICK_COUNT_INS.contains(&bars) => {
                    loaded.conf.click_count_in = Some(bars);
                }
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"click_count_in\" ist 0, 1, 2 oder leer, übergangen"
                )),
            },
            "click_db" => match (value, value.parse::<i8>()) {
                ("", _) => loaded.conf.click_db = None,
                (_, Ok(db)) if CLICK_DB_STEPS.contains(&db) => {
                    loaded.conf.click_db = Some(db);
                }
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"click_db\" ist -12, -6, 0, 6 oder leer, übergangen"
                )),
            },
            "audio_log" => match (value, value.parse::<u32>()) {
                ("", _) => loaded.conf.audio_log = None,
                (_, Ok(minutes)) => loaded.conf.audio_log = Some(minutes),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"audio_log\" ist eine Zahl oder leer, übergangen"
                )),
            },
            "track_view" => match value {
                "" => loaded.conf.track_mode = None,
                "columns" => loaded.conf.track_mode = Some(TrackModeSetting::Columns),
                "sidebar" => loaded.conf.track_mode = Some(TrackModeSetting::Sidebar),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"track_view\" ist columns, sidebar oder leer, übergangen"
                )),
            },
            "window" => match (value, WindowSetting::parse(value)) {
                ("", _) => loaded.conf.window = None,
                (_, Some(window)) => loaded.conf.window = Some(window),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"window\" ist Zustand, Breite, Höhe, x und y oder leer, übergangen"
                )),
            },
            "default_grid" => match (value, GridSetting::parse(value)) {
                ("", _) => loaded.conf.grid = None,
                (_, Some(grid)) => loaded.conf.grid = Some(grid),
                _ => loaded.warnings.push(format!(
                    "ui.conf Zeile {line_no}: \"default_grid\" ist bar, beat, 1/N, 1/NT oder leer, übergangen"
                )),
            },
            // Schlüssel späterer Versionen sind kein Fehler und bleiben beim Schreiben erhalten.
            _ => loaded.conf.extra.push(line.to_owned()),
        }
    }
    loaded
}

/// Liest einen Schalter `on`, `off` oder leer in das Feld, das `field` aus der Konfiguration wählt.
fn parse_switch(
    loaded: &mut Loaded,
    line_no: usize,
    key: &str,
    value: &str,
    field: impl FnOnce(&mut UiConf) -> &mut Option<bool>,
) {
    match value {
        "" => *field(&mut loaded.conf) = None,
        "on" => *field(&mut loaded.conf) = Some(true),
        "off" => *field(&mut loaded.conf) = Some(false),
        _ => loaded.warnings.push(format!(
            "ui.conf Zeile {line_no}: \"{key}\" ist on, off oder leer, übergangen"
        )),
    }
}

/// Nimmt einen Pfad einer Zeile `key=<Pfad>` auf: leer wird übergangen, ein relativer Pfad
/// ergibt eine Warnung, Doppelte fallen weg.
fn parse_path_line(
    warnings: &mut Vec<String>,
    list: &mut Vec<PathBuf>,
    key: &str,
    number: usize,
    value: &str,
) {
    if value.is_empty() {
        return;
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        warnings.push(format!(
            "ui.conf Zeile {}: \"{key}\" braucht einen absoluten Pfad, übergangen",
            number + 1
        ));
    } else if !list.contains(&path) {
        list.push(path);
    }
}

/// Ob sich der Pfad als eine Zeile `favorite=<Pfad>` ablegen und unverändert wieder lesen lässt.
fn storable(path: &Path) -> Option<&str> {
    let text = path.to_str()?;
    (path.is_absolute() && !text.contains(['\n', '\r']) && text.trim() == text).then_some(text)
}

/// Der Inhalt der Datei für `conf`.
pub fn render(conf: &UiConf) -> String {
    let value = match conf.bpm_answer {
        None => "",
        Some(Answer::Detect) => "detect",
        Some(Answer::Skip) => "skip",
    };
    let mut text = format!("# Arpeo Oberfläche, leer heißt Standard\nbpm_answer={value}\n");
    for text_path in conf.favorites.iter().filter_map(|p| storable(p)) {
        text.push_str("favorite=");
        text.push_str(text_path);
        text.push('\n');
    }
    for text_path in conf.recent.iter().filter_map(|p| storable(p)) {
        text.push_str("recent=");
        text.push_str(text_path);
        text.push('\n');
    }
    for text_path in conf.plugin_dirs.iter().filter_map(|p| storable(p)) {
        text.push_str("plugin_dir=");
        text.push_str(text_path);
        text.push('\n');
    }
    let switch = |on: bool| if on { "on" } else { "off" };
    if let Some(theme) = conf.theme {
        let name = match theme {
            ThemeSetting::Dark => "dark",
            ThemeSetting::Light => "light",
        };
        text.push_str(&format!("theme={name}\n"));
    }
    if let Some(on) = conf.auto_bpm {
        text.push_str(&format!("auto_bpm={}\n", switch(on)));
    }
    if let Some(on) = conf.warp_import {
        text.push_str(&format!("warp_import={}\n", switch(on)));
    }
    if let Some(grid) = conf.grid {
        text.push_str(&format!("default_grid={}\n", grid.render()));
    }
    if let Some(on) = conf.snap_on {
        text.push_str(&format!("snap_on={}\n", switch(on)));
    }
    if let Some(on) = conf.track_inserts {
        text.push_str(&format!("track_inserts={}\n", switch(on)));
    }
    if let Some(on) = conf.track_sends {
        text.push_str(&format!("track_sends={}\n", switch(on)));
    }
    if let Some(mode) = conf.track_mode {
        let name = match mode {
            TrackModeSetting::Columns => "columns",
            TrackModeSetting::Sidebar => "sidebar",
        };
        text.push_str(&format!("track_view={name}\n"));
    }
    if let Some(on) = conf.mixer_inspector {
        text.push_str(&format!("mixer_inspector={}\n", switch(on)));
    }
    if let Some(on) = conf.advanced_effects {
        text.push_str(&format!("advanced_effects={}\n", switch(on)));
    }
    if let Some(db) = conf.click_db {
        text.push_str(&format!("click_db={db}\n"));
    }
    if let Some(on) = conf.click_accent {
        text.push_str(&format!("click_accent={}\n", switch(on)));
    }
    if let Some(bars) = conf.click_count_in {
        text.push_str(&format!("click_count_in={bars}\n"));
    }
    if let Some(on) = conf.overview_strip {
        text.push_str(&format!("overview_strip={}\n", switch(on)));
    }
    if let Some(minutes) = conf.audio_log {
        text.push_str(&format!("audio_log={minutes}\n"));
    }
    if let Some(window) = conf.window {
        text.push_str(&format!("window={}\n", window.render()));
    }
    for line in &conf.extra {
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// Pfad der Datei: `$XDG_CONFIG_HOME/arpeo/ui.conf`, sonst `~/.config/arpeo/ui.conf`.
/// Ein relativer oder leerer `xdg` Wert gilt nicht. `None`, wenn beides fehlt.
pub fn conf_path(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("arpeo").join("ui.conf"))
}

/// [`conf_path`] aus der Umgebung des Prozesses.
pub fn default_path() -> Option<PathBuf> {
    conf_path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Liest die Datei. Fehlt sie, ist das die Voreinstellung ohne Warnung.
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Loaded::default(),
        Err(err) => Loaded {
            conf: UiConf::default(),
            warnings: vec![format!("ui.conf ({}) nicht lesbar: {err}", path.display())],
        },
    }
}

/// Schreibt die Datei atomar mit Rechten 0600 und legt den Ordner mit 0700 an, siehe
/// [`rustdaw_plugins::private_fs::write_atomic`].
pub fn save(path: &Path, conf: &UiConf) -> std::io::Result<()> {
    rustdaw_plugins::private_fs::write_atomic(path, render(conf).as_bytes())
}

/// [`Preferences`] über einer Datei, nur mit Feature `gui`.
#[cfg(feature = "gui")]
mod file_prefs {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use rustdaw_ui::bpm_ask::BpmAnswer;
    use rustdaw_ui::prefs::Preferences;
    use rustdaw_ui::song::publish::ClickSettings;
    use rustdaw_ui::song::track_view::{TrackView, TrackViewMode};
    use rustdaw_ui::theme::ThemeMode;
    use rustdaw_ui::timeline::viewport::Snap;
    use rustdaw_ui::window_place::{WindowPlace, WindowShape};

    use super::{
        Answer, GridSetting, ThemeSetting, TrackModeSetting, UiConf, WindowSetting,
        WindowShapeSetting, load, save,
    };

    /// Das Raster der Oberfläche als Wert der Datei, `None` für [`Snap::Off`].
    fn grid_to_conf(snap: Snap) -> Option<GridSetting> {
        match snap {
            Snap::Off => None,
            Snap::Bar => Some(GridSetting::Bar),
            Snap::Beat => Some(GridSetting::Beat),
            Snap::Div(n) => Some(GridSetting::Div(n)),
            Snap::Triplet(n) => Some(GridSetting::Triplet(n)),
        }
    }

    fn grid_from_conf(grid: GridSetting) -> Snap {
        match grid {
            GridSetting::Bar => Snap::Bar,
            GridSetting::Beat => Snap::Beat,
            GridSetting::Div(n) => Snap::Div(n),
            GridSetting::Triplet(n) => Snap::Triplet(n),
        }
    }

    /// [`Preferences`] über einer Datei. Ohne Pfad (kein `HOME`) bleibt alles im Arbeitsspeicher.
    pub struct FilePreferences {
        path: Option<PathBuf>,
        conf: RefCell<UiConf>,
    }

    impl FilePreferences {
        /// Liest `path` (falls vorhanden) und meldet Warnungen auf stderr.
        pub fn open(path: Option<PathBuf>) -> Self {
            let loaded = path.as_deref().map(load).unwrap_or_default();
            for warning in &loaded.warnings {
                eprintln!("arpeo: {warning}");
            }
            Self {
                path,
                conf: RefCell::new(loaded.conf),
            }
        }
    }

    impl FilePreferences {
        /// Ändert eine Kopie der ganzen Konfiguration und schreibt sie, so verliert ein Schreiber
        /// nie die Werte des anderen. Ein Schreibfehler ist kein Grund, die Arbeit zu stören: der
        /// Wert gilt bis zum Ende der Sitzung, die Meldung steht auf stderr.
        fn update(&self, change: impl FnOnce(&mut UiConf)) {
            let mut conf = self.conf.borrow().clone();
            change(&mut conf);
            if let Some(path) = &self.path
                && let Err(err) = save(path, &conf)
            {
                eprintln!(
                    "arpeo: ui.conf ({}) nicht schreibbar: {err}",
                    path.display()
                );
            }
            *self.conf.borrow_mut() = conf;
        }
    }

    impl Preferences for FilePreferences {
        fn bpm_answer(&self) -> Option<BpmAnswer> {
            self.conf.borrow().bpm_answer.map(|a| match a {
                Answer::Detect => BpmAnswer::Detect,
                Answer::Skip => BpmAnswer::Skip,
            })
        }

        fn favorites(&self) -> Vec<PathBuf> {
            self.conf.borrow().favorites.clone()
        }

        fn set_favorites(&self, favorites: &[PathBuf]) {
            self.update(|conf| conf.favorites = favorites.to_vec());
        }

        fn recent_projects(&self) -> Vec<PathBuf> {
            self.conf.borrow().recent.clone()
        }

        fn set_recent_projects(&self, projects: &[PathBuf]) {
            self.update(|conf| conf.recent = projects.to_vec());
        }

        fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
            self.update(|conf| {
                conf.bpm_answer = answer.map(|a| match a {
                    BpmAnswer::Detect => Answer::Detect,
                    BpmAnswer::Skip => Answer::Skip,
                });
            });
        }

        fn plugin_dirs(&self) -> Vec<PathBuf> {
            self.conf.borrow().plugin_dirs.clone()
        }

        fn set_plugin_dirs(&self, dirs: &[PathBuf]) {
            self.update(|conf| conf.plugin_dirs = dirs.to_vec());
        }

        fn theme_mode(&self) -> ThemeMode {
            match self.conf.borrow().theme {
                Some(ThemeSetting::Light) => ThemeMode::Light,
                Some(ThemeSetting::Dark) | None => ThemeMode::Dark,
            }
        }

        fn set_theme_mode(&self, mode: ThemeMode) {
            self.update(|conf| {
                conf.theme = Some(match mode {
                    ThemeMode::Dark => ThemeSetting::Dark,
                    ThemeMode::Light => ThemeSetting::Light,
                });
            });
        }

        fn auto_bpm(&self) -> bool {
            self.conf.borrow().auto_bpm.unwrap_or(true)
        }

        fn set_auto_bpm(&self, on: bool) {
            self.update(|conf| conf.auto_bpm = Some(on));
        }

        fn warp_import(&self) -> bool {
            self.conf.borrow().warp_import.unwrap_or(true)
        }

        fn set_warp_import(&self, on: bool) {
            self.update(|conf| conf.warp_import = Some(on));
        }

        fn default_grid(&self) -> Snap {
            let grid = self.conf.borrow().grid;
            grid.map_or(Snap::DEFAULT, grid_from_conf)
        }

        fn set_default_grid(&self, grid: Snap) {
            if let Some(grid) = grid_to_conf(grid) {
                self.update(|conf| conf.grid = Some(grid));
            }
        }

        fn default_snap_on(&self) -> bool {
            self.conf.borrow().snap_on.unwrap_or(true)
        }

        fn set_default_snap_on(&self, on: bool) {
            self.update(|conf| conf.snap_on = Some(on));
        }

        fn track_view(&self) -> TrackView {
            let conf = self.conf.borrow();
            let default = TrackView::default();
            TrackView {
                inserts: conf.track_inserts.unwrap_or(default.inserts),
                sends: conf.track_sends.unwrap_or(default.sends),
                mode: match conf.track_mode {
                    Some(TrackModeSetting::Sidebar) => TrackViewMode::Sidebar,
                    Some(TrackModeSetting::Columns) => TrackViewMode::Columns,
                    None => default.mode,
                },
            }
        }

        fn set_track_view(&self, view: TrackView) {
            self.update(|conf| {
                conf.track_inserts = Some(view.inserts);
                conf.track_sends = Some(view.sends);
                conf.track_mode = Some(match view.mode {
                    TrackViewMode::Columns => TrackModeSetting::Columns,
                    TrackViewMode::Sidebar => TrackModeSetting::Sidebar,
                });
            });
        }

        fn mixer_inspector(&self) -> bool {
            self.conf.borrow().mixer_inspector.unwrap_or(true)
        }

        fn set_mixer_inspector(&self, open: bool) {
            self.update(|conf| conf.mixer_inspector = Some(open));
        }

        fn click_settings(&self) -> ClickSettings {
            let conf = self.conf.borrow();
            let default = ClickSettings::default();
            ClickSettings {
                volume_db: conf.click_db.unwrap_or(default.volume_db),
                accent: conf.click_accent.unwrap_or(default.accent),
                count_in: conf.click_count_in.unwrap_or(default.count_in),
            }
        }

        fn set_click_settings(&self, click: ClickSettings) {
            self.update(|conf| {
                conf.click_db = Some(click.volume_db);
                conf.click_accent = Some(click.accent);
                conf.click_count_in = Some(click.count_in);
            });
        }

        fn overview_strip(&self) -> bool {
            self.conf.borrow().overview_strip.unwrap_or(true)
        }

        fn set_overview_strip(&self, on: bool) {
            self.update(|conf| conf.overview_strip = Some(on));
        }

        fn advanced_effects(&self) -> bool {
            self.conf.borrow().advanced_effects.unwrap_or(false)
        }

        fn set_advanced_effects(&self, on: bool) {
            self.update(|conf| conf.advanced_effects = Some(on));
        }

        fn window_place(&self) -> Option<WindowPlace> {
            self.conf.borrow().window.map(|w| WindowPlace {
                x: w.origin.0,
                y: w.origin.1,
                width: w.size.0,
                height: w.size.1,
                shape: match w.shape {
                    WindowShapeSetting::Normal => WindowShape::Normal,
                    WindowShapeSetting::Maximized => WindowShape::Maximized,
                    WindowShapeSetting::Fullscreen => WindowShape::Fullscreen,
                },
            })
        }

        fn set_window_place(&self, place: WindowPlace) {
            self.update(|conf| {
                conf.window = Some(WindowSetting {
                    shape: match place.shape {
                        WindowShape::Normal => WindowShapeSetting::Normal,
                        WindowShape::Maximized => WindowShapeSetting::Maximized,
                        WindowShape::Fullscreen => WindowShapeSetting::Fullscreen,
                    },
                    size: (place.width, place.height),
                    origin: (place.x, place.y),
                });
            });
        }

        fn audio_log_minutes(&self) -> u32 {
            self.conf.borrow().audio_log.unwrap_or(0)
        }

        fn set_audio_log_minutes(&self, minutes: u32) {
            self.update(|conf| conf.audio_log = Some(minutes));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::ui_conf::tests::TempDir;

        #[test]
        fn file_preferences_persist_across_a_restart() {
            let dir = TempDir::new("prefs");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.bpm_answer(), None);
            prefs.set_bpm_answer(Some(BpmAnswer::Detect));
            let again = FilePreferences::open(Some(path.clone()));
            assert_eq!(again.bpm_answer(), Some(BpmAnswer::Detect));
            again.set_bpm_answer(None);
            assert_eq!(FilePreferences::open(Some(path)).bpm_answer(), None);
        }

        #[test]
        fn favorites_and_the_answer_survive_each_others_writes() {
            let dir = TempDir::new("prefs-both");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            prefs.set_favorites(&[PathBuf::from("/data/s"), PathBuf::from("/data/a")]);
            prefs.set_bpm_answer(Some(BpmAnswer::Detect));
            let again = FilePreferences::open(Some(path.clone()));
            assert_eq!(again.bpm_answer(), Some(BpmAnswer::Detect));
            assert_eq!(
                again.favorites(),
                [PathBuf::from("/data/s"), PathBuf::from("/data/a")]
            );
            again.set_favorites(&[]);
            let last = FilePreferences::open(Some(path));
            assert_eq!(last.bpm_answer(), Some(BpmAnswer::Detect));
            assert!(last.favorites().is_empty());
        }

        #[test]
        fn plugin_dirs_persist_across_a_restart() {
            let dir = TempDir::new("prefs-plugin-dirs");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert!(prefs.plugin_dirs().is_empty());
            prefs.set_plugin_dirs(&[PathBuf::from("/opt/a"), PathBuf::from("/opt/b")]);
            prefs.set_favorites(&[PathBuf::from("/fav")]);
            let again = FilePreferences::open(Some(path));
            assert_eq!(
                again.plugin_dirs(),
                [PathBuf::from("/opt/a"), PathBuf::from("/opt/b")]
            );
            assert_eq!(again.favorites(), [PathBuf::from("/fav")]);
        }

        #[test]
        fn warp_import_defaults_to_on_and_persists() {
            let dir = TempDir::new("prefs-warp");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert!(prefs.warp_import());
            prefs.set_warp_import(false);
            let again = FilePreferences::open(Some(path));
            assert!(!again.warp_import());
        }

        #[test]
        fn settings_persist_across_a_restart_next_to_the_rest() {
            use rustdaw_ui::theme::ThemeMode;
            use rustdaw_ui::timeline::viewport::Snap;
            let dir = TempDir::new("prefs-settings");
            let path = dir.0.join("ui.conf");
            std::fs::write(&path, "farbe=rot\nbpm_answer=skip\n").unwrap();
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.theme_mode(), ThemeMode::Dark);
            assert!(prefs.auto_bpm() && prefs.default_snap_on());
            assert_eq!(prefs.default_grid(), Snap::DEFAULT);
            prefs.set_theme_mode(ThemeMode::Light);
            prefs.set_auto_bpm(false);
            prefs.set_default_grid(Snap::Triplet(8));
            prefs.set_default_snap_on(false);
            prefs.set_default_grid(Snap::Off);
            let again = FilePreferences::open(Some(path.clone()));
            assert_eq!(again.theme_mode(), ThemeMode::Light);
            assert!(!again.auto_bpm() && !again.default_snap_on());
            assert_eq!(again.default_grid(), Snap::Triplet(8));
            assert_eq!(again.bpm_answer(), Some(BpmAnswer::Skip));
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("farbe=rot"), "{text}");
        }

        #[test]
        fn the_track_view_persists_across_a_restart() {
            use rustdaw_ui::song::track_view::{TrackView, TrackViewMode};
            let dir = TempDir::new("prefs-track-view");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.track_view(), TrackView::default());
            let view = TrackView {
                inserts: true,
                sends: false,
                mode: TrackViewMode::Sidebar,
            };
            prefs.set_track_view(view);
            prefs.set_auto_bpm(false);
            let again = FilePreferences::open(Some(path));
            assert_eq!(again.track_view(), view);
            assert!(!again.auto_bpm());
        }

        #[test]
        fn the_click_settings_persist_across_a_restart() {
            let dir = TempDir::new("prefs-click");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.click_settings(), ClickSettings::default());
            let quiet = ClickSettings {
                volume_db: -12,
                accent: false,
                count_in: 2,
            };
            prefs.set_click_settings(quiet);
            assert_eq!(FilePreferences::open(Some(path)).click_settings(), quiet);
        }

        #[test]
        fn the_mixer_inspector_persists_across_a_restart() {
            let dir = TempDir::new("prefs-inspector");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert!(prefs.mixer_inspector());
            prefs.set_mixer_inspector(false);
            prefs.set_auto_bpm(false);
            let again = FilePreferences::open(Some(path.clone()));
            assert!(!again.mixer_inspector());
            assert!(!again.auto_bpm());
            again.set_mixer_inspector(true);
            assert!(FilePreferences::open(Some(path)).mixer_inspector());
        }

        #[test]
        fn the_view_of_the_effect_windows_persists_across_a_restart() {
            let dir = TempDir::new("prefs-effects");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert!(!prefs.advanced_effects());
            prefs.set_advanced_effects(true);
            assert!(FilePreferences::open(Some(path)).advanced_effects());
        }

        #[test]
        fn the_window_place_persists_across_a_restart() {
            let dir = TempDir::new("prefs-window");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.window_place(), None);
            for shape in [
                WindowShape::Normal,
                WindowShape::Maximized,
                WindowShape::Fullscreen,
            ] {
                let place = WindowPlace {
                    x: -20,
                    y: 40,
                    width: 1600,
                    height: 900,
                    shape,
                };
                prefs.set_window_place(place);
                let again = FilePreferences::open(Some(path.clone()));
                assert_eq!(again.window_place(), Some(place));
            }
        }

        #[test]
        fn grid_settings_without_a_path_stay_in_memory() {
            use rustdaw_ui::timeline::viewport::Snap;
            let prefs = FilePreferences::open(None);
            prefs.set_default_grid(Snap::Bar);
            assert_eq!(prefs.default_grid(), Snap::Bar);
        }

        #[test]
        fn favorites_without_a_path_stay_in_memory() {
            let prefs = FilePreferences::open(None);
            prefs.set_favorites(&[PathBuf::from("/x")]);
            assert_eq!(prefs.favorites(), [PathBuf::from("/x")]);
        }

        #[test]
        fn file_preferences_without_a_path_stay_in_memory() {
            let prefs = FilePreferences::open(None);
            prefs.set_bpm_answer(Some(BpmAnswer::Skip));
            assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        }
    }
}

#[cfg(feature = "gui")]
pub use file_prefs::FilePreferences;

#[cfg(test)]
mod tests {
    use super::*;

    /// Temporärer Ordner, der beim Verwerfen gelöscht wird.
    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("arpeo-ui-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn conf(answer: Option<Answer>) -> UiConf {
        UiConf {
            bpm_answer: answer,
            ..UiConf::default()
        }
    }

    #[test]
    fn render_then_parse_gives_every_answer_back() {
        for answer in [None, Some(Answer::Detect), Some(Answer::Skip)] {
            let loaded = parse(&render(&conf(answer)));
            assert_eq!(loaded.conf, conf(answer));
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        }
    }

    #[test]
    fn comments_blank_lines_unknown_keys_and_crlf_are_fine() {
        let loaded = parse("# Kommentar\n\nfarbe=rot\r\nbpm_answer = detect \r\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn bad_lines_and_values_warn_and_ask_again() {
        let loaded = parse("kaputt ohne gleichheitszeichen\nbpm_answer=vielleicht\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    }

    #[test]
    fn the_last_of_equal_keys_wins_and_empty_means_ask() {
        let loaded = parse("bpm_answer=skip\nbpm_answer=detect\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        let loaded = parse("bpm_answer=skip\nbpm_answer=\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert!(loaded.warnings.is_empty());
    }

    fn favs(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn favorites_round_trip_in_order_next_to_the_answer() {
        let original = UiConf {
            bpm_answer: Some(Answer::Skip),
            favorites: favs(&["/data/Mein Ordner", "/a=b/c", "/home/u/Müll #1"]),
            ..UiConf::default()
        };
        let loaded = parse(&render(&original));
        assert_eq!(loaded.conf, original);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn plugin_dirs_round_trip_apart_from_favorites_and_skip_bad_lines() {
        let original = UiConf {
            favorites: favs(&["/fav"]),
            plugin_dirs: favs(&["/opt/Meine Plugins", "/data/clap"]),
            ..UiConf::default()
        };
        let loaded = parse(&render(&original));
        assert_eq!(loaded.conf, original);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let loaded = parse("plugin_dir=/a\nplugin_dir=\nplugin_dir=rel\nplugin_dir=/a\n");
        assert_eq!(loaded.conf.plugin_dirs, favs(&["/a"]));
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    }

    #[test]
    fn paths_that_a_line_cannot_hold_are_not_written() {
        let conf = UiConf {
            favorites: favs(&["/ok", "/zwei\nzeilen", "/cr\rhier", "relativ"]),
            ..UiConf::default()
        };
        let text = render(&conf);
        assert_eq!(text.matches("favorite=").count(), 1, "{text}");
        assert_eq!(parse(&text).conf.favorites, favs(&["/ok"]));
    }

    #[test]
    fn recent_projects_round_trip_newest_first() {
        let original = UiConf {
            recent: favs(&["/m/Neu/Neu.rustdaw", "/m/Alt/Alt.rustdaw"]),
            favorites: favs(&["/fav"]),
            ..UiConf::default()
        };
        let loaded = parse(&render(&original));
        assert_eq!(loaded.conf, original);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(parse("recent=rel\nrecent=\n").conf.recent, favs(&[]));
    }

    #[test]
    fn favorites_ignore_empty_relative_and_duplicate_lines() {
        let loaded = parse("favorite=/a\nfavorite=\nfavorite=rel\nfavorite=/b\nfavorite=/a\n");
        assert_eq!(loaded.conf.favorites, favs(&["/a", "/b"]));
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    }

    #[test]
    fn a_broken_window_line_warns_and_means_the_default() {
        for bad in [
            "normal",
            "normal 0 0 0 0",
            "normal 1 2 3",
            "normal 1 2 3 4 5",
            "schief 1280 800 0 0",
            "normal 1280 800 0 9999999",
        ] {
            let loaded = parse(&format!("window={bad}\n"));
            assert_eq!(loaded.conf.window, None, "{bad}");
            assert_eq!(loaded.warnings.len(), 1, "{bad}");
        }
    }

    #[test]
    fn an_old_file_without_favorites_still_loads() {
        let loaded = parse("bpm_answer=detect\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        assert!(loaded.conf.favorites.is_empty());
    }

    fn full() -> UiConf {
        UiConf {
            bpm_answer: Some(Answer::Detect),
            favorites: favs(&["/data/s"]),
            theme: Some(ThemeSetting::Light),
            auto_bpm: Some(false),
            warp_import: Some(false),
            grid: Some(GridSetting::Triplet(8)),
            snap_on: Some(false),
            extra: vec!["zukunft=1".to_owned()],
            ..UiConf::default()
        }
    }

    fn track_view_conf() -> UiConf {
        UiConf {
            track_inserts: Some(false),
            track_sends: Some(true),
            track_mode: Some(TrackModeSetting::Sidebar),
            ..UiConf::default()
        }
    }

    #[test]
    fn the_click_settings_round_trip() {
        let conf = UiConf {
            click_db: Some(-6),
            click_accent: Some(false),
            click_count_in: Some(2),
            ..UiConf::default()
        };
        let text = render(&conf);
        assert!(text.contains("click_db=-6\n"), "{text}");
        assert!(text.contains("click_accent=off\n"), "{text}");
        assert!(text.contains("click_count_in=2\n"), "{text}");
        let loaded = parse(&text);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.conf, conf);
        assert_eq!(parse("click_db=6\n").conf.click_db, Some(6));
        assert_eq!(parse("click_db=\n").conf.click_db, None);
        // Keine Stufe der Oberfläche oder keine Zahl: Warnung, Standard.
        assert_eq!(parse("click_db=-7\n").warnings.len(), 1);
        assert_eq!(parse("click_db=laut\n").warnings.len(), 1);
        assert_eq!(parse("click_db=-7\n").conf.click_db, None);
        assert_eq!(parse("click_accent=halb\n").warnings.len(), 1);
        assert_eq!(parse("click_count_in=1\n").conf.click_count_in, Some(1));
        assert_eq!(parse("click_count_in=\n").conf.click_count_in, None);
        assert_eq!(parse("click_count_in=3\n").warnings.len(), 1);
        assert_eq!(parse("click_count_in=3\n").conf.click_count_in, None);
    }

    #[test]
    fn the_audio_log_round_trips_and_a_bad_value_warns() {
        let conf = UiConf {
            audio_log: Some(5),
            ..UiConf::default()
        };
        let text = render(&conf);
        assert!(text.contains("audio_log=5\n"), "{text}");
        assert_eq!(parse(&text).conf, conf);
        assert_eq!(parse("audio_log=\n").conf.audio_log, None);
        assert_eq!(parse("audio_log=viel\n").warnings.len(), 1);
    }

    #[test]
    fn the_mixer_inspector_round_trips() {
        let conf = UiConf {
            mixer_inspector: Some(false),
            ..UiConf::default()
        };
        let text = render(&conf);
        assert!(text.contains("mixer_inspector=off\n"), "{text}");
        let loaded = parse(&text);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.conf, conf);
        assert_eq!(
            parse("mixer_inspector=on\n").conf.mixer_inspector,
            Some(true)
        );
        assert_eq!(parse("mixer_inspector=\n").conf.mixer_inspector, None);
        assert_eq!(parse("mixer_inspector=halb\n").warnings.len(), 1);
    }

    #[test]
    fn the_view_of_the_effect_windows_round_trips() {
        for on in [true, false] {
            let conf = UiConf {
                advanced_effects: Some(on),
                ..UiConf::default()
            };
            let loaded = parse(&render(&conf));
            assert_eq!((loaded.conf, loaded.warnings.len()), (conf, 0));
        }
        assert_eq!(parse("advanced_effects=halb\n").warnings.len(), 1);
    }

    #[test]
    fn the_track_view_round_trips() {
        let text = render(&track_view_conf());
        assert!(text.contains("track_inserts=off\n"), "{text}");
        assert!(text.contains("track_sends=on\n"), "{text}");
        assert!(text.contains("track_view=sidebar\n"), "{text}");
        let loaded = parse(&text);
        assert_eq!(loaded.conf, track_view_conf());
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let columns = parse("track_view=columns\n");
        assert_eq!(columns.conf.track_mode, Some(TrackModeSetting::Columns));
    }

    #[test]
    fn bad_track_view_values_warn_and_keep_the_default() {
        let loaded = parse("track_inserts=ja\ntrack_sends=2\ntrack_view=breit\n");
        assert_eq!(loaded.warnings.len(), 3, "{:?}", loaded.warnings);
        assert_eq!(loaded.conf, UiConf::default());
        let text = render(&UiConf::default());
        for key in ["track_inserts=", "track_sends=", "track_view="] {
            assert!(!text.contains(key), "{text}");
        }
    }

    #[test]
    fn every_setting_round_trips() {
        let loaded = parse(&render(&full()));
        assert_eq!(loaded.conf, full());
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn unset_settings_write_no_line_and_read_back_as_none() {
        let text = render(&UiConf::default());
        for key in [
            "theme=",
            "auto_bpm=",
            "warp_import=",
            "default_grid=",
            "snap_on=",
        ] {
            assert!(!text.contains(key), "{text}");
        }
        assert_eq!(parse(&text).conf, UiConf::default());
    }

    #[test]
    fn every_grid_value_round_trips_and_bad_ones_do_not_parse() {
        for g in [
            GridSetting::Bar,
            GridSetting::Beat,
            GridSetting::Div(2),
            GridSetting::Div(32),
            GridSetting::Triplet(4),
            GridSetting::Triplet(32),
        ] {
            assert_eq!(GridSetting::parse(&g.render()), Some(g), "{g:?}");
        }
        assert_eq!(GridSetting::parse("1/16T"), Some(GridSetting::Triplet(16)));
        for bad in ["", "1/3", "1/0", "1/2t", "0/4", "x", "1/", "1/16 t", "-1/4"] {
            assert_eq!(GridSetting::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn unknown_lines_survive_a_rewrite_in_order() {
        let text = "farbe=rot\nbpm_answer=skip\nlayout = breit\nfavorite=/a\n";
        let loaded = parse(text);
        assert_eq!(loaded.conf.extra, ["farbe=rot", "layout = breit"]);
        assert!(loaded.warnings.is_empty());
        let again = parse(&render(&loaded.conf));
        assert_eq!(again.conf, loaded.conf);
        let out = render(&loaded.conf);
        assert!(
            out.contains("farbe=rot\n") && out.contains("layout = breit\n"),
            "{out}"
        );
    }

    #[test]
    fn bad_values_of_the_new_keys_warn_and_keep_the_default() {
        let loaded = parse("theme=pink\nauto_bpm=vielleicht\ndefault_grid=1/3\nsnap_on=2\n");
        assert_eq!(loaded.warnings.len(), 4, "{:?}", loaded.warnings);
        assert_eq!(loaded.conf, UiConf::default());
    }

    #[test]
    fn new_keys_read_values_trimmed_and_the_last_wins() {
        let loaded =
            parse("theme = light \ntheme=dark\nauto_bpm=off\nsnap_on=on\ndefault_grid=1/8t\n");
        assert_eq!(loaded.conf.theme, Some(ThemeSetting::Dark));
        assert_eq!(loaded.conf.auto_bpm, Some(false));
        assert_eq!(loaded.conf.snap_on, Some(true));
        assert_eq!(loaded.conf.grid, Some(GridSetting::Triplet(8)));
        assert!(loaded.warnings.is_empty());
        // Leer heißt wieder Standard.
        assert_eq!(parse("theme=light\ntheme=\n").conf.theme, None);
    }

    #[test]
    fn path_prefers_an_absolute_xdg_dir_then_home() {
        let p = conf_path(Some(OsStr::new("/x/cfg")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/x/cfg/arpeo/ui.conf")));
        let p = conf_path(None, Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/arpeo/ui.conf")));
        let p = conf_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/arpeo/ui.conf")));
        assert_eq!(conf_path(None, None), None);
        assert_eq!(conf_path(None, Some(OsStr::new(""))), None);
    }

    #[test]
    fn a_missing_file_is_the_default_without_warning() {
        let dir = TempDir::new("missing");
        let loaded = load(&dir.0.join("nope").join("ui.conf"));
        assert_eq!(loaded, Loaded::default());
    }

    #[test]
    fn save_creates_the_folder_and_load_reads_it_back() {
        let dir = TempDir::new("save");
        let path = dir.0.join("arpeo").join("ui.conf");
        save(&path, &conf(Some(Answer::Skip))).unwrap();
        assert_eq!(load(&path).conf, conf(Some(Answer::Skip)));
        assert!(
            !path.with_extension("conf.tmp").exists(),
            "keine Nebendatei"
        );
    }

    #[test]
    fn an_unreadable_file_gives_the_default_with_a_warning() {
        let dir = TempDir::new("unreadable");
        // Ein Ordner statt einer Datei lässt sich nicht lesen.
        let loaded = load(&dir.0);
        assert_eq!(loaded.conf, UiConf::default());
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn parallel_saves_never_fail_and_leave_a_valid_file() {
        let dir = TempDir::new("parallel-save");
        let path = dir.0.join("arpeo/ui.conf");
        std::thread::scope(|s| {
            for n in 0..4u32 {
                let path = &path;
                s.spawn(move || {
                    for _ in 0..200 {
                        let conf = UiConf {
                            theme: Some(if n % 2 == 0 {
                                ThemeSetting::Dark
                            } else {
                                ThemeSetting::Light
                            }),
                            ..UiConf::default()
                        };
                        save(path, &conf).unwrap();
                        assert!(load(path).warnings.is_empty());
                    }
                });
            }
        });
        assert!(load(&path).conf.theme.is_some());
    }

    #[test]
    fn save_makes_the_file_0600_and_the_new_folder_0700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("perms");
        let path = dir.0.join("arpeo/ui.conf");
        save(&path, &UiConf::default()).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
}
