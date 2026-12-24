//! GUI Binary, startet die Oberfläche über der echten Engine (Feature `gui`).
//!
//! Ohne Audio läuft sie über die Mock Engine der Oberfläche:
//!
//! * `--mock` oder `RUSTDAW_MOCK=1` erzwingt die Mock Engine.
//! * Startet das Audio Gerät oder der Stream nicht, fällt das Programm selbst darauf zurück
//!   und meldet das auf stderr.
//!
//! Die gemerkte Audio Auswahl liegt in `$XDG_CONFIG_HOME/arpeo/audio.conf` (siehe
//! [`rustdaw_app::audio_conf`]). Fehlt das Gerät beim Start, nimmt das Programm das Standardgerät
//! und meldet das auf stderr und in der Statusleiste. Das Fenster "Audio Einstellungen" wechselt
//! Gerät, Rate und Puffer im Betrieb, mit der Mock Engine über Beispielgeräte.
//!
//! Mit der echten Engine meldet die Oberfläche jeden Stand des Songs an einen eigenen Thread
//! ([`rustdaw_app::song_port`]), der die benutzten Audio Dateien auf die Rate der Engine lädt,
//! daraus den Wiedergabeplan baut und ihn über die Brücke an die Engine schickt
//! ([`rustdaw_app::plan_link`]). Eine neue Rate in den Audio Einstellungen lädt neu. Fehler beim
//! Laden stehen einmal auf stderr. Den Ladezustand meldet der Thread an die Oberfläche
//! ([`rustdaw_app::clip_status`]): ladende Clips sind gekennzeichnet, Play wartet auf sie. Die
//! Mock Engine lädt nichts.
//!
//! Die Mock Engine zeigt dieselben Zeilen wie die Demo der echten Engine (kick, snare, hat),
//! siehe [`rustdaw_ui::mock::demo_rows`].

use std::rc::Rc;
use std::sync::Arc;

use rustdaw_app::audio_conf;
use rustdaw_app::audio_control::AudioController;
use rustdaw_app::bridge::EngineBridge;
use rustdaw_app::cached_probe::CachedProbe;
use rustdaw_app::chain_presets::FileChains;
use rustdaw_app::chord_decode::AnalysisChords;
use rustdaw_app::clip_status::LoadStatus;
use rustdaw_app::decode_probe::AnyProbe;
use rustdaw_app::effect_presets::FilePresets;
use rustdaw_app::export::FileExporter;
use rustdaw_app::freeze::FileFreezer;
use rustdaw_app::midi_files::StandardMidi;
use rustdaw_app::plan_link::plan_channel;
use rustdaw_app::plugin_catalog::{PluginCatalog, ScannedCatalog};
use rustdaw_app::plugin_port::{UiPluginInstances, UiPluginPort};
use rustdaw_app::plugin_rack::PluginRack;
use rustdaw_app::project_store::FileStore;
use rustdaw_app::song_port;
use rustdaw_app::stretch_file::{self, FileStretcher};
use rustdaw_app::tempo_decode::{AnalysisDetector, AnalysisTransients};
use rustdaw_app::ui_conf::{self, FilePreferences};
use rustdaw_plugins::client::HostCommand;
use rustdaw_ui::Ports;
use rustdaw_ui::audio_settings::{AudioDevices, mock::MockDevices};
use rustdaw_ui::chords::{ChordAnalyzer, NoAnalyzer};
use rustdaw_ui::chrome::AudioInfo;
use rustdaw_ui::fx_chains::Chain;
use rustdaw_ui::fx_presets::{EffectPresets, MemoryPresets, MemoryStore, PresetStore};
use rustdaw_ui::link::EngineLink;
use rustdaw_ui::master_loudness::{MasterLoudness, NoLoudness};
use rustdaw_ui::mock::{MockEngine, demo_rows};
use rustdaw_ui::plugin_instances::{NoInstances, PluginInstances};
use rustdaw_ui::plugin_settings::{NoPlugins, PluginPort};
use rustdaw_ui::prefs::{MemoryPreferences, Preferences};
use rustdaw_ui::song::clip_load::{ClipLoadPort, NoLoads};
use rustdaw_ui::song::export::{Exporter, NoExporter};
use rustdaw_ui::song::freeze::{NoFreezer, TrackFreezer};
use rustdaw_ui::song::import::AudioProbe;
use rustdaw_ui::song::publish::{NoSink, SongSink};
use rustdaw_ui::song::stretch::{ClipStretcher, NoStretcher};
use rustdaw_ui::step_grid::TrackRow;
use rustdaw_ui::tempo_detect::{FixedDetector, TempoDetector};

