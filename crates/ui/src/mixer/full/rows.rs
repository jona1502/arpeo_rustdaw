//! Zeilen und Beschriftungen eines Kanalzugs im Vollbild Mixer ohne gpui.

use rustdaw_model::{Project, Slot, Track, TrackId};

use crate::mixer::full::filter::Rows;
use crate::mixer::{clamp_pan, format_db};
use crate::song::sends::{can_have_sends, send_targets};

/// Eine Zeile der Insert Liste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsertRow {
    /// Ein belegter Platz.
    Plugin {
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
        /// Name des Plugins.
        name: String,
        /// Ob es umgangen wird (Ring aus).
        bypass: bool,
    },
    /// "+": ein Effekt in diesen freien Platz.
    Add {
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
    },
    /// So viele weitere Plugins passen nicht mehr in die Liste.
    More(usize),
}

/// Die Insert Liste für `rows`. Kompakt: die belegten Plätze von oben nach unten und "+" für
/// den ersten freien Platz. Passt das nicht, stehen so viele Plugins da, wie neben einer Zeile
/// "+n" Platz haben, und "+" fehlt (der Reiter Inserts zeigt alles). "Alle": jeder Platz,
/// frei als "+". Ausgeblendet: leer.
pub fn insert_rows(track: &Track, rows: Rows) -> Vec<InsertRow> {
    insert_rows_of(&track.inserts, rows)
}

/// Wie [`insert_rows`], für beliebige Plätze (etwa die des Masters).
pub fn insert_rows_of(slots: &[Slot], rows: Rows) -> Vec<InsertRow> {
    let plugin = |slot: usize| match slots.get(slot) {
        Some(Slot::Plugin { name, bypass, .. }) => Some(InsertRow::Plugin {
            slot,
            name: name.clone(),
            bypass: *bypass,
        }),
        _ => None,
    };
    match rows {
        Rows::Hidden => Vec::new(),
        Rows::All => (0..slots.len())
            .map(|slot| plugin(slot).unwrap_or(InsertRow::Add { slot }))
            .collect(),
        Rows::Compact(max) => {
            let filled: Vec<InsertRow> = (0..slots.len()).filter_map(plugin).collect();
            let free = slots.iter().position(|s| *s == Slot::Empty);
            compact(
                filled,
                free.map(|slot| InsertRow::Add { slot }),
                max,
                InsertRow::More,
            )
        }
    }
}

/// Kürzt `items` samt der Zeile `add` auf `max` Zeilen: passt alles, kommt `add` ans Ende,
/// sonst ersetzt eine Zeile "+n" den Rest und `add` fällt weg.
fn compact<T>(mut items: Vec<T>, add: Option<T>, max: usize, more: fn(usize) -> T) -> Vec<T> {
    if max == 0 {
        return Vec::new();
    }
    let need = items.len() + usize::from(add.is_some());
    if need <= max {
        items.extend(add);
        return items;
    }
    let shown = max - 1;
    let rest = items.len() - shown;
    items.truncate(shown);
    items.push(more(rest));
    items
}

/// Ein Send in der Liste.
#[derive(Clone, Debug, PartialEq)]
pub struct SendRow {
    /// Platz in der Spur, 0 bis 9.
    pub slot: usize,
    /// Ziel des Sends.
    pub target: TrackId,
    /// Name des Ziels, "?" wenn es fehlt.
    pub name: String,
    /// Pegel in dB.
    pub level_db: f32,
    /// Ob der Send stumm ist.
    pub mute: bool,
}

/// Eine Zeile der Send Liste.
#[derive(Clone, Debug, PartialEq)]
pub enum SendLine {
    /// Ein Send.
    Send(SendRow),
    /// "+": einen Send anlegen.
    Add,
    /// So viele weitere Sends passen nicht mehr in die Liste.
    More(usize),
}

/// Die Send Liste der Spur für `rows`, wie [`insert_rows`]. "+" gibt es nur, wenn die Spur
/// Sends haben darf (keine Bus Spur), ein Platz frei ist und es ein Ziel (Bus) gibt.
pub fn send_lines(project: &Project, track: &Track, rows: Rows) -> Vec<SendLine> {
    if rows == Rows::Hidden {
        return Vec::new();
    }
    let sends: Vec<SendLine> = track
        .sends
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| {
            let target = s.target?;
            Some(SendLine::Send(SendRow {
                slot,
                target,
                name: project
                    .track(target)
                    .map_or_else(|| "?".to_string(), |t| t.name.clone()),
                level_db: s.level_db,
                mute: s.mute,
            }))
        })
        .collect();
    let add = (can_have_sends(track)
        && first_free_send(track).is_some()
        && !send_targets(project).is_empty())
    .then_some(SendLine::Add);
    match rows {
        Rows::Compact(max) => compact(sends, add, max, SendLine::More),
        _ => sends.into_iter().chain(add).collect(),
    }
}

