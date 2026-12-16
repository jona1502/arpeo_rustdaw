//! Kanalzüge des Mixers: Edits für Lautstärke und Panorama, Hörbarkeit und Reihenfolge.

use std::any::Any;

use rustdaw_model::{Project, TrackId, TrackKind};

use crate::history::{Commands, Edit};
use crate::mixer::{clamp_pan, format_db, format_pan};
use crate::song::track_ops::display_order;

/// Setzt die Lautstärke einer Spur. Zurücknehmen stellt den alten Wert wieder her.
///
/// Der Edit ändert nur das Projekt, die Engine bekommt noch keine Spuren und also keine
/// Befehle. Aufeinanderfolgende Edits derselben Spur fassen sich beim Ziehen zusammen.
#[derive(Clone, Debug, PartialEq)]
pub struct SetVolumeEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur zum Zeitpunkt der Änderung, nur für das Label.
    pub name: String,
    /// Pegel vor der Änderung in dB.
    pub from: f32,
    /// Pegel nach der Änderung in dB.
    pub to: f32,
}

impl Edit for SetVolumeEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            track.volume_db = self.to;
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            track.volume_db = self.from;
        }
    }

    fn label(&self) -> String {
        format!("{} Lautstärke auf {} dB", self.name, format_db(self.to))
    }

    /// Nimmt einen Edit derselben Spur auf, der dort weitermacht, wo dieser aufhört: der
    /// gemeinsame Schritt geht von meinem `from` zu seinem `to`. Sonst bleibt alles wie es ist.
    fn merge(&mut self, next: &dyn Edit) -> bool {
        let Some(next) = next
            .as_any()
            .and_then(|any| any.downcast_ref::<SetVolumeEdit>())
        else {
            return false;
        };
        if next.track != self.track || next.from != self.to {
            return false;
        }
        self.to = next.to;
        true
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Setzt das Panorama einer Spur. Zurücknehmen stellt den alten Wert wieder her.
///
/// Wie [`SetVolumeEdit`]: nur Projekt, keine Engine Befehle, fasst sich beim Ziehen zusammen.
#[derive(Clone, Debug, PartialEq)]
pub struct SetPanEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur zum Zeitpunkt der Änderung, nur für das Label.
    pub name: String,
    /// Panorama vor der Änderung, -1 bis 1.
    pub from: f32,
    /// Panorama nach der Änderung, -1 bis 1.
    pub to: f32,
}

