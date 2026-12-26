//! Gemerkte Audio Auswahl in `$XDG_CONFIG_HOME/arpeo/audio.conf`.
//!
//! Eine einfache Schlüssel=Wert Datei, nur mit `std`: `output`, `input`, `sample_rate`,
//! `buffer`, `input_channels` (`mono1`, `stereo1`, …) und `midi_input` (Name des MIDI Eingangs). Sie enthält nur Gerätenamen und
//! Zahlen. Gelesen wird beim Start, geschrieben nach einem erfolgreichen Anwenden, beides im Oberflächen Thread und nie im Audio Thread.
//! Eine kaputte Datei ergibt die Voreinstellung und eine Warnung, nie einen Fehler.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::input_channels::InputChannels;

/// Die gemerkte Auswahl. `None` heißt Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioConf {
    /// Name des Ausgabegeräts.
    pub output: Option<String>,
    /// Name des Eingabegeräts.
    pub input: Option<String>,
    /// Sample Rate in Hz.
    pub sample_rate: Option<u32>,
    /// Feste Puffergröße in Samples.
    pub buffer: Option<u32>,
    /// Welche Eingangskanäle aufgenommen und mitgehört werden. `None` heißt Voreinstellung
    /// (Mono 1 bei einem Kanal, sonst Stereo 1+2).
    pub input_channels: Option<InputChannels>,
    /// Name des MIDI Eingangs (ohne Adresse, siehe `midi_input::stable_name`). `None` heißt aus.
    pub midi_input: Option<String>,
}

/// Eine gelesene Konfiguration samt Warnungen über Zeilen, die nicht zu gebrauchen waren.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Was sich lesen ließ.
    pub conf: AudioConf,
    /// Eine Warnung je unbrauchbare Zeile oder für die ganze Datei.
    pub warnings: Vec<String>,
}

/// Liest den Inhalt einer Datei. Unbekannte Schlüssel und Kommentare (`#`) werden übergangen,
/// unbrauchbare Zeilen ergeben eine Warnung, der Rest bleibt gültig. Der letzte von mehreren
/// gleichen Schlüsseln gilt.
pub fn parse(text: &str) -> Loaded {
    let mut loaded = Loaded::default();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            loaded.warnings.push(format!(
                "audio.conf Zeile {}: kein Schlüssel=Wert, übergangen",
                number + 1
            ));
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let conf = &mut loaded.conf;
        match key {
            "output" => conf.output = device_value(value),
            "input" => conf.input = device_value(value),
            "midi_input" => conf.midi_input = (!value.is_empty()).then(|| value.to_owned()),
            "sample_rate" | "buffer" => match number_value(value) {
                Some(n) => {
                    if key == "buffer" {
                        conf.buffer = n;
                    } else {
                        conf.sample_rate = n;
                    }
                }
                None => loaded.warnings.push(format!(
                    "audio.conf Zeile {}: \"{key}\" braucht eine Zahl größer 0, übergangen",
                    number + 1
                )),
            },
            "input_channels" => {
                if value.is_empty() {
                    conf.input_channels = None;
                } else if let Some(sel) = InputChannels::from_key(value) {
                    conf.input_channels = Some(sel);
                } else {
                    loaded.warnings.push(format!(
                        "audio.conf Zeile {}: \"input_channels\" kennt \"{value}\" nicht, übergangen",
                        number + 1
                    ));
                }
            }
            // Schlüssel späterer Versionen sind kein Fehler.
            _ => {}
        }
    }
    loaded
}

/// Name des Systemstandards, wie ALSA und die Geräteliste ihn nennen.
pub const SYSTEM_DEFAULT: &str = "default";