/// Ob die Mock Engine ausdrücklich verlangt ist, per Argument oder Umgebungsvariable.
fn mock_requested() -> bool {
    let flag = std::env::args().skip(1).any(|a| a == "--mock");
    let env = std::env::var("RUSTDAW_MOCK").is_ok_and(|v| !v.is_empty() && v != "0");
    flag || env
}

type Started = (
    Box<dyn EngineLink>,
    Vec<TrackRow>,
    AudioInfo,
    Rc<dyn AudioDevices>,
    Song,
    Rc<dyn MasterLoudness>,
);

/// Empfänger für den Stand des Songs und der Ladezustand seiner Audio Dateien.
type Song = (Rc<dyn SongSink>, Rc<dyn ClipLoadPort>);

/// Ohne Clip Lader: nichts wird geladen, Play wartet nie.
fn no_song() -> Song {
    (Rc::new(NoSink), Rc::new(NoLoads))
}

fn mock() -> Started {
    let rows = demo_rows();
    (
        Box::new(MockEngine::new(rows.clone())),
        rows,
        AudioInfo::mock(),
        Rc::new(MockDevices::new()),
        no_song(),
        Rc::new(NoLoudness),
    )
}

/// Empfänger für den Stand des Songs: ein eigener Thread mit dem Clip Lader für die Rate der
/// Engine, der den Plan baut und über die Brücke an die Engine schickt, dazu sein Ladezustand
/// für die Oberfläche. Ohne Gerät (Rate 0) oder wenn er nicht startet, lädt die app nichts.
fn song_sink(bridge: &EngineBridge, sample_rate: u32, rack: Arc<PluginRack>) -> Song {
    if sample_rate == 0 {
        return no_song();
    }
    let (outbox, mut inbox) = plan_channel();
    let status = LoadStatus::new();
    inbox.use_rack(rack.clone());
    match song_port::spawn_with_status(sample_rate, outbox, status.clone(), Some(rack.clone())) {
        // Der Thread endet von selbst, wenn Oberfläche und Brücke ihre Sender fallen lassen.
        Ok((sink, _thread)) => {
            // Die gedehnten Dateien bekommen die Rate der laufenden Engine.
            stretch_file::set_engine_rate(sample_rate);
            let mut notify = sink.rate_notifier();
            inbox.on_engine_rate(move |rate| {
                stretch_file::set_engine_rate(rate);
                notify(rate);
            });
            bridge.connect_plans(inbox);
            (Rc::new(sink), Rc::new(status))
        }
        Err(err) => {
            eprintln!("arpeo: kein Clip Lader ({err}), Audio Clips werden nicht geladen");
            no_song()
        }
    }
}

/// Angaben der Titelleiste aus dem geöffneten Gerät.
fn audio_info(bridge: &EngineBridge) -> AudioInfo {
    bridge
        .device_info()
        .map_or_else(AudioInfo::mock, |d| AudioInfo {
            host: d.host.clone(),
            sample_rate: d.sample_rate,
            buffer: d.buffer,
        })
}

