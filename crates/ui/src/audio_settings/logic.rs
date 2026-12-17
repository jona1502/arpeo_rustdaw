//! Auswahl, Rückfall auf Standardwerte und Latenz der Audio Einstellungen, ohne gpui.

use super::devices::{AudioSelection, DeviceCaps, DeviceList, StreamTiming};
use crate::chrome::AudioInfo;

/// Die Puffergrößen, die das Fenster anbietet. 16, 32 und 64 stehen immer da (siehe
/// [`ALWAYS_BUFFERS`]), die größeren nur, soweit das Gerät sie kann.
pub const COMMON_BUFFERS: [u32; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];

/// Die Größen, die jedes Gerät angeboten bekommt, auch ohne bekannten Bereich. Ob ein Gerät
/// sie wirklich läuft, zeigt sich beim Öffnen: die app fällt Stufe für Stufe auf die nächste
/// Größe zurück, wenn keine Blöcke ankommen.
pub const ALWAYS_BUFFERS: [u32; 3] = [16, 32, 64];

/// Ab dieser Größe gilt ein Puffer nicht mehr als experimentell.
pub const SAFE_BUFFER: u32 = 64;

/// Latenz eines Puffers in Millisekunden. `None` bei Rate 0 oder Puffer 0.
pub fn latency_ms(buffer: u32, rate: u32) -> Option<f64> {
    if buffer == 0 || rate == 0 {
        return None;
    }
    Some(f64::from(buffer) * 1000.0 / f64::from(rate))
}

/// Latenz als Text, etwa "128 samples · 2,7 ms". Ohne feste Größe steht "Standard des
/// Treibers", ohne Rate fehlt der Wert in Millisekunden.
pub fn latency_text(buffer: Option<u32>, rate: Option<u32>) -> String {
    let Some(frames) = buffer.filter(|&n| n > 0) else {
        return "Standard des Treibers".to_owned();
    };
    let ms = latency_ms(frames, rate.unwrap_or(0)).map_or_else(
        || "\u{2013}".to_owned(),
        |ms| format!("{ms:.1} ms").replace('.', ","),
    );
    format!("{frames} samples \u{b7} {ms}")
}

/// Die Kanalwahl eines Geräts mit `device_channels` Eingängen als (Schlüssel, Text): Mono je
/// Eingang, dann Stereo Paare. Die Schlüssel (`mono1`, `stereo1`, …) liest die app aus
/// `audio.conf`.
pub fn channel_choices(device_channels: u16) -> Vec<(String, String)> {
    let monos = (1..=device_channels).map(|n| (format!("mono{n}"), format!("Mono Eingang {n}")));
    let pairs = (0..device_channels / 2).map(|p| {
        let first = 2 * p + 1;
        (
            format!("stereo{first}"),
            format!("Stereo {first}+{}", first + 1),
        )
    });
    monos.chain(pairs).collect()
}

/// Der Schlüssel der Voreinstellung: Mono 1 bei einem Eingang, sonst Stereo 1+2.
pub fn default_channel_key(device_channels: u16) -> String {
    if device_channels == 1 {
        "mono1"
    } else {
        "stereo1"
    }
    .to_owned()
}

/// Wie viele Eingänge das Gerät hat, als Text für das Fenster.
pub fn channels_text(device_channels: u16) -> String {
    match device_channels {
        0 => "Eingänge des Geräts unbekannt".to_owned(),
        1 => "Das Gerät hat 1 Eingang".to_owned(),
        n => format!("Das Gerät hat {n} Eingänge"),
    }
}

/// Die Eingänge eines Geräts: die größte Kanalzahl, 0 ohne Angabe.
pub fn input_count(device: &DeviceCaps) -> u16 {
    device.channels.iter().copied().max().unwrap_or(0)
}