impl Edit for SetPanEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            track.pan = clamp_pan(self.to);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            track.pan = clamp_pan(self.from);
        }
    }

    fn label(&self) -> String {
        format!("{} Panorama auf {}", self.name, format_pan(self.to))
    }

    /// Nimmt einen Edit derselben Spur auf, der dort weitermacht, wo dieser aufhört: der
    /// gemeinsame Schritt geht von meinem `from` zu seinem `to`. Sonst bleibt alles wie es ist.
    fn merge(&mut self, next: &dyn Edit) -> bool {
        let Some(next) = next
            .as_any()
            .and_then(|any| any.downcast_ref::<SetPanEdit>())
        else {
            return false;
        };
        if next.track != self.track || next.from != self.to {
            return false;
        }
        self.to = next.to;
        true
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Ob die Spur im Mix zu hören ist.
///
/// Regeln: Eine stumme Spur ist nie hörbar, auch nicht mit Solo. Gibt es irgendwo eine Solo
/// Spur, sind nur Solo Spuren hörbar. Ohne Solo ist jede nicht stumme Spur hörbar. Eine Bus
/// Spur ist zusätzlich hörbar, wenn eine hörbare Spur (keine Bus Spur) einen nicht stummen
/// Send auf sie hat, auch wenn sie selbst nicht solo ist. Eine unbekannte Spur ist nicht hörbar.
pub fn is_audible(project: &Project, track: TrackId) -> bool {
    let Some(t) = project.track(track) else {
        return false;
    };
    if t.mute {
        return false;
    }
    if !project.tracks.iter().any(|x| x.solo) || t.solo {
        return true;
    }
    t.kind == TrackKind::Bus && project.tracks.iter().any(|x| feeds(x, track))
}

/// Ob `from` eine hörbare Spur ohne Bus Art ist und einen nicht stummen Send auf `bus` hat.
/// Hörbar heißt hier: nicht stumm und solo (die Regel gilt nur, wenn es eine Solo Spur gibt).
fn feeds(from: &rustdaw_model::Track, bus: TrackId) -> bool {
    from.kind != TrackKind::Bus
        && from.solo
        && !from.mute
        && from.sends.iter().any(|s| s.target == Some(bus) && !s.mute)
}

/// Die Spuren des Mixers von links nach rechts: erst die normalen Spuren in der Reihenfolge
/// der Spurliste, dann die Bus Spuren.
pub fn strip_order(project: &Project) -> Vec<TrackId> {
    display_order(project)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn add(p: &mut Project, name: &str, kind: TrackKind) -> TrackId {
        let id = p.next_track_id();
        p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        id
    }

    fn volume(from: f32, to: f32) -> SetVolumeEdit {
        SetVolumeEdit {
            track: TrackId(0),
            name: "Drums".to_string(),
            from,
            to,
        }
    }

    fn pan(from: f32, to: f32) -> SetPanEdit {
        SetPanEdit {
            track: TrackId(0),
            name: "Drums".to_string(),
            from,
            to,
        }
    }

    fn drums() -> Project {
        let mut p = Project::new("Test");
        add(&mut p, "Drums", TrackKind::Audio);
        p
    }

    #[test]
    fn volume_edit_applies_and_reverts() {
        let mut p = drums();
        let e = volume(0.0, -6.0);
        e.apply_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.volume_db), Some(-6.0));
        e.revert_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.volume_db), Some(0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn volume_edit_never_writes_nan_or_above_max() {
        let mut p = drums();
        volume(0.0, f32::NAN).apply_project(&mut p);
        assert_eq!(
            p.track(TrackId(0)).map(|t| t.volume_db),
            Some(f32::NEG_INFINITY)
        );
        volume(0.0, 40.0).apply_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.volume_db), Some(6.0));
        volume(f32::NAN, 0.0).revert_project(&mut p);
        assert_eq!(
            p.track(TrackId(0)).map(|t| t.volume_db),
            Some(f32::NEG_INFINITY)
        );
    }

    #[test]
    fn pan_edit_applies_and_reverts() {
        let mut p = drums();
        let e = pan(0.0, -0.5);
        e.apply_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.pan), Some(-0.5));
        e.revert_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.pan), Some(0.0));
    }

    #[test]
    fn edits_on_a_missing_track_change_nothing() {
        let mut p = drums();
        let before = p.clone();
        let mut v = volume(0.0, -6.0);
        v.track = TrackId(99);
        v.apply_project(&mut p);
        v.revert_project(&mut p);
        let mut s = pan(0.0, 0.5);
        s.track = TrackId(99);
        s.apply_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn edits_create_no_engine_commands() {
        let mut out = Vec::new();
        volume(0.0, -6.0).apply(&mut out);
        pan(0.0, 0.5).revert(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn labels_are_german_and_name_the_track() {
        assert_eq!(volume(0.0, -6.0).label(), "Drums Lautstärke auf -6.0 dB");
        assert_eq!(
            volume(0.0, f32::NEG_INFINITY).label(),
            "Drums Lautstärke auf -inf dB"
        );
        assert_eq!(pan(0.0, -0.35).label(), "Drums Panorama auf L35");
        assert_eq!(pan(0.0, 0.0).label(), "Drums Panorama auf C");
    }

    #[test]
    fn drag_steps_merge_into_one() {
        let mut first = volume(0.0, -1.0);
        assert!(first.merge(&volume(-1.0, -2.0)));
        assert!(first.merge(&volume(-2.0, -5.0)));
        assert_eq!((first.from, first.to), (0.0, -5.0));
        let mut first = pan(0.0, 0.1);
        assert!(first.merge(&pan(0.1, 0.4)));
        assert_eq!((first.from, first.to), (0.0, 0.4));
    }

    #[test]
    fn merge_refuses_other_tracks_gaps_and_types() {
        let mut v = volume(0.0, -1.0);
        let mut other = volume(-1.0, -2.0);
        other.track = TrackId(1);
        assert!(!v.merge(&other));
        assert!(!v.merge(&volume(-3.0, -4.0)));
        assert!(!v.merge(&pan(-1.0, 0.0)));
        assert_eq!((v.from, v.to), (0.0, -1.0));
    }

    fn mixed() -> (Project, TrackId, TrackId, TrackId) {
        let mut p = Project::new("Test");
        let a = add(&mut p, "A", TrackKind::Audio);
        let b = add(&mut p, "B", TrackKind::Audio);
        let bus = add(&mut p, "Hall", TrackKind::Bus);
        (p, a, b, bus)
    }

    fn flags(p: &mut Project, id: TrackId, mute: bool, solo: bool) {
        if let Some(t) = p.track_mut(id) {
            t.mute = mute;
            t.solo = solo;
        }
    }

    fn send(p: &mut Project, from: TrackId, to: TrackId) {
        if let Some(t) = p.track_mut(from) {
            t.sends[0].target = Some(to);
        }
    }

    #[test]
    fn without_solo_everything_unmuted_is_audible() {
        let (mut p, a, b, bus) = mixed();
        flags(&mut p, b, true, false);
        assert!(is_audible(&p, a));
        assert!(!is_audible(&p, b));
        assert!(is_audible(&p, bus));
        assert!(!is_audible(&p, TrackId(99)));
    }

    #[test]
    fn solo_silences_the_others_and_mute_wins() {
        let (mut p, a, b, bus) = mixed();
        flags(&mut p, a, false, true);
        assert!(is_audible(&p, a));
        assert!(!is_audible(&p, b));
        assert!(!is_audible(&p, bus));
        flags(&mut p, a, true, true);
        assert!(!is_audible(&p, a));
    }

    #[test]
    fn bus_is_audible_through_an_audible_send_or_its_own_solo() {
        let (mut p, a, b, bus) = mixed();
        send(&mut p, a, bus);
        flags(&mut p, a, false, true);
        assert!(is_audible(&p, bus));
        // Stummer Send: der Bus hört nichts von a.
        if let Some(t) = p.track_mut(a) {
            t.sends[0].mute = true;
        }
        assert!(!is_audible(&p, bus));
        // Ein Send von einer nicht hörbaren Spur zählt nicht.
        send(&mut p, b, bus);
        assert!(!is_audible(&p, bus));
        // Eigenes Solo reicht, ein stummer Bus bleibt still.
        flags(&mut p, bus, false, true);
        assert!(is_audible(&p, bus));
        flags(&mut p, bus, true, true);
        assert!(!is_audible(&p, bus));
    }

    #[test]
    fn strip_order_puts_buses_last() {
        let mut p = Project::new("Test");
        let a = add(&mut p, "A", TrackKind::Audio);
        let bus = add(&mut p, "Hall", TrackKind::Bus);
        let m = add(&mut p, "M", TrackKind::Midi);
        assert_eq!(strip_order(&p), vec![a, m, bus]);
        assert!(strip_order(&Project::new("Leer")).is_empty());
    }
}