/// Startet die echte Engine mit der gemerkten Auswahl und baut die Steuerung dazu.
fn real(
    conf_path: Option<std::path::PathBuf>,
    rack: Arc<PluginRack>,
) -> Result<Started, Box<dyn std::error::Error>> {
    let loaded = conf_path
        .as_deref()
        .map(audio_conf::load)
        .unwrap_or_default();
    let (bridge, mut notices) = EngineBridge::try_start_with(&loaded.conf)?;
    notices.splice(0..0, loaded.warnings);
    for notice in &notices {
        eprintln!("arpeo: {notice}");
    }
    let rows = bridge
        .initial_tracks()
        .into_iter()
        .map(|t| TrackRow {
            id: t.id,
            name: t.name,
            steps: t.steps,
        })
        .collect();
    let audio = audio_info(&bridge);
    let song = song_sink(&bridge, audio.sample_rate, rack);
    let devices: Rc<dyn AudioDevices> = match (bridge.parts(), bridge.opened()) {
        (Some(parts), Some(opened)) => {
            let controller = AudioController::new(parts, opened, &loaded.conf, conf_path, notices);
            controller.check_saved_input();
            Rc::new(controller)
        }
        _ => Rc::new(MockDevices::new()),
    };
    // Misst erst, wenn der Vollbild Mixer offen ist, und bleibt über einen Neustart der
    // Ausgabe gültig (derselbe Kern).
    let loudness: Rc<dyn MasterLoudness> = Rc::new(bridge.loudness_port());
    Ok((Box::new(bridge), rows, audio, devices, song, loudness))
}

