//! Reiter, Ausgangsfilter und Bus Wahl des Vollbild Mixers ohne gpui.
//!
//! Das Modell kennt noch keinen Ausgang je Spur, alle Spuren gehen auf den Master ("Main").
//! Der Filter "Output" zeigt deshalb für einen Bus die Spuren, die einen Send auf ihn haben,
//! und den Bus selbst. Die Wahl "Bus" bestimmt, welcher Bus im Reiter Sends hervorgehoben wird.

use rustdaw_model::{Project, Track, TrackId, TrackKind};

/// Ein Reiter der oberen Leiste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MixerTab {
    /// Alles kompakt, wie im Entwurf.
    #[default]
    Channels,
    /// Alle zehn Insert Plätze, keine Sends.
    Inserts,
    /// Alle Sends, keine Inserts, der gewählte Bus hervorgehoben.
    Sends,
    /// Ausgang und Send Ziele als Pfeile, keine Inserts.
    Routing,
}

impl MixerTab {
    /// Alle Reiter in der Reihenfolge der Leiste.
    pub const ALL: [MixerTab; 4] = [
        MixerTab::Channels,
        MixerTab::Inserts,
        MixerTab::Sends,
        MixerTab::Routing,
    ];

    /// Beschriftung, wie im Entwurf englisch.
    pub const fn label(self) -> &'static str {
        match self {
            MixerTab::Channels => "Channels",
            MixerTab::Inserts => "Inserts",
            MixerTab::Sends => "Sends",
            MixerTab::Routing => "Routing",
        }
    }
}

/// Wie viele Zeilen ein Abschnitt des Kanalzugs zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Abschnitt fehlt.
    Hidden,
    /// Höchstens so viele Zeilen, der Rest als "+n".
    Compact(usize),
    /// Alle Plätze (zehn) und die Zeile "+".
    All,
}

/// Welche Abschnitte ein Kanalzug im Reiter zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sections {
    /// Insert Liste.
    pub inserts: Rows,
    /// Send Liste.
    pub sends: Rows,
    /// Sends als Pfeile zu ihrem Ziel (Reiter Routing).
    pub arrows: bool,
    /// Sends auf den gewählten Bus hervorheben (Reiter Sends).
    pub highlight_bus: bool,
}

/// Zeilen der Insert Liste im Reiter Channels: vier Plugins und "+", wie im Entwurf.
pub const COMPACT_INSERT_ROWS: usize = 5;
/// Zeilen der Send Liste im Reiter Channels: zwei Sends und "+".
pub const COMPACT_SEND_ROWS: usize = 3;

/// Die Abschnitte des Kanalzugs für den Reiter.
pub fn sections(_tab: MixerTab) -> Sections {
    Sections {
        inserts: Rows::Hidden,
        sends: Rows::Hidden,
        arrows: false,
        highlight_bus: false,
    }
}

/// Der Filter "Output" der oberen Leiste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutputFilter {
    /// Alle Kanalzüge.
    #[default]
    All,
    /// Nur der Bus und die Spuren mit einem Send auf ihn.
    Bus(TrackId),
}

/// Beschriftung für alle Kanalzüge, wie im Entwurf.
pub const ALL_CHANNELS: &str = "All Channels";

/// Die Bus Spuren in der Reihenfolge des Mixers.
pub fn buses(_project: &Project) -> Vec<TrackId> {
    Vec::new()
}

/// Die Einträge des Filters: alle Kanalzüge, dann jeder Bus.
pub fn filter_options(_project: &Project) -> Vec<OutputFilter> {
    Vec::new()
}

/// Der Filter, der noch gilt: ein Bus, den es nicht mehr gibt, wird zu "alle".
pub fn resolve_filter(_project: &Project, filter: OutputFilter) -> OutputFilter {
    filter
}

/// Beschriftung eines Filters: [`ALL_CHANNELS`] oder der Name des Busses.
pub fn filter_label(_project: &Project, _filter: OutputFilter) -> String {
    String::new()
}

/// Ob die Spur einen Send auf `bus` hat (auch stumm).
pub fn sends_to(_track: &Track, _bus: TrackId) -> bool {
    false
}

/// Die sichtbaren Kanalzüge von links nach rechts (ohne Master).
pub fn visible_strips(_project: &Project, _filter: OutputFilter) -> Vec<TrackId> {
    Vec::new()
}

/// Der gewählte Bus: `chosen`, solange es ihn als Bus gibt, sonst der erste Bus.
pub fn resolve_bus(_project: &Project, _chosen: Option<TrackId>) -> Option<TrackId> {
    None
}

/// Beschriftung der Bus Wahl: Name des Busses oder "—" ohne Bus.
pub fn bus_label(_project: &Project, _bus: Option<TrackId>) -> String {
    String::new()
}