/// Messung des laufenden Streams als Text, etwa "Block 64 · Ausgabe 3,3 ms". Fehlt ein Teil,
/// steht nur der andere da, fehlt beides, ein Strich.
pub fn timing_text(timing: Option<StreamTiming>) -> String {
    let timing = timing.unwrap_or_default();
    let block = timing.block.map(|frames| format!("Block {frames}"));
    let delay = timing.output_delay.map(|d| {
        let ms = d.as_secs_f64() * 1000.0;
        format!("Ausgabe {ms:.1} ms").replace('.', ",")
    });
    match (block, delay) {
        (Some(block), Some(delay)) => format!("{block} \u{b7} {delay}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => "\u{2013}".to_owned(),
    }
}

/// Zähler der Aussetzer als Text. `None` heißt: wird nicht gezählt.
pub fn dropout_text(count: Option<u32>) -> String {
    count.map_or_else(|| "\u{2013}".to_owned(), |n| n.to_string())
}

/// Sample Rate als Text wie in der Titelleiste, etwa "48 kHz" oder "44.1 kHz".
pub fn rate_text(rate: u32) -> String {
    AudioInfo {
        host: String::new(),
        sample_rate: rate,
        buffer: None,
    }
    .sample_rate_text()
    .unwrap_or_else(|| "\u{2013}".to_owned())
}

/// Name für die Liste: gekürzt auf `max` Zeichen mit "…", das Standardgerät mit Zusatz.
pub fn display_name(name: &str, is_default: bool, max: usize) -> String {
    let shown = if name.chars().count() > max {
        let keep = max.saturating_sub(1);
        let mut cut: String = name.chars().take(keep).collect();
        cut.push('\u{2026}');
        cut
    } else {
        name.to_owned()
    };
    if is_default {
        format!("{shown} (Standard)")
    } else {
        shown
    }
}

/// Die Puffergrößen aus [`COMMON_BUFFERS`]: immer [`ALWAYS_BUFFERS`], dazu die größeren, die
/// der Bereich des Geräts enthält. Ohne bekannten Bereich bleiben nur die immer angebotenen.
pub fn offered_buffers(caps: &DeviceCaps) -> Vec<u32> {
    COMMON_BUFFERS
        .into_iter()
        .filter(|n| {
            ALWAYS_BUFFERS.contains(n)
                || caps
                    .buffer
                    .is_some_and(|(min, max)| (min..=max).contains(n))
        })
        .collect()
}

/// Der Eintrag der Puffergröße `n` im Fenster, die kleinen mit Hinweis.
pub fn buffer_label(n: u32) -> String {
    if n < SAFE_BUFFER {
        format!("{n} samples (experimentell)")
    } else {
        format!("{n} samples")
    }
}

/// Die Raten des Geräts, aufsteigend, ohne Doppelte und ohne 0.
pub fn offered_rates(caps: &DeviceCaps) -> Vec<u32> {
    let mut rates: Vec<u32> = caps
        .sample_rates
        .iter()
        .copied()
        .filter(|&r| r > 0)
        .collect();
    rates.sort_unstable();
    rates.dedup();
    rates
}

/// Die Rate, die gilt: `wanted`, wenn das Gerät sie kann, sonst die Rate des Geräts, 48000,
/// 44100 oder die erste angebotene. `None`, wenn das Gerät keine nennt.
pub fn fallback_rate(caps: &DeviceCaps, wanted: Option<u32>) -> Option<u32> {
    let rates = offered_rates(caps);
    let can = |r: &u32| rates.contains(r);
    wanted
        .filter(can)
        .or(caps.default_rate.filter(can))
        .or(Some(48_000).filter(can))
        .or(Some(44_100).filter(can))
        .or(rates.first().copied())
}

/// Der Puffer, der gilt: `wanted`, wenn das Gerät ihn kann, sonst `None` (Treiber Standard).
pub fn fallback_buffer(caps: &DeviceCaps, wanted: Option<u32>) -> Option<u32> {
    wanted.filter(|n| offered_buffers(caps).contains(n))
}

/// Eine Auswahl, an die Liste angepasst, mit den Gründen für jede Änderung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Die angepasste Auswahl.
    pub selection: AudioSelection,
    /// Was geändert werden musste, jeweils ein Satz.
    pub notes: Vec<String>,
}

