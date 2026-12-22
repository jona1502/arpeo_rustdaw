//! Wo die Datei einer Aufnahme auf der Zeitleiste liegt (ADR 0027), ohne gpui und ohne
//! Dateizugriff. Dieselbe Rechnung gilt für den fertigen Clip und den wachsenden Clip.

use rustdaw_model::{Project, Tick};

use super::import::shift_earlier;

/// Wie die Datei einer Aufnahme zeitlich zur Wiedergabe lag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeTiming {
    /// Songposition, an der die Wiedergabe für die Aufnahme losging, ohne Latenzausgleich.
    pub start: Tick,
    /// Latenzausgleich in Mikrosekunden.
    pub lead_micros: u64,
    /// So viele Mikrosekunden der Datei entstanden, bevor die Position lief.
    pub wait_micros: u64,
}

/// Wo ein Clip der Datei liegt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Beginn des Clips.
    pub start: Tick,
    /// So viele Sekunden am Anfang der Datei liegen vor dem Clip: sie bleiben in der Datei, der
    /// Clip beginnt per Offset dahinter.
    pub skip_seconds: f64,
}

impl From<Tick> for Placement {
    fn from(start: Tick) -> Self {
        Self {
            start,
            skip_seconds: 0.0,
        }
    }
}

/// Der Platz der Datei zu `timing`. Der Clip beginnt um den Latenzausgleich vor dem Start der
/// Wiedergabe. Was die Datei davor hat, bleibt in ihr: die Wartezeit vor dem Lauf, und am
/// Songanfang auch der Teil des Latenzausgleichs, der vor Tick 0 läge. So zählt die Latenz genau
/// einmal.
#[must_use]
pub fn place(project: &Project, timing: TakeTiming) -> Placement {
    let lead = timing.lead_micros as f64 / 1e6;
    let before_song = (lead - project.tempo_map.tick_to_seconds(timing.start)).max(0.0);
    Placement {
        start: shift_earlier(project, timing.start, lead),
        skip_seconds: timing.wait_micros as f64 / 1e6 + before_song,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::import::{AssetTable, AudioInfo, Probed, plan_recording};
    use rustdaw_model::{Clip, ClipContent, Fades, Rgb, Track, TrackKind};

    /// 120 bpm: eine Sekunde sind 1920 Ticks.
    const SEC: u64 = 1920;

    fn timing(start: u64, lead_micros: u64, wait_micros: u64) -> TakeTiming {
        TakeTiming {
            start: Tick(start),
            lead_micros,
            wait_micros,
        }
    }

    fn clip(at: Placement, seconds: f64, punch: Option<(Tick, Tick)>) -> Option<Clip> {
        let mut project = Project::new("t");
        let id = project.next_track_id();
        let mut track = Track::new(id, "Mic", Rgb(1, 2, 3), TrackKind::Audio);
        track.rec_arm = true;
        project.tracks.push(track);
        let probed = Probed {
            path: "/r/rec.wav".into(),
            result: Ok(AudioInfo {
                duration_seconds: seconds,
                peaks: Vec::new(),
                detail: None,
            }),
        };
        let plan = plan_recording(&mut project, &mut AssetTable::default(), probed, at, punch);
        plan.edit.map(|edit| edit.entries[0].clip.clone())
    }

    #[test]
    fn without_a_wait_the_clip_starts_earlier_by_the_latency() {
        let p = Project::new("t");
        let at = place(&p, timing(4 * SEC, 13_000, 0));
        assert_eq!(at.start, shift_earlier(&p, Tick(4 * SEC), 0.013));
        assert_eq!(at.skip_seconds, 0.0);
        let clip = clip(at, 2.0, None).unwrap();
        assert_eq!((clip.offset, clip.length), (Tick::ZERO, Tick(2 * SEC)));
        assert!(matches!(
            clip.content,
            ClipContent::Audio { fades, .. } if fades == Fades::NONE
        ));
    }

    #[test]
    fn a_wait_stays_in_the_file_before_the_clip() {
        let p = Project::new("t");
        let at = place(&p, timing(4 * SEC, 10_000, 2_000_000));
        assert_eq!(at.start, shift_earlier(&p, Tick(4 * SEC), 0.01));
        assert!((at.skip_seconds - 2.0).abs() < 1e-9);
        let clip = clip(at, 5.0, None).unwrap();
        assert_eq!(clip.offset, Tick(2 * SEC));
        assert_eq!(clip.length, Tick(3 * SEC));
        // Die Schnittkante bekommt eine kurze Blende, das Ende nicht.
        assert!(matches!(
            clip.content,
            ClipContent::Audio { fades, .. }
                if fades.fade_in > Tick::ZERO && fades.fade_out == Tick::ZERO
        ));
    }

    #[test]
    fn at_the_song_start_the_latency_is_trimmed_off_the_file() {
        let p = Project::new("t");
        // Vor Tick 0 kann der Clip nicht beginnen: die Latenz geht in den Offset.
        let at = place(&p, timing(0, 250_000, 0));
        assert_eq!(at.start, Tick::ZERO);
        assert!((at.skip_seconds - 0.25).abs() < 1e-9);
        let at = place(&p, timing(SEC / 10, 250_000, 1_000_000));
        assert_eq!(at.start, Tick::ZERO);
        assert!((at.skip_seconds - 1.15).abs() < 1e-9);
    }

    #[test]
    fn a_file_that_ends_before_the_clip_makes_none() {
        let p = Project::new("t");
        let at = place(&p, timing(SEC, 0, 2_000_000));
        assert_eq!(clip(at, 1.5, None), None);
        assert_eq!(clip(at, 1.5, Some((Tick(0), Tick(8 * SEC)))), None);
    }

    #[test]
    fn punch_counts_from_the_clip_not_from_the_file() {
        let p = Project::new("t");
        let at = place(&p, timing(4 * SEC, 0, 2_000_000));
        // Punch In vor dem Start: der Clip beginnt trotzdem erst am Start.
        let early = clip(at, 6.0, Some((Tick(2 * SEC), Tick(6 * SEC)))).unwrap();
        assert_eq!(
            (early.start, early.length, early.offset),
            (Tick(4 * SEC), Tick(2 * SEC), Tick(2 * SEC))
        );
        let inside = clip(at, 6.0, Some((Tick(5 * SEC), Tick(20 * SEC)))).unwrap();
        assert_eq!(
            (inside.start, inside.length, inside.offset),
            (Tick(5 * SEC), Tick(3 * SEC), Tick(3 * SEC))
        );
    }
}
