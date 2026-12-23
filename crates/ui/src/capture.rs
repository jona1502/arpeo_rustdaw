//! MIDI erfassen: Ringpuffer der live gespielten Noten und die letzte Phrase daraus (ADR 0044).
//!
//! Reine Logik ohne gpui. Jede Note, die live gespielt wird (heute das Tastaturklavier der
//! Piano Roll), landet mit Wanduhrzeit und, solange die Wiedergabe läuft, mit der Songposition im
//! Ring. Der Befehl "MIDI erfassen" macht aus der letzten Phrase einen MIDI Clip.

use rustdaw_model::{Clip, ClipContent, Note, PPQ, Project, Tick, TrackId, TrackKind};

use crate::song::import::{ImportAudioEdit, ImportEntry};
use crate::song::new_track::new_track_edit;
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

    /// Hängt ein Ereignis an und hält die Grenzen ein: höchstens [`RING_EVENTS`] Ereignisse, keines
    /// älter als [`RING_AGE_US`] gegenüber dem neuesten. Ein Aus ohne Ein wegen des Abschneidens
    /// ignoriert das Paaren später.
    pub fn push(&mut self, event: LiveEvent) {
        self.events.push_back(event);
        while self.events.len() > RING_EVENTS {
            self.events.pop_front();
        }
        while self
            .events
            .front()
            .is_some_and(|e| e.wall_us.saturating_add(RING_AGE_US) < event.wall_us)
        {
            self.events.pop_front();
        }
    }

    /// Alle Ereignisse, älteste zuerst.
    pub fn events(&self) -> impl Iterator<Item = &LiveEvent> {
        self.events.iter()
    }
}

/// Eine Note aus Ein und Aus, in der Zeiteinheit des Modus (Ticks beim Spielen, Mikrosekunden
/// bei stehendem Transport).
#[derive(Clone, Copy, Debug)]
struct Timed {
    start: u64,
    end: u64,
    pitch: u8,
    velocity: u8,
}

/// Ein Ein mit seinem Aus, `None` solange die Note hängt.
struct Span {
    on: LiveEvent,
    off: Option<LiveEvent>,
}

/// Paart Ein und Aus je Tonhöhe. Ein Aus ohne Ein zählt nicht, ein zweites Ein derselben Tonhöhe
/// beendet die alte Note.
fn pair(ring: &CaptureRing) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut open: [Option<usize>; 256] = [None; 256];
    for e in ring.events() {
        let slot = &mut open[usize::from(e.pitch)];
        if e.velocity > 0 {
            if let Some(i) = slot.take() {
                spans[i].off = Some(LiveEvent { velocity: 0, ..*e });
            }
            *slot = Some(spans.len());
            spans.push(Span { on: *e, off: None });
        } else if let Some(i) = slot.take() {
            spans[i].off = Some(*e);
        }
    }
    spans
}

/// Mikrosekunden in Ticks bei `bpm`.
fn us_to_ticks(us: u64, bpm: f64) -> u64 {
    (us as f64 * bpm * PPQ as f64 / 60e6).round() as u64
}

/// Länge der Stille in Zeiteinheiten des Modus, ab der eine Phrase endet.
fn gap_units(playing: bool, gap_ticks: u64, bpm: f64) -> u64 {
    if playing {
        gap_ticks
    } else {
        (gap_ticks as f64 * 60e6 / (bpm * PPQ as f64)).round() as u64
    }
}

/// Die Noten der letzten Phrase: ab der letzten Stille von mindestens `gap`, oder ab dem letzten
/// Sprung zurück. Die Stille bis jetzt zählt nicht.
fn last_phrase(notes: &[Timed], gap: u64) -> &[Timed] {
    let mut from = 0;
    let mut max_end = 0u64;
    let mut prev_start = 0;
    for (i, n) in notes.iter().enumerate() {
        if i > 0 && (n.start < prev_start || n.start >= max_end.saturating_add(gap)) {
            from = i;
            max_end = 0;
        }
        max_end = max_end.max(n.end);
        prev_start = n.start;
    }
    &notes[from..]
}

