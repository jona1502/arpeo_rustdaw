//! Zeichnet die Oberfläche und kennt nur protocol und model.
#![deny(missing_docs)]

pub mod assets;
pub mod audio_settings;
pub mod beat;
pub mod bottom_panel;
pub mod bpm_ask;
pub mod bpm_dialog;
pub mod browser;
pub mod capture;
pub mod chords;
pub mod chords_view;
pub mod chrome;
pub mod clip_curve;
pub mod commands;
pub mod comp_curve;
pub mod design;
pub mod dnd;
pub mod dock;
pub mod eq_curve;
pub mod eq_view;
pub mod export_dialog;
pub mod focus_guard;
pub mod fx_chains;
pub mod fx_look;
pub mod fx_params;
pub mod fx_presets;
pub mod fx_values;
pub mod fxdrop;
pub mod history;
pub mod history_panel;
pub mod history_size;
pub mod keys_piano;
pub mod layer;
pub mod layout;
pub mod link;
pub mod live_route;
pub mod master_loudness;
pub mod meter;
pub mod metering;
pub mod metering_view;
pub mod midi_learn;
pub mod mixer;
pub mod mock;
pub mod monitor;
pub mod pages;
pub mod palette;
pub mod persist;
pub mod piano_roll;
pub mod plugin_instances;
pub mod plugin_settings;
pub mod popup;
pub mod prefs;
pub mod prompt_view;
pub mod rack_fx;
pub mod sat_curve;
pub mod settings;
pub mod settings_view;
pub mod shell;
pub mod shortcuts;
pub mod shortcuts_view;
pub mod song;
pub mod step_grid;
pub mod stretch_dialog;
pub mod system_load;
pub mod tempo_detect;
pub mod theme;
pub mod timeline;
pub mod transients;
pub mod transport;
pub mod tune;
pub mod tune_melody;
pub mod widgets;
pub mod window_place;

use std::rc::Rc;
use std::sync::Arc;

use chrome::AudioInfo;
use gpui::{
    App, AppContext, Bounds, KeyBinding, TaskExt, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
};
use gpui_platform::application;
use link::EngineLink;
use palette::OpenCommandPalette;
use shell::ToggleTheme;
use shell::{Redo, Undo};
use step_grid::TrackRow;
use transport::TogglePlay;

