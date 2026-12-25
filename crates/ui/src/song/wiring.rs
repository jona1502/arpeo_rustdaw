//! Zusammenspiel von Spurliste, Zeitleiste und Engine auf der Song Seite, ohne gpui.
//!
//! * Die Zeilen beider Spalten beginnen auf gleicher Höhe und sind gleich hoch
//!   ([`LIST_ROWS_TOP`], [`list_row_top`]).
//! * Die Zeitleiste zeigt die Spuren in der Reihenfolge der Spurliste
//!   ([`ordered_project`]) und reserviert Zeilen für das, was die Spurliste unter den Spuren
//!   zeigt ([`TRAILING_ROWS`]).
//! * Die senkrechte Scroll Position hat eine Quelle ([`SharedScroll`]), beide Spalten lesen sie.
//! * Der Abspielkopf folgt der Engine ([`playhead_from_event`]).

use rustdaw_model::{AutoLane, ClipId, Project, Rgb, Tick, Track, TrackId, TrackKind};
use rustdaw_protocol::Event;

use super::lane_rows::LanesShown;
use super::take_rows::{TAKE_ROW_ID_BASE, TakeRow, is_take_row, take_row_track};
use super::track_list::{ListRow, list_rows_with};
use crate::chrome::time_display::step_to_tick;
use crate::design::{HEADER_H, RULER_H, TRACK_HEADER_H};
use crate::timeline::rows::RowHeights;

/// Obere Kante der ersten Spurzeile in der Spurliste, von der Oberkante der Spalte gemessen:
/// leerer Platz neben dem Lineal, dann die Kopfzeile TRACK / INSERTS / SENDS.
pub const LIST_ROWS_TOP: f32 = RULER_H + TRACK_HEADER_H;

// Beide Spalten stehen unter derselben Werkzeugleiste und beginnen ihre Zeilen nach derselben
// Kopfhöhe: Lineal und Sektionen der Zeitleiste sind genauso hoch wie Platz und Kopf
// der Spurliste.
const _: () = {
    assert!(LIST_ROWS_TOP == HEADER_H);
};

/// Wie viele Zeilen die Spurliste hinter allen Spuren zeigt (die Zeile "+ Send Spur"). Die
/// Zeitleiste bekommt dafür leere Zeilen gleicher Höhe, damit beide Spalten gleich weit
/// scrollen und die Trennlinien bündig bleiben. Die Zeile "+ Spur" steht dagegen mitten in der
/// Liste: sie liegt in [`ordered_project`] als leere Platzhalter Spur ([`GAP_TRACK_ID`]) an
/// ihrer Stelle. Wer der Spurliste eine Zeile hinzufügt (siehe `list_rows`), muss eine der
/// beiden Stellen anpassen, der Test `every_list_row_has_a_timeline_row_at_the_same_height_and_place`
/// schlägt sonst fehl.
pub const TRAILING_ROWS: usize = 1;

/// Kennung der leeren Platzhalter Spur, die [`ordered_project`] an die Stelle der Zeile
/// "+ Spur" legt. Echte Kennungen zählen von 0 hoch, sie erreichen den Höchstwert nie.
pub const GAP_TRACK_ID: TrackId = TrackId(u32::MAX);

/// Obere Kante der Zeile `index` in der Spurliste, von der Oberkante der Spalte gemessen.
pub fn list_row_top(index: usize, row_h: impl RowHeights, scroll_y: f32) -> f32 {
    LIST_ROWS_TOP + row_h.top(index) - scroll_y
}

/// Die erste Kennung der Platzhalter Spuren für Automation Zeilen. Wie [`GAP_TRACK_ID`] liegen
/// sie hinter allen echten Kennungen (die zählen von 0 hoch).
pub const LANE_ROW_ID_BASE: u32 = 0xFFFF_0000;

/// Ob `id` zu einer Platzhalter Spur der Zeitleiste gehört: der Zeile "+ Spur" oder einer
/// Automation Zeile (auch "+ Lane"). Keine davon ist eine Spur des Projekts.
pub fn is_placeholder(id: TrackId) -> bool {
    id == GAP_TRACK_ID || is_lane_row(id) || is_take_row(id)
}

/// Ob `id` zu einer Automation Zeile oder der Zeile "+ Lane" gehört.
pub fn is_lane_row(id: TrackId) -> bool {
    id.0 >= LANE_ROW_ID_BASE && id != GAP_TRACK_ID
}

