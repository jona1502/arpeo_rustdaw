//! Die echten Audio Geräte des Systems, wie PipeWire sie kennt.
//!
//! Über cpal und ALSA sieht die app nur ALSA Namen (`default`, `pipewire`, `hw:...`), nicht die
//! Geräte, die ein Mensch kennt. PipeWire kennt sie als Knoten mit Namen und Beschreibung, etwa
//! `alsa_output.usb-...analog-stereo` mit "Volt 1 Analoges Stereo". Dieses Modul fragt sie über
//! das Programm `pw-dump` ab, das mit PipeWire kommt, und liest seine JSON Ausgabe. Eine neue
//! Abhängigkeit braucht es dafür nicht. Fehlt `pw-dump`, hängt es oder liefert es Unsinn, ist
//! das ein [`ToolError`], die app zeigt dann nur die ALSA Geräte.
//!
//! Die Abfrage startet einen Prozess und wartet auf ihn, sie läuft im Thread des
//! [`crate::stream_host::StreamHost`] und nie im Oberflächen- oder Audio Thread.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::json::{self, Json};

/// Vorsilbe der Auswahl für einen PipeWire Knoten, etwa
/// `pw-node:alsa_output.usb-Universal_Audio_Volt_1-00.analog-stereo`. ALSA kennt kein Gerät mit
/// diesem Namen, also verwechselt sie nichts mit einem ALSA Namen aus alten `audio.conf` Dateien.
pub const NODE_PREFIX: &str = "pw-node:";

/// Wie lange `pw-dump` brauchen darf.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(3);

/// Ein Gerät, wie PipeWire es kennt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// `node.name`, der feste Name des Knotens.
    pub name: String,
    /// Name für Menschen: `node.description`, sonst `node.nick`, sonst `node.name`. In einer
    /// Liste eindeutig, Doppelte bekommen " (2)", " (3)" angehängt.
    pub label: String,
}

/// Ausgaben (Sinks) und Eingänge (Sources) samt den Standardgeräten.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemNodes {
    /// Ausgabegeräte, nach Label sortiert.
    pub sinks: Vec<Node>,
    /// Eingabegeräte ohne die Monitore der Ausgaben, nach Label sortiert.
    pub sources: Vec<Node>,
    /// `node.name` des Standard Ausgabegeräts.
    pub default_sink: Option<String>,
    /// `node.name` des Standard Eingabegeräts.
    pub default_source: Option<String>,
}

impl SystemNodes {
    /// Das Ausgabegerät mit diesem `node.name`.
    pub fn sink(&self, name: &str) -> Option<&Node> {
        self.sinks.iter().find(|n| n.name == name)
    }

    /// Das Eingabegerät mit diesem `node.name`.
    pub fn source(&self, name: &str) -> Option<&Node> {
        self.sources.iter().find(|n| n.name == name)
    }
}

/// Die Auswahl für einen Knoten.
pub fn node_key(name: &str) -> String {
    format!("{NODE_PREFIX}{name}")
}

/// Der `node.name` einer Auswahl, `None` wenn sie keinen Knoten meint.
pub fn node_of(key: &str) -> Option<&str> {
    key.strip_prefix(NODE_PREFIX)
        .filter(|name| !name.is_empty())
}

/// Ob ein Knoten dieser `media.class` ein Ausgabegerät ist.
fn is_sink(class: &str) -> bool {
    matches!(class, "Audio/Sink" | "Audio/Duplex")
}

/// Ob ein Knoten dieser `media.class` ein Eingabegerät ist. Die Monitore der Ausgaben sind bei
/// PipeWire keine eigenen Knoten, sie fehlen hier von selbst.
fn is_source(class: &str) -> bool {
    matches!(
        class,
        "Audio/Source" | "Audio/Source/Virtual" | "Audio/Duplex"
    )
}

/// Der Name eines Standardgeräts aus einem Eintrag der Metadaten `default`. Der Wert ist ein
/// Objekt `{"name": ...}`, ältere Versionen von `pw-dump` schreiben ihn als JSON Text.
fn default_name(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => json::parse(text).ok().as_ref().and_then(default_name),
        other => other.get("name").and_then(Json::as_str).map(str::to_owned),
    }
}