/// Passt `wanted` an die Liste an: ein fehlendes Gerät wird zum Standardgerät, eine Rate oder
/// ein Puffer, den das Gerät nicht kann, fällt auf den Standard zurück (siehe
/// [`fallback_rate`] und [`fallback_buffer`]). Eine leere Liste ändert nichts.
pub fn resolve_selection(list: &DeviceList, wanted: &AudioSelection) -> Resolved {
    let mut selection = wanted.clone();
    let mut notes = Vec::new();

    if let Some(out) = pick(
        &list.outputs,
        wanted.output.as_deref(),
        "Ausgabegerät",
        &mut notes,
    ) {
        selection.output = Some(out.name.clone());
        let rate = fallback_rate(out, wanted.sample_rate);
        if wanted.sample_rate.is_some() && rate != wanted.sample_rate {
            notes.push(match rate {
                Some(r) => format!(
                    "{} wird von \"{}\" nicht unterstützt, {} gewählt",
                    rate_text(wanted.sample_rate.unwrap_or(0)),
                    out.shown_name(),
                    rate_text(r)
                ),
                None => format!("\"{}\" nennt keine Sample Rate", out.shown_name()),
            });
        }
        selection.sample_rate = rate;
        let buffer = fallback_buffer(out, wanted.buffer);
        if wanted.buffer.is_some() && buffer != wanted.buffer {
            notes.push(format!(
                "Puffer {} wird von \"{}\" nicht unterstützt, Treiber Standard gewählt",
                wanted.buffer.unwrap_or(0),
                out.shown_name()
            ));
        }
        selection.buffer = buffer;
    }
    if let Some(input) = pick(
        &list.inputs,
        wanted.input.as_deref(),
        "Eingabegerät",
        &mut notes,
    ) {
        selection.input = Some(input.name.clone());
        // Eine Kanalwahl gilt nur, wenn das gewählte Gerät sie hat.
        if let Some(key) = &wanted.input_channels {
            let fits = channel_choices(input_count(input))
                .iter()
                .any(|(k, _)| k == key);
            if !fits {
                selection.input_channels = None;
                notes.push(format!(
                    "Eingangskanäle \"{key}\" passen nicht zu \"{}\", Voreinstellung gewählt",
                    input.shown_name()
                ));
            }
        }
    }
    Resolved { selection, notes }
}