/// Eine Kopie des Projekts, deren Spuren in der Reihenfolge der Spurliste liegen (normale
/// Spuren, dann eine leere Platzhalter Spur für die Zeile "+ Spur", dann die Bus Spuren),
/// damit die Zeitleiste dieselben Zeilen zeigt. Die Zeile "+ Send Spur" am Ende reserviert
/// [`TRAILING_ROWS`]. Unter einer Spur in `shown` liegt je Automation Zeile eine Platzhalter
/// Spur mit genau dieser Lane (und Farbe und festem Wert der Spur), dazu eine leere für "+ Lane".
pub fn ordered_project(project: &Project, shown: &LanesShown) -> Project {
    // Die Kopie braucht die Zähler des Projekts, die privat sind, daher erst klonen und dann
    // die Spuren in Listenreihenfolge neu legen.
    let mut ordered = project.clone();
    let mut lane_rows = 0_u32;
    let mut take_count = 0_u32;
    let mut next_take_row = || {
        let id = TrackId(TAKE_ROW_ID_BASE + take_count);
        take_count += 1;
        id
    };
    let mut next_id = || {
        let id = TrackId(LANE_ROW_ID_BASE + lane_rows);
        lane_rows += 1;
        id
    };
    ordered.tracks = list_rows_with(project, shown)
        .into_iter()
        .filter_map(|row| match row {
            ListRow::Track(track) => Some(track.clone()),
            ListRow::AddTrack => Some(gap_track()),
            ListRow::Take { track, group, take } => Some(take_row_track(
                next_take_row(),
                track,
                TakeRow {
                    group,
                    take: Some(take),
                },
            )),
            ListRow::TakeFooter { track, group } => Some(take_row_track(
                next_take_row(),
                track,
                TakeRow { group, take: None },
            )),
            ListRow::Lane { track, lane } => Some(lane_row_track(next_id(), track, Some(lane))),
            ListRow::AddLane(track) => Some(lane_row_track(next_id(), track, None)),
            ListRow::MasterLane(lane) => Some(master_row_track(next_id(), Some(lane))),
            ListRow::MasterAddLane => Some(master_row_track(next_id(), None)),
            ListRow::AddSend => None,
        })
        .collect();
    ordered
}

/// Die Platzhalter Spur einer Automation Zeile: ohne Clips, Art Bus (nimmt keine Clips), Farbe
/// und fester Pegel und Pan der Spur, dazu die Lane. Die Spur der Lane steht in ihrem Ziel.
fn lane_row_track(id: TrackId, owner: &Track, lane: Option<&AutoLane>) -> Track {
    let mut row = Track::new(id, "", owner.color, TrackKind::Bus);
    row.volume_db = owner.volume_db;
    row.pan = owner.pan;
    row.lanes = lane.cloned().into_iter().collect();
    row
}

/// Die Farbe der Automation Zeilen des Masters (wie das neutrale Quadrat der Master Zeile).
pub const MASTER_LANE_COLOR: Rgb = Rgb(150, 150, 160);

/// Die Platzhalter Spur einer Automation Zeile des Masters, wie [`lane_row_track`].
fn master_row_track(id: TrackId, lane: Option<&AutoLane>) -> Track {
    let mut row = Track::new(id, "", MASTER_LANE_COLOR, TrackKind::Bus);
    row.lanes = lane.cloned().into_iter().collect();
    row
}

/// Die leere Platzhalter Spur für die Zeile "+ Spur": ohne Clips, die Zeitleiste zeichnet nur
/// eine leere Zeile. Die Art ist Bus, denn Bus Spuren nehmen keine Clips: ein gezogener Clip
/// kann dort nicht landen (`timeline::edit::compatible`).
fn gap_track() -> Track {
    Track::new(GAP_TRACK_ID, "", Rgb(0, 0, 0), TrackKind::Bus)
}

/// Ob es den Clip in der Spur noch gibt.
pub fn clip_exists(project: &Project, track: TrackId, clip: ClipId) -> bool {
    project
        .track(track)
        .is_some_and(|t| t.clips.iter().any(|c| c.id == clip))
}

/// Die eine Quelle der senkrechten Scroll Position von Spurliste und Zeitleiste.
///
/// Wer scrollt, meldet es hier. Die Rückgabe sagt, ob die andere Spalte nachgeführt werden
/// muss. Die Spalte, von der die Bewegung kommt, wird nie zurückgestoßen, so gibt es keine
/// Rückkopplung.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SharedScroll {
    y: f32,
}

impl SharedScroll {
    /// Aktuelle Position in Pixeln, 0 ist ganz oben.
    pub fn y(&self) -> f32 {
        self.y
    }

    /// Die Zeitleiste hat selbst gescrollt (oder sich neu geklemmt) und steht jetzt bei `y`.
    /// Gibt zurück, ob sich die Position geändert hat, dann muss die Spurliste neu zeichnen.
    pub fn from_timeline(&mut self, y: f32) -> bool {
        if !y.is_finite() || y == self.y {
            return false;
        }
        self.y = y;
        true
    }

    /// Mausrad über der Spurliste: `dy` ist der Radschritt in Pixeln (positiv schiebt den
    /// Inhalt nach unten, also zurück nach oben). `clamp` begrenzt das Ergebnis auf den
    /// scrollbaren Bereich. Gibt die neue Position zurück, die an die Zeitleiste zu geben ist,
    /// oder `None`, wenn sich nichts ändert.
    pub fn from_list_wheel(&mut self, dy: f32, clamp: impl FnOnce(f32) -> f32) -> Option<f32> {
        if !dy.is_finite() {
            return None;
        }
        let wanted = clamp(self.y - dy);
        // Ein Klemmer, der Unsinn liefert, bewegt nichts.
        (wanted.is_finite() && wanted != self.y).then(|| {
            self.y = wanted;
            wanted
        })
    }
}

