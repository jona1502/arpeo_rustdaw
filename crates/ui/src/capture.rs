//! MIDI erfassen: Ringpuffer der live gespielten Noten und die letzte Phrase daraus (ADR 0044).
//!
//! Reine Logik ohne gpui. Jede Note, die live gespielt wird (heute das Tastaturklavier der
//! Piano Roll), landet mit Wanduhrzeit und, solange die Wiedergabe läuft, mit der Songposition im
//! Ring. Der Befehl "MIDI erfassen" macht aus der letzten Phrase einen MIDI Clip.

use rustdaw_model::{Note, Project, Tick, TrackId};

use crate::song::import::ImportAudioEdit;
use crate::theme::Theme;

/// Höchstzahl der Ereignisse im Ring.
pub const RING_EVENTS: usize = 20_000;
/// Ältestes Ereignis im Ring in Mikrosekunden (zehn Minuten).
pub const RING_AGE_US: u64 = 10 * 60 * 1_000_000;
/// Ab so vielen Noten schätzt das Erfassen bei stehendem Transport das Tempo.
pub const MIN_NOTES_FOR_TEMPO: usize = 8;
/// Stille in Takten, ab der eine neue Phrase beginnt.
pub const GAP_BARS: u64 = 2;

/// Ein Tastendruck oder Loslassen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveEvent {
    /// Wanduhrzeit in Mikrosekunden seit einem festen Nullpunkt.
    pub wall_us: u64,
    /// Songposition, nur wenn die Wiedergabe lief.
    pub song: Option<Tick>,
    /// MIDI Tonhöhe.
    pub pitch: u8,
    /// Anschlagstärke, 0 bedeutet Loslassen.
    pub velocity: u8,
}

/// Der Ring der letzten Ereignisse.
#[derive(Clone, Debug, Default)]
pub struct CaptureRing {
    events: std::collections::VecDeque<LiveEvent>,
}

/// Zustand beim Erfassen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// Wanduhrzeit jetzt, im Maß von [`LiveEvent::wall_us`].
    pub wall_us: u64,
    /// Ob die Wiedergabe läuft.
    pub playing: bool,
    /// Abspielkopf.
    pub playhead: Tick,
}

/// Die erfasste Phrase, bereit für einen Clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    /// Beginn des Clips im Song.
    pub start: Tick,
    /// Länge des Clips, ganze Takte.
    pub length: Tick,
    /// Noten relativ zum Clipanfang.
    pub notes: Vec<Note>,
    /// Geschätztes Tempo, nur bei stehendem Transport und mindestens acht Noten.
    pub tempo: Option<f64>,
}

impl CaptureRing {
    /// Leerer Ring.
    pub fn new() -> Self {
        Self::default()
    }

    /// Anzahl der Ereignisse.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Ob der Ring leer ist.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Hängt ein Ereignis an und hält die Grenzen ein.
    pub fn push(&mut self, _event: LiveEvent) {}

    /// Alle Ereignisse, älteste zuerst.
    pub fn events(&self) -> impl Iterator<Item = &LiveEvent> {
        self.events.iter()
    }
}

/// Die letzte Phrase aus dem Ring, `None` ohne Noten.
pub fn extract(_ring: &CaptureRing, _project: &Project, _now: Now) -> Option<Phrase> {
    None
}

/// Schätzt das Tempo aus Notenbeginnen (Mikrosekunden), `None` unter acht Noten.
pub fn estimate_bpm(_onsets_us: &[u64]) -> Option<f64> {
    None
}

/// Der Edit, der die Phrase als Clip anlegt: auf der gewählten MIDI Spur, wenn dort Platz ist,
/// sonst auf einer neuen MIDI Spur.
pub fn plan_clip(
    _project: &mut Project,
    _selected: Option<TrackId>,
    _phrase: &Phrase,
    _theme: &Theme,
) -> Option<ImportAudioEdit> {
    None
}

