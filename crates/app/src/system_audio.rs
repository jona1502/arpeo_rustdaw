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

use std::time::Duration;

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
pub fn node_of(_key: &str) -> Option<&str> {
    None
}

/// Liest die Ausgabe von `pw-dump`.
pub fn parse_pw_dump(_text: &str) -> Result<SystemNodes, String> {
    Err("noch nicht umgesetzt".to_owned())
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
pub fn run_tool(program: &str, _args: &[&str], _timeout: Duration) -> Result<String, ToolError> {
    Err(ToolError::Failed(format!(
        "{program}: noch nicht umgesetzt"
    )))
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn node_keys_round_trip_and_alsa_names_are_no_nodes() {
        let key = node_key("alsa_output.usb-Volt");
        assert_eq!(key, "pw-node:alsa_output.usb-Volt");
        assert_eq!(node_of(&key), Some("alsa_output.usb-Volt"));
        for alsa in ["default", "pipewire", "hw:CARD=Generic,DEV=0", "pw-node:"] {
            assert_eq!(node_of(alsa), None, "{alsa}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_tool_is_reported_as_missing() {
        let err = run_tool("rustdaw-gibt-es-nicht", &[], Duration::from_secs(1)).unwrap_err();
        assert_eq!(err, ToolError::Missing("rustdaw-gibt-es-nicht".into()));
        assert!(err.to_string().contains("nicht gefunden"));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_tool_that_hangs_is_stopped_after_the_timeout() {
        let start = std::time::Instant::now();
        let err = run_tool("sleep", &["10"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(err, ToolError::TimedOut("sleep".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn a_tool_that_fails_is_a_failure() {
        let err = run_tool("false", &[], Duration::from_secs(5)).unwrap_err();
        assert!(matches!(err, ToolError::Failed(_)), "{err:?}");
    }
}