/// Die Kürzel, die nicht zu einem einzelnen Bereich gehören: die der Shell, die Ausnahmen für
/// Eingabefelder und die der Effektfenster. Die Bereiche binden ihre eigenen Kürzel selbst
/// (etwa [`timeline::actions::bind_keys`]).
pub fn global_key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("space", TogglePlay, Some("Shell")),
        KeyBinding::new("ctrl-z", Undo, Some("Shell")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("Shell")),
        KeyBinding::new("ctrl-y", Redo, Some("Shell")),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, Some("Shell")),
        KeyBinding::new("ctrl-shift-p", OpenCommandPalette, Some("Shell")),
        KeyBinding::new("f1", shell::ShowShortcuts, Some("Shell")),
        KeyBinding::new("ctrl-,", shell::OpenSettings, Some("Shell")),
        KeyBinding::new("ctrl-b", shell::ToggleLeftDock, Some("Shell")),
        KeyBinding::new("ctrl-j", shell::ToggleBottomDock, Some("Shell")),
        KeyBinding::new("ctrl-tab", shell::TogglePage, Some("Shell")),
        KeyBinding::new("ctrl-shift-g", shell::ToggleGhostNotes, Some("Shell")),
        KeyBinding::new("ctrl-shift-m", shell::CaptureMidi, Some("Shell")),
        KeyBinding::new("tab", shell::ToggleMixerFull, Some("Shell")),
        KeyBinding::new("f9", shell::ShowMixer, Some("Shell")),
        KeyBinding::new("f7", shell::ShowPianoRoll, Some("Shell")),
        // Beim Tippen in der Zeitleiste (Sektionsnamen) bleiben Leertaste und Tab Text, und
        // Strg+Tab wechselt nicht die Seite.
        KeyBinding::new("space", gpui::NoAction, Some("ArrangeInput")),
        KeyBinding::new("tab", gpui::NoAction, Some("ArrangeInput")),
        KeyBinding::new("ctrl-tab", gpui::NoAction, Some("ArrangeInput")),
        // Dasselbe im Filterfeld des Browsers.
        KeyBinding::new("space", gpui::NoAction, Some("BrowserFilter")),
        KeyBinding::new("tab", gpui::NoAction, Some("BrowserFilter")),
        KeyBinding::new("ctrl-tab", gpui::NoAction, Some("BrowserFilter")),
        // Dasselbe in der Suche der Effekte.
        KeyBinding::new("space", gpui::NoAction, Some("EffectMenu")),
        KeyBinding::new("tab", gpui::NoAction, Some("EffectMenu")),
        KeyBinding::new("ctrl-tab", gpui::NoAction, Some("EffectMenu")),
        // Und beim Namen eines Presets, sonst startet die Leertaste die Wiedergabe.
        KeyBinding::new("space", gpui::NoAction, Some("PresetPanel")),
        // Effektfenster liegen neben dem Shell Kontext, brauchen aber Transport und Undo.
        KeyBinding::new("space", TogglePlay, Some("EffectWindow")),
        KeyBinding::new("ctrl-z", Undo, Some("EffectWindow")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("EffectWindow")),
        KeyBinding::new("ctrl-y", Redo, Some("EffectWindow")),
        KeyBinding::new("f2", song::track_manage_view::RenameTrack, Some("Shell")),
        KeyBinding::new("ctrl-o", shell::OpenProject, Some("Shell")),
        KeyBinding::new("ctrl-s", shell::SaveProject, Some("Shell")),
        KeyBinding::new("ctrl-shift-s", shell::SaveProjectAs, Some("Shell")),
        KeyBinding::new("ctrl-s", shell::SaveProject, Some("EffectWindow")),
    ]
}

/// Öffnet das Hauptfenster und läuft, bis es geschlossen wird.
///
/// `link` ist die Verbindung zur Engine, die der Aufrufer einspeist. Die Oberfläche kennt nur
/// den Trait [`EngineLink`], nie die Engine selbst. `rows` sind die Spuren, die das Step Grid
/// beim Start zeigt, der Aufrufer liest sie aus der Engine. Die Leertaste schaltet Play und
/// Stop um, Strg+Z nimmt die letzte Änderung zurück, Strg+Umschalt+Z und Strg+Y wiederholen sie.
///
/// `audio` sind die Angaben zum Audio Gerät für die Titelleiste (Host, Rate, Puffer), die
/// Mock Engine übergibt [`AudioInfo::mock`].
///
/// Das Fenster fordert eigene Dekoration an (die Titelleiste zeichnet Fensterknöpfe und lässt
/// sich zum Verschieben ziehen). Gewährt der Compositor das nicht, bleibt die Systemdekoration
/// und die Oberfläche zeichnet keine eigenen Fensterknöpfe.
///
/// Die Wahl zwischen Wayland und X11 trifft gpui über die Umgebung: ist
/// `WAYLAND_DISPLAY` gesetzt, gilt Wayland, sonst X11 über `DISPLAY`.
///
/// Beenden: `QuitMode::LastWindowClosed` beendet das Programm, sobald das
/// einzige Fenster schließt. Das ist auf Linux der Standard, wird aber
/// ausdrücklich gesetzt, damit das Verhalten nicht an einer Voreinstellung
/// hängt. Ein Fehler beim Öffnen des Fensters wird nur geloggt.
pub fn run(link: Box<dyn EngineLink>, rows: Vec<TrackRow>, audio: AudioInfo) {
    run_with_probe(link, rows, audio, Arc::new(song::import::NoProbe));
}