/// Der erste freie Send Platz der Spur.
pub fn first_free_send(track: &Track) -> Option<usize> {
    track.sends.iter().position(|s| s.target.is_none())
}

/// Panorama wie im Entwurf: "C", "L 15", "R 30". Geklemmt, ganze Prozent, NaN ist "C".
pub fn pan_label(pan: f32) -> String {
    let pan = clamp_pan(pan);
    // Durch die Klemmung höchstens 100.
    let percent = (pan.abs() * 100.0).round() as u32;
    match (percent, pan < 0.0) {
        (0, _) => "C".to_string(),
        (n, true) => format!("L {n}"),
        (n, false) => format!("R {n}"),
    }
}

/// Pegel mit Einheit für das Feld unter dem Pan Regler und die Sends: "-6.0 dB", "+3.0 dB",
/// "-∞ dB".
pub fn db_label(db: f32) -> String {
    let text = format_db(db);
    if text == "-inf" {
        "-∞ dB".to_string()
    } else {
        format!("{text} dB")
    }
}

/// Auf eine Nachkommastelle gerundet, ohne "-0.0" für Werte knapp unter null.
fn one_decimal(v: f32) -> f32 {
    (v * 10.0).round() / 10.0 + 0.0
}

/// Lautheit (LUFS integriert) für das Feld am Master, "—" ohne Messwert.
pub fn lufs_text(lufs: Option<f32>) -> String {
    match lufs.filter(|v| v.is_finite()) {
        Some(v) => format!("{:.1}", one_decimal(v)),
        None => "—".to_string(),
    }
}

