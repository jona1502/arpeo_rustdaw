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

use rustdaw_model::{BarBeat, Clip, ClipId, Project, TempoMap, Tick};

use super::edit::{ClipEditKind, ClipPlacement, Preview, ReplaceClipEdit, placement_of};
use crate::chrome::time_display::TICKS_PER_STEP;

/// Hinweis unter dem Eingabefeld.
pub const SPOT_HINT: &str = "Takt.Zählzeit.16tel oder m:ss.mmm, Enter setzt, Esc bricht ab";

/// Eine Zahl ohne Vorzeichen aus Ziffern, sonst `None`.
fn digits(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// Eine Kommazahl ohne Vorzeichen (Punkt oder Komma), endlich, sonst `None`.
fn decimal(part: &str) -> Option<f64> {
    let part = part.trim().replace(',', ".");
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    part.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Sekunden aus `m:ss(.mmm)` oder `h:mm:ss(.mmm)`.
fn clock_seconds(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [m, s] => (0, digits(m.trim())?, decimal(s)?),
        [h, m, s] => {
            let m = digits(m.trim())?;
            if m >= 60 {
                return None;
            }
            (digits(h.trim())?, m, decimal(s)?)
        }
        _ => return None,
    };
    if seconds >= 60.0 {
        return None;
    }
    Some(hours as f64 * 3600.0 + minutes as f64 * 60.0 + seconds)
}

/// Takt, Zählzeit, Sechzehntel und Ticks, geprüft gegen die Taktart des Takts.
fn bar_beat(text: &str, map: &TempoMap) -> Option<Tick> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let mut nums = [1u64, 1, 1, 0];
    for (slot, part) in nums.iter_mut().zip(&parts) {
        *slot = digits(part)?;
    }
    let [bar, beat, sixteenth, tick] = nums;
    let bar = u32::try_from(bar).ok().filter(|b| *b >= 1)?;
    let sig = map.time_sig_at_bar(bar);
    let per_beat = sig.ticks_per_beat();
    let steps = (per_beat / TICKS_PER_STEP).max(1);
    if !(1..=u64::from(sig.num())).contains(&beat)
        || !(1..=steps).contains(&sixteenth)
        || tick >= TICKS_PER_STEP
    {
        return None;
    }
    let in_beat = (sixteenth - 1) * TICKS_PER_STEP + tick;
    Some(map.barbeat_to_tick(BarBeat {
        bar,
        beat: u32::try_from(beat).ok()?,
        tick: u32::try_from(in_beat).ok()?,
    }))
}

/// Liest eine Position aus `text`, siehe Moduldoku. `None` bei ungültiger Eingabe.
pub fn parse_position(text: &str, map: &TempoMap) -> Option<Tick> {
    let text = text.trim();
    if text.contains(':') {
        return clock_seconds(text).map(|s| map.seconds_to_tick(s));
    }
    if let Some(seconds) = text.strip_suffix('s') {
        return decimal(seconds).map(|s| map.seconds_to_tick(s));
    }
    bar_beat(text, map)
}

/// Text, mit dem das Feld für einen Clip bei `tick` startet: Takt, Zählzeit und Sechzehntel ab
/// 1, Ticks im Sechzehntel nur wenn nicht 0. [`parse_position`] liest ihn wieder genau ein.
pub fn spot_text(tick: Tick, map: &TempoMap) -> String {
    let pos = map.tick_to_barbeat(tick);
    let in_beat = u64::from(pos.tick);
    let sixteenth = in_beat / TICKS_PER_STEP + 1;
    let rest = in_beat % TICKS_PER_STEP;
    if rest == 0 {
        format!("{}.{}.{}", pos.bar, pos.beat, sixteenth)
    } else {
        format!("{}.{}.{}.{}", pos.bar, pos.beat, sixteenth, rest)
    }
}

/// Vorschau von `clip` mit neuem Beginn `start` auf seiner Spur, für den Modus Shuffle. `None`,
/// wenn es den Clip nicht gibt.
pub fn spot_preview(project: &Project, clip: ClipId, start: Tick) -> Option<Preview> {
    let place = placement_of(project, clip)?;
    Some(Preview {
        clip,
        track: place.track,
        start,
        length: place.clip.length,
        offset: place.clip.offset,
        copy: false,
    })
}

/// Edit, der `clip` auf seiner Spur nach `start` verschiebt (danach liegt er oben wie bei jedem
/// Verschieben). `None`, wenn es den Clip nicht gibt oder er schon dort beginnt.
pub fn spot_edit(project: &Project, clip: ClipId, start: Tick) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    if before.clip.start == start {
        return None;
    }
    let len = project.track(before.track)?.clips.len();
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Move,
        after: Some(ClipPlacement {
            track: before.track,
            index: len.saturating_sub(1),
            clip: Clip {
                start,
                ..before.clip.clone()
            },
        }),
        before: Some(before),
        also: None,
    })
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
            comp_of: None,
            id: ClipId(n),
            start: Tick(start),
            length: Tick(PPQ),
            offset: Tick::ZERO,
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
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
