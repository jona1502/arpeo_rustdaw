//! Ghost Notes der Piano Roll, rein und ohne gpui.
//!
//! Ghost Notes sind die Noten anderer MIDI Clips im Zeitraum des offenen Clips. Die Piano Roll
//! zeigt sie blass hinter den eigenen Noten, bearbeiten lassen sie sich nicht. Hier stehen das
//! Sammeln aus dem Projekt ([`collect`]), die Umrechnung zwischen Song Ticks und Ticks im Clip
//! ([`to_local`], [`to_song`]), der Filter nach Schalter und Quelle ([`visible`]) und der
//! Treffertest für Strg+Klick ([`ghost_at`]).

use rustdaw_model::{ClipContent, ClipId, Note, Project, Tick, TrackId, TrackKind};

/// Woher die Ghost Notes kommen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GhostSource {
    /// Andere Clips aller MIDI Spuren.
    #[default]
    AllTracks,
    /// Nur andere Clips der Spur des offenen Clips.
    ThisTrack,
}

impl GhostSource {
    /// Alle Quellen in der Reihenfolge des Weiterschaltens.
    pub const ALL: [GhostSource; 2] = [GhostSource::AllTracks, GhostSource::ThisTrack];

    /// Deutscher Name für den Knopf.
    pub fn label(self) -> &'static str {
        match self {
            GhostSource::AllTracks => "Alle Spuren",
            GhostSource::ThisTrack => "Diese Spur",
        }
    }

    /// Die nächste Quelle, nach der letzten wieder die erste.
    pub fn next(self) -> GhostSource {
        match self {
            GhostSource::AllTracks => GhostSource::ThisTrack,
            GhostSource::ThisTrack => GhostSource::AllTracks,
        }
    }
}

/// Schalter und Quelle der Ghost Notes, Sitzungszustand der Piano Roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GhostSettings {
    /// Ob Ghost Notes gezeigt werden. Anfang: an.
    pub visible: bool,
    /// Woher sie kommen.
    pub source: GhostSource,
}

impl Default for GhostSettings {
    fn default() -> Self {
        Self {
            visible: true,
            source: GhostSource::AllTracks,
        }
    }
}

impl GhostSettings {
    /// Schaltet die Ghost Notes ein oder aus, die Quelle bleibt.
    pub fn toggled(self) -> Self {
        Self {
            visible: !self.visible,
            ..self
        }
    }

    /// Schaltet zur nächsten Quelle weiter, der Schalter bleibt.
    pub fn next_source(self) -> Self {
        Self {
            source: self.source.next(),
            ..self
        }
    }
}

/// Eine Ghost Note: die Note mit Anfang relativ zum offenen Clip und ihr Herkunftsclip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ghost {
    /// Spur des Herkunftsclips.
    pub track: TrackId,
    /// Der Herkunftsclip.
    pub clip: ClipId,
    /// Die Note, Anfang relativ zum Anfang des offenen Clips, auf ihn beschnitten.
    pub note: Note,
}

/// Song Tick als Tick im Clip, der bei `clip_start` beginnt. `None` vor dem Clipanfang.
pub fn to_local(clip_start: Tick, song: Tick) -> Option<Tick> {
    song.0.checked_sub(clip_start.0).map(Tick)
}

/// Tick im Clip, der bei `clip_start` beginnt, als Song Tick. Sättigt am Ende des Wertebereichs.
pub fn to_song(clip_start: Tick, local: Tick) -> Tick {
    clip_start.saturating_add(local)
}