/// Sortiert nach Label und macht gleiche Labels mit " (2)", " (3)" eindeutig.
fn finish(mut nodes: Vec<Node>) -> Vec<Node> {
    nodes.sort_by_cached_key(|n| (n.label.to_lowercase(), n.name.clone()));
    let mut seen: Vec<(String, usize)> = Vec::new();
    for node in &mut nodes {
        match seen.iter_mut().find(|(label, _)| *label == node.label) {
            Some((_, count)) => {
                *count += 1;
                node.label = format!("{} ({count})", node.label);
            }
            None => seen.push((node.label.clone(), 1)),
        }
    }
    nodes
}

/// Liest die Ausgabe von `pw-dump`: eine Liste von Objekten, davon die Knoten der Audio
/// Geräte und die Metadaten `default` mit den Standardgeräten. Alles andere wird übergangen.
pub fn parse_pw_dump(text: &str) -> Result<SystemNodes, String> {
    let root = json::parse(text)?;
    let objects = root
        .as_array()
        .ok_or_else(|| "pw-dump liefert keine Liste".to_owned())?;
    let mut sinks = Vec::new();
    let mut sources = Vec::new();
    let mut nodes = SystemNodes::default();
    for object in objects {
        match object.get("type").and_then(Json::as_str) {
            Some("PipeWire:Interface:Node") => {
                let Some(props) = object.get("info").and_then(|i| i.get("props")) else {
                    continue;
                };
                let text = |key: &str| {
                    props
                        .get(key)
                        .and_then(Json::as_str)
                        .filter(|s| !s.trim().is_empty())
                };
                let (Some(class), Some(name)) = (text("media.class"), text("node.name")) else {
                    continue;
                };
                let label = text("node.description")
                    .or_else(|| text("node.nick"))
                    .unwrap_or(name)
                    .to_owned();
                let node = Node {
                    name: name.to_owned(),
                    label,
                };
                if is_sink(class) {
                    sinks.push(node.clone());
                }
                if is_source(class) {
                    sources.push(node);
                }
            }
            Some("PipeWire:Interface:Metadata") => {
                let is_default = object
                    .get("props")
                    .and_then(|p| p.get("metadata.name"))
                    .and_then(Json::as_str)
                    == Some("default");
                if !is_default {
                    continue;
                }
                for entry in object
                    .get("metadata")
                    .and_then(Json::as_array)
                    .unwrap_or_default()
                {
                    let target = match entry.get("key").and_then(Json::as_str) {
                        Some("default.audio.sink") => &mut nodes.default_sink,
                        Some("default.audio.source") => &mut nodes.default_source,
                        _ => continue,
                    };
                    if let Some(name) = entry.get("value").and_then(default_name) {
                        *target = Some(name);
                    }
                }
            }
            _ => {}
        }
    }
    nodes.sinks = finish(sinks);
    nodes.sources = finish(sources);
    Ok(nodes)
}

/// Warum ein Hilfsprogramm nichts geliefert hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// Das Programm gibt es nicht.
    Missing(String),
    /// Es lief nicht in der Zeit und wurde beendet.
    TimedOut(String),
    /// Es lief, endete aber mit Fehler oder lieferte Unbrauchbares.
    Failed(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Missing(program) => write!(f, "{program} nicht gefunden"),
            ToolError::TimedOut(program) => write!(f, "{program} antwortet nicht"),
            ToolError::Failed(reason) => f.write_str(reason),
        }
    }
}

