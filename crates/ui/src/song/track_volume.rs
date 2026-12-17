//! Lautstärke Regler im Spurkopf der Spurliste, Logik ohne gpui.
//!
//! Der Regler ist der Fader des Mixers quer gelegt: dieselbe Kennlinie ([`Scale::Level`], 0 dB
//! bei drei Vierteln der Bahn), derselbe Edit ([`SetVolumeEdit`]) und dieselbe Quelle, nämlich
//! `Track::volume_db` im Projekt der Song Seite. Es gibt keinen eigenen Wert neben dem Modell,
//! deshalb folgen Fader und Spurkopf einander ohne Abgleich.

use rustdaw_model::{Project, TrackId};

use crate::design::{
    TRACK_BUTTON, TRACK_BUTTON_GAP, TRACK_BUTTON_PAD_R, TRACK_NAME_GAP, TRACK_SWATCH,
};
use crate::mixer::clamp_db;
use crate::mixer::strip::SetVolumeEdit;
use crate::song::track_list::{CHEVRON_GAP, CHEVRON_PAD_L, CHEVRON_W};
use crate::widgets::slider::{MAX_DB, Scale};

/// Schritt des Mausrads in dB.
pub const WHEEL_STEP_DB: f32 = 0.5;
/// Unterster Pegel, den das Mausrad vor stumm einstellt. Von stumm springt es hierher.
pub const WHEEL_FLOOR_DB: f32 = -60.0;
/// Unter dieser Breite der Bahn verschwindet der Regler, er wäre nicht mehr zu treffen.
pub const MIN_SLIDER_W: f32 = 40.0;
/// Abstand zwischen dem rechten Ende der Bahn und dem Knopf M.
pub const SLIDER_PAD_R: f32 = 8.0;

/// Was in der Spalte TRACK neben der Bahn fest belegt ist: Pfeil, Farbquadrat, Abstand zum
/// Namen, die vier Knöpfe M, S, Rec, I mit ihren Abständen und der Abstand vor den Knöpfen.
const FIXED_W: f32 = CHEVRON_PAD_L
    + CHEVRON_W
    + CHEVRON_GAP
    + TRACK_SWATCH
    + TRACK_NAME_GAP
    + 4.0 * TRACK_BUTTON
    + 3.0 * TRACK_BUTTON_GAP
    + TRACK_BUTTON_PAD_R
    + SLIDER_PAD_R;

/// Der Edit, der die Spur auf `to` dB stellt (geklemmt und auf 0,1 dB gerastet wie der Fader).
/// `None`, wenn die Spur fehlt oder sich nichts ändert.
pub fn volume_edit(project: &Project, track: TrackId, to: f32) -> Option<SetVolumeEdit> {
    let t = project.track(track)?;
    let to = Scale::Level.snap(clamp_db(to));
    (to != t.volume_db).then(|| SetVolumeEdit {
        track,
        name: t.name.clone(),
        from: t.volume_db,
        to,
    })
}

/// Anteil 0 bis 1 der Bahn für den Pegel der Spur, wie ihn der Fader zeigt. 0 bei fehlender
/// Spur.
pub fn slider_frac(project: &Project, track: TrackId) -> f32 {
    project
        .track(track)
        .map_or(0.0, |t| Scale::Level.to_frac(t.volume_db))
}

/// Ein Schritt des Mausrads: `up` hebt um [`WHEEL_STEP_DB`], sonst senkt es. Von stumm geht es
/// auf [`WHEEL_FLOOR_DB`], unterhalb davon auf stumm, oben hört es bei +6 dB auf.
pub fn wheel_db(db: f32, up: bool) -> f32 {
    let db = if db.is_nan() { 0.0 } else { db };
    if up {
        if db < WHEEL_FLOOR_DB {
            WHEEL_FLOOR_DB
        } else {
            (db + WHEEL_STEP_DB).min(MAX_DB)
        }
    } else if db < WHEEL_FLOOR_DB + WHEEL_STEP_DB {
        f32::NEG_INFINITY
    } else {
        (db - WHEEL_STEP_DB).min(MAX_DB)
    }
}

