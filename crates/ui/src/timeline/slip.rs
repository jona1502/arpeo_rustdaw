//! Inhalt eines Clips verschieben, ohne gpui (Strg+Alt und Ziehen im Inneren eines Audio Clips).
//!
//! Beginn und Länge bleiben, nur `offset` ändert sich: zieht der Zeiger nach rechts, wandert der
//! Inhalt mit nach rechts und `offset` wird kleiner. `offset` bleibt mindestens 0 (der Clip
//! reicht nie vor den Anfang seines Materials). Das Ende des Materials kennt das Modell nicht,
//! nach links ist der Zug deshalb nicht begrenzt. Der Zug ist immer Tick genau (Alt ist ohnehin
//! gedrückt). MIDI Clips haben keinen Inhalt in diesem Sinn (`offset` wirkt dort nicht), für sie
//! gibt es keinen Zug.

use rustdaw_model::{Clip, ClipId, Project, TrackId};

use super::edit::{Pointer, Preview, ReplaceClipEdit};

/// Ein laufender Zug am Inhalt eines Clips.
#[derive(Clone, Debug)]
#[allow(dead_code)] // Die Felder liest erst die Umsetzung im nächsten Commit.
pub struct ContentSlip {
    track: TrackId,
    origin: Clip,
    grab_tick: f64,
    down_px: (f32, f32),
    active: bool,
    offset: rustdaw_model::Tick,
}

impl ContentSlip {
    /// Beginnt den Zug an `clip` auf `track`. `None`, wenn es den Clip dort nicht gibt oder er
    /// kein Audio Clip ist.
    pub fn begin(
        _project: &Project,
        _track: TrackId,
        _clip: ClipId,
        _pointer: Pointer,
    ) -> Option<Self> {
        None
    }

    /// Führt den Offset zum Zeigerstand nach. Unterhalb der Zugschwelle passiert nichts.
    pub fn update(&mut self, _pointer: Pointer) {}

    /// Die Vorschau, erst wenn die Schwelle überschritten ist.
    pub fn preview(&self) -> Option<Preview> {
        None
    }

    /// Beendet den Zug. Der Edit ersetzt den Clip an seinem Platz, `None` ohne echten Zug oder
    /// wenn der Offset gleich bleibt.
    pub fn finish(self) -> Option<ReplaceClipEdit> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::timeline::edit::ClipEditKind;
    use rustdaw_model::{AssetId, ClipContent, Rgb, Tick, Track, TrackKind};

    fn audio(n: u32, start: u64, offset: u64) -> Clip {
        Clip {
            id: ClipId(n),
            start: Tick(start),
            length: Tick(1000),
            offset: Tick(offset),
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(1),
                gain_db: 0.0,
            },
        }
    }

    /// Spur 1 Audio: Clips 1 (Offset 500) und 2. Spur 2 MIDI: Clip 3.
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![audio(1, 2000, 500), audio(2, 5000, 0)];
        let mut m = Track::new(TrackId(2), "M", Rgb(1, 2, 3), TrackKind::Midi);
        m.clips = vec![Clip {
            content: ClipContent::Midi { notes: Vec::new() },
            ..audio(3, 0, 0)
        }];
        p.tracks = vec![a, m];
        p
    }

    /// Zeiger bei `tick`, ein Pixel pro Tick.
    fn ptr(tick: f64) -> Pointer {
        Pointer {
            tick,
            track: Some(TrackId(1)),
            px: (tick as f32, 0.0),
            copy: false,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_audio_clips_slip() {
        let p = project();
        assert!(ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).is_some());
        assert!(ContentSlip::begin(&p, TrackId(2), ClipId(3), ptr(100.0)).is_none());
        assert!(ContentSlip::begin(&p, TrackId(2), ClipId(1), ptr(100.0)).is_none());
        assert!(ContentSlip::begin(&p, TrackId(1), ClipId(9), ptr(100.0)).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_right_moves_the_content_right_and_lowers_the_offset() {
        let p = project();
        let mut s = ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).expect("Zug");
        assert_eq!(s.preview(), None);
        s.update(ptr(2501.0));
        // Unter der Schwelle: noch kein Zug.
        assert_eq!(s.preview(), None);
        s.update(ptr(2700.0));
        let pv = s.preview().expect("Vorschau");
        assert_eq!(
            (pv.start, pv.length, pv.offset),
            (Tick(2000), Tick(1000), Tick(300))
        );
        assert_eq!(pv.track, TrackId(1));
        assert!(!pv.copy);
        // Nach links wird der Offset größer, ohne Grenze.
        s.update(ptr(1000.0));
        assert_eq!(s.preview().map(|p| p.offset), Some(Tick(2000)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_offset_never_goes_below_zero() {
        let p = project();
        let mut s = ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).expect("Zug");
        s.update(ptr(9000.0));
        assert_eq!(s.preview().map(|p| p.offset), Some(Tick::ZERO));
        // Nicht endliche Zeiger ändern nichts.
        s.update(ptr(f64::NAN));
        assert_eq!(s.preview().map(|p| p.offset), Some(Tick::ZERO));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn finishing_writes_one_in_place_edit() {
        let p = project();
        let mut s = ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).expect("Zug");
        s.update(ptr(2600.0));
        let edit = s.finish().expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Slip);
        assert_eq!(edit.label(), "Clip C1 Inhalt verschieben");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        let ids: Vec<u32> = q.tracks[0].clips.iter().map(|c| c.id.0).collect();
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(q.tracks[0].clips[0].offset, Tick(400));
        assert_eq!(q.tracks[0].clips[0].start, Tick(2000));
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_click_or_a_return_to_the_start_is_no_edit() {
        let p = project();
        let s = ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).expect("Zug");
        assert_eq!(s.finish(), None);
        let mut s = ContentSlip::begin(&p, TrackId(1), ClipId(1), ptr(2500.0)).expect("Zug");
        s.update(ptr(2700.0));
        s.update(ptr(2500.0));
        assert_eq!(s.finish(), None);
    }
}