/// Die Noten in Songticks (Wiedergabe läuft). Ereignisse ohne Songposition fehlen.
fn timed_playing(spans: &[Span], project: &Project, now: Now) -> Vec<Timed> {
    spans
        .iter()
        .filter_map(|s| {
            let start = s.on.song?.0;
            let end = match s.off {
                Some(off) => match off.song {
                    Some(t) if t.0 >= start => t.0,
                    _ => {
                        let bpm = project.tempo_map.tempo_at(Tick(start));
                        start + us_to_ticks(off.wall_us.saturating_sub(s.on.wall_us), bpm)
                    }
                },
                None => now.playhead.0,
            };
            Some(Timed {
                start,
                end: end.max(start + 1),
                pitch: s.on.pitch,
                velocity: s.on.velocity,
            })
        })
        .collect()
}

/// Die Noten in Mikrosekunden Wanduhrzeit (Transport steht).
fn timed_stopped(spans: &[Span], now: Now) -> Vec<Timed> {
    spans
        .iter()
        .map(|s| {
            let end = s.off.map_or(now.wall_us, |o| o.wall_us);
            Timed {
                start: s.on.wall_us,
                end: end.max(s.on.wall_us + 1),
                pitch: s.on.pitch,
                velocity: s.on.velocity,
            }
        })
        .collect()
}

/// Die letzte Phrase aus dem Ring, `None` ohne Noten.
///
/// Läuft die Wiedergabe, behalten die Noten ihre Songposition und der Clip beginnt am Taktanfang
/// der ersten Note. Steht der Transport, zählt die Wanduhr: der Clip beginnt am Abspielkopf, die
/// erste Note liegt auf seinem Anfang. Das Tempo ist das des Projekts, bei mindestens
/// [`MIN_NOTES_FOR_TEMPO`] Noten das aus den Noten geschätzte. Nichts wird quantisiert.
pub fn extract(ring: &CaptureRing, project: &Project, now: Now) -> Option<Phrase> {
    let spans = pair(ring);
    let map = &project.tempo_map;
    let sig_at = |tick: Tick| map.time_sig_at_bar(map.tick_to_barbeat(tick).bar);
    let gap_ticks = GAP_BARS * sig_at(now.playhead).ticks_per_bar();
    if now.playing {
        let timed = timed_playing(&spans, project, now);
        let phrase = last_phrase(&timed, gap_ticks);
        let first = phrase.iter().map(|n| n.start).min()?;
        let start = map.bar_start_tick(map.tick_to_barbeat(Tick(first)).bar);
        let notes = phrase
            .iter()
            .map(|n| Note {
                start: Tick(n.start - start.0),
                length: Tick(n.end - n.start),
                pitch: n.pitch,
                velocity: n.velocity,
            })
            .collect();
        return Some(finish(start, notes, None, sig_at(start).ticks_per_bar()));
    }
    let timed = timed_stopped(&spans, now);
    let project_bpm = map.tempo_at(now.playhead);
    let mut phrase = last_phrase(&timed, gap_units(false, gap_ticks, project_bpm));
    let mut bpm = project_bpm;
    let mut tempo = None;
    if phrase.len() >= MIN_NOTES_FOR_TEMPO {
        let onsets: Vec<u64> = phrase.iter().map(|n| n.start).collect();
        if let Some(est) = estimate_bpm(&onsets) {
            let again = last_phrase(&timed, gap_units(false, gap_ticks, est));
            if again.len() >= MIN_NOTES_FOR_TEMPO {
                phrase = again;
                bpm = est;
                tempo = Some(est);
            }
        }
    }
    let base = phrase.first()?.start;
    let notes = phrase
        .iter()
        .map(|n| {
            let start = us_to_ticks(n.start - base, bpm);
            let end = us_to_ticks(n.end - base, bpm);
            Note {
                start: Tick(start),
                length: Tick(end.saturating_sub(start).max(1)),
                pitch: n.pitch,
                velocity: n.velocity,
            }
        })
        .collect();
    Some(finish(
        now.playhead,
        notes,
        tempo,
        sig_at(now.playhead).ticks_per_bar(),
    ))
}