fn main() {
    // Vor allem, was Konfiguration oder Daten liest: alte rustdaw Ordner nach arpeo übernehmen.
    rustdaw_app::migrate::run_from_env();
    // Vor jedem weiteren Thread: das Ziel für PipeWire anlegen, das der Stream Thread später
    // beim Wechsel des Geräts setzt.
    rustdaw_app::stream_host::prepare_target();
    // Die installierten Plugins und die laufenden des Projekts (ADR 0057). Ein Plugin, das an einem
    // anderen Ort liegt als im Projekt, findet der Katalog an seiner Kennung.
    let catalog = Arc::new(ScannedCatalog::for_user());
    let rack = Arc::new(PluginRack::new(HostCommand::locate(), {
        let catalog = catalog.clone();
        Box::new(move |wanted| {
            let mut known = catalog.plugins().into_iter();
            known.find(|p| p.id == wanted.id).map(|p| p.path)
        })
    }));
    let (link, rows, audio, devices, (song, clip_loads), loudness): Started = if mock_requested() {
        eprintln!("arpeo: Mock Engine (kein Audio), angefordert");
        mock()
    } else {
        match real(audio_conf::default_path(), rack.clone()) {
            Ok(started) => started,
            Err(err) => {
                eprintln!("arpeo: kein Audio ({err}), die Oberflaeche nutzt die Mock Engine");
                mock()
            }
        }
    };
    // Mit der Mock Engine bleibt die Antwort im Arbeitsspeicher, die Datei des Nutzers bleibt
    // unberührt.
    let prefs: Rc<dyn Preferences> = if mock_requested() {
        Rc::new(MemoryPreferences::default())
    } else {
        Rc::new(FilePreferences::open(ui_conf::default_path()))
    };
    // Die Mock Engine meldet ein festes Tempo, ohne Dateien zu dekodieren.
    let detector: Arc<dyn TempoDetector> = if mock_requested() {
        Arc::new(FixedDetector(128.0))
    } else {
        Arc::new(AnalysisDetector)
    };
    // Der Wellenform Cache liegt im Cache Ordner des Nutzers. Die Mock Engine schreibt dort
    // nichts hin, wie bei den Einstellungen.
    let probe: Arc<dyn AudioProbe> = if mock_requested() {
        Arc::new(AnyProbe)
    } else {
        Arc::new(CachedProbe::for_user(AnyProbe))
    };
    // Die Mock Engine dekodiert keine Dateien, das Panel meldet dann, dass nichts angeschlossen ist.
    let chords: Arc<dyn ChordAnalyzer> = if mock_requested() {
        Arc::new(NoAnalyzer)
    } else {
        Arc::new(AnalysisChords)
    };
    // Sitzungs Ordner des ungespeicherten Projekts (ADR 0051): Aufnahmen, gedehnte und
    // eingefrorene Dateien landen in dessen `Audio Files`. Muss vor den Ports stehen, sie lesen
    // den Ordner beim Anlegen. Die Mock Engine legt nichts im Datenordner an.
    if !mock_requested() {
        let _ = rustdaw_app::project_dirs::start_session();
    }
    // Gedehnte Dateien liegen im Datenordner des Nutzers. Ohne ihn (kein HOME) dehnt nichts.
    let stretcher: Arc<dyn ClipStretcher> = match FileStretcher::for_user() {
        Some(s) => Arc::new(s),
        None => Arc::new(NoStretcher),
    };
    // Eingefrorene Spuren liegen ebenfalls im Datenordner. Ohne ihn friert nichts ein.
    let freezer: Arc<dyn TrackFreezer> = match FileFreezer::for_user() {
        Some(f) => Arc::new(f.with_rack(rack.clone())),
        None => Arc::new(NoFreezer),
    };
    // Export (ADR 0054). Die Mock Engine dekodiert nichts und exportiert nicht.
    let exporter: Arc<dyn Exporter> = if mock_requested() {
        Arc::new(NoExporter)
    } else {
        Arc::new(FileExporter::for_user().with_rack(rack.clone()))
    };
    // Die Suche nach Plugins liest nur den Cache und scannt auf Wunsch im Hintergrund. Die Mock
    // Engine legt keinen Cache an und scannt nichts.
    let plugins: Rc<dyn PluginPort> = if mock_requested() {
        Rc::new(NoPlugins)
    } else {
        Rc::new(UiPluginPort::new(catalog))
    };
    let plugin_instances: Rc<dyn PluginInstances> = if mock_requested() {
        Rc::new(NoInstances)
    } else {
        Rc::new(UiPluginInstances::new(rack))
    };
    // Eigene Presets der Effekte (ADR 0068), mit der Mock Engine nur im Arbeitsspeicher.
    let effect_presets: Arc<dyn EffectPresets> = match FilePresets::for_user() {
        Some(files) if !mock_requested() => Arc::new(files),
        _ => Arc::new(MemoryPresets::default()),
    };
    // Eigene Effektketten (ADR 0073), ebenso.
    let chains: Arc<dyn PresetStore<Chain>> = match FileChains::for_user() {
        Some(files) if !mock_requested() => Arc::new(files),
        _ => Arc::new(MemoryStore::default()),
    };
    // Speichern und Öffnen. Mit der Mock Engine gibt es keine Sitzungen, gespeichert wird nur, wo
    // der Nutzer es wählt.
    let mut store = FileStore::new(rustdaw_app::project_dirs::current().clone());
    // Merker und Sicherungen für die Wiederherstellung nach einem Absturz.
    if !mock_requested()
        && let Some(dir) = rustdaw_app::running::default_dir()
    {
        store = store.with_recovery(dir);
    }
    let store = Arc::new(store);
    rustdaw_ui::run_with_ports(
        link,
        rows,
        audio,
        Ports {
            store,
            probe,
            devices,
            prefs,
            detector,
            // Auch mit der Mock Engine gelesen: die Erkennung liest nur Dateien, die der
            // Nutzer selbst abgelegt hat.
            transients: Arc::new(AnalysisTransients),
            song,
            loudness,
            system_load: Rc::new(rustdaw_app::proc_load::UiSystemLoad::new()),
            clip_loads,
            chords,
            stretcher,
            freezer,
            exporter,
            // Auch mit der Mock Engine: gelesen und geschrieben wird nur, was der Nutzer wählt.
            midi: Arc::new(StandardMidi),
            plugins,
            plugin_instances,
            effect_presets,
            chains,
        },
    );
}