/// Statusmeldung nach dem Erfassen.
pub fn status_text(_phrase: Option<&Phrase>) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::song::new_track::next_track_name;
    use rustdaw_model::{ClipContent, PPQ, Rgb, Track, TrackKind};

    const BAR: u64 = 4 * PPQ;

    fn ev(wall_us: u64, song: Option<u64>, pitch: u8, velocity: u8) -> LiveEvent {
        LiveEvent {
            wall_us,
            song: song.map(Tick),
            pitch,
            velocity,
        }
    }

    fn project() -> Project {
        let mut p = Project::new("T");
        p.tracks = vec![
            Track::new(TrackId(1), "Keys", Rgb(1, 2, 3), TrackKind::Midi),
            Track::new(TrackId(2), "Gtr", Rgb(4, 5, 6), TrackKind::Audio),
        ];
        p
    }

    fn stopped(wall_us: u64, playhead: u64) -> Now {
        Now {
            wall_us,
            playing: false,
            playhead: Tick(playhead),
        }
    }

    fn playing(wall_us: u64, playhead: u64) -> Now {
        Now {
            wall_us,
            playing: true,
            playhead: Tick(playhead),
        }
    }

    /// Eine Note beim Spielen: Ein bei `at`, Aus bei `at + len` (Songticks).
    fn song_note(ring: &mut CaptureRing, at: u64, len: u64, pitch: u8) {
        ring.push(ev(at * 100, Some(at), pitch, 90));
        ring.push(ev((at + len) * 100, Some(at + len), pitch, 0));
    }

    #[test]
    fn ring_keeps_at_most_the_event_limit() {
        let mut ring = CaptureRing::new();
        for i in 0..(RING_EVENTS as u64 + 500) {
            ring.push(ev(i, None, 60, 90));
        }
        assert_eq!(ring.len(), RING_EVENTS);
        assert_eq!(ring.events().next().map(|e| e.wall_us), Some(500));
    }

    #[test]
    fn ring_drops_events_older_than_ten_minutes() {
        let mut ring = CaptureRing::new();
        ring.push(ev(0, None, 60, 90));
        ring.push(ev(1_000, None, 60, 0));
        ring.push(ev(RING_AGE_US + 5_000, None, 62, 90));
        let walls: Vec<u64> = ring.events().map(|e| e.wall_us).collect();
        assert_eq!(walls, vec![RING_AGE_US + 5_000]);
    }

    #[test]
    fn empty_ring_captures_nothing() {
        let ring = CaptureRing::new();
        assert_eq!(extract(&ring, &project(), stopped(0, 0)), None);
        assert_eq!(extract(&ring, &project(), playing(0, 0)), None);
    }

    #[test]
    fn playing_keeps_song_positions_and_snaps_the_clip_to_the_bar() {
        let mut ring = CaptureRing::new();
        song_note(&mut ring, BAR + 480, 240, 60);
        song_note(&mut ring, BAR + 960, 480, 64);
        let phrase = extract(&ring, &project(), playing(500_000, 3 * BAR)).expect("Phrase");
        assert_eq!(phrase.start, Tick(BAR));
        assert_eq!(phrase.length, Tick(BAR));
        assert_eq!(phrase.tempo, None);
        assert_eq!(
            phrase.notes,
            vec![
                Note {
                    start: Tick(480),
                    length: Tick(240),
                    pitch: 60,
                    velocity: 90
                },
                Note {
                    start: Tick(960),
                    length: Tick(480),
                    pitch: 64,
                    velocity: 90
                },
            ]
        );
    }

    #[test]
    fn silence_of_two_bars_starts_a_new_phrase() {
        let mut ring = CaptureRing::new();
        song_note(&mut ring, 0, 480, 60);
        song_note(&mut ring, 480 + 2 * BAR, 480, 62);
        song_note(&mut ring, 480 + 2 * BAR + 960, 480, 64);
        let phrase = extract(&ring, &project(), playing(10_000_000, 4 * BAR)).expect("Phrase");
        let pitches: Vec<u8> = phrase.notes.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![62, 64]);
        assert_eq!(phrase.start, Tick(2 * BAR));
    }

    #[test]
    fn silence_just_under_two_bars_keeps_the_phrase_together() {
        let mut ring = CaptureRing::new();
        song_note(&mut ring, 0, 480, 60);
        song_note(&mut ring, 480 + 2 * BAR - 1, 480, 62);
        let phrase = extract(&ring, &project(), playing(10_000_000, 4 * BAR)).expect("Phrase");
        assert_eq!(phrase.notes.len(), 2);
    }

    #[test]
    fn a_jump_back_in_the_song_starts_a_new_phrase() {
        let mut ring = CaptureRing::new();
        song_note(&mut ring, 2 * BAR, 480, 60);
        song_note(&mut ring, 0, 480, 62);
        let phrase = extract(&ring, &project(), playing(10_000_000, BAR)).expect("Phrase");
        assert_eq!(phrase.notes.len(), 1);
        assert_eq!(phrase.notes[0].pitch, 62);
    }

    #[test]
    fn hanging_notes_are_closed_at_capture_time() {
        let mut ring = CaptureRing::new();
        ring.push(ev(0, Some(0), 60, 80));
        let phrase = extract(&ring, &project(), playing(100_000, 1_000)).expect("Phrase");
        assert_eq!(phrase.notes.len(), 1);
        assert_eq!(phrase.notes[0].length, Tick(1_000));
    }

    #[test]
    fn off_without_on_is_ignored_and_a_repeated_on_closes_the_old_note() {
        let mut ring = CaptureRing::new();
        ring.push(ev(0, Some(0), 60, 0));
        ring.push(ev(10, Some(0), 60, 80));
        ring.push(ev(20_000, Some(200), 60, 70));
        ring.push(ev(30_000, Some(300), 60, 0));
        let phrase = extract(&ring, &project(), playing(40_000, 400)).expect("Phrase");
        let spans: Vec<(u64, u64, u8)> = phrase
            .notes
            .iter()
            .map(|n| (n.start.0, n.length.0, n.velocity))
            .collect();
        assert_eq!(spans, vec![(0, 200, 80), (200, 100, 70)]);
    }

    #[test]
    fn stopped_uses_wall_clock_and_project_tempo_and_starts_at_the_playhead() {
        // 120 BPM: eine Viertel dauert 500 ms und hat 960 Ticks.
        let mut ring = CaptureRing::new();
        ring.push(ev(10_000_000, None, 60, 90));
        ring.push(ev(10_500_000, None, 60, 0));
        ring.push(ev(10_500_000, None, 64, 90));
        ring.push(ev(11_000_000, None, 64, 0));
        let mut p = project();
        p.tempo_map.set_tempo(Tick::ZERO, 120.0);
        let phrase = extract(&ring, &p, stopped(12_000_000, 2 * BAR)).expect("Phrase");
        assert_eq!(phrase.start, Tick(2 * BAR));
        assert_eq!(phrase.tempo, None);
        assert_eq!(phrase.notes[0].start, Tick::ZERO);
        assert_eq!(phrase.notes[0].length, Tick(960));
        assert_eq!(phrase.notes[1].start, Tick(960));
        assert_eq!(phrase.length, Tick(BAR));
    }

    #[test]
    fn stopped_ignores_song_stamps_and_mixes_both_kinds() {
        let mut ring = CaptureRing::new();
        // Beim Spielen aufgenommen, dann gestoppt weitergespielt: beides zählt nach Wanduhr.
        ring.push(ev(1_000_000, Some(5_000), 60, 90));
        ring.push(ev(1_500_000, Some(5_960), 60, 0));
        ring.push(ev(2_000_000, None, 62, 90));
        ring.push(ev(2_500_000, None, 62, 0));
        let phrase = extract(&ring, &project(), stopped(3_000_000, 0)).expect("Phrase");
        assert_eq!(phrase.notes.len(), 2);
    }

    #[test]
    fn stopped_with_eight_notes_estimates_the_tempo() {
        // Achtel bei 100 BPM: 300 ms Abstand, 150 ms lang. Projekt steht auf 120.
        let mut ring = CaptureRing::new();
        for i in 0..10u64 {
            let t = 1_000_000 + i * 300_000;
            ring.push(ev(t, None, 60 + (i % 4) as u8, 90));
            ring.push(ev(t + 150_000, None, 60 + (i % 4) as u8, 0));
        }
        let mut p = project();
        p.tempo_map.set_tempo(Tick::ZERO, 120.0);
        let phrase = extract(&ring, &p, stopped(5_000_000, 0)).expect("Phrase");
        let bpm = phrase.tempo.expect("Tempo");
        assert!((bpm - 100.0).abs() < 2.0, "{bpm}");
        // Abstand der ersten beiden Noten: 300 ms bei 100 BPM sind 480 Ticks.
        let gap = phrase.notes[1].start.0 - phrase.notes[0].start.0;
        assert!((470..=490).contains(&gap), "{gap}");
    }

    #[test]
    fn stopped_with_seven_notes_keeps_the_project_tempo() {
        let mut ring = CaptureRing::new();
        for i in 0..7u64 {
            let t = 1_000_000 + i * 300_000;
            ring.push(ev(t, None, 60, 90));
            ring.push(ev(t + 150_000, None, 60, 0));
        }
        let phrase = extract(&ring, &project(), stopped(5_000_000, 0)).expect("Phrase");
        assert_eq!(phrase.tempo, None);
    }

    #[test]
    fn tempo_estimate_needs_eight_onsets() {
        let seven: Vec<u64> = (0..7).map(|i| i * 500_000).collect();
        assert_eq!(estimate_bpm(&seven), None);
        let eight: Vec<u64> = (0..8).map(|i| i * 500_000).collect();
        let bpm = estimate_bpm(&eight).expect("Tempo");
        assert!((bpm - 120.0).abs() < 2.0, "{bpm}");
    }

    #[test]
    fn clip_goes_on_the_selected_midi_track() {
        let mut p = project();
        let phrase = Phrase {
            start: Tick(BAR),
            length: Tick(BAR),
            notes: vec![Note {
                start: Tick::ZERO,
                length: Tick(480),
                pitch: 60,
                velocity: 90,
            }],
            tempo: None,
        };
        let edit = plan_clip(&mut p, Some(TrackId(1)), &phrase, &Theme::dark()).expect("Edit");
        edit.apply_project(&mut p);
        let clips = &p.track(TrackId(1)).expect("Spur").clips;
        assert_eq!(clips.len(), 1);
        assert_eq!((clips[0].start, clips[0].length), (Tick(BAR), Tick(BAR)));
        assert!(matches!(&clips[0].content, ClipContent::Midi { notes } if notes.len() == 1));
    }

    #[test]
    fn clip_goes_on_a_new_midi_track_without_a_fitting_selection() {
        let phrase = Phrase {
            start: Tick::ZERO,
            length: Tick(BAR),
            notes: vec![Note {
                start: Tick::ZERO,
                length: Tick(480),
                pitch: 60,
                velocity: 90,
            }],
            tempo: None,
        };
        // Audio Spur gewählt, keine Auswahl, Platz belegt: jeweils neue Spur.
        for selected in [Some(TrackId(2)), None] {
            let mut p = project();
            let name = next_track_name(&p, TrackKind::Midi);
            let edit = plan_clip(&mut p, selected, &phrase, &Theme::dark()).expect("Edit");
            edit.apply_project(&mut p);
            assert_eq!(p.tracks.len(), 3);
            let new = p.tracks.last().expect("Spur");
            assert_eq!(
                (new.kind, new.name.as_str()),
                (TrackKind::Midi, name.as_str())
            );
            assert_eq!(new.clips.len(), 1);
        }
        let mut p = project();
        let busy = plan_clip(&mut p, Some(TrackId(1)), &phrase, &Theme::dark()).expect("Edit");
        busy.apply_project(&mut p);
        let again = plan_clip(&mut p, Some(TrackId(1)), &phrase, &Theme::dark()).expect("Edit");
        again.apply_project(&mut p);
        assert_eq!(p.tracks.len(), 3);
    }

    #[test]
    fn undo_removes_clip_and_new_track_in_one_step() {
        let phrase = Phrase {
            start: Tick::ZERO,
            length: Tick(BAR),
            notes: Vec::new(),
            tempo: None,
        };
        let mut p = project();
        let before = p.tracks.clone();
        let edit = plan_clip(&mut p, None, &phrase, &Theme::dark()).expect("Edit");
        edit.apply_project(&mut p);
        assert_ne!(p.tracks, before);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks, before);
    }

    #[test]
    fn status_text_names_the_note_count_or_says_nothing_was_captured() {
        assert_eq!(
            status_text(None),
            "Nichts zu erfassen: keine Noten gespielt"
        );
        let phrase = Phrase {
            start: Tick::ZERO,
            length: Tick(BAR),
            notes: vec![
                Note {
                    start: Tick::ZERO,
                    length: Tick(1),
                    pitch: 60,
                    velocity: 90
                };
                3
            ],
            tempo: None,
        };
        assert_eq!(status_text(Some(&phrase)), "3 Noten erfasst");
        let with_tempo = Phrase {
            tempo: Some(100.4),
            ..phrase
        };
        assert_eq!(
            status_text(Some(&with_tempo)),
            "3 Noten erfasst, Tempo etwa 100 BPM"
        );
    }
}