/// Der Tick, auf den ein Engine Ereignis den Abspielkopf der Song Seite setzt, `None` für
/// Ereignisse ohne Bezug. Ein Step der Engine ist ein Sechzehntel, ein gestoppter Transport
/// setzt auf den Songanfang zurück.
pub fn playhead_from_event(event: &Event) -> Option<Tick> {
    match *event {
        Event::Playhead { step } => Some(step_to_tick(step)),
        Event::Position { tick, .. } => Some(Tick(tick)),
        Event::Transport { playing: false, .. } => Some(Tick::ZERO),
        Event::Transport { .. } | Event::Level { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::time_display::{format_position, step_to_tick};
    use crate::design::TRACK_ROW_H;
    use crate::song::demo::demo_project;
    use crate::song::track_list::{list_rows, list_tracks};
    use crate::timeline::geometry::{max_scroll_y, row_top, rows_view_h};
    use rustdaw_model::AutoLane;

    fn names(p: &Project) -> Vec<String> {
        p.tracks.iter().map(|t| t.name.clone()).collect()
    }

    /// Demo Projekt mit einem Bus mitten zwischen den Spuren und einer Spur am Ende.
    fn mixed() -> Project {
        let mut p = demo_project();
        let id = p.next_track_id();
        p.tracks
            .insert(2, Track::new(id, "Room", Rgb(1, 1, 1), TrackKind::Bus));
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Ende", Rgb(1, 1, 1), TrackKind::Audio));
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Plate", Rgb(1, 1, 1), TrackKind::Bus));
        p
    }

    // ---- Bündigkeit ----

    #[test]
    fn rows_of_both_columns_start_at_the_same_height() {
        assert_eq!(LIST_ROWS_TOP, HEADER_H);
        assert_eq!(LIST_ROWS_TOP, RULER_H + TRACK_HEADER_H);
    }

    #[test]
    fn every_row_top_matches_between_list_and_timeline_for_any_scroll() {
        for scroll in [0.0, 1.0, 27.5, 54.0, 100.0, 431.0] {
            for index in 0..20 {
                let list = list_row_top(index, TRACK_ROW_H, scroll);
                let timeline = HEADER_H + row_top(index, TRACK_ROW_H, scroll);
                assert_eq!(list, timeline, "Zeile {index}, Scroll {scroll}");
            }
        }
    }

    #[test]
    fn at_max_scroll_the_last_row_ends_at_the_bottom_of_both_columns() {
        let p = mixed();
        let rows = ordered_project(&p, &Default::default()).tracks.len() + TRAILING_ROWS;
        // Gleiche Höhe der Spalten unter dem Kopf: die Zeitleiste ist so hoch wie die Spalte
        // der Spurliste, ihr Zeilenbereich ist rows_view_h hoch.
        let total_h = 500.0;
        let view_h = rows_view_h(total_h);
        let max = max_scroll_y(rows, TRACK_ROW_H, view_h);
        assert!(max > 0.0);
        let last = rows - 1;
        let list_bottom = list_row_top(last, TRACK_ROW_H, max) + TRACK_ROW_H;
        let timeline_bottom = HEADER_H + row_top(last, TRACK_ROW_H, max) + TRACK_ROW_H;
        assert_eq!(list_bottom, total_h);
        assert_eq!(timeline_bottom, total_h);
        // Ohne die reservierten Zeilen würde die Zeitleiste früher anhalten.
        assert!(max_scroll_y(rows - TRAILING_ROWS, TRACK_ROW_H, view_h) < max);
    }

    /// Projekte für die Bündigkeit: leer, nur normale Spuren, nur Busse, gemischt, Demo.
    fn layouts() -> Vec<Project> {
        let mut only_buses = mixed();
        only_buses.tracks.retain(|t| t.kind == TrackKind::Bus);
        let mut only_normal = mixed();
        only_normal.tracks.retain(|t| t.kind != TrackKind::Bus);
        vec![
            Project::new("leer"),
            only_normal,
            only_buses,
            mixed(),
            demo_project(),
        ]
    }

    #[test]
    fn every_list_row_has_a_timeline_row_at_the_same_height_and_place() {
        for p in layouts() {
            let rows = list_rows(&p);
            let ordered = ordered_project(&p, &Default::default());
            // Die Zeitleiste hat so viele Zeilen wie die Spurliste.
            assert_eq!(
                ordered.tracks.len() + TRAILING_ROWS,
                rows.len(),
                "{}",
                p.name
            );
            for scroll in [0.0, 13.0, 54.0, 200.0] {
                for (i, row) in rows.iter().enumerate() {
                    let list = list_row_top(i, TRACK_ROW_H, scroll);
                    let timeline = HEADER_H + row_top(i, TRACK_ROW_H, scroll);
                    assert_eq!(list, timeline, "{} Zeile {i}", p.name);
                    // Und es ist die passende Zeile: Spur auf Spur, "+ Spur" auf der leeren
                    // Platzhalter Zeile, "+ Send Spur" auf einer der reservierten Zeilen.
                    match (row, ordered.tracks.get(i)) {
                        (ListRow::Track(t), Some(o)) => assert_eq!(t.id, o.id),
                        (ListRow::AddTrack, Some(o)) => {
                            assert_eq!(o.id, GAP_TRACK_ID);
                            assert!(o.clips.is_empty());
                        }
                        (ListRow::AddSend, None) => {}
                        (row, o) => panic!("{} Zeile {i}: {row:?} gegen {o:?}", p.name),
                    }
                }
            }
        }
    }

    #[test]
    fn collapsed_rows_stay_flush_between_list_and_timeline() {
        use crate::song::track_layout::{COLLAPSED_ROW_H, Collapsed, row_layout};
        use crate::timeline::rows::RowHeights;
        for p in layouts() {
            let mut collapsed = Collapsed::default();
            // Jede zweite Spur einklappen.
            for t in p.tracks.iter().step_by(2) {
                collapsed.toggle(t.id);
            }
            let layout = row_layout(&p, &collapsed, &Default::default());
            let rows = list_rows(&p);
            assert_eq!(layout.len(), rows.len(), "{}", p.name);
            for (i, row) in rows.iter().enumerate() {
                let expected = match row {
                    ListRow::Track(t) if collapsed.contains(t.id) => COLLAPSED_ROW_H,
                    _ => TRACK_ROW_H,
                };
                assert_eq!((&layout).height(i), expected, "{} Zeile {i}", p.name);
                for scroll in [0.0, 13.0, 90.0] {
                    assert_eq!(
                        list_row_top(i, &layout, scroll),
                        HEADER_H + row_top(i, &layout, scroll),
                        "{} Zeile {i}",
                        p.name
                    );
                }
            }
            // Ganz unten enden beide Spalten auf derselben Höhe.
            let total_h = 300.0;
            let view_h = rows_view_h(total_h);
            let max = max_scroll_y(rows.len(), &layout, view_h);
            if max > 0.0 {
                let last = rows.len() - 1;
                let bottom = list_row_top(last, &layout, max) + (&layout).height(last);
                assert_eq!(bottom, total_h, "{}", p.name);
            }
        }
    }

    #[test]
    fn the_gap_row_has_no_clips_and_no_real_track_id() {
        for p in layouts() {
            let ordered = ordered_project(&p, &Default::default());
            let gaps: Vec<_> = ordered
                .tracks
                .iter()
                .filter(|t| t.id == GAP_TRACK_ID)
                .collect();
            assert_eq!(gaps.len(), 1, "{}", p.name);
            assert!(gaps[0].clips.is_empty());
            assert!(p.track(GAP_TRACK_ID).is_none());
        }
    }

    // ---- Platzhalter Zeile ----

    #[test]
    fn no_clip_may_land_on_the_gap_row() {
        use crate::timeline::edit::compatible;
        for p in layouts() {
            let ordered = ordered_project(&p, &Default::default());
            let Some(gap) = ordered.track(GAP_TRACK_ID) else {
                panic!("{}: keine Platzhalter Zeile", p.name)
            };
            for from in [TrackKind::Audio, TrackKind::Midi, TrackKind::Bus] {
                assert!(!compatible(from, gap.kind), "{} von {from:?}", p.name);
            }
        }
    }

    #[test]
    fn the_list_never_shows_the_gap_track_as_a_track_row() {
        for p in layouts() {
            for row in list_rows(&p) {
                if let ListRow::Track(t) = row {
                    assert_ne!(t.id, GAP_TRACK_ID, "{}", p.name);
                }
            }
        }
    }

    #[test]
    fn inserts_never_target_the_gap_track() {
        use crate::song::inserts::{ChipAction, EFFECTS, action_edit, insert_edit};
        for p in layouts() {
            assert!(insert_edit(&p, GAP_TRACK_ID, 0, &EFFECTS[0]).is_none());
            for action in [
                ChipAction::ToggleBypass,
                ChipAction::MoveLeft,
                ChipAction::MoveRight,
                ChipAction::Remove,
            ] {
                assert!(action_edit(&p, GAP_TRACK_ID, 0, action).is_none());
            }
        }
    }

    // ---- Zeilenreihenfolge ----

    #[test]
    fn timeline_rows_follow_the_track_list_order() {
        let p = mixed();
        let list: Vec<String> = list_tracks(&p).map(|t| t.name.clone()).collect();
        let ordered = ordered_project(&p, &Default::default());
        // Ohne die Platzhalter Zeile sind es dieselben Spuren in derselben Reihenfolge.
        let real: Vec<String> = ordered
            .tracks
            .iter()
            .filter(|t| t.id != GAP_TRACK_ID)
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(real, list);
        // Die Busse stehen hinten, auch der in der Mitte der Projektliste, und die Platzhalter
        // Zeile liegt vor ihnen, hinter der letzten normalen Spur.
        assert_eq!(&list[list.len() - 2..], ["Room", "Plate"]);
        let names = names(&ordered);
        assert_eq!(&names[names.len() - 3..], ["", "Room", "Plate"]);
    }

    #[test]
    fn ordering_keeps_everything_but_the_track_order() {
        let p = mixed();
        let ordered = ordered_project(&p, &Default::default());
        assert_eq!(ordered.name, p.name);
        assert_eq!(ordered.tempo_map, p.tempo_map);
        assert_eq!(ordered.sections, p.sections);
        assert_eq!(ordered.loop_range, p.loop_range);
        assert_eq!(ordered.tracks.len(), p.tracks.len() + 1);
        for t in &p.tracks {
            assert_eq!(ordered.track(t.id), Some(t));
        }
    }

    #[test]
    fn ordering_a_project_without_buses_only_appends_the_gap_row() {
        let p = demo_project();
        let ordered = ordered_project(&p, &Default::default());
        assert_eq!(&ordered.tracks[..p.tracks.len()], &p.tracks[..]);
        assert_eq!(ordered.tracks.len(), p.tracks.len() + 1);
        // Ein leeres Projekt hat nur die Platzhalter Zeile für "+ Spur".
        let empty = ordered_project(&Project::new("leer"), &Default::default());
        assert_eq!(empty.tracks.len(), 1);
        assert_eq!(empty.tracks[0].id, GAP_TRACK_ID);
    }

    #[test]
    fn clip_exists_finds_only_clips_of_that_track() {
        let p = demo_project();
        let Some(drums) = p.tracks.first() else {
            panic!("keine Spur")
        };
        let Some(clip) = drums.clips.first() else {
            panic!("kein Clip")
        };
        assert!(clip_exists(&p, drums.id, clip.id));
        // ClipId ist im Projekt eindeutig, in einer anderen Spur gibt es sie nicht.
        let other = p.tracks[1].id;
        assert!(!clip_exists(&p, other, clip.id));
        assert!(!clip_exists(&p, TrackId(999), clip.id));
        assert!(!clip_exists(&p, drums.id, ClipId(9999)));
    }

    // ---- Scroll ----

    fn clamp_to(max: f32) -> impl Fn(f32) -> f32 {
        move |y| y.clamp(0.0, max)
    }

    #[test]
    fn list_wheel_down_moves_both_columns_by_the_same_amount() {
        let mut s = SharedScroll::default();
        // Rad nach unten drehen schiebt den Inhalt nach oben, die Position wächst.
        assert_eq!(s.from_list_wheel(-28.0, clamp_to(500.0)), Some(28.0));
        assert_eq!(s.y(), 28.0);
        assert_eq!(s.from_list_wheel(-28.0, clamp_to(500.0)), Some(56.0));
        assert_eq!(s.y(), 56.0);
        assert_eq!(s.from_list_wheel(28.0, clamp_to(500.0)), Some(28.0));
    }

    #[test]
    fn list_wheel_is_clamped_and_reports_nothing_at_the_ends() {
        let mut s = SharedScroll::default();
        assert_eq!(s.from_list_wheel(28.0, clamp_to(100.0)), None);
        assert_eq!(s.y(), 0.0);
        assert_eq!(s.from_list_wheel(-500.0, clamp_to(100.0)), Some(100.0));
        assert_eq!(s.from_list_wheel(-28.0, clamp_to(100.0)), None);
        assert_eq!(s.y(), 100.0);
    }

    #[test]
    fn timeline_scroll_is_adopted_without_pushing_back() {
        let mut s = SharedScroll::default();
        assert!(s.from_timeline(81.0));
        assert_eq!(s.y(), 81.0);
        // Dieselbe Position noch einmal: nichts zu tun, die Liste zeichnet nicht neu.
        assert!(!s.from_timeline(81.0));
        // Das Rad über der Liste setzt bei der Position der Zeitleiste fort.
        assert_eq!(s.from_list_wheel(-19.0, clamp_to(500.0)), Some(100.0));
    }

    #[test]
    fn timeline_scroll_with_garbage_values_is_ignored() {
        let mut s = SharedScroll::default();
        assert!(s.from_timeline(40.0));
        assert!(!s.from_timeline(f32::NAN));
        assert!(!s.from_timeline(f32::INFINITY));
        assert_eq!(s.y(), 40.0);
    }

    #[test]
    fn two_columns_never_trigger_each_other() {
        // Zwei Ansichten mit eigener Position, SharedScroll als Quelle. Jede Bewegung darf
        // höchstens die andere Spalte anstoßen, nie die eigene, und am Ende stehen beide gleich.
        let (mut list, mut timeline) = (0.0_f32, 0.0_f32);
        let mut s = SharedScroll::default();
        let mut pushes_to_timeline = 0;
        let mut pushes_to_list = 0;
        let clamp = clamp_to(300.0);
        for step in 0..40 {
            if step % 3 == 0 {
                // Rad über der Zeitleiste: sie klemmt selbst und meldet ihre Position.
                timeline = (timeline + 28.0).clamp(0.0, 300.0);
                if s.from_timeline(timeline) {
                    pushes_to_list += 1;
                    list = s.y();
                }
            } else if let Some(y) = s.from_list_wheel(-19.0, &clamp) {
                list = s.y();
                timeline = y;
                pushes_to_timeline += 1;
            }
            assert_eq!(list, timeline, "Schritt {step}");
            assert_eq!(s.y(), timeline);
        }
        assert!(pushes_to_list > 0 && pushes_to_timeline > 0);
        // Am Anschlag ändert sich nichts mehr und es wird nichts mehr gemeldet.
        assert_eq!(s.y(), 300.0);
        assert_eq!(s.from_list_wheel(-19.0, &clamp), None);
        assert!(!s.from_timeline(300.0));
    }

    // ---- Abspielkopf ----

    #[test]
    fn engine_step_becomes_a_sixteenth_tick() {
        assert_eq!(
            playhead_from_event(&Event::Playhead { step: 0 }),
            Some(Tick::ZERO)
        );
        assert_eq!(
            playhead_from_event(&Event::Playhead { step: 4 }),
            Some(Tick(960))
        );
        assert_eq!(
            playhead_from_event(&Event::Playhead { step: 36 }),
            Some(step_to_tick(36))
        );
        // Dieselbe Umrechnung wie in der Zeitanzeige: Step 36 ist 003.2.01.
        let map = demo_project().tempo_map;
        let tick = playhead_from_event(&Event::Playhead { step: 36 });
        assert_eq!(
            tick.map(|t| format_position(t, &map)).as_deref(),
            Some("003.2.01")
        );
    }

    #[test]
    fn a_song_position_sets_the_playhead_to_its_tick() {
        let map = demo_project().tempo_map;
        let tick = playhead_from_event(&Event::Position {
            tick: 4 * 3840 + 960 + 240,
            plan: 1,
        });
        assert_eq!(tick, Some(Tick(4 * 3840 + 960 + 240)));
        assert_eq!(
            tick.map(|t| format_position(t, &map)).as_deref(),
            Some("005.2.02")
        );
    }

    #[test]
    fn stopped_transport_rewinds_and_other_events_are_ignored() {
        assert_eq!(
            playhead_from_event(&Event::Transport {
                playing: false,
                bpm: 120.0
            }),
            Some(Tick::ZERO)
        );
        assert_eq!(
            playhead_from_event(&Event::Transport {
                playing: true,
                bpm: 120.0
            }),
            None
        );
    }

    #[test]
    fn the_largest_step_does_not_overflow() {
        assert_eq!(
            playhead_from_event(&Event::Playhead { step: u16::MAX }),
            Some(Tick(u64::from(u16::MAX) * 240))
        );
    }

    // ---- Automation Zeilen ----

    /// `mixed()` mit Lanes: Drums mit Lautstärke und Pan, Ende mit Pan, Room (Bus) mit
    /// Lautstärke. Zeilen zeigen Drums, Ende und Room.
    fn with_lanes() -> (Project, LanesShown) {
        use rustdaw_model::AutoTarget;
        let mut p = mixed();
        let ids: Vec<(TrackId, &str)> = p.tracks.iter().map(|t| (t.id, t.name.as_str())).collect();
        let find = |name: &str| ids.iter().find(|(_, n)| *n == name).map(|(id, _)| *id);
        let (drums, ende, room) = (find("Drums"), find("Ende"), find("Room"));
        let (Some(drums), Some(ende), Some(room)) = (drums, ende, room) else {
            panic!("Spuren fehlen")
        };
        let add = |p: &mut Project, track: TrackId, target: AutoTarget| {
            let id = p.next_lane_id();
            if let Some(t) = p.track_mut(track) {
                t.lanes.push(AutoLane::new(id, target));
            }
        };
        add(&mut p, drums, AutoTarget::TrackVolume(drums));
        add(&mut p, drums, AutoTarget::TrackPan(drums));
        add(&mut p, ende, AutoTarget::TrackPan(ende));
        add(&mut p, room, AutoTarget::TrackVolume(room));
        p.master_inserts[0] = rustdaw_model::Slot::Plugin {
            name: "Limiter".to_owned(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        let id = p.next_lane_id();
        p.master_lanes
            .push(AutoLane::new(id, AutoTarget::MasterVolume));
        let mut shown = LanesShown::default();
        for t in [drums, ende, room] {
            shown.show(t);
        }
        shown.toggle_master();
        (p, shown)
    }

    #[test]
    fn every_list_row_has_a_timeline_row_with_lane_rows_shown() {
        let (p, shown) = with_lanes();
        let rows = list_rows_with(&p, &shown);
        let ordered = ordered_project(&p, &shown);
        assert_eq!(ordered.tracks.len() + TRAILING_ROWS, rows.len());
        for (i, row) in rows.iter().enumerate() {
            let placeholder = ordered.tracks.get(i);
            match (row, placeholder) {
                (ListRow::Track(t), Some(o)) => assert_eq!(t.id, o.id, "Zeile {i}"),
                (ListRow::AddTrack, Some(o)) => assert_eq!(o.id, GAP_TRACK_ID),
                (ListRow::Lane { track, lane }, Some(o)) => {
                    assert!(is_lane_row(o.id) && is_placeholder(o.id), "Zeile {i}");
                    assert_eq!(o.lanes, [(*lane).clone()]);
                    assert_eq!(o.color, track.color);
                    assert!(o.clips.is_empty());
                    assert_eq!(o.kind, TrackKind::Bus);
                }
                (ListRow::AddLane(track), Some(o)) => {
                    assert!(is_lane_row(o.id), "Zeile {i}");
                    assert!(o.lanes.is_empty());
                    assert_eq!(o.color, track.color);
                }
                (ListRow::MasterLane(lane), Some(o)) => {
                    assert!(is_lane_row(o.id), "Zeile {i}");
                    assert_eq!(o.lanes, [(*lane).clone()]);
                    assert_eq!(o.kind, TrackKind::Bus);
                }
                (ListRow::MasterAddLane, Some(o)) => {
                    assert!(is_lane_row(o.id) && o.lanes.is_empty(), "Zeile {i}");
                }
                (ListRow::AddSend, None) => {}
                (row, o) => panic!("Zeile {i}: {row:?} gegen {o:?}"),
            }
        }
    }

    #[test]
    fn lane_rows_sit_directly_below_their_track_with_the_right_heights() {
        use crate::design::{LANE_ADD_ROW_H, LANE_ROW_H};
        use crate::song::track_layout::{Collapsed, row_layout};
        use crate::timeline::rows::RowHeights;
        let (p, shown) = with_lanes();
        let rows = list_rows_with(&p, &shown);
        let layout = row_layout(&p, &Collapsed::default(), &shown);
        assert_eq!(layout.len(), rows.len());
        let mut owner: Option<TrackId> = None;
        for (i, row) in rows.iter().enumerate() {
            let h = (&layout).height(i);
            match row {
                ListRow::Track(t) => {
                    owner = Some(t.id);
                    assert_eq!(h, TRACK_ROW_H);
                }
                ListRow::Lane { track, lane } => {
                    assert_eq!(Some(track.id), owner, "Lane steht unter ihrer Spur");
                    assert_eq!(h, LANE_ROW_H);
                    assert_eq!(
                        crate::timeline::lane_target::owner_of(lane.target),
                        crate::timeline::lane_target::LaneOwner::Track(track.id)
                    );
                }
                ListRow::MasterLane(_) => {
                    assert_eq!(owner, None, "die Master Zeilen stehen vor der ersten Spur");
                    assert_eq!(h, LANE_ROW_H);
                }
                ListRow::MasterAddLane => {
                    assert_eq!(owner, None);
                    assert_eq!(h, LANE_ADD_ROW_H);
                }
                ListRow::AddLane(t) => {
                    assert_eq!(Some(t.id), owner);
                    assert_eq!(h, LANE_ADD_ROW_H);
                }
                ListRow::Take { .. } | ListRow::TakeFooter { .. } => {
                    panic!("ohne aufgeklappte Takes keine Zeile")
                }
                ListRow::AddTrack | ListRow::AddSend => assert_eq!(h, TRACK_ROW_H),
            }
        }
        // Mute ist bei Drums noch frei: die Zeile "+ Lane" bleibt.
        let drums_rows = rows
            .iter()
            .filter(|r| matches!(r, ListRow::AddLane(t) if t.name == "Drums"))
            .count();
        assert_eq!(drums_rows, 1);
        // Die Master Zeilen stehen ganz oben.
        assert!(matches!(rows.first(), Some(ListRow::MasterLane(_))));
        assert!(matches!(rows.get(1), Some(ListRow::MasterAddLane)));
    }

    #[test]
    fn lane_rows_stay_flush_between_list_and_timeline_with_chord_and_tempo_lane() {
        use crate::song::master_row::{lane_h, list_rows_top};
        use crate::song::track_layout::{Collapsed, row_layout};
        use crate::timeline::chordlane::header_height;
        use crate::timeline::rows::RowHeights;
        let (p, shown) = with_lanes();
        let mut collapsed = Collapsed::default();
        collapsed.toggle(p.tracks[1].id);
        let layout = row_layout(&p, &collapsed, &shown);
        let count = list_rows_with(&p, &shown).len();
        for chord in [false, true] {
            for tempo in [false, true] {
                for scroll in [0.0, 13.0, 90.0, 300.0] {
                    for i in 0..count {
                        let list = list_rows_top(chord, tempo) + (&layout).top(i) - scroll;
                        let timeline =
                            header_height(chord, tempo, lane_h()) + row_top(i, &layout, scroll);
                        assert_eq!(list, timeline, "Zeile {i}, Akkord {chord}, Tempo {tempo}");
                    }
                }
            }
        }
        // Ganz unten enden beide Spalten auf derselben Höhe.
        let total_h = 400.0;
        let view_h = rows_view_h(total_h);
        let max = max_scroll_y(count, &layout, view_h);
        if max > 0.0 {
            let last = count - 1;
            let bottom = list_row_top(last, &layout, max) + (&layout).height(last);
            assert_eq!(bottom, total_h);
        }
    }

    #[test]
    fn hidden_lanes_add_no_rows_and_other_tracks_stay_as_they_were() {
        let (p, _) = with_lanes();
        let none = LanesShown::default();
        assert_eq!(list_rows_with(&p, &none).len(), list_rows(&p).len());
        assert_eq!(
            ordered_project(&p, &none).tracks.len(),
            p.tracks.len() + 1,
            "nur die Zeile + Spur kommt dazu"
        );
    }

    #[test]
    fn lane_row_ids_are_placeholders_and_never_real_tracks() {
        let (p, shown) = with_lanes();
        let ordered = ordered_project(&p, &shown);
        let mut seen = Vec::new();
        for t in &ordered.tracks {
            if is_lane_row(t.id) {
                assert!(p.track(t.id).is_none());
                assert!(!seen.contains(&t.id), "Kennungen sind eindeutig");
                seen.push(t.id);
            }
        }
        assert!(seen.len() >= 4);
        assert!(is_placeholder(GAP_TRACK_ID));
        assert!(!is_lane_row(GAP_TRACK_ID));
        assert!(!is_placeholder(TrackId(0)));
    }

    #[test]
    fn the_track_blocks_fold_the_lane_rows_into_their_track() {
        use crate::song::track_layout::{Collapsed, row_layout, track_blocks};
        use crate::timeline::rows::RowHeights;
        let (p, shown) = with_lanes();
        let collapsed = Collapsed::default();
        let blocks = track_blocks(&p, &collapsed, &shown);
        let plain = row_layout(&p, &collapsed, &LanesShown::default());
        let full = row_layout(&p, &collapsed, &shown);
        assert_eq!(blocks.len(), plain.len(), "ein Block je Zeile ohne Lanes");
        let master = crate::song::track_layout::master_lanes_h(&p, &shown);
        assert!(master > 0.0);
        assert_eq!(
            blocks.total() + master,
            full.total(),
            "gleiche Gesamthöhe, die Master Zeilen stehen über den Blöcken"
        );
        assert!((&blocks).height(0) > (&plain).height(0));
        // Die Lücke zwischen zwei Spuren liegt an der Grenze des Blocks, nie mitten in seinen
        // Automation Zeilen: eine Höhe knapp über dem Ende von Drums samt Lanes ist Lücke 1.
        use crate::song::track_ops::nearest_gap;
        let drums_block = (&blocks).height(0);
        let rows = plain.len();
        assert_eq!(nearest_gap(drums_block - 1.0, &blocks, rows), 1);
        assert_eq!(nearest_gap(1.0, &blocks, rows), 0);
        assert_eq!(nearest_gap(drums_block + 1.0, &blocks, rows), 1);
    }

    #[test]
    fn take_rows_have_a_timeline_row_at_the_same_height() {
        use crate::design::{TAKE_FOOT_H, TAKE_ROW_H};
        use crate::song::track_layout::{Collapsed, row_layout, track_blocks};
        use crate::timeline::rows::RowHeights;
        use rustdaw_model::{AssetId, Take, TakeGroup};
        let mut p = mixed();
        let id = p.next_take_group_id();
        let takes = (0..2)
            .map(|i| Take {
                id: p.next_take_id(),
                name: format!("Take {}", i + 1),
                asset: AssetId(0),
                offset: Tick::ZERO,
                lead: Tick::ZERO,
                length: Tick(100),
                gain_db: 0.0,
            })
            .collect();
        p.tracks[0].take_groups.push(TakeGroup {
            id,
            start: Tick::ZERO,
            length: Tick(100),
            takes,
            comp: Vec::new(),
        });
        let mut shown = LanesShown::default();
        let closed = ordered_project(&p, &shown).tracks.len();
        shown.show_takes(p.tracks[0].id);
        let rows = list_rows_with(&p, &shown);
        let ordered = ordered_project(&p, &shown);
        let layout = row_layout(&p, &Collapsed::default(), &shown);
        assert_eq!(
            ordered.tracks.len(),
            closed + 3,
            "zwei Takes und die Fußzeile"
        );
        assert_eq!(ordered.tracks.len() + TRAILING_ROWS, rows.len());
        for (i, (row, o)) in rows.iter().zip(&ordered.tracks).enumerate() {
            let h = (&layout).height(i);
            match row {
                ListRow::Take { track, take, .. } => {
                    assert!(is_placeholder(o.id) && !is_lane_row(o.id), "Zeile {i}");
                    assert_eq!(o.take_groups[0].takes, std::slice::from_ref(*take));
                    assert_eq!((o.color, h), (track.color, TAKE_ROW_H));
                }
                ListRow::TakeFooter { group, .. } => {
                    assert!(is_placeholder(o.id), "Zeile {i}");
                    assert_eq!(o.take_groups[0].id, group.id);
                    assert!(o.take_groups[0].takes.is_empty());
                    assert_eq!(h, TAKE_FOOT_H);
                }
                _ => {}
            }
        }
        // Beim Ziehen einer Spur gehören ihre Take Zeilen zu ihrem Block.
        let blocks = track_blocks(&p, &Collapsed::default(), &shown);
        assert_eq!(
            (&blocks).height(0),
            TRACK_ROW_H + 2.0 * TAKE_ROW_H + TAKE_FOOT_H
        );
    }
}