/// Wie [`run`], mit einer Leseschicht für Audio Dateien: `probe` öffnet abgelegte Dateien und
/// liefert Dauer und Spitzenwerte (siehe [`song::import::AudioProbe`]). Die app speist sie ein,
/// `ui` liest selbst keine Dateien. Mit [`run`] ist jede Datei "noch nicht unterstützt".
pub fn run_with_probe(
    link: Box<dyn EngineLink>,
    rows: Vec<TrackRow>,
    audio: AudioInfo,
    probe: Arc<dyn song::import::AudioProbe>,
) {
    run_with_devices(
        link,
        rows,
        audio,
        probe,
        Rc::new(audio_settings::NoDevices::new()),
    );
}

/// Wie [`run_with_probe`], mit der Verbindung zum Audio System für das Fenster Audio
/// Einstellungen: `devices` fragt Geräte ab und startet die Ausgabe neu (siehe
/// [`audio_settings::AudioDevices`]). Die app setzt sie mit cpal um, `ui` kennt cpal nie. Ohne sie
/// meldet das Fenster, dass kein Audio System angebunden ist.
pub fn run_with_devices(
    link: Box<dyn EngineLink>,
    rows: Vec<TrackRow>,
    audio: AudioInfo,
    probe: Arc<dyn song::import::AudioProbe>,
    devices: Rc<dyn audio_settings::AudioDevices>,
) {
    run_with_preferences(
        link,
        rows,
        audio,
        probe,
        devices,
        Rc::new(prefs::MemoryPreferences::default()),
    );
}

/// Wie [`run_with_devices`], mit einem Speicher für Einstellungen der Oberfläche: `prefs` merkt
/// die Antwort auf "BPM automatisch erkennen?" (siehe [`prefs::Preferences`]). Die app setzt
/// ihn mit einer Datei um, `ui` greift nie selbst auf Dateien zu. Ohne ihn gilt ein Speicher im
/// Arbeitsspeicher, nichts bleibt über den Neustart.
pub fn run_with_preferences(
    link: Box<dyn EngineLink>,
    rows: Vec<TrackRow>,
    audio: AudioInfo,
    probe: Arc<dyn song::import::AudioProbe>,
    devices: Rc<dyn audio_settings::AudioDevices>,
    prefs: Rc<dyn prefs::Preferences>,
) {
    run_with_detector(
        link,
        rows,
        audio,
        probe,
        devices,
        prefs,
        Arc::new(tempo_detect::NoDetector),
    );
}

/// Wie [`run_with_preferences`], mit einer Tempo Erkennung: `detector` bestimmt das Tempo
/// importierter Dateien (siehe [`tempo_detect::TempoDetector`]). Die app setzt sie mit Dekoder
/// und Analyse um, `ui` liest nie selbst Dateien. Ohne sie findet "Erkennen" kein Tempo.
pub fn run_with_detector(
    link: Box<dyn EngineLink>,
    rows: Vec<TrackRow>,
    audio: AudioInfo,
    probe: Arc<dyn song::import::AudioProbe>,
    devices: Rc<dyn audio_settings::AudioDevices>,
    prefs: Rc<dyn prefs::Preferences>,
    detector: Arc<dyn tempo_detect::TempoDetector>,
) {
    run_with_ports(
        link,
        rows,
        audio,
        Ports {
            store: Arc::new(persist::NoStore),
            probe,
            devices,
            prefs,
            detector,
            transients: Arc::new(transients::NoTransientDetector),
            song: Rc::new(song::publish::NoSink),
            loudness: Rc::new(master_loudness::NoLoudness),
            system_load: Rc::new(system_load::NoLoad),
            clip_loads: Rc::new(song::clip_load::NoLoads),
            chords: Arc::new(chords::NoAnalyzer),
            stretcher: Arc::new(song::stretch::NoStretcher),
            freezer: Arc::new(song::freeze::NoFreezer),
            exporter: Arc::new(song::export::NoExporter),
            midi: Arc::new(song::midi_files::NoMidiFiles),
            plugins: Rc::new(plugin_settings::NoPlugins),
            plugin_instances: Rc::new(plugin_instances::NoInstances),
            effect_presets: Arc::new(fx_presets::MemoryPresets::default()),
            chains: Arc::new(fx_presets::MemoryStore::default()),
        },
    );
}

