//! Inserts der Song Spuren für die Engine (ADR 0019, Nachtrag "Inserts der Plan Spuren").
//!
//! Die Engine hat [`PLAN_MIX_TRACKS`] Insert Ketten für die Plan Spuren, eine Plan Spur nennt ihre
//! Kette in `PlanTrack::inserts`. [`InsertMirror`] lebt in der Brücke (UI Thread, neben dem
//! einzigen `CommandSender`) und hält drei Dinge zusammen:
//!
//! * **Kette je Spur.** Jede `TrackId` bekommt beim ersten Plan eine freie Kette und behält sie,
//!   solange sie in den Plänen vorkommt ([`InsertMirror::assign`] trägt sie vor `set_plan` in den
//!   Plan ein). Ein neuer Plan, der Spuren umsortiert, löscht oder einfügt, lässt die Ketten der
//!   übrigen Spuren samt Zustand in Ruhe. Eine gelöschte Spur gibt ihre Kette frei, sie wird
//!   geleert.
//! * **Soll.** Art und Bypass je Platz kommen aus dem Modell (`Track::inserts`, über den Thread
//!   des Songs, [`InsertMirror::set_model`]), die Reglerwerte aus der Oberfläche
//!   ([`InsertMirror::set_param`]), denn das Modell kennt keine Parameter. Ein Wert gehört zu
//!   einer Art, wechselt die Art im Platz, gilt er nicht mehr.
//! * **Ist.** Was die Engine nach den gesendeten Befehlen in jeder Kette hat.
//!
//! [`InsertMirror::reconcile`] schickt den Unterschied als `SetInsertKind`, `SetInsertBypass` und
//! `SetInsertParam` mit `InsertTarget::Plan`. Nach einem Wechsel der Art schickt es alle Werte
//! der neuen Art neu, denn die neue Instanz beginnt mit ihren Startwerten. Ein voller Befehlsring
//! verliert nichts: der Ist Stand ändert sich nur bei Erfolg, der nächste Abgleich holt den Rest
//! nach. Eine neue Engine ([`InsertMirror::engine_reset`]) beginnt mit leeren Ketten, der
//! nächste Abgleich baut alles aus dem Soll wieder auf.

use rustdaw_engine::{CommandSender, INSERT_SLOTS, InsertKind, Plan};
use rustdaw_model::TrackId;

/// Soll eines Platzes: Art und Bypass, `None` für einen leeren Platz.
pub type SlotState = Option<(InsertKind, bool)>;

/// Die Insert Plätze einer Spur, wie das Modell sie trägt.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackInserts {
    /// Die Spur.
    pub track: TrackId,
    /// Art und Bypass je Platz (A bis J).
    pub slots: [SlotState; INSERT_SLOTS],
}

/// Abgleich der Inserts zwischen Modell, Oberfläche und Engine, siehe Moduldoku.
#[derive(Debug, Default)]
pub struct InsertMirror;

impl InsertMirror {
    /// Leerer Abgleich: keine Spur, alle Ketten leer.
    pub fn new() -> Self {
        Self
    }

    /// Übernimmt Art und Bypass aller Spuren aus dem Modell.
    pub fn set_model(&mut self, tracks: Vec<TrackInserts>) {
        let _ = tracks;
    }

    /// Merkt einen Reglerwert der Oberfläche für Spur, Platz und Art.
    pub fn set_param(
        &mut self,
        track: TrackId,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        let _ = (track, slot, kind, param, value);
    }

    /// Trägt die Kette jeder Spur in den Plan ein.
    pub fn assign(&mut self, plan: &mut Plan, tracks: &[TrackId]) {
        let _ = (plan, tracks);
    }

    /// Der Plan mit den Spuren `tracks` ist bei der Engine angekommen.
    pub fn delivered(&mut self, tracks: &[TrackId]) {
        let _ = tracks;
    }

    /// Die Kette der Spur, `None` ohne Kette.
    pub fn chain_of(&self, track: TrackId) -> Option<usize> {
        let _ = track;
        None
    }

    /// Eine neue Engine hängt ein, ihre Ketten sind leer.
    pub fn engine_reset(&mut self) {}