/// Ein Gerätename, leer heißt Standard. Die ALSA Geräte `pipewire` und `pulse` leiten wie
/// `default` an das Standardgerät von PipeWire oder PulseAudio weiter, ältere Versionen haben
/// sie gespeichert. Sie werden als `default` gelesen, das Fenster zeigt sie dann als
/// Systemstandard mit dem Namen des Geräts.
fn device_value(value: &str) -> Option<String> {
    match value {
        "" => None,
        "pipewire" | "pulse" => Some(SYSTEM_DEFAULT.to_owned()),
        other => Some(other.to_owned()),
    }
}

/// Ein Zahlen Wert: leer heißt Standard (`Some(None)`), eine Zahl größer 0 ist gültig
/// (`Some(Some(n))`), alles andere ist unbrauchbar (`None`).
fn number_value(value: &str) -> Option<Option<u32>> {
    if value.is_empty() {
        return Some(None);
    }
    value.parse::<u32>().ok().filter(|&n| n > 0).map(Some)
}

/// Der Inhalt der Datei für `conf`. Zeilenumbrüche in Namen werden zu Leerzeichen.
pub fn render(conf: &AudioConf) -> String {
    let mut out = String::from("# Arpeo Audio Auswahl, leer heißt Standard\n");
    let mut line = |key: &str, value: Option<String>| {
        out.push_str(key);
        out.push('=');
        out.push_str(&value.unwrap_or_default());
        out.push('\n');
    };
    let one_line = |s: &String| s.replace(['\n', '\r'], " ");
    line("output", conf.output.as_ref().map(one_line));
    line("input", conf.input.as_ref().map(one_line));
    line("sample_rate", conf.sample_rate.map(|n| n.to_string()));
    line("buffer", conf.buffer.map(|n| n.to_string()));
    line("input_channels", conf.input_channels.map(|c| c.key()));
    line("midi_input", conf.midi_input.as_ref().map(one_line));
    out
}

/// Der Inhalt der Datei für `conf` auf der Grundlage von `existing`, dem bisherigen Inhalt:
/// Kommentare, Leerzeilen und unbekannte Schlüssel bleiben stehen, die bekannten Schlüssel
/// werden an ihrer Stelle ersetzt, fehlende hinten angehängt.
pub fn render_onto(existing: &str, conf: &AudioConf) -> String {
    if existing.trim().is_empty() {
        return render(conf);
    }
    let fresh = render(conf);
    let known: Vec<(&str, &str)> = fresh
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    let mut written: Vec<&str> = Vec::new();
    let mut out = String::new();
    for raw in existing.lines() {
        let key = raw
            .trim()
            .split_once('=')
            .filter(|_| !raw.trim_start().starts_with('#'))
            .map(|(key, _)| key.trim());
        match key.and_then(|key| known.iter().find(|(k, _)| *k == key)) {
            Some((key, value)) => {
                // Doppelte Zeilen eines bekannten Schlüssels fallen weg, sonst gälte die letzte.
                if !written.contains(key) {
                    written.push(key);
                    out.push_str(&format!("{key}={value}\n"));
                }
            }
            None => {
                out.push_str(raw);
                out.push('\n');
            }
        }
    }
    for (key, value) in &known {
        if !written.contains(key) {
            out.push_str(&format!("{key}={value}\n"));
        }
    }
    out
}

/// Pfad der Datei: `$XDG_CONFIG_HOME/arpeo/audio.conf`, sonst `~/.config/arpeo/audio.conf`.
/// Ein relativer oder leerer `xdg` Wert gilt nicht (XDG Spezifikation). `None`, wenn beides fehlt.
pub fn conf_path(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("arpeo").join("audio.conf"))
}

/// [`conf_path`] aus der Umgebung des Prozesses.
pub fn default_path() -> Option<PathBuf> {
    conf_path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Liest die Datei. Fehlt sie, ist das die Voreinstellung ohne Warnung. Lässt sie sich nicht
/// lesen oder ist sie kein Text, ist es die Voreinstellung mit einer Warnung.
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Loaded::default(),
        Err(err) => Loaded {
            conf: AudioConf::default(),
            warnings: vec![format!(
                "audio.conf ({}) nicht lesbar: {err}",
                path.display()
            )],
        },
    }
}