/// Alle Schnittstellen, die die app in die Oberfläche einspeist. `ui` kennt nur die Traits.
pub struct Ports {
    /// Speichert und öffnet Projekte (siehe [`persist::ProjectStore`]).
    pub store: Arc<dyn persist::ProjectStore>,
    /// Liest abgelegte Audio Dateien (siehe [`song::import::AudioProbe`]).
    pub probe: Arc<dyn song::import::AudioProbe>,
    /// Audio System für das Fenster Audio Einstellungen (siehe [`audio_settings::AudioDevices`]).
    pub devices: Rc<dyn audio_settings::AudioDevices>,
    /// Speicher für Einstellungen der Oberfläche (siehe [`prefs::Preferences`]).
    pub prefs: Rc<dyn prefs::Preferences>,
    /// Tempo Erkennung importierter Dateien (siehe [`tempo_detect::TempoDetector`]).
    pub detector: Arc<dyn tempo_detect::TempoDetector>,
    /// Erkennung der Transienten für die Anzeige in der Zeitleiste (siehe
    /// [`transients::TransientDetector`]).
    pub transients: Arc<dyn transients::TransientDetector>,
    /// Empfänger für den Stand des Songs, aus dem die app den Wiedergabeplan baut (siehe
    /// [`song::publish::SongSink`]).
    pub song: Rc<dyn song::publish::SongSink>,
    /// Lautheit des Masters für den Vollbild Mixer (siehe
    /// [`master_loudness::MasterLoudness`]). Gelesen wird nur, solange er offen ist.
    pub loudness: Rc<dyn master_loudness::MasterLoudness>,
    /// CPU und RAM des Prozesses für die Titelleiste (siehe [`system_load::SystemLoad`]).
    pub system_load: Rc<dyn system_load::SystemLoad>,
    /// Ladezustand der Audio Quellen, für die Ladeanzeige der Clips und ein Play, das darauf
    /// wartet (siehe [`song::clip_load::ClipLoadPort`]).
    pub clip_loads: Rc<dyn song::clip_load::ClipLoadPort>,
    /// Akkord Erkennung für das Akkord Panel (siehe [`chords::ChordAnalyzer`]).
    pub chords: Arc<dyn chords::ChordAnalyzer>,
    /// Zeit Dehnung für "Clip an Projekt Tempo anpassen" (siehe
    /// [`song::stretch::ClipStretcher`]).
    pub stretcher: Arc<dyn song::stretch::ClipStretcher>,
    /// Rendert Spuren offline für "Spur einfrieren" (siehe [`song::freeze::TrackFreezer`]).
    pub freezer: Arc<dyn song::freeze::TrackFreezer>,
    /// Exportiert den Song (ADR 0054).
    pub exporter: Arc<dyn song::export::Exporter>,
    /// Liest und schreibt MIDI Dateien (ADR 0069).
    pub midi: Arc<dyn song::midi_files::MidiFiles>,
    /// Suche nach fremden Plugins für den Bereich "Plugins" der Einstellungen (siehe
    /// [`plugin_settings::PluginPort`]).
    pub plugins: Rc<dyn plugin_settings::PluginPort>,
    /// Die Plugins des laufenden Projekts (siehe [`plugin_instances::PluginInstances`]).
    pub plugin_instances: Rc<dyn plugin_instances::PluginInstances>,
    /// Ablage der eigenen Presets der eingebauten Effekte (ADR 0068).
    pub effect_presets: Arc<dyn fx_presets::EffectPresets>,
    /// Eigene Effektketten.
    pub chains: Arc<dyn fx_presets::PresetStore<fx_chains::Chain>>,
}

