//! Clips auf den Takt ausrichten, ohne gpui.
//!
//! Die Beat Erkennung ([`crate::tempo_detect::BeatInfo`]) liefert die Zeit des ersten Taktanfangs
//! in der Datei. Hier wird daraus ein Edit: der erste Taktanfang des Clips soll auf einer
//! Taktlinie liegen. Rechnung siehe
//! [0048-takt-ausrichtung.md](../../../../docs/decisions/0048-takt-ausrichtung.md).

use rustdaw_model::{Clip, ClipContent, ClipId, PPQ, Project, TempoMap, Tick, TimeSig};

use crate::history::{Commands, Edit, SetTempoEdit};
use crate::song::import::AssetInfo;
use crate::tempo_detect::{BeatInfo, ClipBeats};
use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};
use crate::timeline::group::GroupClipEdit;
use crate::transport::bpm_label;

/// Liegt der Taktanfang näher als so viele Sekunden an der Taktlinie, ist nichts zu tun.
pub const SKIP_SECONDS: f64 = 0.005;
/// Hörbares Material vor dem Taktanfang, das mindestens so lang ist, gilt als Auftakt und bleibt.
pub const PICKUP_SECONDS: f64 = 0.03;
/// Ab dieser Abweichung (Verhältnis) gilt das Tempo einer Datei als anders als das des Projekts.
const DIFFERS_RATIO: f64 = 0.02;
/// Darunter gilt die Erkennung der Schläge als unsicher, der Clip bleibt.
pub const MIN_CONFIDENCE: f32 = 0.5;

/// Ob die Schläge sicher genug sitzen, um einen Clip danach auszurichten.
pub fn is_reliable(beats: &BeatInfo) -> bool {
    beats.confidence >= MIN_CONFIDENCE
}

/// Schläge je Takt (Viertel, mindestens 1) der Taktart, das Tempo zählt in Vierteln.
pub fn beats_per_bar(sig: TimeSig) -> u32 {
    let quarters = (sig.ticks_per_bar() as f64 / PPQ as f64).round();
    (quarters as u32).max(1)
}

/// Die Tempo Karte des Projekts mit dem Tempo `bpm` der Transportleiste ab Tick 0. Die Karte
/// des Projekts pflegt die Oberfläche nicht mit (siehe `song::publish::build_snapshot`).
pub fn tempo_map_at(project: &Project, bpm: f64) -> TempoMap {
    let mut map = project.tempo_map.clone();
    map.set_tempo(Tick::ZERO, bpm);
    map
}

/// Sekunden im Material der Datei als `offset` eines Clips. Wie die Engine rechnet: Ticks
/// verhalten sich zu `nominal_ticks` wie Sekunden zur Dauer der Datei.
pub fn seconds_to_offset(asset: &AssetInfo, seconds: f64) -> Tick {
    if !seconds.is_finite()
        || seconds <= 0.0
        || !asset.duration_seconds.is_finite()
        || asset.duration_seconds <= 0.0
    {
        return Tick::ZERO;
    }
    // `as` sättigt.
    Tick((seconds / asset.duration_seconds * asset.nominal_ticks.0 as f64).round() as u64)
}

/// `offset` eines Clips als Sekunden im Material der Datei.
pub fn offset_to_seconds(asset: &AssetInfo, offset: Tick) -> f64 {
    if asset.nominal_ticks.0 == 0 || !asset.duration_seconds.is_finite() {
        return 0.0;
    }
    offset.0 as f64 / asset.nominal_ticks.0 as f64 * asset.duration_seconds
}

/// Die Taktlinie, die `tick` am nächsten liegt (bei Gleichstand die frühere).
pub fn nearest_bar_tick(map: &TempoMap, tick: Tick) -> Tick {
    let bar = map.tick_to_barbeat(tick).bar;
    let (before, after) = (
        map.bar_start_tick(bar),
        map.bar_start_tick(bar.saturating_add(1)),
    );
    if tick.0.saturating_sub(before.0) <= after.0.saturating_sub(tick.0) {
        before
    } else {
        after
    }
}