/// Breite der Bahn in einer Spalte TRACK der Breite `track_w`, `None` wenn kein Platz bleibt
/// (unter [`MIN_SLIDER_W`]) oder die Breite ungültig ist.
pub fn slider_width(track_w: f32) -> Option<f32> {
    let w = track_w - FIXED_W;
    (w.is_finite() && w >= MIN_SLIDER_W).then_some(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::TRACK_NAME_W;
    use crate::history::{Edit, History};
    use crate::mixer::view::MixerEvent;
    use crate::mixer::wiring::MixerEdit;
    use crate::mixer::{db_to_position, format_db};
    use crate::song::track_layout::MIN_TRACK_W;
    use crate::widgets::slider::SliderState;
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn drums() -> Project {
        let mut p = Project::new("T");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Drums", Rgb(1, 2, 3), TrackKind::Audio));
        p
    }

    fn db(p: &Project) -> f32 {
        p.track(TrackId(0)).map_or(f32::NAN, |t| t.volume_db)
    }

    #[test]
    fn header_edit_is_the_mixer_edit() {
        let p = drums();
        let header = volume_edit(&p, TrackId(0), -6.0);
        let mixer = MixerEdit::from_event(
            &p,
            &MixerEvent::Volume {
                track: TrackId(0),
                from: 0.0,
                to: -6.0,
            },
        );
        assert_eq!(header.clone().map(MixerEdit::Volume), mixer);
        assert_eq!(
            header.map(|e| e.label()),
            Some("Drums Lautstärke auf -6.0 dB".to_string())
        );
    }

    #[test]
    fn edit_snaps_clamps_and_skips_no_change() {
        let p = drums();
        let e = volume_edit(&p, TrackId(0), -6.04).expect("edit");
        assert!(close(e.to, -6.0));
        let e = volume_edit(&p, TrackId(0), 40.0).expect("edit");
        assert_eq!(e.to, MAX_DB);
        let e = volume_edit(&p, TrackId(0), f32::NAN).expect("edit");
        assert_eq!(e.to, f32::NEG_INFINITY);
        assert_eq!(volume_edit(&p, TrackId(0), 0.0), None);
        assert_eq!(volume_edit(&p, TrackId(0), 0.04), None);
        assert_eq!(volume_edit(&p, TrackId(9), -6.0), None);
    }

    #[test]
    fn header_edit_shows_in_the_mixer_fader() {
        let mut p = drums();
        volume_edit(&p, TrackId(0), -12.0)
            .expect("edit")
            .apply_project(&mut p);
        // So liest der Mixer den Stand in `MixerView::set_project`.
        let fader = SliderState::new(Scale::Level, db(&p));
        assert!(close(fader.value(), -12.0));
        assert!(close(fader.frac(), slider_frac(&p, TrackId(0))));
        assert_eq!(format_db(db(&p)), "-12.0");
    }

    #[test]
    fn mixer_edit_shows_in_the_header() {
        let mut p = drums();
        let event = MixerEvent::Volume {
            track: TrackId(0),
            from: 0.0,
            to: 3.0,
        };
        MixerEdit::from_event(&p, &event)
            .expect("edit")
            .apply_project(&mut p);
        assert!(close(slider_frac(&p, TrackId(0)), db_to_position(3.0)));
        assert!(close(slider_frac(&p, TrackId(0)), 0.875));
        assert_eq!(slider_frac(&p, TrackId(9)), 0.0);
        assert!(close(slider_frac(&drums(), TrackId(0)), 0.75));
    }

    #[test]
    fn a_drag_is_one_undo_step_even_across_both_controls() {
        let mut p = drums();
        let mut history = History::new();
        for to in [-1.0, -2.5, -4.0] {
            let e = volume_edit(&p, TrackId(0), to).expect("edit");
            e.apply_project(&mut p);
            history.push(e);
        }
        // Der Mixer macht dort weiter, wo der Spurkopf aufgehört hat.
        let event = MixerEvent::Volume {
            track: TrackId(0),
            from: db(&p),
            to: -5.0,
        };
        let MixerEdit::Volume(e) = MixerEdit::from_event(&p, &event).expect("edit") else {
            panic!("kein Volume Edit");
        };
        e.apply_project(&mut p);
        history.push(e);
        assert_eq!(history.undo_len(), 1);
        assert!(close(db(&p), -5.0));
        history.undo_in(&mut p);
        assert_eq!(db(&p), 0.0);
        history.redo_in(&mut p);
        assert!(close(db(&p), -5.0));
    }

    #[test]
    fn wheel_steps_half_a_db_and_reaches_silence() {
        assert!(close(wheel_db(0.0, true), 0.5));
        assert!(close(wheel_db(0.0, false), -0.5));
        assert!(close(wheel_db(5.8, true), MAX_DB));
        assert!(close(wheel_db(MAX_DB, true), MAX_DB));
        assert!(close(wheel_db(f32::NEG_INFINITY, true), WHEEL_FLOOR_DB));
        assert!(close(wheel_db(-70.0, true), WHEEL_FLOOR_DB));
        assert_eq!(wheel_db(WHEEL_FLOOR_DB, false), f32::NEG_INFINITY);
        assert_eq!(wheel_db(-59.8, false), f32::NEG_INFINITY);
        assert_eq!(wheel_db(f32::NEG_INFINITY, false), f32::NEG_INFINITY);
        assert!(close(wheel_db(f32::NAN, true), 0.5));
    }

    #[test]
    fn slider_fits_the_default_column_and_hides_when_narrow() {
        let w = slider_width(TRACK_NAME_W).expect("Platz in der Standardbreite");
        assert!(w >= MIN_SLIDER_W);
        let wider = slider_width(TRACK_NAME_W + 100.0).expect("breiter");
        assert!(close(wider - w, 100.0));
        assert_eq!(slider_width(MIN_TRACK_W), None);
        assert_eq!(slider_width(0.0), None);
        assert_eq!(slider_width(f32::NAN), None);
        assert_eq!(slider_width(f32::INFINITY), None);
    }
}