/// Setzt die Clip Länge auf ganze Takte, mindestens einen, die alle Noten umfassen.
fn finish(start: Tick, notes: Vec<Note>, tempo: Option<f64>, bar: u64) -> Phrase {
    let end = notes
        .iter()
        .map(|n| n.start.0 + n.length.0)
        .max()
        .unwrap_or(0);
    let bars = end.div_ceil(bar).max(1);
    Phrase {
        start,
        length: Tick(bars * bar),
        notes,
        tempo,
    }
}

/// Schätzt das Tempo aus Notenbeginnen (Mikrosekunden), `None` unter [`MIN_NOTES_FOR_TEMPO`]
/// Noten.
///
/// Probiert 60 bis 200 BPM in Schritten von 0,5 und nimmt das Tempo, auf dessen Achtelraster die
/// Beginne am besten fallen. Ein leichter Zug zu 110 BPM entscheidet zwischen gleich guten
/// Vielfachen.
pub fn estimate_bpm(onsets_us: &[u64]) -> Option<f64> {
    if onsets_us.len() < MIN_NOTES_FOR_TEMPO {
        return None;
    }
    let first = *onsets_us.iter().min()?;
    let mut best: Option<(f64, f64)> = None;
    for step in 0..=280 {
        let bpm = 60.0 + f64::from(step) * 0.5;
        let eighth_us = 60e6 / bpm / 2.0;
        let fit: f64 = onsets_us
            .iter()
            .map(|t| (std::f64::consts::TAU * (t - first) as f64 / eighth_us).cos())
            .sum();
        let score = fit * (1.0 - 0.02 * (bpm / 110.0).ln().abs());
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((bpm, score));
        }
    }
    best.map(|(bpm, _)| bpm)
}

/// Der Edit, der die Phrase als Clip anlegt: auf der gewählten MIDI Spur, wenn dort Platz ist,
/// sonst auf einer neuen MIDI Spur. Ein Undo Schritt. Der Edit ist noch nicht angewendet, das
/// Projekt wird nur für die Kennungen verändert.
pub fn plan_clip(
    project: &mut Project,
    selected: Option<TrackId>,
    phrase: &Phrase,
    theme: &Theme,
) -> Option<ImportAudioEdit> {
    if phrase.length == Tick::ZERO {
        return None;
    }
    let end = phrase.start.saturating_add(phrase.length);
    let fits = |id: TrackId| {
        project.track(id).is_some_and(|t| {
            t.kind == TrackKind::Midi
                && !t
                    .clips
                    .iter()
                    .any(|c| c.start < end && phrase.start < c.end())
        })
    };
    let existing = selected.filter(|id| fits(*id));
    let new_track = if existing.is_none() {
        Some(new_track_edit(project, TrackKind::Midi, theme).track)
    } else {
        None
    };
    let track = existing.or(new_track.as_ref().map(|t| t.id))?;
    let clip = Clip {
        comp_of: None,
        id: project.next_clip_id(),
        start: phrase.start,
        length: phrase.length,
        offset: Tick::ZERO,
        name: "Erfasst".to_owned(),
        color: None,
        content: ClipContent::Midi {
            notes: phrase.notes.clone(),
        },
    };
    Some(ImportAudioEdit {
        entries: vec![ImportEntry {
            new_track,
            insert_after: None,
            rename: None,
            track,
            clip,
        }],
    })
}

/// Statusmeldung nach dem Erfassen.
pub fn status_text(phrase: Option<&Phrase>) -> String {
    let Some(phrase) = phrase else {
        return "Nichts zu erfassen: keine Noten gespielt".to_owned();
    };
    let n = phrase.notes.len();
    let mut text = format!("{n} {} erfasst", if n == 1 { "Note" } else { "Noten" });
    if let Some(bpm) = phrase.tempo {
        text.push_str(&format!(", Tempo etwa {} BPM", bpm.round()));
    }
    text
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
