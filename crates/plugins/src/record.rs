//! Zeilenformat für [`PluginInfo`], gemeinsam für die Ausgabe des Scanners und den Cache.
//!
//! Jede Zeile ist `schlüssel=wert`. Im Wert werden `\` als `\\`, Zeilenumbruch als `\n` und
//! Wagenrücklauf als `\r` geschrieben, damit jeder Text in eine Zeile passt. Ein Plugin steht
//! zwischen `plugin` und `end`:
//!
//! ```text
//! plugin
//! format=clap
//! path=/usr/lib/clap/x.clap
//! id=com.example.x
//! name=X
//! vendor=Example
//! version=1.0
//! feature=audio-effect
//! feature=stereo
//! ports=1 1 2 2
//! end
//! ```
//!
//! `ports` ist optional (Eingänge, Ausgänge, Kanäle des Haupt Eingangs und Ausgangs, `-` für
//! keinen). Die Ausgabe des Scanners beginnt mit [`SCAN_HEADER`] und endet mit `done`, damit eine
//! abgebrochene Ausgabe auffällt.

use crate::info::PluginInfo;

/// Erste Zeile der Scanner Ausgabe, mit Version des Formats.
pub const SCAN_HEADER: &str = "rustdaw-plugin-scan 1";

/// Schreibt `text` so, dass er in eine Zeile passt.
pub fn escape(text: &str) -> String {
    let _ = text;
    String::new()
}

/// Liest [`escape`] zurück. `None` bei einem unbekannten oder offenen Escape.
pub fn unescape(text: &str) -> Option<String> {
    let _ = text;
    None
}

/// Hängt ein Plugin als Block an `out`. Ein Pfad ohne UTF-8 wird verlustbehaftet geschrieben,
/// der Leser ersetzt ihn ohnehin durch den angefragten Pfad (siehe `scanner`).
pub fn write_plugin(out: &mut String, info: &PluginInfo) {
    let _ = (out, info);
}

/// Liest einen Plugin Block nach der Zeile `plugin` bis einschließlich `end`.
pub fn read_plugin<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Result<PluginInfo, String> {
    let _ = lines;
    Err("noch nicht umgesetzt".to_owned())
}

/// Die vollständige Ausgabe des Scanners für eine Datei.
pub fn encode_scan(plugins: &[PluginInfo]) -> String {
    let _ = plugins;
    String::new()
}

/// Liest die Ausgabe des Scanners streng: Kopfzeile, Plugin Blöcke, `done`, sonst nichts.
pub fn decode_scan(text: &str) -> Result<Vec<PluginInfo>, String> {
    let _ = text;
    Err("noch nicht umgesetzt".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::{AudioPortsSummary, sample};

    #[test]
    #[ignore = "implemented in next commit"]
    fn escape_round_trips_awkward_text() {
        for text in ["", "a=b", "zwei\nZeilen\r", "back\\slash \\n", "Ä ß 🎵"] {
            assert_eq!(unescape(&escape(text)).as_deref(), Some(text));
            assert!(!escape(text).contains('\n'));
        }
        assert_eq!(unescape("offen\\"), None);
        assert_eq!(unescape("\\x"), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn scan_output_round_trips() {
        let mut a = sample("com.example.a", &["audio-effect", "stereo"]);
        a.name = "Mit\nUmbruch = und \\".to_owned();
        a.audio_ports = Some(AudioPortsSummary {
            inputs: 2,
            outputs: 1,
            main_input_channels: Some(2),
            main_output_channels: None,
        });
        let b = sample("com.example.b", &[]);
        let text = encode_scan(&[a.clone(), b.clone()]);
        assert_eq!(decode_scan(&text), Ok(vec![a, b]));
        assert_eq!(decode_scan(&encode_scan(&[])), Ok(vec![]));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn truncated_or_foreign_output_is_refused() {
        let full = encode_scan(&[sample("a", &[])]);
        let cut = &full[..full.len() - "done\n".len()];
        assert!(decode_scan(cut).is_err());
        assert!(decode_scan("hello world\n").is_err());
        assert!(decode_scan("").is_err());
        assert!(decode_scan(&format!("{full}mehr\n")).is_err());
        let no_id = full.replace("id=a\n", "");
        assert!(decode_scan(&no_id).is_err());
        let bad_ports = full.replace("end\n", "ports=1 x - -\nend\n");
        assert!(decode_scan(&bad_ports).is_err());
    }
}