    /// Schickt den Unterschied zwischen Soll und Ist an die Engine.
    pub fn reconcile(&mut self, tx: &mut CommandSender) {
        let _ = tx;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{COMMAND_CAPACITY, CommandReceiver, PlanTrack, command_queue};
    use rustdaw_engine::{Command, InsertTarget, PLAN_MIX_TRACKS};
    use std::collections::HashSet;

    fn slots(set: &[(usize, InsertKind, bool)]) -> [SlotState; INSERT_SLOTS] {
        let mut s = [None; INSERT_SLOTS];
        for &(slot, kind, bypass) in set {
            s[slot] = Some((kind, bypass));
        }
        s
    }

    fn model(track: u32, set: &[(usize, InsertKind, bool)]) -> TrackInserts {
        TrackInserts {
            track: TrackId(track),
            slots: slots(set),
        }
    }

    fn plan(tracks: usize) -> Plan {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); tracks];
        p
    }

    fn ids(ids: &[u32]) -> Vec<TrackId> {
        ids.iter().map(|&i| TrackId(i)).collect()
    }

    /// Vergibt die Ketten für `tracks`, meldet den Plan als übergeben und gibt ihn zurück.
    fn deliver(m: &mut InsertMirror, tracks: &[u32]) -> Plan {
        let tracks = ids(tracks);
        let mut p = plan(tracks.len());
        m.assign(&mut p, &tracks);
        m.delivered(&tracks);
        p
    }

    fn received(rx: &mut CommandReceiver) -> Vec<Command> {
        std::iter::from_fn(|| rx.try_recv()).collect()
    }

    /// Die Befehle als vergleichbarer Text, die Instanzen im zweiten Ring zählen nicht.
    fn text(cmds: &[Command]) -> Vec<String> {
        cmds.iter().map(|c| format!("{c:?}")).collect()
    }

    fn kind(chain: usize, slot: usize, kind: Option<InsertKind>) -> String {
        format!(
            "{:?}",
            Command::SetInsertKind {
                target: InsertTarget::Plan(chain),
                slot,
                kind,
            }
        )
    }

    fn bypass(chain: usize, slot: usize, bypass: bool) -> String {
        format!(
            "{:?}",
            Command::SetInsertBypass {
                target: InsertTarget::Plan(chain),
                slot,
                bypass,
            }
        )
    }

    fn param(chain: usize, slot: usize, param: u8, value: f32) -> String {
        format!(
            "{:?}",
            Command::SetInsertParam {
                target: InsertTarget::Plan(chain),
                slot,
                param,
                value,
            }
        )
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn model_inserts_become_commands_for_the_chain_of_their_track() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(
            5,
            &[(0, InsertKind::Eq, false), (7, InsertKind::Delay, true)],
        )]);
        let p = deliver(&mut m, &[9, 5]);
        let c = m.chain_of(TrackId(5)).expect("Kette");
        assert_eq!(p.tracks[1].inserts, Some(c));
        assert_eq!(p.tracks[0].inserts, m.chain_of(TrackId(9)));
        assert_ne!(p.tracks[0].inserts, Some(c));
        m.reconcile(&mut tx);
        assert_eq!(
            text(&received(&mut rx)),
            [
                kind(c, 0, Some(InsertKind::Eq)),
                kind(c, 7, Some(InsertKind::Delay)),
                bypass(c, 7, true),
            ]
        );
        m.reconcile(&mut tx);
        assert!(received(&mut rx).is_empty(), "nichts doppelt");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn knob_values_follow_their_kind_and_wait_for_it() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        let _ = deliver(&mut m, &[2]);
        let c = m.chain_of(TrackId(2)).expect("Kette");
        // Der Regler kommt vor dem Modell: erst mit der Art geht er hinaus.
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 3, 0.7);
        m.reconcile(&mut tx);
        assert!(received(&mut rx).is_empty());
        m.set_model(vec![model(2, &[(3, InsertKind::Reverb, false)])]);
        m.reconcile(&mut tx);
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 3, Some(InsertKind::Reverb)), param(c, 3, 3, 0.7)]
        );
        // Ein neuer Wert geht live hinaus, ohne neue Instanz.
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 3, 0.2);
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 99, 0.2);
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 0, f32::NAN);
        m.reconcile(&mut tx);
        assert_eq!(text(&received(&mut rx)), [param(c, 3, 3, 0.2)]);
        // Eine andere Art im Platz: die alten Werte gelten nicht mehr.
        m.set_model(vec![model(2, &[(3, InsertKind::Delay, false)])]);
        m.reconcile(&mut tx);
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 3, Some(InsertKind::Delay))]
        );
        m.set_param(TrackId(2), 3, InsertKind::Delay, 0, 250.0);
        m.reconcile(&mut tx);
        assert_eq!(text(&received(&mut rx)), [param(c, 3, 0, 250.0)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_plan_swap_keeps_the_chains_of_unchanged_tracks() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![
            model(1, &[(0, InsertKind::Eq, false)]),
            model(2, &[(1, InsertKind::Gate, false)]),
        ]);
        let _ = deliver(&mut m, &[1, 2]);
        m.set_param(TrackId(1), 0, InsertKind::Eq, 2, 6.0);
        m.reconcile(&mut tx);
        let (a, b) = (m.chain_of(TrackId(1)), m.chain_of(TrackId(2)));
        assert_eq!(received(&mut rx).len(), 3);
        // Umsortiert und eine neue Spur dazwischen: keine Befehle, dieselben Ketten.
        let p = deliver(&mut m, &[2, 7, 1]);
        m.reconcile(&mut tx);
        assert!(received(&mut rx).is_empty(), "der Zustand bleibt");
        assert_eq!(p.tracks[0].inserts, b);
        assert_eq!(p.tracks[2].inserts, a);
        let c = p.tracks[1].inserts.expect("die neue Spur hat eine Kette");
        assert!(Some(c) != a && Some(c) != b);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_deleted_track_clears_its_chain_and_a_new_track_starts_empty() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(1, &[(4, InsertKind::Chorus, true)])]);
        let _ = deliver(&mut m, &[1]);
        m.reconcile(&mut tx);
        let a = m.chain_of(TrackId(1)).expect("Kette");
        received(&mut rx);
        m.set_model(Vec::new());
        let _ = deliver(&mut m, &[]);
        m.reconcile(&mut tx);
        assert_eq!(text(&received(&mut rx)), [kind(a, 4, None)]);
        assert_eq!(m.chain_of(TrackId(1)), None);
        // Eine neue Spur bekommt die Kette wieder, ohne alten Inhalt. Der Bypass der Engine
        // steht noch, er wird mit der neuen Art passend gesetzt.
        m.set_model(vec![model(8, &[(4, InsertKind::Eq, false)])]);
        let _ = deliver(&mut m, &[8]);
        m.reconcile(&mut tx);
        let d = m.chain_of(TrackId(8)).expect("Kette");
        let cmds = text(&received(&mut rx));
        if d == a {
            assert_eq!(
                cmds,
                [kind(d, 4, Some(InsertKind::Eq)), bypass(d, 4, false)]
            );
        } else {
            assert_eq!(cmds, [kind(d, 4, Some(InsertKind::Eq))]);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_engine_gets_every_insert_again() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(3, &[(9, InsertKind::Compressor, true)])]);
        let _ = deliver(&mut m, &[3]);
        m.set_param(TrackId(3), 9, InsertKind::Compressor, 0, -30.0);
        m.reconcile(&mut tx);
        let first = text(&received(&mut rx));
        assert_eq!(first.len(), 3);
        // Neue Engine, neue Warteschlange: alles noch einmal, in derselben Reihenfolge.
        let (mut tx, mut rx) = command_queue(44_100.0);
        m.engine_reset();
        m.reconcile(&mut tx);
        assert_eq!(text(&received(&mut rx)), first);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_full_queue_loses_nothing() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(1, &[(0, InsertKind::Eq, true)])]);
        let _ = deliver(&mut m, &[1]);
        for _ in 0..COMMAND_CAPACITY {
            tx.send(Command::Play).unwrap();
        }
        m.reconcile(&mut tx);
        assert_eq!(received(&mut rx).len(), COMMAND_CAPACITY);
        m.reconcile(&mut tx);
        let c = m.chain_of(TrackId(1)).expect("Kette");
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 0, Some(InsertKind::Eq)), bypass(c, 0, true)]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tracks_beyond_the_mixer_get_no_chain() {
        let mut m = InsertMirror::new();
        let all: Vec<u32> = (0..PLAN_MIX_TRACKS as u32 + 3).collect();
        let p = deliver(&mut m, &all);
        let chains: HashSet<usize> = p.tracks.iter().filter_map(|t| t.inserts).collect();
        assert_eq!(chains.len(), PLAN_MIX_TRACKS, "jede Kette einmal");
        assert!(
            p.tracks[PLAN_MIX_TRACKS..]
                .iter()
                .all(|t| t.inserts.is_none())
        );
    }
}