/// Schreibt die Datei atomar mit Rechten 0600 und legt den Ordner mit 0700 an, siehe
/// [`rustdaw_plugins::private_fs::write_atomic`]. Fremde Zeilen der Datei bleiben erhalten.
pub fn save(path: &Path, conf: &AudioConf) -> std::io::Result<()> {
    // Eine Datei, die sich nicht lesen lässt, wird ersetzt wie bisher.
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    rustdaw_plugins::private_fs::write_atomic(path, render_onto(&existing, conf).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Temporärer Ordner, der beim Verwerfen gelöscht wird.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("arpeo-conf-{}-{name}", std::process::id()));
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

    fn full() -> AudioConf {
        AudioConf {
            output: Some("HDA Intel PCH: ALC1220 Analog (hw:0,0)".into()),
            input: Some("USB Mikro = Tisch".into()),
            sample_rate: Some(44_100),
            buffer: Some(256),
            input_channels: Some(InputChannels::Mono(1)),
            midi_input: Some("Keystation 49:Keystation 49 MIDI 1".into()),
        }
    }

    #[test]
    fn the_midi_input_round_trips_and_empty_means_off() {
        let conf = full();
        assert_eq!(parse(&render(&conf)).conf.midi_input, conf.midi_input);
        assert_eq!(parse("midi_input=\n").conf.midi_input, None);
        assert_eq!(parse("output=x\n").conf.midi_input, None);
        assert_eq!(
            parse("midi_input = Pad = 2\n").conf.midi_input.as_deref(),
            Some("Pad = 2")
        );
    }

    #[test]
    fn render_onto_replaces_the_midi_input_line_in_place() {
        let old = "# mein Kommentar\nmidi_input=Alt\ninput=Mikro\n";
        let conf = AudioConf {
            midi_input: Some("Neu".into()),
            input: Some("Mikro".into()),
            ..AudioConf::default()
        };
        let out = render_onto(old, &conf);
        assert!(
            out.starts_with("# mein Kommentar\nmidi_input=Neu\ninput=Mikro\n"),
            "{out}"
        );
        assert_eq!(out.matches("midi_input").count(), 1);
    }

    #[test]
    fn input_channels_round_trip_through_the_file() {
        for sel in InputChannels::options(4) {
            let conf = AudioConf {
                input_channels: Some(sel),
                ..AudioConf::default()
            };
            let text = render(&conf);
            assert!(
                text.contains(&format!("input_channels={}\n", sel.key())),
                "{text}"
            );
            let loaded = parse(&text);
            assert_eq!(loaded.conf, conf);
            assert!(loaded.warnings.is_empty());
        }
    }

    #[test]
    fn an_empty_or_missing_input_channels_value_means_default() {
        let loaded = parse("input_channels=\n");
        assert_eq!(loaded.conf.input_channels, None);
        assert!(loaded.warnings.is_empty());
        assert_eq!(parse("output=x\n").conf.input_channels, None);
    }

    #[test]
    fn a_bad_input_channels_value_warns_and_keeps_the_rest() {
        let loaded = parse("input=Mikro\ninput_channels=quad9\n");
        assert_eq!(loaded.conf.input_channels, None);
        assert_eq!(loaded.conf.input.as_deref(), Some("Mikro"));
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        assert!(loaded.warnings[0].contains("input_channels"));
    }

    #[test]
    fn render_onto_replaces_the_input_channels_line_in_place() {
        let conf = AudioConf {
            input_channels: Some(InputChannels::Stereo(0)),
            ..AudioConf::default()
        };
        let out = render_onto("# mein Kommentar\ninput_channels=mono1\nfoo=bar\n", &conf);
        assert!(out.contains("# mein Kommentar\n"));
        assert!(out.contains("foo=bar\n"));
        assert_eq!(out.matches("input_channels=").count(), 1);
        assert_eq!(
            parse(&out).conf.input_channels,
            Some(InputChannels::Stereo(0))
        );
    }

    #[test]
    fn render_then_parse_gives_the_same_conf() {
        let loaded = parse(&render(&full()));
        assert_eq!(loaded.conf, full());
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn an_empty_conf_renders_only_comments_or_nothing_and_parses_back() {
        let loaded = parse(&render(&AudioConf::default()));
        assert_eq!(loaded.conf, AudioConf::default());
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn values_may_contain_equals_signs_and_keep_inner_spaces() {
        let loaded = parse("output = a=b  c \ninput=\nbuffer=64\n");
        assert_eq!(loaded.conf.output.as_deref(), Some("a=b  c"));
        assert_eq!(loaded.conf.input, None);
        assert_eq!(loaded.conf.buffer, Some(64));
    }

    #[test]
    fn comments_blank_lines_and_unknown_keys_are_ignored_quietly() {
        let loaded = parse("# Kommentar\n\nfarbe=rot\nsample_rate=48000\r\n");
        assert_eq!(loaded.conf.sample_rate, Some(48_000));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn bad_lines_warn_and_the_rest_stays_valid() {
        let loaded = parse(
            "output=Intern\nkaputt ohne gleichheitszeichen\nsample_rate=viel\nbuffer=0\nbuffer=-5\ninput=Mikro\n",
        );
        assert_eq!(loaded.conf.output.as_deref(), Some("Intern"));
        assert_eq!(loaded.conf.input.as_deref(), Some("Mikro"));
        assert_eq!(loaded.conf.sample_rate, None);
        assert_eq!(loaded.conf.buffer, None);
        assert_eq!(loaded.warnings.len(), 4, "{:?}", loaded.warnings);
    }

    #[test]
    fn the_last_of_equal_keys_wins() {
        let loaded = parse("buffer=64\nbuffer=128\n");
        assert_eq!(loaded.conf.buffer, Some(128));
    }

    #[test]
    fn newlines_in_names_cannot_inject_keys() {
        let evil = AudioConf {
            output: Some("Gerät\nbuffer=1".into()),
            ..AudioConf::default()
        };
        let loaded = parse(&render(&evil));
        assert_eq!(loaded.conf.buffer, None);
        assert_eq!(loaded.conf.output.as_deref(), Some("Gerät buffer=1"));
    }

    #[cfg(unix)]
    #[test]
    fn path_prefers_an_absolute_xdg_dir_then_home() {
        let p = conf_path(Some(OsStr::new("/x/cfg")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/x/cfg/arpeo/audio.conf")));
        let p = conf_path(None, Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/arpeo/audio.conf")));
        // Relativ oder leer gilt nicht, sagt die Spezifikation.
        let p = conf_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/arpeo/audio.conf")));
        let p = conf_path(Some(OsStr::new("")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/arpeo/audio.conf")));
        assert_eq!(conf_path(None, None), None);
        assert_eq!(conf_path(None, Some(OsStr::new(""))), None);
    }

    #[test]
    fn save_creates_the_folder_and_load_reads_it_back() {
        let dir = TempDir::new("roundtrip");
        let path = dir.0.join("neu").join("arpeo").join("audio.conf");
        save(&path, &full()).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.conf, full());
        assert!(loaded.warnings.is_empty());
        // Überschreiben ersetzt, es bleibt keine Nebendatei.
        let other = AudioConf {
            buffer: Some(64),
            ..AudioConf::default()
        };
        save(&path, &other).unwrap();
        assert_eq!(load(&path).conf, other);
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1);
    }

    #[test]
    fn a_missing_file_is_the_default_without_a_warning() {
        let dir = TempDir::new("missing");
        let loaded = load(&dir.0.join("gibt-es-nicht.conf"));
        assert_eq!(loaded, Loaded::default());
    }

    #[test]
    fn a_binary_file_is_the_default_with_a_warning() {
        let dir = TempDir::new("binary");
        let path = dir.0.join("audio.conf");
        std::fs::write(&path, [0xff, 0xfe, 0x00, 0x80, 0xc3]).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.conf, AudioConf::default());
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn a_directory_instead_of_a_file_is_the_default_with_a_warning() {
        let dir = TempDir::new("isdir");
        let loaded = load(&dir.0);
        assert_eq!(loaded.conf, AudioConf::default());
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn a_half_broken_file_keeps_its_good_lines() {
        let dir = TempDir::new("half");
        let path = dir.0.join("audio.conf");
        std::fs::write(&path, "output=Intern\n\u{0}\u{0}müll müll\nbuffer=128\n").unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.conf.output.as_deref(), Some("Intern"));
        assert_eq!(loaded.conf.buffer, Some(128));
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn pipewire_and_pulse_are_read_as_the_system_default() {
        let loaded = parse("output=pipewire\ninput=pulse\n");
        assert_eq!(loaded.conf.output.as_deref(), Some("default"));
        assert_eq!(loaded.conf.input.as_deref(), Some("default"));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn node_keys_and_other_alsa_names_are_kept() {
        let loaded = parse("output=pw-node:alsa_output.usb-Volt\ninput=sysdefault:CARD=C960\n");
        assert_eq!(
            loaded.conf.output.as_deref(),
            Some("pw-node:alsa_output.usb-Volt")
        );
        assert_eq!(loaded.conf.input.as_deref(), Some("sysdefault:CARD=C960"));
    }

    #[test]
    fn render_onto_keeps_comments_and_unknown_keys_and_replaces_known_ones_in_place() {
        let existing = "# von Hand\noutput=default\nfarbe=rot\n\n# Puffer\nbuffer=64\nbuffer=32\nzukunft = 1\n";
        let conf = AudioConf {
            output: Some("pw-node:alsa_output.usb-Volt".into()),
            input: None,
            sample_rate: Some(48_000),
            buffer: Some(128),
            input_channels: None,
            midi_input: None,
        };
        assert_eq!(
            render_onto(existing, &conf),
            "# von Hand\noutput=pw-node:alsa_output.usb-Volt\nfarbe=rot\n\n# Puffer\nbuffer=128\nzukunft = 1\ninput=\nsample_rate=48000\ninput_channels=\nmidi_input=\n"
        );
        assert_eq!(parse(&render_onto(existing, &conf)).conf, conf);
    }

    #[test]
    fn render_onto_nothing_is_the_plain_file() {
        assert_eq!(render_onto("", &full()), render(&full()));
        assert_eq!(render_onto("  \n", &full()), render(&full()));
    }

    #[test]
    fn save_keeps_the_unknown_lines_of_the_file() {
        let dir = TempDir::new("keep");
        let path = dir.0.join("audio.conf");
        std::fs::write(&path, "# meins\nfarbe=rot\noutput=pipewire\n").unwrap();
        save(&path, &full()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# meins\nfarbe=rot\noutput="), "{text}");
        assert_eq!(load(&path).conf, full());
    }

    #[test]
    fn parallel_saves_never_fail_and_leave_a_valid_file() {
        let dir = TempDir::new("parallel-save");
        let path = dir.0.join("arpeo/audio.conf");
        std::thread::scope(|s| {
            for _ in 0..4 {
                let path = &path;
                s.spawn(move || {
                    for _ in 0..200 {
                        save(path, &full()).unwrap();
                        let loaded = load(path);
                        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
                        assert_eq!(loaded.conf, full());
                    }
                });
            }
        });
    }

    #[cfg(unix)]
    #[test]
    fn save_makes_the_file_0600_and_the_new_folder_0700() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("perms");
        let path = dir.0.join("arpeo/audio.conf");
        save(&path, &full()).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
}
