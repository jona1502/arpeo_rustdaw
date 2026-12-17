//! Ausgang eines Kanalzugs ohne gpui: Beschriftung, Einträge des Menüs und der Edit.
//!
//! Der Ausgang steht im Modell (`Track::output`, `None` ist der Master). Das Menü bietet
//! "Main" und jede Bus Spur in der Reihenfolge des Mixers. Ziele, die
//! `Project::check_output` ablehnt (die Spur selbst, ein Kreis), stehen gesperrt mit Grund
//! darin, damit sichtbar bleibt, warum ein Bus fehlt.

use rustdaw_model::{Project, RouteError, TrackId};

use crate::history::{Commands, Edit};
use crate::mixer::full::filter::buses;

/// Beschriftung des Masters als Ausgang, wie im Entwurf.
pub const MAIN: &str = "Main";

/// Ein Eintrag im Menü des Ausgangs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputOption {
    /// Ziel, `None` für den Master.
    pub target: Option<TrackId>,
    /// Beschriftung: [`MAIN`] oder der Name des Busses.
    pub label: String,
    /// Warum das Ziel gesperrt ist, `None` wenn es wählbar ist.
    pub blocked: Option<RouteError>,
    /// Ob es der aktuelle Ausgang ist.
    pub current: bool,
}

/// Setzt den Ausgang einer Spur von `from` auf `to`. Zurücknehmen setzt `from` zurück.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetOutputEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur, nur für das Label.
    pub name: String,
    /// Name des neuen Ziels, nur für das Label ([`MAIN`] für den Master).
    pub target_name: String,
    /// Ausgang vorher.
    pub from: Option<TrackId>,
    /// Ausgang nachher.
    pub to: Option<TrackId>,
}

impl Edit for SetOutputEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if let Some(t) = project.track_mut(self.track) {
            t.output = self.to;
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(t) = project.track_mut(self.track) {
            t.output = self.from;
        }
    }

    fn label(&self) -> String {
        format!("Ausgang von {} auf {}", self.name, self.target_name)
    }
}

/// Name eines Ziels: [`MAIN`], der Name der Spur oder "?".
fn target_name(project: &Project, target: Option<TrackId>) -> String {
    match target {
        None => MAIN.to_string(),
        Some(id) => project
            .track(id)
            .map_or_else(|| "?".to_string(), |t| t.name.clone()),
    }
}

/// Beschriftung des Ausgangs der Spur: [`MAIN`], der Name des Busses oder "?" für ein Ziel,
/// das es nicht mehr gibt.
pub fn output_label(project: &Project, track: TrackId) -> String {
    target_name(project, project.track(track).and_then(|t| t.output))
}

/// Die Einträge des Menüs für die Spur: [`MAIN`], dann jede Bus Spur in der Reihenfolge des
/// Mixers. Leer, wenn es die Spur nicht gibt.
pub fn output_options(project: &Project, track: TrackId) -> Vec<OutputOption> {
    let Some(current) = project.track(track).map(|t| t.output) else {
        return Vec::new();
    };
    std::iter::once(None)
        .chain(buses(project).into_iter().map(Some))
        .map(|target| OutputOption {
            target,
            label: target_name(project, target),
            blocked: project.check_output(track, target).err(),
            current: target == current,
        })
        .collect()
}

/// Der Edit, der den Ausgang der Spur auf `to` setzt. `None`, wenn sich nichts ändert oder
/// `Project::check_output` das Ziel ablehnt.
pub fn output_edit(
    project: &Project,
    track: TrackId,
    to: Option<TrackId>,
) -> Option<SetOutputEdit> {
    let t = project.track(track)?;
    if t.output == to || project.check_output(track, to).is_err() {
        return None;
    }
    Some(SetOutputEdit {
        track,
        name: t.name.clone(),
        target_name: target_name(project, to),
        from: t.output,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use rustdaw_model::{Rgb, Track, TrackKind};

    /// Drums (Audio), Room (Bus), Delay (Bus), in dieser Reihenfolge angelegt.
    fn project() -> (Project, [TrackId; 3]) {
        let mut p = Project::new("t");
        let mut add = |name: &str, kind| {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
            id
        };
        let drums = add("Drums", TrackKind::Audio);
        let room = add("Room", TrackKind::Bus);
        let delay = add("Delay", TrackKind::Bus);
        (p, [drums, room, delay])
    }

    #[test]
    fn the_label_names_main_the_bus_or_a_missing_target() {
        let (mut p, [drums, room, _]) = project();
        assert_eq!(output_label(&p, drums), MAIN);
        p.tracks[0].output = Some(room);
        assert_eq!(output_label(&p, drums), "Room");
        p.tracks[0].output = Some(TrackId(99));
        assert_eq!(output_label(&p, drums), "?");
    }

    #[test]
    fn options_offer_main_and_every_bus_with_blocked_targets_and_reasons() {
        let (mut p, [drums, room, delay]) = project();
        let got = output_options(&p, drums);
        let targets: Vec<_> = got.iter().map(|o| o.target).collect();
        assert_eq!(targets, [None, Some(room), Some(delay)]);
        assert_eq!(got[0].label, MAIN);
        assert!(got[0].current);
        assert!(got.iter().all(|o| o.blocked.is_none()));

        // Room geht in Delay: Delay darf nicht mehr in Room, und kein Bus in sich selbst.
        p.tracks[1].output = Some(delay);
        let got = output_options(&p, delay);
        assert_eq!(got[1].target, Some(room));
        assert_eq!(got[1].blocked, Some(RouteError::Cycle));
        assert_eq!(got[2].blocked, Some(RouteError::SelfRoute));
        let room_opts = output_options(&p, room);
        assert!(room_opts[2].current, "Room geht in Delay");
        assert!(output_options(&p, TrackId(99)).is_empty());
    }

    #[test]
    fn the_edit_routes_undoes_and_rejects_bad_targets() {
        let (mut p, [drums, room, delay]) = project();
        let before = p.clone();
        let edit = output_edit(&p, drums, Some(room)).expect("edit");
        assert_eq!(edit.label(), "Ausgang von Drums auf Room");
        let mut history = History::new();
        edit.apply_project(&mut p);
        history.push(edit);
        assert_eq!(p.track(drums).and_then(|t| t.output), Some(room));
        history.undo_in(&mut p);
        assert_eq!(p, before);
        history.redo_in(&mut p);
        assert_eq!(p.track(drums).and_then(|t| t.output), Some(room));

        assert_eq!(output_edit(&p, drums, Some(room)), None, "unverändert");
        assert_eq!(output_edit(&p, drums, Some(drums)), None, "sich selbst");
        p.tracks[1].output = Some(delay);
        assert_eq!(output_edit(&p, delay, Some(room)), None, "Kreis");
        let back = output_edit(&p, drums, None).expect("Main");
        assert_eq!(back.label(), "Ausgang von Drums auf Main");
    }
}
