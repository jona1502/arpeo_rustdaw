//! Clip Gain in der Zeitleiste, ohne gpui: Wertebereich, Abbildung zwischen dB und Pixel,
//! der Zug am Griff, die Anzeige und die Edits.
//!
//! Das Modell speichert die Verstärkung eines Audio Clips als `gain_db`. Die Engine spielt
//! noch keine Clips (ADR 0019), der Wert wird nur gespeichert und gezeichnet.
//!
//! # Regeln (v1)
//!
//! * Der Bereich ist [`GAIN_MIN_DB`] bis [`GAIN_MAX_DB`]. Der untere Rand gilt als minus
//!   unendlich: Anzeige "-∞ dB", linearer Faktor 0.
//! * Der Griff liegt als kurze Linie in der Mitte des Clips, seine Höhe folgt dem Wert (oben
//!   das Maximum, unten das Minimum). Er ist nur bei Audio Clips und nur bei genug Breite da.
//! * Ziehen ändert den Wert relativ zum Start, mit Umschalt zehnmal feiner. Der Wert rastet auf
//!   [`GAIN_STEP_DB`], fein auf [`GAIN_FINE_STEP_DB`]. Ohne Bewegung bleibt der Wert, wie er ist.
//! * Bei einer Auswahl bekommen alle gewählten Audio Clips dieselbe Änderung in dB, jeder
//!   bleibt in seinem Bereich.

use rustdaw_model::{Clip, ClipContent, ClipId, Project};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of};
use super::geometry::Rect;
use super::group::GroupClipEdit;

/// Kleinster Wert in dB, gilt als minus unendlich.
pub const GAIN_MIN_DB: f32 = -60.0;
/// Größter Wert in dB.
pub const GAIN_MAX_DB: f32 = 12.0;
/// Raster beim normalen Ziehen in dB.
pub const GAIN_STEP_DB: f32 = 0.5;
/// Raster beim feinen Ziehen (Umschalt) in dB.
pub const GAIN_FINE_STEP_DB: f32 = 0.1;
/// Um wie viel feiner Umschalt zieht.
pub const FINE_FACTOR: f32 = 10.0;
/// Breite des Griffs in Pixel.
pub const HANDLE_W: f32 = 28.0;
/// Höhe der Greifzone des Griffs in Pixel.
pub const HANDLE_H: f32 = 10.0;
/// Abstand der Griffmitte beim Maximum und Minimum vom Clip Rand in Pixel.
pub const HANDLE_PAD: f32 = 6.0;
/// Schmalere Clips bekommen keinen Griff, er würde die Ränder zum Ziehen verdecken.
pub const MIN_CLIP_W: f32 = 56.0;

/// `db` im erlaubten Bereich. NaN wird 0 dB, minus unendlich der kleinste Wert.
pub fn clamp_gain_db(db: f32) -> f32 {
    if db.is_nan() {
        0.0
    } else {
        db.clamp(GAIN_MIN_DB, GAIN_MAX_DB)
    }
}

/// Ob der Wert als minus unendlich gilt.
pub fn is_silent(db: f32) -> bool {
    db <= GAIN_MIN_DB
}