/// Ob ein Bus Kanalzug (für die Farbe der Kopfzeile und den Ausgang).
pub fn is_bus(track: &Track) -> bool {
    track.kind == TrackKind::Bus
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::Rgb;

    fn add(p: &mut Project, name: &str, kind: TrackKind) -> TrackId {
        let id = p.next_track_id();
        p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        id
    }

    fn send(p: &mut Project, from: TrackId, slot: usize, to: TrackId) {
        if let Some(t) = p.track_mut(from) {
            t.sends[slot].target = Some(to);
        }
    }

    /// Drums, Bass, Room (Bus), Delay (Bus); Drums sendet auf Room.
    fn project() -> (Project, [TrackId; 4]) {
        let mut p = Project::new("T");
        let drums = add(&mut p, "Drums", TrackKind::Audio);
        let room = add(&mut p, "Room", TrackKind::Bus);
        let bass = add(&mut p, "Bass", TrackKind::Midi);
        let delay = add(&mut p, "Delay", TrackKind::Bus);
        send(&mut p, drums, 3, room);
        (p, [drums, bass, room, delay])
    }

    #[test]
    fn tabs_have_the_design_labels_in_order() {
        let labels: Vec<_> = MixerTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Channels", "Inserts", "Sends", "Routing"]);
        assert_eq!(MixerTab::default(), MixerTab::Channels);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn channels_is_compact_and_the_other_tabs_focus_one_section() {
        let c = sections(MixerTab::Channels);
        assert_eq!(c.inserts, Rows::Compact(COMPACT_INSERT_ROWS));
        assert_eq!(c.sends, Rows::Compact(COMPACT_SEND_ROWS));
        assert!(!c.arrows && !c.highlight_bus);
        let i = sections(MixerTab::Inserts);
        assert_eq!((i.inserts, i.sends), (Rows::All, Rows::Hidden));
        let s = sections(MixerTab::Sends);
        assert_eq!((s.inserts, s.sends), (Rows::Hidden, Rows::All));
        assert!(s.highlight_bus && !s.arrows);
        let r = sections(MixerTab::Routing);
        assert_eq!((r.inserts, r.sends), (Rows::Hidden, Rows::All));
        assert!(r.arrows && !r.highlight_bus);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn buses_follow_the_mixer_order() {
        let (p, [_, _, room, delay]) = project();
        assert_eq!(buses(&p), vec![room, delay]);
        assert!(buses(&Project::new("Leer")).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn filter_offers_all_then_every_bus_with_labels() {
        let (p, [_, _, room, delay]) = project();
        assert_eq!(
            filter_options(&p),
            vec![
                OutputFilter::All,
                OutputFilter::Bus(room),
                OutputFilter::Bus(delay)
            ]
        );
        assert_eq!(filter_label(&p, OutputFilter::All), ALL_CHANNELS);
        assert_eq!(filter_label(&p, OutputFilter::Bus(room)), "Room");
        assert_eq!(
            filter_options(&Project::new("Leer")),
            vec![OutputFilter::All]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn vanished_or_non_bus_filter_falls_back_to_all() {
        let (p, [drums, _, room, _]) = project();
        assert_eq!(
            resolve_filter(&p, OutputFilter::Bus(room)),
            OutputFilter::Bus(room)
        );
        assert_eq!(
            resolve_filter(&p, OutputFilter::Bus(drums)),
            OutputFilter::All
        );
        assert_eq!(
            resolve_filter(&p, OutputFilter::Bus(TrackId(99))),
            OutputFilter::All
        );
        assert_eq!(
            filter_label(&p, OutputFilter::Bus(TrackId(99))),
            ALL_CHANNELS
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn all_shows_every_strip_buses_last() {
        let (p, [drums, bass, room, delay]) = project();
        assert_eq!(
            visible_strips(&p, OutputFilter::All),
            vec![drums, bass, room, delay]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bus_filter_shows_its_senders_and_itself() {
        let (mut p, [drums, bass, room, delay]) = project();
        assert!(sends_to(p.track(drums).expect("drums"), room));
        assert!(!sends_to(p.track(bass).expect("bass"), room));
        assert_eq!(
            visible_strips(&p, OutputFilter::Bus(room)),
            vec![drums, room]
        );
        assert_eq!(visible_strips(&p, OutputFilter::Bus(delay)), vec![delay]);
        // Ein stummer Send zählt, er ist Routing, nicht Pegel.
        send(&mut p, bass, 0, delay);
        if let Some(t) = p.track_mut(bass) {
            t.sends[0].mute = true;
        }
        assert_eq!(
            visible_strips(&p, OutputFilter::Bus(delay)),
            vec![bass, delay]
        );
        // Ein verschwundener Bus zeigt alles.
        assert_eq!(visible_strips(&p, OutputFilter::Bus(TrackId(99))).len(), 4);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bus_choice_keeps_a_valid_bus_or_takes_the_first() {
        let (p, [drums, _, room, delay]) = project();
        assert_eq!(resolve_bus(&p, Some(delay)), Some(delay));
        assert_eq!(resolve_bus(&p, None), Some(room));
        assert_eq!(resolve_bus(&p, Some(drums)), Some(room));
        assert_eq!(resolve_bus(&p, Some(TrackId(99))), Some(room));
        assert_eq!(resolve_bus(&Project::new("Leer"), None), None);
        assert_eq!(bus_label(&p, Some(delay)), "Delay");
        assert_eq!(bus_label(&p, None), "—");
    }

    #[test]
    fn bus_kind_is_detected() {
        let (p, [drums, _, room, _]) = project();
        assert!(is_bus(p.track(room).expect("room")));
        assert!(!is_bus(p.track(drums).expect("drums")));
    }
}