/// Ob das Tempo `own` einer Datei merklich (über 2 %) vom Projekt Tempo abweicht. Das halbe und
/// das doppelte Tempo gelten als gleich, die Erkennung wählt oft die andere Oktave.
pub fn tempo_differs(own: f64, project: f64) -> bool {
    if !(own.is_finite() && project.is_finite() && own > 0.0 && project > 0.0) {
        return false;
    }
    ![0.5, 1.0, 2.0]
        .iter()
        .any(|octave| (own / (project * octave) - 1.0).abs() <= DIFFERS_RATIO)
}

/// Die Tempi der Dateien in `found`, die merklich vom Projekt Tempo abweichen, ohne
/// Wiederholungen.
pub fn differing_tempi(found: &[ClipBeats], project_bpm: f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for own in found.iter().filter_map(|c| c.own_bpm) {
        if tempo_differs(own, project_bpm) && !out.contains(&own) {
            out.push(own);
        }
    }
    out
}

/// Meldung der Statusleiste nach dem Ausrichten: wie viele Clips verschoben wurden, wie viele
/// unsicher blieben und der Hinweis auf "Clip an Projekt Tempo anpassen", wenn die Datei ein
/// anderes Tempo hat (`differing`: die Tempi dieser Dateien).
pub fn align_status(aligned: usize, unsure: usize, differing: &[f64], project_bpm: f64) -> String {
    let clips = |n: usize| {
        if n == 1 {
            "1 Clip".to_owned()
        } else {
            format!("{n} Clips")
        }
    };
    let mut text = match (aligned, unsure) {
        (0, 0) => "Schon auf dem Takt".to_owned(),
        (0, n) => format!("Takt nicht sicher erkannt, {} bleiben", clips(n)),
        (n, _) => format!("{} auf Takt ausgerichtet", clips(n)),
    };
    if unsure > 0 && aligned > 0 {
        text.push_str(&format!(", {} unsicher", clips(unsure)));
    }
    if let Some(own) = differing.first() {
        text.push_str(&format!(
            ". Tempo der Datei {} BPM, Projekt {} BPM: \"Clip an Projekt Tempo anpassen\" lässt sie passen",
            bpm_label(*own as f32),
            bpm_label(project_bpm as f32)
        ));
    }
    text
}

/// Edit, der den ersten Taktanfang von `clip` auf eine Taktlinie legt: Beginn, Offset und Länge
/// ändern sich, das Ende des Materials bleibt. `None` bei MIDI, unbekanntem Clip, schon
/// ausgerichtetem Clip (Abstand unter [`SKIP_SECONDS`]) oder wenn der Taktanfang hinter dem Ende
/// des Clips liegt.
///
/// * Taktanfang: der erste der Datei, bei einem angeschnittenen Clip (`offset > 0`) der erste
///   ab dem Beginn des Clips (die Takte folgen im Abstand `bar_seconds`).
/// * Taktlinie: beginnt der Clip am Anfang der Datei auf einer Taktlinie, bleibt er in seinem
///   Takt, sonst gilt die dem Taktanfang nächste.
/// * Davor liegendes Material: Stille wird abgeschnitten (Offset wächst). Hörbares Material
///   (ab [`PICKUP_SECONDS`]) ist ein Auftakt und bleibt, der Clip beginnt dann früher. Reicht
///   dafür der Platz vor Tick 0 nicht, wird der Rest abgeschnitten.
pub fn align_edit(
    project: &Project,
    map: &TempoMap,
    asset: &AssetInfo,
    clip: ClipId,
    beats: &BeatInfo,
) -> Option<ReplaceClipEdit> {
    let (track, index, old) = project.tracks.iter().find_map(|t| {
        let i = t.clips.iter().position(|c| c.id == clip)?;
        Some((t.id, i, t.clips.get(i)?))
    })?;
    if !matches!(old.content, ClipContent::Audio { .. }) {
        return None;
    }
    let bar = beats.bar_seconds;
    if !(bar.is_finite() && bar > 0.0 && beats.first_downbeat.is_finite()) {
        return None;
    }
    let offset_s = offset_to_seconds(asset, old.offset);
    let mut down = beats.first_downbeat;
    if down < offset_s - SKIP_SECONDS {
        down += ((offset_s - SKIP_SECONDS - down) / bar).ceil() * bar;
    }
    let start_s = map.tick_to_seconds(old.start);
    let content_end = offset_s + (map.tick_to_seconds(old.end()) - start_s);
    if down >= content_end {
        return None;
    }
    let down_on_timeline = start_s + (down - offset_s);
    let on_bar = old.offset == Tick::ZERO
        && map.bar_start_tick(map.tick_to_barbeat(old.start).bar) == old.start;
    let bar_tick = if on_bar {
        old.start
    } else {
        nearest_bar_tick(map, map.seconds_to_tick(down_on_timeline))
    };
    let target = map.tick_to_seconds(bar_tick);
    if (down_on_timeline - target).abs() < SKIP_SECONDS {
        return None;
    }

    // Ab wo das Material im Clip beginnt: nach der Stille, mit Auftakt früher.
    let audible = beats.first_audible.max(offset_s).min(down);
    let mut from = if down - audible > PICKUP_SECONDS {
        audible
    } else {
        down
    };
    let mut new_start = if from == down {
        bar_tick
    } else {
        map.seconds_to_tick(target - (down - from))
    };
    if from < down && target - (down - from) < 0.0 {
        from = down - target;
        new_start = Tick::ZERO;
    }
    let new_start_s = map.tick_to_seconds(new_start);
    let end = map.seconds_to_tick(new_start_s + (content_end - from));
    let length = Tick(end.0.saturating_sub(new_start.0).max(1));
    let new = Clip {
        start: new_start,
        offset: seconds_to_offset(asset, from),
        length,
        ..old.clone()
    }
    .clamp_fades();
    if new == *old {
        return None;
    }
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Align,
        before: Some(ClipPlacement {
            track,
            index,
            clip: old.clone(),
        }),
        after: Some(ClipPlacement {
            track,
            index,
            clip: new,
        }),
        also: None,
    })
}

