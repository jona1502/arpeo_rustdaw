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
//! Unbekannte Schlüssel im Block werden übergangen, damit eine ältere Version den Cache einer
//! neueren lesen kann. `ports` ist optional (Eingänge, Ausgänge, Kanäle des Haupt Eingangs und Ausgangs, `-` für
//! keinen). Die Ausgabe des Scanners beginnt mit [`SCAN_HEADER`] und endet mit `done`, damit eine
//! abgebrochene Ausgabe auffällt.

use std::path::PathBuf;

use crate::info::{AudioPortsSummary, PluginFormat, PluginInfo};

/// Erste Zeile der Scanner Ausgabe, mit Version des Formats.
pub const SCAN_HEADER: &str = "rustdaw-plugin-scan 1";

/// Schreibt `text` so, dass er in eine Zeile passt.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// Liest [`escape`] zurück. `None` bei einem unbekannten oder offenen Escape.
pub fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            _ => return None,
        }
    }
    Some(out)
}

/// Hängt ein Plugin als Block an `out`. Ein Pfad ohne UTF-8 wird verlustbehaftet geschrieben,
/// der Leser ersetzt ihn ohnehin durch den angefragten Pfad (siehe `scanner`).
pub fn write_plugin(out: &mut String, info: &PluginInfo) {
    out.push_str("plugin\n");
    let mut line = |key: &str, value: &str| {
        out.push_str(key);
        out.push('=');
        out.push_str(&escape(value));
        out.push('\n');
    };
    line("format", info.format.as_str());
    line("path", &info.path.to_string_lossy());
    line("id", &info.id);
    line("name", &info.name);
    line("vendor", &info.vendor);
    line("version", &info.version);
    for feature in &info.features {
        line("feature", feature);
    }
    if let Some(p) = info.audio_ports {
        let opt = |v: Option<u32>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
        line(
            "ports",
            &format!(
                "{} {} {} {}",
                p.inputs,
                p.outputs,
                opt(p.main_input_channels),
                opt(p.main_output_channels)
            ),
        );
    }
    out.push_str("end\n");
}

/// Liest einen Plugin Block nach der Zeile `plugin` bis einschließlich `end`.
pub fn read_plugin<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Result<PluginInfo, String> {
    let mut format = None;
    let mut path = None;
    let (mut id, mut name, mut vendor, mut version) = (None, None, None, None);
    let mut features = Vec::new();
    let mut audio_ports = None;
    loop {
        let line = lines.next().ok_or("Plugin ohne end")?;
        if line == "end" {
            break;
        }
        let (key, raw) = line
            .split_once('=')
            .ok_or_else(|| format!("keine schlüssel=wert Zeile: {line:?}"))?;
        let value = unescape(raw).ok_or_else(|| format!("kaputtes Escape: {line:?}"))?;
        match key {
            "format" => {
                format = Some(
                    PluginFormat::parse(&value)
                        .ok_or_else(|| format!("unbekanntes Format {value:?}"))?,
                );
            }
            "path" => path = Some(PathBuf::from(value)),
            "id" => id = Some(value),
            "name" => name = Some(value),
            "vendor" => vendor = Some(value),
            "version" => version = Some(value),
            "feature" => features.push(value),
            "ports" => audio_ports = Some(parse_ports(&value)?),
            // Unbekannte Schlüssel stammen von einer neueren Version und werden übergangen.
            _ => {}
        }
    }
    let id = id.filter(|id| !id.is_empty()).ok_or("Plugin ohne id")?;
    Ok(PluginInfo {
        format: format.ok_or("Plugin ohne format")?,
        path: path.ok_or("Plugin ohne path")?,
        name: name.unwrap_or_else(|| id.clone()),
        id,
        vendor: vendor.unwrap_or_default(),
        version: version.unwrap_or_default(),
        features,
        audio_ports,
    })
}

fn parse_ports(value: &str) -> Result<AudioPortsSummary, String> {
    let bad = || format!("kaputte ports Zeile {value:?}");
    let parts: Vec<&str> = value.split(' ').collect();
    let [inputs, outputs, main_in, main_out] = parts.as_slice() else {
        return Err(bad());
    };
    let num = |s: &str| s.parse::<u32>().map_err(|_| bad());
    let opt = |s: &str| {
        if s == "-" { Ok(None) } else { num(s).map(Some) }
    };
    Ok(AudioPortsSummary {
        inputs: num(inputs)?,
        outputs: num(outputs)?,
        main_input_channels: opt(main_in)?,
        main_output_channels: opt(main_out)?,
    })
}

/// Die vollständige Ausgabe des Scanners für eine Datei.
pub fn encode_scan(plugins: &[PluginInfo]) -> String {
    let mut out = String::new();
    out.push_str(SCAN_HEADER);
    out.push('\n');
    for info in plugins {
        write_plugin(&mut out, info);
    }
    out.push_str("done\n");
    out
}

/// Liest die Ausgabe des Scanners streng: Kopfzeile, Plugin Blöcke, `done`, sonst nichts.
pub fn decode_scan(text: &str) -> Result<Vec<PluginInfo>, String> {
    let mut lines = text.lines();
    if lines.next() != Some(SCAN_HEADER) {
        return Err("Kopfzeile fehlt".to_owned());
    }
    let mut plugins = Vec::new();
    loop {
        match lines.next() {
            Some("plugin") => plugins.push(read_plugin(&mut lines)?),
            Some("done") => break,
            Some(other) => return Err(format!("unerwartete Zeile {other:?}")),
            None => return Err("Ausgabe ohne done, abgebrochen".to_owned()),
        }
    }
    if lines.any(|l| !l.is_empty()) {
        return Err("Zeilen nach done".to_owned());
    }
    Ok(plugins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::sample;

    #[test]
    fn escape_round_trips_awkward_text() {
        for text in ["", "a=b", "zwei\nZeilen\r", "back\\slash \\n", "Ä ß 🎵"] {
            assert_eq!(unescape(&escape(text)).as_deref(), Some(text));
            assert!(!escape(text).contains('\n'));
        }
        assert_eq!(unescape("offen\\"), None);
        assert_eq!(unescape("\\x"), None);
    }

    #[test]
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
    fn unknown_keys_in_a_block_are_skipped() {
        let full = encode_scan(&[sample("a", &[])]);
        let newer = full.replace("end\n", "latency=128\nend\n");
        assert_eq!(decode_scan(&newer), decode_scan(&full));
    }

    #[test]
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