/// Ghost Notes für den Clip `(track, clip)`.
///
/// Das sind die Noten aller anderen MIDI Clips derselben Spur und aller MIDI Spuren, soweit sie
/// zeitlich mit dem Clip überlappen. Die Anfänge sind relativ zum Clipanfang, Noten vor dem
/// Anfang beginnen bei 0, alles wird auf die Länge des Clips und die Länge des Quellclips
/// beschnitten. Wie die Piano Roll selbst ignoriert die Rechnung `Clip::offset`. Die Liste ist
/// nach Anfang und Tonhöhe sortiert, leer ohne den Clip.
pub fn collect(project: &Project, track: TrackId, clip: ClipId) -> Vec<Ghost> {
    let Some(this) = project
        .track(track)
        .and_then(|t| t.clips.iter().find(|c| c.id == clip))
    else {
        return Vec::new();
    };
    let window_end = this.start.saturating_add(this.length);
    let mut out = Vec::new();
    for t in project.tracks.iter().filter(|t| t.kind == TrackKind::Midi) {
        for other in t.clips.iter().filter(|c| !(t.id == track && c.id == clip)) {
            let ClipContent::Midi { notes } = &other.content else {
                continue;
            };
            let limit = other.start.saturating_add(other.length).min(window_end);
            out.extend(notes.iter().filter_map(|n| {
                let start = to_song(other.start, n.start);
                let end = start.saturating_add(n.length).min(limit);
                // Leere oder ganz außerhalb liegende Stücke fallen weg.
                let from = to_local(this.start, start.max(this.start))?;
                let to = to_local(this.start, end)?;
                (from < to).then(|| Ghost {
                    track: t.id,
                    clip: other.id,
                    note: Note {
                        start: from,
                        length: Tick(to.0 - from.0),
                        ..*n
                    },
                })
            }));
        }
    }
    out.sort_by_key(|g| (g.note.start, g.note.pitch));
    out
}

/// Die Ghost Notes, die nach `settings` zu sehen sind. `own_track` ist die Spur des offenen
/// Clips, für [`GhostSource::ThisTrack`]. Ausgeschaltet bleibt nichts.
pub fn visible(ghosts: &[Ghost], settings: GhostSettings, own_track: TrackId) -> Vec<Ghost> {
    if !settings.visible {
        return Vec::new();
    }
    ghosts
        .iter()
        .filter(|g| match settings.source {
            GhostSource::AllTracks => true,
            GhostSource::ThisTrack => g.track == own_track,
        })
        .copied()
        .collect()
}