/// Startet `program` mit `args`, wartet höchstens `timeout` und liefert die Standardausgabe.
/// Danach wird es beendet. Die Fehlerausgabe wird verworfen.
pub fn run_tool(program: &str, args: &[&str], timeout: Duration) -> Result<String, ToolError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => ToolError::Missing(program.to_owned()),
            _ => ToolError::Failed(format!("{program} startet nicht: {err}")),
        })?;
    // Ein eigener Thread leert die Pipe, sonst bliebe ein Programm mit großer Ausgabe hängen,
    // sobald ihr Puffer voll ist. Er endet, wenn das Programm endet oder beendet wird.
    let mut stdout = child.stdout.take();
    let reader = std::thread::Builder::new()
        .name("rustdaw-tool".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            if let Some(pipe) = stdout.as_mut() {
                let _ = pipe.read_to_end(&mut out);
            }
            out
        })
        .map_err(|err| ToolError::Failed(format!("{program}: {err}")))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(ToolError::TimedOut(program.to_owned()));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(ToolError::Failed(format!("{program}: {err}")));
            }
        }
    };
    let out = reader
        .join()
        .map_err(|_| ToolError::Failed(format!("{program}: Ausgabe nicht lesbar")))?;
    if !status.success() {
        return Err(ToolError::Failed(format!("{program} endete mit {status}")));
    }
    String::from_utf8(out).map_err(|_| ToolError::Failed(format!("{program} liefert kein UTF-8")))
}