/// True Peak für das Feld am Master: "-1.0 dBTP", "—" ohne Messwert.
pub fn true_peak_text(db: Option<f32>) -> String {
    match db.filter(|v| v.is_finite()) {
        Some(v) => format!("{:.1} dBTP", one_decimal(v)),
        None => "—".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, TrackKind};

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass,
            external: None,
            sidechain: None,
        }
    }

    fn track(plugins: &[(usize, &str, bool)]) -> Track {
        let mut t = Track::new(TrackId(0), "Lead", Rgb(1, 2, 3), TrackKind::Audio);
        for &(i, name, bypass) in plugins {
            t.inserts[i] = plugin(name, bypass);
        }
        t
    }

    fn row(slot: usize, name: &str, bypass: bool) -> InsertRow {
        InsertRow::Plugin {
            slot,
            name: name.into(),
            bypass,
        }
    }

    #[test]
    fn compact_inserts_list_plugins_then_add_for_the_first_gap() {
        let t = track(&[(0, "EQ", false), (2, "Comp", true)]);
        assert_eq!(
            insert_rows(&t, Rows::Compact(5)),
            vec![
                row(0, "EQ", false),
                row(2, "Comp", true),
                InsertRow::Add { slot: 1 }
            ]
        );
        assert_eq!(
            insert_rows(&track(&[]), Rows::Compact(5)),
            vec![InsertRow::Add { slot: 0 }]
        );
    }

    #[test]
    fn compact_inserts_overflow_into_a_more_row() {
        let names = ["A", "B", "C", "D", "E", "F"];
        let list: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (i, *n, false))
            .collect();
        let t = track(&list);
        let rows = insert_rows(&t, Rows::Compact(5));
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[3], row(3, "D", false));
        assert_eq!(rows[4], InsertRow::More(2));
        // Vier Plugins und "+" passen genau.
        let t = track(&list[..4]);
        let rows = insert_rows(&t, Rows::Compact(5));
        assert_eq!(rows.last(), Some(&InsertRow::Add { slot: 4 }));
        // Alle zehn belegt: kein "+", auch wenn alles passt.
        let all: Vec<_> = (0..10).map(|i| (i, "X", false)).collect();
        let full = track(&all);
        assert_eq!(insert_rows(&full, Rows::Compact(11)).len(), 10);
        assert!(
            !insert_rows(&full, Rows::Compact(11))
                .iter()
                .any(|r| matches!(r, InsertRow::Add { .. }))
        );
    }

    #[test]
    fn all_inserts_show_every_slot_and_hidden_shows_none() {
        let t = track(&[(1, "EQ", false)]);
        let rows = insert_rows(&t, Rows::All);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0], InsertRow::Add { slot: 0 });
        assert_eq!(rows[1], row(1, "EQ", false));
        assert_eq!(rows[9], InsertRow::Add { slot: 9 });
        assert!(insert_rows(&t, Rows::Hidden).is_empty());
        assert!(insert_rows(&t, Rows::Compact(0)).is_empty());
    }

    /// Lead (Audio), Room (Bus), Delay (Bus); Lead sendet auf Platz 2 an Room.
    fn routed() -> (Project, TrackId, TrackId, TrackId) {
        let mut p = Project::new("T");
        let lead = p.next_track_id();
        p.tracks
            .push(Track::new(lead, "Lead", Rgb(1, 2, 3), TrackKind::Audio));
        let room = p.next_track_id();
        p.tracks
            .push(Track::new(room, "Room", Rgb(4, 5, 6), TrackKind::Bus));
        let delay = p.next_track_id();
        p.tracks
            .push(Track::new(delay, "Delay", Rgb(7, 8, 9), TrackKind::Bus));
        if let Some(t) = p.track_mut(lead) {
            t.sends[2].target = Some(room);
            t.sends[2].level_db = -14.0;
        }
        (p, lead, room, delay)
    }

    #[test]
    fn send_lines_name_the_target_and_offer_add() {
        let (p, lead, room, _) = routed();
        let t = p.track(lead).expect("lead");
        let lines = send_lines(&p, t, Rows::Compact(3));
        assert_eq!(
            lines,
            vec![
                SendLine::Send(SendRow {
                    slot: 2,
                    target: room,
                    name: "Room".into(),
                    level_db: -14.0,
                    mute: false,
                }),
                SendLine::Add,
            ]
        );
        assert_eq!(first_free_send(t), Some(0));
    }

    #[test]
    fn buses_and_projects_without_targets_get_no_add() {
        let (p, _, room, _) = routed();
        let bus = p.track(room).expect("room");
        assert!(send_lines(&p, bus, Rows::Compact(3)).is_empty());
        let mut alone = Project::new("T");
        let id = alone.next_track_id();
        alone
            .tracks
            .push(Track::new(id, "Solo", Rgb(1, 2, 3), TrackKind::Audio));
        let t = alone.track(id).expect("track");
        assert!(send_lines(&alone, t, Rows::All).is_empty());
    }

    #[test]
    fn send_lines_overflow_and_hide() {
        let (mut p, lead, room, delay) = routed();
        if let Some(t) = p.track_mut(lead) {
            t.sends[0].target = Some(delay);
            t.sends[5].target = Some(room);
        }
        let t = p.track(lead).expect("lead");
        let compact = send_lines(&p, t, Rows::Compact(3));
        assert_eq!(compact.len(), 3);
        assert!(matches!(&compact[0], SendLine::Send(r) if r.slot == 0 && r.name == "Delay"));
        assert!(matches!(&compact[1], SendLine::Send(r) if r.slot == 2));
        assert_eq!(compact[2], SendLine::More(1));
        let all = send_lines(&p, t, Rows::All);
        assert_eq!(all.len(), 4);
        assert_eq!(all[3], SendLine::Add);
        assert!(send_lines(&p, t, Rows::Hidden).is_empty());
    }

    #[test]
    fn send_to_a_vanished_track_is_named_with_a_question_mark() {
        let (mut p, lead, _, _) = routed();
        if let Some(t) = p.track_mut(lead) {
            t.sends[2].target = Some(TrackId(99));
        }
        let t = p.track(lead).expect("lead");
        assert!(matches!(
            &send_lines(&p, t, Rows::All)[0],
            SendLine::Send(r) if r.name == "?"
        ));
    }

    #[test]
    fn pan_label_puts_a_space_between_side_and_percent() {
        assert_eq!(pan_label(0.0), "C");
        assert_eq!(pan_label(-0.15), "L 15");
        assert_eq!(pan_label(0.3), "R 30");
        assert_eq!(pan_label(0.004), "C");
        assert_eq!(pan_label(-3.0), "L 100");
        assert_eq!(pan_label(f32::NAN), "C");
    }

    #[test]
    fn db_label_has_unit_and_infinity() {
        assert_eq!(db_label(-6.0), "-6.0 dB");
        assert_eq!(db_label(-3.84), "-3.8 dB");
        assert_eq!(db_label(3.0), "+3.0 dB");
        assert_eq!(db_label(0.0), "0.0 dB");
        assert_eq!(db_label(f32::NEG_INFINITY), "-∞ dB");
        assert_eq!(db_label(f32::NAN), "-∞ dB");
    }

    #[test]
    fn loudness_fields_show_values_or_a_dash() {
        assert_eq!(lufs_text(Some(-16.14)), "-16.1");
        assert_eq!(lufs_text(None), "—");
        assert_eq!(lufs_text(Some(f32::NEG_INFINITY)), "—");
        assert_eq!(true_peak_text(None), "—");
        assert_eq!(true_peak_text(Some(f32::NAN)), "—");
    }

    #[test]
    fn true_peak_field_names_dbtp_with_one_decimal() {
        assert_eq!(true_peak_text(Some(-1.0)), "-1.0 dBTP");
        assert_eq!(true_peak_text(Some(-0.04)), "0.0 dBTP");
        assert_eq!(true_peak_text(Some(0.56)), "0.6 dBTP");
        assert_eq!(true_peak_text(Some(f32::NEG_INFINITY)), "—");
        assert_eq!(lufs_text(Some(-0.04)), "0.0");
    }
}