/// Die Ghost Note an `tick` (im Clip) und `pitch`, die zuletzt gezeichnete gewinnt. `None`
/// ohne Treffer. Eine Note deckt `start..start + length` ab, mindestens einen Tick.
pub fn ghost_at(ghosts: &[Ghost], tick: Tick, pitch: u8) -> Option<&Ghost> {
    ghosts.iter().rev().find(|g| {
        let end = g.note.start.0.saturating_add(g.note.length.0.max(1));
        g.note.pitch == pitch && (g.note.start.0..end).contains(&tick.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Clip, Rgb, Track};

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 90,
        }
    }

    fn midi_clip(id: u32, start: u64, length: u64, notes: Vec<Note>) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(0),
            name: "C".into(),
            color: None,
            content: ClipContent::Midi { notes },
        }
    }

    fn ghost(track: u32, clip: u32, note: Note) -> Ghost {
        Ghost {
            track: TrackId(track),
            clip: ClipId(clip),
            note,
        }
    }

    /// Spur 0 mit Clip 7 (1000..2000) und Clip 8, Spur 1 mit Clip 9.
    fn project() -> Project {
        let mut p = Project::new("G");
        for _ in 0..2 {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, "T", Rgb(1, 2, 3), TrackKind::Midi));
        }
        p.tracks[0]
            .clips
            .push(midi_clip(7, 1000, 1000, vec![n(0, 10, 50)]));
        p.tracks[0]
            .clips
            .push(midi_clip(8, 1500, 1000, vec![n(0, 100, 60)]));
        p.tracks[1]
            .clips
            .push(midi_clip(9, 1000, 500, vec![n(100, 100, 64)]));
        p
    }

    #[test]
    fn song_and_clip_ticks_map_both_ways() {
        assert_eq!(to_local(Tick(1000), Tick(1250)), Some(Tick(250)));
        assert_eq!(to_local(Tick(1000), Tick(1000)), Some(Tick::ZERO));
        assert_eq!(to_local(Tick(1000), Tick(999)), None);
        assert_eq!(to_song(Tick(1000), Tick(250)), Tick(1250));
        assert_eq!(to_song(Tick(u64::MAX - 1), Tick(5)), Tick(u64::MAX));
        for local in [0, 1, 480, 99_999] {
            let song = to_song(Tick(960), Tick(local));
            assert_eq!(to_local(Tick(960), song), Some(Tick(local)));
        }
    }

    #[test]
    fn collected_ghosts_know_their_clip_and_are_relative_to_the_open_clip() {
        let ghosts = collect(&project(), TrackId(0), ClipId(7));
        assert_eq!(
            ghosts,
            vec![ghost(1, 9, n(100, 100, 64)), ghost(0, 8, n(500, 100, 60))]
        );
    }

    #[test]
    fn a_missing_clip_collects_nothing() {
        let p = project();
        assert!(collect(&p, TrackId(0), ClipId(99)).is_empty());
        assert!(collect(&p, TrackId(5), ClipId(7)).is_empty());
    }

    #[test]
    fn this_track_keeps_only_ghosts_of_the_own_track() {
        let ghosts = collect(&project(), TrackId(0), ClipId(7));
        let all = GhostSettings::default();
        assert_eq!(visible(&ghosts, all, TrackId(0)), ghosts);
        let this = GhostSettings {
            source: GhostSource::ThisTrack,
            ..all
        };
        assert_eq!(
            visible(&ghosts, this, TrackId(0)),
            vec![ghost(0, 8, n(500, 100, 60))]
        );
    }

    #[test]
    fn switched_off_shows_nothing_from_any_source() {
        let ghosts = vec![ghost(0, 8, n(0, 10, 60)), ghost(1, 9, n(0, 10, 62))];
        for source in GhostSource::ALL {
            let off = GhostSettings {
                visible: false,
                source,
            };
            assert!(visible(&ghosts, off, TrackId(0)).is_empty(), "{source:?}");
        }
    }

    #[test]
    fn toggling_and_cycling_keep_the_other_field() {
        let s = GhostSettings::default();
        assert!(s.visible);
        assert_eq!(s.source, GhostSource::AllTracks);
        let off = s.toggled();
        assert_eq!((off.visible, off.source), (false, GhostSource::AllTracks));
        assert_eq!(off.toggled(), s);
        let this = off.next_source();
        assert_eq!((this.visible, this.source), (false, GhostSource::ThisTrack));
        assert_eq!(this.next_source().source, GhostSource::AllTracks);
    }

    #[test]
    fn sources_have_distinct_german_labels() {
        assert_eq!(GhostSource::AllTracks.label(), "Alle Spuren");
        assert_eq!(GhostSource::ThisTrack.label(), "Diese Spur");
        assert_eq!(GhostSource::ThisTrack.next(), GhostSource::AllTracks);
    }

    #[test]
    fn hit_test_finds_the_ghost_under_the_pointer_and_the_last_wins() {
        let ghosts = vec![
            ghost(0, 8, n(100, 100, 60)),
            ghost(1, 9, n(150, 100, 60)),
            ghost(1, 9, n(0, 0, 70)),
        ];
        assert_eq!(ghost_at(&ghosts, Tick(100), 60), ghosts.first());
        assert_eq!(ghost_at(&ghosts, Tick(160), 60), ghosts.get(1));
        assert_eq!(ghost_at(&ghosts, Tick(249), 60), ghosts.get(1));
        // Eine Note mit Länge 0 deckt noch ihren Anfang ab.
        assert_eq!(ghost_at(&ghosts, Tick(0), 70), ghosts.get(2));
    }

    #[test]
    fn hit_test_misses_outside_the_notes() {
        let ghosts = vec![ghost(0, 8, n(100, 100, 60))];
        assert!(ghost_at(&ghosts, Tick(99), 60).is_none());
        assert!(ghost_at(&ghosts, Tick(200), 60).is_none());
        assert!(ghost_at(&ghosts, Tick(150), 61).is_none());
        assert!(ghost_at(&[], Tick(150), 60).is_none());
    }
}
