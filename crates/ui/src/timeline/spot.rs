//! Edit Modus Spot, ohne gpui: eine genaue Startposition für einen Clip eintippen.
//!
//! Die Eingabe versteht zwei Schreibweisen:
//!
//! * **Takt und Zählzeit** wie die Transportleiste, alles ab 1: `5`, `5.2`, `5.2.3` (Takt,
//!   Zählzeit, Sechzehntel) und `5.2.3.120` (dazu Ticks im Sechzehntel, 0 bis 239). Die Taktart
//!   kommt aus der Tempo Karte, eine Zählzeit oder ein Sechzehntel außerhalb des Takts ist
//!   ungültig.
//! * **Zeit** mit Doppelpunkt `m:ss`, `m:ss.mmm` oder `h:mm:ss.mmm`, oder Sekunden mit `s`
//!   (`12.5s`). Ein Komma gilt wie ein Punkt. Tempowechsel zählen mit.
//!
//! Ungültige Eingaben liefern `None`, die Ansicht lässt das Feld dann offen.

use rustdaw_model::{ClipId, Project, TempoMap, Tick};

use super::edit::{Preview, ReplaceClipEdit};

/// Hinweis unter dem Eingabefeld.
pub const SPOT_HINT: &str = "Takt.Zählzeit.16tel oder m:ss.mmm, Enter setzt, Esc bricht ab";

/// Liest eine Position aus `text`, siehe Moduldoku. `None` bei ungültiger Eingabe.
pub fn parse_position(_text: &str, _map: &TempoMap) -> Option<Tick> {
    None
}

/// Text, mit dem das Feld für einen Clip bei `tick` startet: Takt, Zählzeit und Sechzehntel ab
/// 1, Ticks im Sechzehntel nur wenn nicht 0. [`parse_position`] liest ihn wieder genau ein.
pub fn spot_text(_tick: Tick, _map: &TempoMap) -> String {
    String::new()
}

/// Vorschau von `clip` mit neuem Beginn `start` auf seiner Spur, für den Modus Shuffle. `None`,
/// wenn es den Clip nicht gibt.
pub fn spot_preview(_project: &Project, _clip: ClipId, _start: Tick) -> Option<Preview> {
    None
}

/// Edit, der `clip` auf seiner Spur nach `start` verschiebt (danach liegt er oben wie bei jedem
/// Verschieben). `None`, wenn es den Clip nicht gibt oder er schon dort beginnt.
pub fn spot_edit(_project: &Project, _clip: ClipId, _start: Tick) -> Option<ReplaceClipEdit> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::timeline::edit::ClipEditKind;
    use rustdaw_model::{AssetId, Clip, ClipContent, PPQ, Rgb, TimeSig, Track, TrackId, TrackKind};

    fn map() -> TempoMap {
        TempoMap::new(120.0, TimeSig::COMMON)
    }

    fn clip(n: u32, start: u64) -> Clip {
        Clip {
            id: ClipId(n),
            start: Tick(start),
            length: Tick(PPQ),
            offset: Tick::ZERO,
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(1),
                gain_db: 0.0,
            },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![clip(1, 0), clip(2, 4 * PPQ)];
        p.tracks = vec![a];
        p
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bars_beats_and_sixteenths_start_at_one() {
        let m = map();
        assert_eq!(parse_position("1", &m), Some(Tick::ZERO));
        assert_eq!(parse_position("2", &m), Some(Tick(4 * PPQ)));
        assert_eq!(parse_position("2.3", &m), Some(Tick(6 * PPQ)));
        assert_eq!(parse_position("2.3.2", &m), Some(Tick(6 * PPQ + PPQ / 4)));
        assert_eq!(
            parse_position(" 2.3.2.10 ", &m),
            Some(Tick(6 * PPQ + PPQ / 4 + 10))
        );
        // Führende Nullen wie in der Transportleiste.
        assert_eq!(parse_position("003.2.01", &m), Some(Tick(9 * PPQ)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn out_of_range_or_garbage_is_rejected() {
        let m = map();
        for bad in [
            "",
            " ",
            "0",
            "1.0",
            "1.5",
            "1.1.0",
            "1.1.5",
            "1.1.1.240",
            "1.1.1.1.1",
            "a",
            "1..2",
            "-1",
            "1.a",
            ":",
            "1:",
            "1:60",
            "x s",
            "-2s",
            "nan s",
            "inf s",
        ] {
            assert_eq!(parse_position(bad, &m), None, "{bad:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_meter_limits_beats_and_sixteenths() {
        let mut m = map();
        m.set_time_sig(1, TimeSig::new(6, 8).expect("6/8"));
        // Sechs Achtel pro Takt, zwei Sechzehntel pro Achtel.
        assert_eq!(parse_position("1.6", &m), Some(Tick(5 * PPQ / 2)));
        assert_eq!(parse_position("1.7", &m), None);
        assert_eq!(parse_position("1.1.2", &m), Some(Tick(PPQ / 4)));
        assert_eq!(parse_position("1.1.3", &m), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clock_times_follow_the_tempo() {
        let m = map();
        // 120 BPM: eine Sekunde sind zwei Viertel.
        assert_eq!(parse_position("0:01", &m), Some(Tick(2 * PPQ)));
        assert_eq!(parse_position("0:01.500", &m), Some(Tick(3 * PPQ)));
        assert_eq!(parse_position("0:01,5", &m), Some(Tick(3 * PPQ)));
        assert_eq!(parse_position("1:00", &m), Some(Tick(120 * PPQ)));
        assert_eq!(parse_position("0:01:00", &m), Some(Tick(120 * PPQ)));
        assert_eq!(parse_position("1.5s", &m), Some(Tick(3 * PPQ)));
        assert_eq!(parse_position("2 s", &m), Some(Tick(4 * PPQ)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn spot_text_round_trips() {
        let m = map();
        assert_eq!(spot_text(Tick::ZERO, &m), "1.1.1");
        assert_eq!(spot_text(Tick(6 * PPQ + PPQ / 4), &m), "2.3.2");
        assert_eq!(spot_text(Tick(6 * PPQ + PPQ / 4 + 10), &m), "2.3.2.10");
        for t in [0, 1, 239, 240, 961, 12_345, 99_999] {
            let text = spot_text(Tick(t), &m);
            assert_eq!(parse_position(&text, &m), Some(Tick(t)), "{text}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn spot_edit_moves_the_clip_on_its_track() {
        let p = project();
        let edit = spot_edit(&p, ClipId(1), Tick(8 * PPQ)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Move);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        let starts: Vec<(u32, u64)> = q.tracks[0]
            .clips
            .iter()
            .map(|c| (c.id.0, c.start.0))
            .collect();
        assert_eq!(starts, vec![(2, 4 * PPQ), (1, 8 * PPQ)]);
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(spot_edit(&p, ClipId(1), Tick::ZERO), None);
        assert_eq!(spot_edit(&p, ClipId(9), Tick::ZERO), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn spot_preview_keeps_track_length_and_offset() {
        let p = project();
        let pv = spot_preview(&p, ClipId(2), Tick(5)).expect("Vorschau");
        assert_eq!(pv.clip, ClipId(2));
        assert_eq!(pv.track, TrackId(1));
        assert_eq!(pv.start, Tick(5));
        assert_eq!(pv.length, Tick(PPQ));
        assert!(!pv.copy);
        assert_eq!(spot_preview(&p, ClipId(9), Tick(5)), None);
    }
}