impl Default for Ports {
    /// Nichts angebunden: liest keine Dateien, kein Audio System, Einstellungen nur im
    /// Arbeitsspeicher, keine Tempo Erkennung, kein Empfänger für den Song, keine Lautheit,
    /// kein Ladezustand.
    fn default() -> Self {
        Self {
            store: Arc::new(persist::NoStore),
            probe: Arc::new(song::import::NoProbe),
            devices: Rc::new(audio_settings::NoDevices::new()),
            prefs: Rc::new(prefs::MemoryPreferences::default()),
            detector: Arc::new(tempo_detect::NoDetector),
            transients: Arc::new(transients::NoTransientDetector),
            song: Rc::new(song::publish::NoSink),
            loudness: Rc::new(master_loudness::NoLoudness),
            system_load: Rc::new(system_load::NoLoad),
            clip_loads: Rc::new(song::clip_load::NoLoads),
            chords: Arc::new(chords::NoAnalyzer),
            stretcher: Arc::new(song::stretch::NoStretcher),
            freezer: Arc::new(song::freeze::NoFreezer),
            exporter: Arc::new(song::export::NoExporter),
            midi: Arc::new(song::midi_files::NoMidiFiles),
            plugins: Rc::new(plugin_settings::NoPlugins),
            plugin_instances: Rc::new(plugin_instances::NoInstances),
            effect_presets: Arc::new(fx_presets::MemoryPresets::default()),
            chains: Arc::new(fx_presets::MemoryStore::default()),
        }
    }
}