/// Das gewünschte Gerät, wenn es in der Liste steht, sonst das Standardgerät (mit Hinweis,
/// wenn ein Name gewünscht war). `None` bei leerer Liste.
fn pick<'a>(
    devices: &'a [DeviceCaps],
    wanted: Option<&str>,
    what: &str,
    notes: &mut Vec<String>,
) -> Option<&'a DeviceCaps> {
    if let Some(found) = wanted.and_then(|name| devices.iter().find(|d| d.name == name)) {
        return Some(found);
    }
    let fallback = devices
        .iter()
        .find(|d| d.is_default)
        .or_else(|| devices.first())?;
    if let Some(name) = wanted {
        notes.push(format!(
            "{what} \"{name}\" nicht gefunden, Standard \"{}\" gewählt",
            fallback.shown_name()
        ));
    }
    Some(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(name: &str, is_default: bool, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
        DeviceCaps {
            name: name.to_owned(),
            is_default,
            channels: vec![2],
            sample_rates: rates.to_vec(),
            default_rate: rates.first().copied(),
            buffer,
            ..DeviceCaps::default()
        }
    }

    fn list() -> DeviceList {
        DeviceList {
            host: "ALSA".into(),
            outputs: vec![
                caps("Intern", true, &[44_100, 48_000, 96_000], Some((64, 4096))),
                caps("USB", false, &[48_000], Some((128, 512))),
                caps("HDMI", false, &[44_100], None),
            ],
            inputs: vec![
                caps("Mikro", true, &[48_000], None),
                caps("Line", false, &[48_000], None),
            ],
            midi_inputs: Vec::new(),
            notice: None,
        }
    }

    // Latenz

    #[test]
    fn latency_is_buffer_over_rate_in_milliseconds() {
        let ms = latency_ms(128, 48_000).expect("Wert");
        assert!((ms - 2.666_666).abs() < 1e-3, "{ms}");
        let ms = latency_ms(1024, 44_100).expect("Wert");
        assert!((ms - 23.219_954).abs() < 1e-3, "{ms}");
    }

    #[test]
    fn latency_needs_a_rate_and_a_buffer() {
        assert_eq!(latency_ms(128, 0), None);
        assert_eq!(latency_ms(0, 48_000), None);
    }

    #[test]
    fn latency_text_uses_a_decimal_comma_and_one_decimal() {
        assert_eq!(
            latency_text(Some(128), Some(48_000)),
            "128 samples \u{b7} 2,7 ms"
        );
        assert_eq!(
            latency_text(Some(64), Some(48_000)),
            "64 samples \u{b7} 1,3 ms"
        );
        assert_eq!(
            latency_text(Some(1024), Some(44_100)),
            "1024 samples \u{b7} 23,2 ms"
        );
    }

    #[test]
    fn latency_text_without_buffer_or_rate_is_honest() {
        assert_eq!(latency_text(None, Some(48_000)), "Standard des Treibers");
        assert_eq!(latency_text(Some(128), None), "128 samples \u{b7} \u{2013}");
        assert_eq!(
            latency_text(Some(128), Some(0)),
            "128 samples \u{b7} \u{2013}"
        );
    }

    #[test]
    fn timing_names_block_and_output_delay_with_a_decimal_comma() {
        let t = StreamTiming {
            block: Some(64),
            output_delay: Some(std::time::Duration::from_micros(3_333)),
        };
        assert_eq!(timing_text(Some(t)), "Block 64 \u{b7} Ausgabe 3,3 ms");
        let block_only = StreamTiming {
            output_delay: None,
            ..t
        };
        assert_eq!(timing_text(Some(block_only)), "Block 64");
        let delay_only = StreamTiming { block: None, ..t };
        assert_eq!(timing_text(Some(delay_only)), "Ausgabe 3,3 ms");
    }

    #[test]
    fn no_timing_is_a_dash() {
        assert_eq!(timing_text(None), "\u{2013}");
        assert_eq!(timing_text(Some(StreamTiming::default())), "\u{2013}");
    }

    #[test]
    fn dropouts_are_a_number_or_a_dash() {
        assert_eq!(dropout_text(Some(0)), "0");
        assert_eq!(dropout_text(Some(12)), "12");
        assert_eq!(dropout_text(None), "\u{2013}");
    }

    // Namen

    #[test]
    fn long_names_are_cut_with_an_ellipsis_and_short_ones_stay() {
        assert_eq!(display_name("Intern", false, 20), "Intern");
        let long = "sysdefault:CARD=PCH_mit_einem_sehr_langen_Namen";
        let shown = display_name(long, false, 20);
        assert_eq!(shown.chars().count(), 20);
        assert!(shown.ends_with('\u{2026}'));
        assert!(shown.starts_with("sysdefault:CARD=PCH"));
    }

    #[test]
    fn the_default_device_is_marked_and_umlauts_are_not_cut_in_half() {
        assert_eq!(display_name("Intern", true, 30), "Intern (Standard)");
        let shown = display_name("Kopfhörer Äußerst Lang", false, 8);
        assert_eq!(shown.chars().count(), 8);
    }

    // Angebot

    #[test]
    fn only_supported_buffers_are_offered() {
        let l = list();
        assert_eq!(
            offered_buffers(&l.outputs[0]),
            [16, 32, 64, 128, 256, 512, 1024, 2048]
        );
        assert_eq!(offered_buffers(&l.outputs[1]), [16, 32, 64, 128, 256, 512]);
        // Ohne bekannten Bereich bleiben die immer angebotenen.
        assert_eq!(offered_buffers(&l.outputs[2]), [16, 32, 64]);
    }

    #[test]
    fn buffer_range_edges_are_included() {
        let c = caps("X", false, &[48_000], Some((256, 256)));
        assert_eq!(offered_buffers(&c), [16, 32, 64, 256]);
        let c = caps("X", false, &[48_000], Some((2000, 1000)));
        assert_eq!(offered_buffers(&c), [16, 32, 64]);
    }

    #[test]
    fn small_buffers_are_labelled_experimental_and_offered_on_every_device() {
        assert_eq!(buffer_label(16), "16 samples (experimentell)");
        assert_eq!(buffer_label(32), "32 samples (experimentell)");
        assert_eq!(buffer_label(64), "64 samples");
        for caps in &list().outputs {
            let offered = offered_buffers(caps);
            assert!(offered.starts_with(&[16, 32, 64]), "{offered:?}");
        }
    }

    #[test]
    fn rates_are_sorted_unique_and_never_zero() {
        let c = caps("X", false, &[96_000, 0, 44_100, 96_000, 48_000], None);
        assert_eq!(offered_rates(&c), [44_100, 48_000, 96_000]);
    }

    // Rückfall

    #[test]
    fn a_supported_rate_is_kept() {
        let l = list();
        assert_eq!(fallback_rate(&l.outputs[0], Some(96_000)), Some(96_000));
    }

    #[test]
    fn an_unsupported_rate_falls_back_to_the_device_default_then_48000_then_44100() {
        let mut c = caps("X", false, &[44_100, 48_000, 96_000], None);
        c.default_rate = Some(44_100);
        assert_eq!(fallback_rate(&c, Some(192_000)), Some(44_100));
        assert_eq!(fallback_rate(&c, None), Some(44_100));
        c.default_rate = None;
        assert_eq!(fallback_rate(&c, Some(192_000)), Some(48_000));
        c.sample_rates = vec![44_100, 96_000];
        assert_eq!(fallback_rate(&c, Some(192_000)), Some(44_100));
        c.sample_rates = vec![88_200, 96_000];
        assert_eq!(fallback_rate(&c, Some(192_000)), Some(88_200));
        c.sample_rates.clear();
        assert_eq!(fallback_rate(&c, Some(48_000)), None);
    }

    #[test]
    fn an_unsupported_buffer_falls_back_to_the_driver_default() {
        let l = list();
        assert_eq!(fallback_buffer(&l.outputs[1], Some(256)), Some(256));
        assert_eq!(fallback_buffer(&l.outputs[1], Some(64)), Some(64));
        assert_eq!(fallback_buffer(&l.outputs[2], Some(128)), None);
        assert_eq!(fallback_buffer(&l.outputs[0], None), None);
        // Nur die angebotenen Größen zählen, auch wenn der Bereich dazwischen liegt.
        assert_eq!(fallback_buffer(&l.outputs[0], Some(100)), None);
    }

    #[test]
    fn a_fitting_selection_is_unchanged_without_notes() {
        let wanted = AudioSelection {
            output: Some("USB".into()),
            input: Some("Line".into()),
            sample_rate: Some(48_000),
            buffer: Some(256),
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&list(), &wanted);
        assert_eq!(r.selection, wanted);
        assert!(r.notes.is_empty());
    }

    #[test]
    fn a_missing_output_becomes_the_default_device_and_says_so() {
        let wanted = AudioSelection {
            output: Some("Weg".into()),
            input: None,
            sample_rate: Some(48_000),
            buffer: None,
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&list(), &wanted);
        assert_eq!(r.selection.output.as_deref(), Some("Intern"));
        assert_eq!(r.selection.input.as_deref(), Some("Mikro"));
        assert!(r.notes.iter().any(|n| n.contains("Weg")), "{:?}", r.notes);
    }

    #[test]
    fn channel_choices_are_every_mono_then_the_pairs() {
        let keys = |n| -> Vec<String> { channel_choices(n).into_iter().map(|c| c.0).collect() };
        let labels = |n| -> Vec<String> { channel_choices(n).into_iter().map(|c| c.1).collect() };
        assert_eq!(keys(1), ["mono1"]);
        assert_eq!(keys(2), ["mono1", "mono2", "stereo1"]);
        assert_eq!(
            labels(4),
            [
                "Mono Eingang 1",
                "Mono Eingang 2",
                "Mono Eingang 3",
                "Mono Eingang 4",
                "Stereo 1+2",
                "Stereo 3+4"
            ]
        );
        assert!(channel_choices(0).is_empty());
    }

    #[test]
    fn the_default_channel_is_mono_1_for_one_input_else_stereo_1_2() {
        assert_eq!(default_channel_key(1), "mono1");
        assert_eq!(default_channel_key(2), "stereo1");
        assert_eq!(default_channel_key(8), "stereo1");
    }

    #[test]
    fn channels_text_names_the_input_count() {
        assert_eq!(channels_text(1), "Das Gerät hat 1 Eingang");
        assert_eq!(channels_text(2), "Das Gerät hat 2 Eingänge");
        assert_eq!(channels_text(0), "Eingänge des Geräts unbekannt");
    }

    #[test]
    fn a_stored_channel_choice_the_device_lacks_is_dropped() {
        let mut l = list();
        l.inputs[0].channels = vec![1, 2, 4];
        l.inputs[1].channels = vec![1];
        let with = |input: &str, key: &str| AudioSelection {
            output: Some("Intern".into()),
            input: Some(input.into()),
            sample_rate: Some(48_000),
            buffer: None,
            input_channels: Some(key.into()),
            midi_input: None,
        };
        let kept = resolve_selection(&l, &with("Mikro", "mono3")).selection;
        assert_eq!(kept.input_channels.as_deref(), Some("mono3"));
        let r = resolve_selection(&l, &with("Line", "mono3"));
        assert_eq!(r.selection.input_channels, None);
        assert!(
            r.notes.iter().any(|n| n.contains("Eingang")),
            "{:?}",
            r.notes
        );
        let garbage = resolve_selection(&l, &with("Mikro", "quad7")).selection;
        assert_eq!(garbage.input_channels, None);
    }

    #[test]
    fn a_missing_input_becomes_the_default_input() {
        let wanted = AudioSelection {
            output: Some("Intern".into()),
            input: Some("Verschwunden".into()),
            sample_rate: Some(44_100),
            buffer: None,
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&list(), &wanted);
        assert_eq!(r.selection.input.as_deref(), Some("Mikro"));
        assert!(r.notes.iter().any(|n| n.contains("Verschwunden")));
    }

    #[test]
    fn rate_and_buffer_the_device_cannot_do_fall_back_and_say_so() {
        let wanted = AudioSelection {
            output: Some("USB".into()),
            input: None,
            sample_rate: Some(96_000),
            buffer: Some(1024),
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&list(), &wanted);
        assert_eq!(r.selection.sample_rate, Some(48_000));
        assert_eq!(r.selection.buffer, None);
        assert_eq!(r.notes.len(), 2, "{:?}", r.notes);
    }

    #[test]
    fn an_empty_list_keeps_the_wish_as_it_is() {
        let empty = DeviceList {
            host: "ALSA".into(),
            outputs: Vec::new(),
            inputs: Vec::new(),
            midi_inputs: Vec::new(),
            notice: None,
        };
        let wanted = AudioSelection {
            output: Some("Intern".into()),
            input: None,
            sample_rate: Some(48_000),
            buffer: Some(128),
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&empty, &wanted);
        assert_eq!(r.selection, wanted);
    }

    #[test]
    fn notes_name_the_device_by_its_label() {
        let mut l = list();
        l.outputs[1].label = "Volt 1 Analoges Stereo".into();
        let wanted = AudioSelection {
            output: Some("USB".into()),
            input: None,
            sample_rate: Some(96_000),
            buffer: None,
            input_channels: None,
            midi_input: None,
        };
        let r = resolve_selection(&l, &wanted);
        assert!(
            r.notes
                .iter()
                .any(|n| n.contains("\"Volt 1 Analoges Stereo\"")),
            "{:?}",
            r.notes
        );
        let gone = AudioSelection {
            output: Some("weg".into()),
            ..AudioSelection::default()
        };
        l.outputs[0].label = "Systemstandard (Intern)".into();
        let r = resolve_selection(&l, &gone);
        assert!(
            r.notes
                .iter()
                .any(|n| n.contains("\"Systemstandard (Intern)\"")),
            "{:?}",
            r.notes
        );
    }
}