/// Fragt PipeWire über `pw-dump` ab.
pub fn query() -> Result<SystemNodes, ToolError> {
    let text = run_tool("pw-dump", &[], QUERY_TIMEOUT)?;
    parse_pw_dump(&text).map_err(ToolError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gekürzte Ausgabe von `pw-dump` auf einem Rechner mit USB Interface, HDMI und Webcam,
    /// dazu ein Stream, ein Gerät ohne Beschreibung, ein Doppel und Objekte anderer Art.
    const DUMP: &str = r#"[
      { "id": 0, "type": "PipeWire:Interface:Core", "info": { "props": {} } },
      { "id": 39, "type": "PipeWire:Interface:Metadata", "props": { "metadata.name": "default" },
        "metadata": [
          { "subject": 0, "key": "default.configured.audio.sink", "type": "Spa:String:JSON",
            "value": { "name": "alsa_output.pci-0000_0a_00.1.hdmi-stereo" } },
          { "subject": 0, "key": "default.audio.sink", "type": "Spa:String:JSON",
            "value": { "name": "alsa_output.usb-Universal_Audio_Volt_1-00.analog-stereo" } },
          { "subject": 0, "key": "default.audio.source", "type": "Spa:String:JSON",
            "value": "{\"name\":\"alsa_input.usb-Universal_Audio_Volt_1-00.analog-stereo\"}" },
          { "subject": 94, "key": "target.node", "type": "Spa:Id", "value": -1 }
        ] },
      { "id": 40, "type": "PipeWire:Interface:Metadata", "props": { "metadata.name": "settings" },
        "metadata": [ { "subject": 0, "key": "default.audio.sink", "value": { "name": "falsch" } } ] },
      { "id": 69, "type": "PipeWire:Interface:Node", "info": { "state": "suspended", "props": {
          "media.class": "Audio/Sink",
          "node.description": "Navi 31 HDMI/DP Audio Digitales Stereo (HDMI) [CQ32G4]",
          "node.name": "alsa_output.pci-0000_0a_00.1.hdmi-stereo", "node.nick": "CQ32G4" } } },
      { "id": 45, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Sink", "node.description": "Volt 1 Analoges Stereo",
          "node.name": "alsa_output.usb-Universal_Audio_Volt_1-00.analog-stereo" } } },
      { "id": 66, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Source", "node.description": "Volt 1 Analoges Stereo",
          "node.name": "alsa_input.usb-Universal_Audio_Volt_1-00.analog-stereo" } } },
      { "id": 67, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Source", "node.nick": "HD Webcam eMeet C960",
          "node.name": "alsa_input.usb-EMEET_HD_Webcam-02.analog-stereo" } } },
      { "id": 80, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Source/Virtual", "node.name": "effect_input.rnnoise" } } },
      { "id": 81, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Sink", "node.description": "Volt 1 Analoges Stereo",
          "node.name": "alsa_output.usb-Universal_Audio_Volt_1-01.analog-stereo" } } },
      { "id": 94, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Stream/Output/Audio", "node.name": "alsa_playback.gui" } } },
      { "id": 95, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Video/Source", "node.name": "v4l2_input.pci" } } },
      { "id": 96, "type": "PipeWire:Interface:Node", "info": null },
      { "id": 97, "type": "PipeWire:Interface:Node", "info": { "props": {
          "media.class": "Audio/Sink", "node.description": "ohne Namen" } } }
    ]"#;

    #[test]
    fn sinks_and_sources_get_friendly_unique_labels_sorted() {
        let nodes = parse_pw_dump(DUMP).unwrap();
        let sinks: Vec<(&str, &str)> = nodes
            .sinks
            .iter()
            .map(|n| (n.label.as_str(), n.name.as_str()))
            .collect();
        assert_eq!(
            sinks,
            [
                (
                    "Navi 31 HDMI/DP Audio Digitales Stereo (HDMI) [CQ32G4]",
                    "alsa_output.pci-0000_0a_00.1.hdmi-stereo"
                ),
                (
                    "Volt 1 Analoges Stereo",
                    "alsa_output.usb-Universal_Audio_Volt_1-00.analog-stereo"
                ),
                (
                    "Volt 1 Analoges Stereo (2)",
                    "alsa_output.usb-Universal_Audio_Volt_1-01.analog-stereo"
                ),
            ]
        );
        let sources: Vec<&str> = nodes.sources.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(
            sources,
            [
                "effect_input.rnnoise",
                "HD Webcam eMeet C960",
                "Volt 1 Analoges Stereo"
            ]
        );
    }

    #[test]
    fn defaults_come_from_the_default_metadata_as_object_or_json_text() {
        let nodes = parse_pw_dump(DUMP).unwrap();
        assert_eq!(
            nodes.default_sink.as_deref(),
            Some("alsa_output.usb-Universal_Audio_Volt_1-00.analog-stereo")
        );
        assert_eq!(
            nodes.default_source.as_deref(),
            Some("alsa_input.usb-Universal_Audio_Volt_1-00.analog-stereo")
        );
        assert!(
            nodes
                .sink("alsa_output.pci-0000_0a_00.1.hdmi-stereo")
                .is_some()
        );
        assert!(nodes.source("alsa_playback.gui").is_none());
    }

    #[test]
    fn an_empty_dump_has_no_devices_and_no_defaults() {
        assert_eq!(parse_pw_dump("[]").unwrap(), SystemNodes::default());
    }

    #[test]
    fn a_dump_that_is_no_list_is_an_error() {
        assert!(parse_pw_dump("").is_err());
        assert!(parse_pw_dump("{\"type\": 1}").is_err());
        assert!(parse_pw_dump("kaputt").is_err());
    }

    #[test]
    fn node_keys_round_trip_and_alsa_names_are_no_nodes() {
        let key = node_key("alsa_output.usb-Volt");
        assert_eq!(key, "pw-node:alsa_output.usb-Volt");
        assert_eq!(node_of(&key), Some("alsa_output.usb-Volt"));
        for alsa in ["default", "pipewire", "hw:CARD=Generic,DEV=0", "pw-node:"] {
            assert_eq!(node_of(alsa), None, "{alsa}");
        }
    }

    #[test]
    fn a_missing_tool_is_reported_as_missing() {
        let err = run_tool("rustdaw-gibt-es-nicht", &[], Duration::from_secs(1)).unwrap_err();
        assert_eq!(err, ToolError::Missing("rustdaw-gibt-es-nicht".into()));
        assert!(err.to_string().contains("nicht gefunden"));
    }

    #[test]
    fn a_tool_that_hangs_is_stopped_after_the_timeout() {
        let start = std::time::Instant::now();
        let err = run_tool("sleep", &["10"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(err, ToolError::TimedOut("sleep".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_tool_delivers_its_whole_output_even_when_it_is_large() {
        // Größer als der Puffer einer Pipe, wie die Ausgabe von pw-dump.
        let out = run_tool(
            "head",
            &["-c", "300000", "/dev/zero"],
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(out.len(), 300_000);
    }

    #[test]
    fn a_tool_that_fails_is_a_failure() {
        let err = run_tool("false", &[], Duration::from_secs(5)).unwrap_err();
        assert!(matches!(err, ToolError::Failed(_)), "{err:?}");
    }
}