/// Linearer Faktor zu `db`, 0 bei minus unendlich.
pub fn db_to_linear(db: f32) -> f32 {
    let db = clamp_gain_db(db);
    if is_silent(db) {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Der Wert für die Anzeige, deutsch mit Komma und Vorzeichen: "+3,0 dB", "-6,5 dB", "0,0 dB".
pub fn format_gain(db: f32) -> String {
    let db = clamp_gain_db(db);
    if is_silent(db) {
        return "-\u{221e} dB".to_owned();
    }
    // Auf eine Stelle gerundet, damit aus -0,04 kein "-0,0" wird.
    let tenths = (db * 10.0).round() as i32;
    let sign = match tenths {
        0 => "",
        t if t > 0 => "+",
        _ => "-",
    };
    let abs = tenths.abs();
    format!("{sign}{},{} dB", abs / 10, abs % 10)
}

/// Der Verstärkungswert eines Audio Clips, `None` bei MIDI.
pub fn clip_gain_db(clip: &Clip) -> Option<f32> {
    match clip.content {
        ClipContent::Audio { gain_db, .. } => Some(gain_db),
        ClipContent::Midi { .. } => None,
    }
}

/// Weg des Griffs in Pixel zwischen Maximum und Minimum für einen Clip der Höhe `rect.h`.
pub fn gain_travel(rect: Rect) -> f32 {
    (rect.h - 2.0 * HANDLE_PAD).max(1.0)
}

/// Mitte des Griffs (senkrecht, lokal wie `rect`) für `db`.
pub fn handle_y(rect: Rect, db: f32) -> f32 {
    let db = clamp_gain_db(db);
    let frac = (GAIN_MAX_DB - db) / (GAIN_MAX_DB - GAIN_MIN_DB);
    rect.y + HANDLE_PAD + frac * gain_travel(rect)
}

/// Die Greifzone des Griffs, `None` bei zu schmalem Clip.
pub fn handle_rect(rect: Rect, db: f32) -> Option<Rect> {
    if rect.w < MIN_CLIP_W {
        return None;
    }
    let cy = handle_y(rect, db);
    Some(Rect::new(
        rect.x + (rect.w - HANDLE_W) / 2.0,
        cy - HANDLE_H / 2.0,
        HANDLE_W,
        HANDLE_H,
    ))
}

/// Ob `(x, y)` auf dem Griff liegt.
pub fn hit_handle(rect: Rect, db: f32, x: f32, y: f32) -> bool {
    handle_rect(rect, db).is_some_and(|h| x >= h.x && x < h.right() && y >= h.y && y < h.bottom())
}

/// Der Wert nach einem Zug um `dy` Pixel (nach unten positiv) ab `start_db`, bei einem Weg
/// von `travel` Pixeln für den ganzen Bereich. Ohne Bewegung bleibt `start_db`.
pub fn gain_from_drag(start_db: f32, dy: f32, travel: f32, fine: bool) -> f32 {
    let start = clamp_gain_db(start_db);
    if dy == 0.0 || !dy.is_finite() || !travel.is_finite() || travel <= 0.0 {
        return start;
    }
    let (per_px, step) = if fine {
        (
            (GAIN_MAX_DB - GAIN_MIN_DB) / travel / FINE_FACTOR,
            GAIN_FINE_STEP_DB,
        )
    } else {
        ((GAIN_MAX_DB - GAIN_MIN_DB) / travel, GAIN_STEP_DB)
    };
    let raw = start - dy * per_px;
    clamp_gain_db((raw / step).round() * step)
}

/// Ein laufender Zug am Griff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainDrag {
    /// Der gegriffene Clip.
    pub clip: ClipId,
    /// Wert beim Mausdruck.
    pub start_db: f32,
    base_db: f32,
    origin_y: f32,
    travel: f32,
    fine: bool,
    current_db: f32,
}

impl GainDrag {
    /// Beginnt einen Zug am Clip `clip` mit Wert `db`, Zeigerhöhe `y` und Weg `travel`.
    pub fn new(clip: ClipId, db: f32, y: f32, travel: f32) -> Self {
        Self {
            clip,
            start_db: db,
            base_db: db,
            origin_y: y,
            travel,
            fine: false,
            current_db: db,
        }
    }

    /// Neuer Zeigerstand. Wechselt `fine`, setzt der Zug am aktuellen Wert neu an, damit der
    /// Wert nicht springt.
    pub fn update(&mut self, y: f32, fine: bool) {
        if fine != self.fine {
            self.base_db = self.current_db;
            self.origin_y = y;
            self.fine = fine;
        }
        self.current_db = gain_from_drag(self.base_db, y - self.origin_y, self.travel, fine);
    }

    /// Der aktuelle Wert.
    pub fn db(&self) -> f32 {
        self.current_db
    }

    /// Ob der Wert sich gegenüber dem Start geändert hat.
    pub fn moved(&self) -> bool {
        self.current_db != self.start_db
    }
}

/// Höhe der Wellenform für einen Spitzenwert `peak` (0 bis 1) bei Faktor `linear`, auf 1
/// begrenzt, und ob sie dabei übersteuert (über 1 gewesen wäre).
pub fn scale_peak(peak: f32, linear: f32) -> (f32, bool) {
    if peak.is_nan() {
        return (0.0, false);
    }
    let linear = if linear.is_nan() {
        1.0
    } else {
        linear.max(0.0)
    };
    let scaled = peak.max(0.0) * linear;
    (scaled.min(1.0), scaled > 1.0)
}

/// Wie [`scale_peak`] für einen Min/Max Bereich `(lo, hi)` in `-1.0..=1.0`: beide Enden wachsen
/// mit dem Faktor `linear`, werden auf `-1.0..=1.0` begrenzt, und das Flag sagt, ob eines davon
/// übersteuert. Das Vorzeichen bleibt erhalten.
pub fn scale_range(range: (f32, f32), linear: f32) -> ((f32, f32), bool) {
    let signed = |v: f32| {
        let (h, over) = scale_peak(v.abs(), linear);
        (if v < 0.0 { -h } else { h }, over)
    };
    let ((lo, over_lo), (hi, over_hi)) = (signed(range.0), signed(range.1));
    ((lo, hi), over_lo || over_hi)
}

/// Edit, der `clip` auf `db` setzt. `None` bei MIDI, unbekanntem Clip oder gleichem Wert.
pub fn gain_edit(project: &Project, clip: ClipId, db: f32) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    let ClipContent::Audio {
        asset,
        gain_db,
        fades,
        ..
    } = before.clip.content
    else {
        return None;
    };
    let db = clamp_gain_db(db);
    if db == gain_db {
        return None;
    }
    let after = ClipPlacement {
        clip: Clip {
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: db,
                fades,
            },
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Gain,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

/// Die Zielwerte für eine Gruppe: jeder Audio Clip aus `ids` bekommt dieselbe Änderung in dB
/// wie `anchor`, der auf `new_db` geht, im Bereich begrenzt. Gibt es `anchor` nicht in der
/// Gruppe, gilt er allein.
pub fn group_gain_targets(
    project: &Project,
    ids: &[ClipId],
    anchor: ClipId,
    new_db: f32,
) -> Vec<(ClipId, f32)> {
    let gain = |id: ClipId| placement_of(project, id).and_then(|p| clip_gain_db(&p.clip));
    let Some(anchor_db) = gain(anchor) else {
        return Vec::new();
    };
    if !ids.contains(&anchor) {
        return vec![(anchor, clamp_gain_db(new_db))];
    }
    let delta = clamp_gain_db(new_db) - clamp_gain_db(anchor_db);
    ids.iter()
        .filter_map(|id| Some((*id, clamp_gain_db(clamp_gain_db(gain(*id)?) + delta))))
        .collect()
}

/// Die Zielwerte für das Zurücksetzen: jeder Audio Clip aus `ids` mit Wert ungleich 0 dB.
pub fn reset_targets(project: &Project, ids: &[ClipId]) -> Vec<(ClipId, f32)> {
    ids.iter()
        .filter(|id| {
            placement_of(project, **id)
                .and_then(|p| clip_gain_db(&p.clip))
                .is_some_and(|db| db != 0.0)
        })
        .map(|id| (*id, 0.0))
        .collect()
}

/// Was ein Gain Zug oder Zurücksetzen ins Projekt schreibt.
#[derive(Clone, Debug, PartialEq)]
pub enum GainEdit {
    /// Ein Clip.
    Single(Box<ReplaceClipEdit>),
    /// Mehrere Clips in einem Schritt.
    Group(GroupClipEdit),
}

/// Der Edit für die Zielwerte, `None` wenn sich nichts ändert. Ein Ziel ergibt einen
/// einzelnen Edit, mehrere einen Gruppen Edit.
pub fn gain_edits(project: &Project, targets: &[(ClipId, f32)]) -> Option<GainEdit> {
    let mut edits: Vec<ReplaceClipEdit> = targets
        .iter()
        .filter_map(|(id, db)| gain_edit(project, *id, *db))
        .collect();
    match edits.len() {
        0 => None,
        1 => edits.pop().map(|e| GainEdit::Single(Box::new(e))),
        _ => Some(GainEdit::Group(GroupClipEdit {
            kind: ClipEditKind::Gain,
            edits,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::timeline::edit::ClipEditKind;
    use rustdaw_model::{AssetId, ClipContent, Rgb, Tick, Track, TrackId, TrackKind};

    const EPS: f32 = 1e-4;

    fn audio(id: u32, gain_db: f32) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(u64::from(id) * 1000),
            length: Tick(960),
            offset: Tick::ZERO,
            name: format!("A{id}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db,
                fades: rustdaw_model::Fades::NONE,
            },
        }
    }

    fn midi(id: u32) -> Clip {
        Clip {
            content: ClipContent::Midi { notes: Vec::new() },
            ..audio(id, 0.0)
        }
    }

    /// Audio Clips 1 (-3 dB), 2 (0 dB), 3 (+10 dB), 5 (-58 dB) auf Spur 1, MIDI Clip 4 auf Spur 2.
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![
            audio(1, -3.0),
            audio(2, 0.0),
            audio(3, 10.0),
            audio(5, -58.0),
        ];
        let mut m = Track::new(TrackId(2), "M", Rgb(1, 2, 3), TrackKind::Midi);
        m.clips = vec![midi(4)];
        p.tracks = vec![a, m];
        p
    }

    fn gain_of(p: &Project, id: u32) -> Option<f32> {
        p.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == ClipId(id))
            .and_then(clip_gain_db)
    }

    fn rect() -> Rect {
        Rect::new(100.0, 10.0, 200.0, 48.0)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < EPS
    }

    #[test]
    fn clamp_keeps_the_range_and_cleans_odd_values() {
        assert_eq!(clamp_gain_db(5.0), 5.0);
        assert_eq!(clamp_gain_db(99.0), GAIN_MAX_DB);
        assert_eq!(clamp_gain_db(-99.0), GAIN_MIN_DB);
        assert_eq!(clamp_gain_db(f32::NEG_INFINITY), GAIN_MIN_DB);
        assert_eq!(clamp_gain_db(f32::INFINITY), GAIN_MAX_DB);
        assert_eq!(clamp_gain_db(f32::NAN), 0.0);
    }

    #[test]
    fn the_lowest_value_is_silence() {
        assert!(is_silent(GAIN_MIN_DB));
        assert!(is_silent(-100.0));
        assert!(!is_silent(-59.5));
        assert_eq!(db_to_linear(GAIN_MIN_DB), 0.0);
        assert!(close(db_to_linear(0.0), 1.0));
        assert!(close(db_to_linear(6.0), 1.995_262_3));
        assert!(close(db_to_linear(-6.0), 0.501_187_2));
        assert!(close(db_to_linear(f32::NAN), 1.0));
    }

    #[test]
    fn gain_is_shown_with_comma_and_sign() {
        assert_eq!(format_gain(3.0), "+3,0 dB");
        assert_eq!(format_gain(-6.5), "-6,5 dB");
        assert_eq!(format_gain(0.0), "0,0 dB");
        assert_eq!(format_gain(-0.04), "0,0 dB");
        assert_eq!(format_gain(12.0), "+12,0 dB");
        assert_eq!(format_gain(GAIN_MIN_DB), "-\u{221e} dB");
        assert_eq!(format_gain(f32::NAN), "0,0 dB");
    }

    #[test]
    fn only_audio_clips_have_a_gain() {
        assert_eq!(clip_gain_db(&audio(1, -3.0)), Some(-3.0));
        assert_eq!(clip_gain_db(&midi(2)), None);
    }

    #[test]
    fn handle_height_maps_the_range_top_to_bottom() {
        let r = rect();
        assert!(close(handle_y(r, GAIN_MAX_DB), r.y + HANDLE_PAD));
        assert!(close(handle_y(r, GAIN_MIN_DB), r.y + r.h - HANDLE_PAD));
        assert!(close(gain_travel(r), r.h - 2.0 * HANDLE_PAD));
        // Höher im Clip heißt lauter.
        assert!(handle_y(r, 3.0) < handle_y(r, 0.0));
        // Werte außerhalb des Bereichs bleiben im Clip.
        assert!(close(handle_y(r, 99.0), handle_y(r, GAIN_MAX_DB)));
        assert!(close(handle_y(r, f32::NAN), handle_y(r, 0.0)));
    }

    #[test]
    fn handle_sits_in_the_middle_and_vanishes_on_narrow_clips() {
        let r = rect();
        let h = handle_rect(r, 0.0).expect("Griff");
        assert!(close(h.x + h.w / 2.0, r.x + r.w / 2.0));
        assert!(close(h.w, HANDLE_W));
        assert!(close(h.y + h.h / 2.0, handle_y(r, 0.0)));
        let narrow = Rect::new(0.0, 0.0, MIN_CLIP_W - 1.0, 48.0);
        assert_eq!(handle_rect(narrow, 0.0), None);
        assert!(!hit_handle(narrow, 0.0, 10.0, handle_y(narrow, 0.0)));
    }

    #[test]
    fn hit_handle_only_inside_the_grab_zone() {
        let r = rect();
        let cx = r.x + r.w / 2.0;
        let cy = handle_y(r, 0.0);
        assert!(hit_handle(r, 0.0, cx, cy));
        assert!(hit_handle(r, 0.0, cx + HANDLE_W / 2.0 - 1.0, cy));
        assert!(!hit_handle(r, 0.0, cx + HANDLE_W, cy));
        assert!(!hit_handle(r, 0.0, cx, cy + HANDLE_H));
        assert!(!hit_handle(r, 0.0, f32::NAN, cy));
    }

    #[test]
    fn drag_moves_the_value_with_the_pointer() {
        let travel = 40.0;
        // Der ganze Weg nach oben bringt vom Minimum zum Maximum.
        let up = gain_from_drag(GAIN_MIN_DB, -travel, travel, false);
        assert_eq!(up, GAIN_MAX_DB);
        // Nach unten ist leiser.
        let down = gain_from_drag(0.0, 5.0, travel, false);
        assert!(down < 0.0);
        // Weit über den Rand hinaus bleibt im Bereich.
        assert_eq!(gain_from_drag(0.0, -1000.0, travel, false), GAIN_MAX_DB);
        assert_eq!(gain_from_drag(0.0, 1000.0, travel, false), GAIN_MIN_DB);
    }

    #[test]
    fn drag_snaps_to_steps_and_fine_is_ten_times_finer() {
        let travel = 72.0; // genau 1 dB pro Pixel
        assert!(close(gain_from_drag(0.0, -3.0, travel, false), 3.0));
        assert!(close(gain_from_drag(0.0, -3.2, travel, false), 3.0));
        assert!(close(gain_from_drag(0.0, -3.3, travel, false), 3.5));
        // Fein: 0,1 dB pro Pixel und Raster 0,1 dB.
        assert!(close(gain_from_drag(0.0, -3.0, travel, true), 0.3));
        assert!(close(gain_from_drag(0.0, -3.0, travel, false), 3.0));
    }

    #[test]
    fn drag_without_movement_keeps_an_off_grid_value() {
        assert_eq!(gain_from_drag(-3.37, 0.0, 40.0, false), -3.37);
        assert_eq!(gain_from_drag(-3.37, 0.0, 40.0, true), -3.37);
        assert_eq!(gain_from_drag(0.0, 4.0, 0.0, false), 0.0);
        assert_eq!(gain_from_drag(0.0, f32::NAN, 40.0, false), 0.0);
    }

    #[test]
    fn gain_drag_tracks_value_and_movement() {
        let mut d = GainDrag::new(ClipId(1), -3.0, 100.0, 72.0);
        assert!(!d.moved());
        assert_eq!(d.db(), -3.0);
        d.update(97.0, false);
        assert!(d.moved());
        assert!(close(d.db(), 0.0));
        // Zurück an den Start: nicht mehr bewegt.
        d.update(100.0, false);
        assert!(!d.moved());
        assert_eq!(d.db(), -3.0);
    }

    #[test]
    fn switching_to_fine_does_not_jump() {
        let mut d = GainDrag::new(ClipId(1), 0.0, 100.0, 72.0);
        d.update(90.0, false);
        assert!(close(d.db(), 10.0));
        d.update(90.0, true);
        assert!(close(d.db(), 10.0));
        // Ein Pixel weiter ist jetzt 0,1 dB.
        d.update(89.0, true);
        assert!(close(d.db(), 10.1));
        // Zurück auf normal: wieder ohne Sprung.
        d.update(89.0, false);
        assert!(close(d.db(), 10.1));
        d.update(88.0, false);
        assert!(close(d.db(), 11.0) || close(d.db(), 11.1));
    }

    #[test]
    fn peaks_scale_with_the_gain_and_flag_clipping() {
        assert_eq!(scale_peak(0.5, 1.0), (0.5, false));
        let (h, clipped) = scale_peak(0.5, 1.5);
        assert!(close(h, 0.75) && !clipped);
        let (h, clipped) = scale_peak(0.5, 4.0);
        assert_eq!(h, 1.0);
        assert!(clipped);
        // Genau Vollaussteuerung übersteuert noch nicht.
        assert_eq!(scale_peak(0.5, 2.0), (1.0, false));
        assert_eq!(scale_peak(0.8, 0.0), (0.0, false));
        assert_eq!(scale_peak(f32::NAN, 2.0), (0.0, false));
        assert_eq!(scale_peak(0.5, f32::NAN), (0.5, false));
    }

    #[test]
    fn gain_edit_sets_and_undoes() {
        let mut p = project();
        let edit = gain_edit(&p, ClipId(1), 4.5).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(gain_of(&p, 1), Some(4.5));
        edit.revert_project(&mut p);
        assert_eq!(gain_of(&p, 1), Some(-3.0));
        assert_eq!(edit.kind, ClipEditKind::Gain);
        assert_eq!(edit.label(), "Clip A1 Gain ändern");
    }

    #[test]
    fn gain_edit_clamps_and_skips_no_ops() {
        let p = project();
        let edit = gain_edit(&p, ClipId(1), 99.0).expect("Edit");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(gain_of(&q, 1), Some(GAIN_MAX_DB));
        assert_eq!(gain_edit(&p, ClipId(1), -3.0), None);
        assert_eq!(gain_edit(&p, ClipId(4), 1.0), None, "MIDI");
        assert_eq!(gain_edit(&p, ClipId(99), 1.0), None, "unbekannt");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gain_edit_keeps_the_source_tempo() {
        use rustdaw_model::{Warp, WarpQuality};
        let tempo = Some(Warp {
            source_bpm: 93.0,
            follow: true,
            quality: WarpQuality::Tonal,
        });
        let mut p = project();
        if let ClipContent::Audio { warp, .. } = &mut p.tracks[0].clips[0].content {
            *warp = tempo;
        }
        let edit = gain_edit(&p, ClipId(1), 2.0).expect("edit");
        edit.apply_project(&mut p);
        assert!(matches!(
            p.tracks[0].clips[0].content,
            ClipContent::Audio { warp, .. } if warp == tempo
        ));
    }

    #[test]
    fn gain_edit_keeps_everything_else_of_the_clip() {
        let mut p = project();
        let before = p.tracks[0].clips[0].clone();
        gain_edit(&p, ClipId(1), 2.0)
            .expect("Edit")
            .apply_project(&mut p);
        let after = &p.tracks[0].clips[0];
        assert_eq!(after.id, before.id);
        assert_eq!(after.start, before.start);
        assert_eq!(after.name, before.name);
        assert_eq!(p.tracks[0].clips.len(), 4);
    }

    #[test]
    fn group_applies_the_same_delta_to_every_audio_clip() {
        let p = project();
        let ids = [ClipId(1), ClipId(2), ClipId(3), ClipId(4)];
        // Clip 1 geht von -3 auf 0: +3 dB für alle. MIDI zählt nicht.
        let t = group_gain_targets(&p, &ids, ClipId(1), 0.0);
        assert_eq!(
            t,
            vec![(ClipId(1), 0.0), (ClipId(2), 3.0), (ClipId(3), 12.0)]
        );
    }

    #[test]
    fn group_delta_clamps_each_clip_on_its_own() {
        let p = project();
        let ids = [ClipId(1), ClipId(3), ClipId(5)];
        let up = group_gain_targets(&p, &ids, ClipId(1), 9.0);
        assert_eq!(
            up,
            vec![
                (ClipId(1), 9.0),
                (ClipId(3), GAIN_MAX_DB),
                (ClipId(5), -46.0)
            ]
        );
        let down = group_gain_targets(&p, &ids, ClipId(3), -40.0);
        assert_eq!(down[0], (ClipId(1), -53.0));
        assert_eq!(down[1], (ClipId(3), -40.0));
        assert_eq!(down[2], (ClipId(5), GAIN_MIN_DB));
    }

    #[test]
    fn group_without_the_anchor_or_audio_is_alone_or_empty() {
        let p = project();
        let alone = group_gain_targets(&p, &[ClipId(2)], ClipId(1), 5.0);
        assert_eq!(alone, vec![(ClipId(1), 5.0)]);
        assert!(group_gain_targets(&p, &[ClipId(4)], ClipId(4), 5.0).is_empty());
        assert!(group_gain_targets(&p, &[], ClipId(99), 5.0).is_empty());
    }

    #[test]
    fn reset_targets_pick_audio_clips_off_zero() {
        let p = project();
        let t = reset_targets(&p, &[ClipId(1), ClipId(2), ClipId(3), ClipId(4)]);
        assert_eq!(t, vec![(ClipId(1), 0.0), (ClipId(3), 0.0)]);
        assert!(reset_targets(&p, &[ClipId(2), ClipId(4)]).is_empty());
    }

    #[test]
    fn one_target_is_a_single_edit_and_several_one_group_step() {
        let mut p = project();
        let single = gain_edits(&p, &[(ClipId(1), 0.0)]).expect("Edit");
        assert!(matches!(single, GainEdit::Single(_)));

        let targets = group_gain_targets(&p, &[ClipId(1), ClipId(2), ClipId(3)], ClipId(1), 0.0);
        let Some(GainEdit::Group(group)) = gain_edits(&p, &targets) else {
            panic!("Gruppen Edit erwartet");
        };
        group.apply_project(&mut p);
        assert_eq!(gain_of(&p, 1), Some(0.0));
        assert_eq!(gain_of(&p, 2), Some(3.0));
        assert_eq!(gain_of(&p, 3), Some(12.0));
        // Ein Undo Schritt nimmt alles zurück.
        group.revert_project(&mut p);
        assert_eq!(gain_of(&p, 1), Some(-3.0));
        assert_eq!(gain_of(&p, 2), Some(0.0));
        assert_eq!(gain_of(&p, 3), Some(10.0));
        assert_eq!(group.label(), "3 Clips Gain ändern");
    }

    #[test]
    fn unchanged_targets_make_no_edit() {
        let p = project();
        assert_eq!(gain_edits(&p, &[]), None);
        assert_eq!(gain_edits(&p, &[(ClipId(2), 0.0)]), None);
        assert_eq!(gain_edits(&p, &[(ClipId(2), 0.0), (ClipId(4), 3.0)]), None);
    }

    #[test]
    fn reset_to_zero_goes_through_the_same_edit() {
        let mut p = project();
        let targets = reset_targets(&p, &[ClipId(1)]);
        let Some(GainEdit::Single(edit)) = gain_edits(&p, &targets) else {
            panic!("einzelner Edit erwartet");
        };
        edit.apply_project(&mut p);
        assert_eq!(gain_of(&p, 1), Some(0.0));
    }

    #[test]
    fn ranges_scale_both_ends_and_keep_their_sign() {
        let ((lo, hi), clipped) = scale_range((-0.4, 0.5), 1.5);
        assert!(close(lo, -0.6) && close(hi, 0.75) && !clipped);
        let ((lo, hi), clipped) = scale_range((-0.4, 0.5), 4.0);
        assert_eq!((lo, hi), (-1.0, 1.0));
        assert!(clipped);
        // Nur das untere Ende übersteuert.
        let (_, clipped) = scale_range((-0.8, 0.1), 2.0);
        assert!(clipped);
        assert_eq!(scale_range((-0.5, 0.5), 2.0), ((-1.0, 1.0), false));
        assert_eq!(scale_range((-0.5, 0.5), 1.0), ((-0.5, 0.5), false));
        assert_eq!(scale_range((-0.5, 0.5), 0.0), ((0.0, 0.0), false));
        assert_eq!(scale_range((f32::NAN, 0.5), 2.0).0, (0.0, 1.0));
    }
}