/// Wie [`run`], mit allen Schnittstellen der app in [`Ports`]. Der Empfänger `ports.song`
/// bekommt nach jeder übernommenen Änderung des Songs gedrosselt einen neuen Stand (ADR 0019,
/// Schritt 3).
pub fn run_with_ports(
    link: Box<dyn EngineLink>,
    rows: Vec<TrackRow>,
    audio: AudioInfo,
    ports: Ports,
) {
    let Ports {
        probe,
        devices,
        prefs,
        detector,
        transients,
        song,
        loudness,
        system_load,
        clip_loads,
        chords,
        stretcher,
        freezer,
        exporter,
        midi,
        plugins,
        plugin_instances,
        effect_presets,
        chains,
        store,
    } = ports;
    application()
        .with_assets(assets::Assets)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            assets::install_fonts(cx);
            prompt_view::install(cx);
            cx.bind_keys(global_key_bindings());
            timeline::actions::bind_keys(cx);
            song::track_actions::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(main_window_bounds(bounds)),
                    app_id: Some("arpeo".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Arpeo".into()),
                        ..Default::default()
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    is_resizable: true,
                    window_min_size: Some(size(px(1240.0), px(600.0))),
                    ..Default::default()
                },
                |window, cx| {
                    let shell = cx.new(|cx| {
                        let mut shell = shell::Shell::new(link, rows, cx);
                        shell.set_audio_info(audio, cx);
                        shell.set_audio_probe(probe, cx);
                        shell.set_audio_devices(devices);
                        shell.set_preferences(prefs, cx);
                        shell.set_tempo_detector(detector);
                        shell.set_transient_detector(transients, cx);
                        shell.set_song_sink(song);
                        shell.set_master_loudness(loudness, cx);
                        shell.set_system_load(system_load);
                        shell.set_clip_load_port(clip_loads);
                        shell.set_chord_analyzer(chords, cx);
                        shell.set_clip_stretcher(stretcher, cx);
                        shell.set_track_freezer(freezer, cx);
                        shell.set_exporter(exporter);
                        shell.set_midi_files(midi, cx);
                        shell.set_plugin_instances(plugin_instances);
                        shell.set_plugin_port(plugins);
                        shell.set_effect_presets(effect_presets);
                        shell.set_chain_store(chains);
                        shell.set_project_store(store);
                        shell
                    });
                    // Ohne Fokus erreicht die Leertaste die Shell nicht.
                    let focus = shell.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                    shell
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Das Hauptfenster startet maximiert. `restore` ist die Größe, auf die es beim Verkleinern
/// zurückgeht.
fn main_window_bounds(restore: Bounds<gpui::Pixels>) -> WindowBounds {
    WindowBounds::Maximized(restore)
}

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyContext, Keystroke};

    #[test]
    fn the_main_window_starts_maximized_and_restores_to_the_default_size() {
        let restore = Bounds::new(gpui::point(px(10.0), px(20.0)), size(px(1280.0), px(800.0)));
        assert_eq!(
            main_window_bounds(restore),
            WindowBounds::Maximized(restore)
        );
    }

    /// Ob eine der Bindungen `keys` im Kontext der Shell ganz trifft und etwas auslöst.
    fn bound_in_shell(bindings: &[KeyBinding], keys: &'static str) -> bool {
        let typed = [Keystroke::parse(keys).expect("Kürzel lässt sich lesen")];
        let shell = [KeyContext::parse("Shell").expect("Kontext lässt sich lesen")];
        bindings.iter().any(|b| {
            b.match_keystrokes(&typed) == Some(false)
                && b.predicate().is_some_and(|p| p.eval(&shell))
                && !gpui::is_no_action(b.action())
        })
    }

    /// Der Name der Aktion, die `keys` im Kontextstapel `stack` (von außen nach innen) auslöst,
    /// wie gpui sie wählt: die Bindung des tiefsten passenden Kontexts, bei Gleichstand die
    /// spätere. `None`, wenn nichts passt oder die gewählte Bindung `NoAction` ist.
    fn action_in(
        bindings: &[KeyBinding],
        keys: &'static str,
        stack: &[&str],
    ) -> Option<&'static str> {
        let typed = [Keystroke::parse(keys).expect("Kürzel lässt sich lesen")];
        let stack: Vec<KeyContext> = stack
            .iter()
            .map(|c| KeyContext::parse(c).expect("Kontext lässt sich lesen"))
            .collect();
        let (_, _, winner) = bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.match_keystrokes(&typed) == Some(false))
            .filter_map(|(i, b)| Some((b.predicate()?.depth_of(&stack)?, i, b)))
            .max_by_key(|&(depth, i, _)| (depth, i))?;
        (!gpui::is_no_action(winner.action())).then(|| winner.action().name())
    }

    #[test]
    fn tab_toggles_the_full_mixer_f9_the_bottom_mixer_and_ctrl_tab_the_page() {
        let bindings = global_key_bindings();
        assert_eq!(
            action_in(&bindings, "tab", &["Shell"]),
            Some("shell::ToggleMixerFull")
        );
        assert_eq!(
            action_in(&bindings, "f9", &["Shell"]),
            Some("shell::ShowMixer")
        );
        assert_eq!(
            action_in(&bindings, "ctrl-tab", &["Shell"]),
            Some("shell::TogglePage")
        );
    }

    #[test]
    fn text_inputs_in_the_shell_keep_tab_and_ctrl_tab() {
        // Beim Tippen darf weder der Mixer aufgehen noch die Seite wechseln.
        let bindings = global_key_bindings();
        for input in ["ArrangeInput", "BrowserFilter", "EffectMenu"] {
            for keys in ["tab", "ctrl-tab"] {
                assert_eq!(
                    action_in(&bindings, keys, &["Shell", input]),
                    None,
                    "{keys} in {input}"
                );
            }
        }
    }

    #[test]
    fn every_registry_shortcut_is_bound_in_the_shell() {
        // Palette, Menü und Übersicht zeigen die Kürzel des Registers, also muss jedes wirken.
        let bindings = global_key_bindings();
        for info in commands::default_registry().all() {
            for keys in info.default_keys {
                assert!(
                    bound_in_shell(&bindings, keys),
                    "{keys} für {} ist nicht gebunden",
                    info.id.as_str()
                );
            }
        }
    }
}