/// Tempo und Ausrichtung als ein Schritt der Historie.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoAlignEdit {
    /// Die Tempo Änderung.
    pub tempo: SetTempoEdit,
    /// Die Ausrichtung der Clips.
    pub clips: GroupClipEdit,
}

impl Edit for TempoAlignEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + self.clips.approx_bytes()
    }

    fn assets(&self, out: &mut std::collections::BTreeSet<rustdaw_model::AssetId>) {
        self.clips.assets(out);
    }

    fn apply(&self, out: &mut Commands) {
        self.tempo.apply(out);
    }

    fn revert(&self, out: &mut Commands) {
        self.tempo.revert(out);
    }

    fn apply_project(&self, project: &mut Project) {
        self.clips.apply_project(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.clips.revert_project(project);
    }

    fn label(&self) -> String {
        format!("{}, {}", self.tempo.label(), self.clips.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AssetId, Fades, Rgb, Track, TrackId, TrackKind};
    use rustdaw_protocol::Command;
    use std::path::PathBuf;

    /// 120 BPM in 4/4: ein Takt hat 3840 Ticks und dauert 2 Sekunden, 1920 Ticks je Sekunde.
    const BAR: u64 = 4 * PPQ;

    fn asset() -> AssetInfo {
        AssetInfo {
            path: PathBuf::from("/a/loop.wav"),
            duration_seconds: 10.0,
            nominal_ticks: Tick(19_200),
            peaks: vec![0.5],
            detail: None,
        }
    }

    fn project(start: u64, offset: u64, length: u64) -> Project {
        let mut p = Project::new("T");
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        t.clips = vec![Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: "Loop".to_owned(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        }];
        p.tracks = vec![t];
        p
    }

    fn beats(first_downbeat: f64, first_audible: f64) -> BeatInfo {
        BeatInfo {
            first_downbeat,
            first_audible,
            bar_seconds: 2.0,
            confidence: 0.9,
            downbeat_confidence: 0.8,
            beat_count: 120,
        }
    }

    fn map() -> TempoMap {
        tempo_map_at(&Project::new("T"), 120.0)
    }

    fn aligned(p: &Project, b: &BeatInfo) -> Option<Clip> {
        let edit = align_edit(p, &map(), &asset(), ClipId(1), b)?;
        assert_eq!(edit.kind, ClipEditKind::Align);
        Some(edit.after.expect("after").clip)
    }

    #[test]
    fn the_tempo_map_takes_the_transport_tempo() {
        let m = tempo_map_at(&Project::new("T"), 90.0);
        assert!((m.tempo_at(Tick::ZERO) - 90.0).abs() < 1e-9);
        assert!((map().tick_to_seconds(Tick(1920)) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn beats_per_bar_counts_quarters() {
        assert_eq!(beats_per_bar(TimeSig::COMMON), 4);
        assert_eq!(beats_per_bar(TimeSig::new(3, 4).unwrap()), 3);
        assert_eq!(beats_per_bar(TimeSig::new(6, 8).unwrap()), 3);
    }

    #[test]
    fn seconds_and_offset_convert_through_the_file_duration() {
        let a = asset();
        assert_eq!(seconds_to_offset(&a, 0.5), Tick(960));
        assert!((offset_to_seconds(&a, Tick(960)) - 0.5).abs() < 1e-9);
        assert_eq!(seconds_to_offset(&a, 0.0), Tick::ZERO);
        assert_eq!(seconds_to_offset(&a, -1.0), Tick::ZERO);
    }

    #[test]
    fn the_nearest_bar_line_wins_and_ties_go_early() {
        let m = map();
        assert_eq!(nearest_bar_tick(&m, Tick(1000)), Tick(0));
        assert_eq!(nearest_bar_tick(&m, Tick(2000)), Tick(BAR));
        assert_eq!(nearest_bar_tick(&m, Tick(BAR)), Tick(BAR));
        assert_eq!(nearest_bar_tick(&m, Tick(BAR / 2)), Tick(0));
    }

    #[test]
    fn lead_in_silence_is_trimmed_and_the_clip_keeps_its_bar() {
        let p = project(0, 0, 19_200);
        let c = aligned(&p, &beats(0.4, 0.4)).expect("edit");
        assert_eq!(c.start, Tick(0));
        assert_eq!(c.offset, Tick(768));
        assert_eq!(
            c.length,
            Tick(19_200 - 768),
            "the end of the material stays"
        );
    }

    #[test]
    fn a_clip_on_a_bar_keeps_that_bar_even_for_a_late_downbeat() {
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(1.7, 1.7)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(3264));
    }

    #[test]
    fn a_downbeat_within_five_milliseconds_does_nothing() {
        let p = project(0, 0, 19_200);
        assert_eq!(aligned(&p, &beats(0.003, 0.003)), None);
        assert_eq!(aligned(&p, &beats(0.0, 0.0)), None);
    }

    #[test]
    fn aligning_twice_changes_nothing_the_second_time() {
        let mut p = project(0, 0, 19_200);
        let info = beats(0.4, 0.4);
        let edit = align_edit(&p, &map(), &asset(), ClipId(1), &info).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(align_edit(&p, &map(), &asset(), ClipId(1), &info), None);
    }

    #[test]
    fn a_pickup_plays_before_the_bar() {
        // Clip auf Takt 2, Material ab 0,1 s hörbar, Taktanfang bei 0,5 s.
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.1)).expect("edit");
        assert_eq!(c.offset, Tick(192), "the pickup stays in the clip");
        assert_eq!(c.start, Tick(3072));
        // Der Taktanfang (Offset 960) liegt jetzt genau auf Takt 2.
        assert_eq!(c.start.0 + (960 - c.offset.0), BAR);
    }

    #[test]
    fn a_pickup_before_bar_one_is_trimmed() {
        let p = project(0, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.1)).expect("edit");
        assert_eq!(c.start, Tick(0));
        assert_eq!(c.offset, Tick(960));
    }

    #[test]
    fn audio_within_thirty_milliseconds_before_the_downbeat_is_no_pickup() {
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.48)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(960));
    }

    #[test]
    fn a_clip_off_the_grid_moves_to_the_nearest_bar() {
        // Beginn bei 5000 Ticks, Taktanfang 0,2 s später bei 5384: Takt 2 (3840) ist am nächsten.
        let p = project(5000, 0, 10_000);
        let c = aligned(&p, &beats(0.2, 0.2)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(384));
    }

    #[test]
    fn the_first_downbeat_inside_the_clip_is_used_after_a_cut() {
        // Beginn des Clips bei 1,0 s im Material (Offset 1920): der erste Taktanfang im Clip ist
        // 0,4 s + 2,0 s = 2,4 s, er liegt 1,4 s hinter dem Beginn bei 3,4 s auf der Zeitleiste,
        // Takt 3 (7680) ist am nächsten. Das hörbare Material davor bleibt als Auftakt.
        let p = project(BAR, 1920, 10_000);
        let c = aligned(&p, &beats(0.4, 0.4)).expect("edit");
        assert_eq!(c.offset, Tick(1920));
        assert_eq!(
            c.start.0 + (seconds_to_offset(&asset(), 2.4).0 - c.offset.0),
            2 * BAR
        );
    }

    #[test]
    fn no_audio_clip_or_unknown_clip_gives_none() {
        let p = project(0, 0, 19_200);
        assert_eq!(
            align_edit(&p, &map(), &asset(), ClipId(9), &beats(0.4, 0.4)),
            None
        );
        let mut midi = p.clone();
        midi.tracks[0].clips[0].content = ClipContent::Midi { notes: Vec::new() };
        assert_eq!(
            align_edit(&midi, &map(), &asset(), ClipId(1), &beats(0.4, 0.4)),
            None
        );
    }

    #[test]
    fn a_downbeat_behind_the_end_gives_none() {
        let p = project(0, 0, 960);
        assert_eq!(aligned(&p, &beats(5.0, 5.0)), None);
    }

    #[test]
    fn a_tempo_off_by_more_than_two_percent_differs_but_octaves_do_not() {
        assert!(tempo_differs(98.0, 120.0));
        assert!(tempo_differs(90.0, 120.0));
        assert!(!tempo_differs(120.0, 120.0));
        assert!(!tempo_differs(121.5, 120.0));
        assert!(!tempo_differs(60.0, 120.0));
        assert!(!tempo_differs(240.5, 120.0));
        assert!(!tempo_differs(f64::NAN, 120.0));
    }

    #[test]
    fn differing_tempi_lists_each_off_tempo_once() {
        let item = |clip: u32, own_bpm| ClipBeats {
            clip: ClipId(clip),
            beats: None,
            own_bpm,
        };
        let found = [
            item(1, Some(120.0)),
            item(2, Some(98.0)),
            item(3, Some(98.0)),
            item(4, None),
            item(5, Some(60.0)),
        ];
        assert_eq!(differing_tempi(&found, 120.0), vec![98.0]);
        assert!(differing_tempi(&[], 120.0).is_empty());
    }

    #[test]
    fn the_status_names_the_result_and_hints_at_stretching() {
        assert_eq!(
            align_status(1, 0, &[], 120.0),
            "1 Clip auf Takt ausgerichtet"
        );
        assert_eq!(
            align_status(3, 0, &[], 120.0),
            "3 Clips auf Takt ausgerichtet"
        );
        assert_eq!(align_status(0, 0, &[], 120.0), "Schon auf dem Takt");
        assert_eq!(
            align_status(0, 2, &[], 120.0),
            "Takt nicht sicher erkannt, 2 Clips bleiben"
        );
        assert_eq!(
            align_status(1, 0, &[98.0], 120.0),
            "1 Clip auf Takt ausgerichtet. Tempo der Datei 98 BPM, Projekt 120 BPM: \
             \"Clip an Projekt Tempo anpassen\" lässt sie passen"
        );
    }

    #[test]
    fn unsure_beats_are_not_reliable() {
        assert!(is_reliable(&beats(0.4, 0.4)));
        let mut weak = beats(0.4, 0.4);
        weak.confidence = 0.3;
        assert!(!is_reliable(&weak));
    }

    #[test]
    fn tempo_and_alignment_are_one_undo_step() {
        let mut p = project(0, 0, 19_200);
        let original = p.tracks[0].clips[0].clone();
        let one = align_edit(&p, &map(), &asset(), ClipId(1), &beats(0.4, 0.4)).expect("edit");
        let edit = TempoAlignEdit {
            tempo: SetTempoEdit {
                from: 120.0,
                to: 128.0,
            },
            clips: GroupClipEdit {
                kind: ClipEditKind::Align,
                edits: vec![one],
            },
        };
        edit.apply_project(&mut p);
        assert_ne!(p.tracks[0].clips[0], original);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].clips[0], original);
        let (mut apply, mut revert) = (Vec::new(), Vec::new());
        edit.apply(&mut apply);
        edit.revert(&mut revert);
        assert_eq!(apply, vec![Command::SetTempo { bpm: 128.0 }]);
        assert_eq!(revert, vec![Command::SetTempo { bpm: 120.0 }]);
        let label = edit.label();
        assert!(
            label.contains("128") && label.contains("ausrichten"),
            "{label}"
        );
    }
}
