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
//! nach. Bekommt eine Kette eine andere Spur, leert der Abgleich erst alle ihre Plätze, auch wenn
//! dieselbe Art im selben Platz folgt: die neue Spur beginnt mit frischen Instanzen und erbt weder
//! Puffer noch Werte der alten. Erst wenn das Leeren angekommen ist, gilt die Kette als die der
//! neuen Spur. Eine neue Engine ([`InsertMirror::engine_reset`]) beginnt mit leeren Ketten, der
//! nächste Abgleich baut alles aus dem Soll wieder auf.

use std::collections::{HashMap, HashSet};

use rustdaw_engine::{
    Command, CommandSender, INSERT_SLOTS, InsertKind, InsertTarget, PLAN_MIX_TRACKS, Plan,
};
use rustdaw_model::TrackId;

use rustdaw_dsp::rack::RackKind;

use crate::freeze::InsertSetting;
use crate::insert_params::param_start;
use crate::plugin_rack::PluginRack;
use crate::tune_learn::Place;

const TUNE: InsertKind = InsertKind::Rack(RackKind::Tuner);

/// Soll eines Platzes: Art und Bypass, `None` für einen leeren Platz. Bei einem Plugin trägt
/// `InsertKind::External` hier die Kennung aus dem Modell (`PluginRef::instance`), erst der
/// Abgleich macht daraus die der laufenden Instanz ([`crate::plugin_rack`]).
pub type SlotState = Option<(InsertKind, bool)>;

/// Die Insert Plätze einer Spur, wie das Modell sie trägt.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackInserts {
    /// Die Spur.
    pub track: TrackId,
    /// Art und Bypass je Platz (A bis J).
    pub slots: [SlotState; INSERT_SLOTS],
}

/// Reglerwerte eines Platzes mit der Art, zu der sie gehören, `None` für einen nie gesetzten
/// Parameter.
type Knobs = (InsertKind, Vec<Option<f32>>);

/// Was die Engine in einem Platz hat, nach den gesendeten Befehlen.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sent {
    kind: Option<InsertKind>,
    /// Der Bypass bleibt in der Engine über einen Wechsel der Art und das Leeren hinweg stehen.
    bypass: bool,
    /// Gesendete Werte je Parameter der Art, `None` für den Startwert der Instanz.
    params: Vec<Option<f32>>,
    /// Gesendetes Wissen über die Stimme, siehe [`crate::tune_learn`].
    miss: Option<f32>,
}

/// Sagt, welche Reglerwerte warten müssen. Eine frische Instanz bekommt ihre Werte trotzdem, sonst
/// liefe sie mit den Startwerten.
pub type Hold = fn(InsertKind, u8) -> bool;

/// Abgleich der Inserts zwischen Modell, Oberfläche und Engine, siehe Moduldoku.
#[derive(Debug)]
pub struct InsertMirror {
    /// Soll aus dem Modell je Spur. Eine Spur ohne Eintrag hat nur leere Plätze.
    model: HashMap<TrackId, [SlotState; INSERT_SLOTS]>,
    /// Reglerwerte der Oberfläche je Spur und Platz, mit der Art, zu der sie gehören.
    params: HashMap<(TrackId, usize), Knobs>,
    /// Wissen über die Stimme je Tune, siehe [`crate::tune_learn`].
    misses: HashMap<Place, f32>,
    /// Ob sich etwas geändert hat, woran es hängen kann.
    learn: bool,
    /// Kette je Spur, vergeben in [`InsertMirror::assign`].
    chains: HashMap<TrackId, usize>,
    /// Spur je Kette im zuletzt an die Engine übergebenen Plan.
    owners: Vec<Option<TrackId>>,
    /// Ist Stand je Kette und Platz.
    engine: Vec<[Sent; INSERT_SLOTS]>,
    /// Für welche Spur der Ist Stand jeder Kette gebaut ist, `None` für eine leere Kette.
    engine_owner: Vec<Option<TrackId>>,
    /// Ob es etwas abzugleichen geben kann.
    dirty: bool,
    /// Stand des Racks beim letzten Abgleich.
    rack_revision: u64,
    /// Werte, die gerade nicht an die Engine dürfen.
    hold: Option<Hold>,
}

impl Default for InsertMirror {
    fn default() -> Self {
        Self::new()
    }
}

impl InsertMirror {
    /// Leerer Abgleich: keine Spur, alle Ketten leer.
    pub fn new() -> Self {
        Self {
            model: HashMap::new(),
            params: HashMap::new(),
            misses: HashMap::new(),
            learn: false,
            chains: HashMap::new(),
            owners: vec![None; PLAN_MIX_TRACKS],
            engine: (0..PLAN_MIX_TRACKS)
                .map(|_| std::array::from_fn(|_| Sent::default()))
                .collect(),
            engine_owner: vec![None; PLAN_MIX_TRACKS],
            dirty: false,
            rack_revision: 0,
            hold: None,
        }
    }

    /// Ob der Wert dieses Reglers gerade zurückgehalten wird.
    pub fn is_waiting(&self, track: TrackId, slot: usize, param: u8) -> bool {
        let i = usize::from(param);
        let chain = self.chains.get(&track).and_then(|&c| self.engine.get(c));
        let sent = chain.and_then(|slots| slots.get(slot));
        let (Some(sent), Some((kind, values))) = (sent, self.params.get(&(track, slot))) else {
            return false;
        };
        let value = |v: &[Option<f32>]| v.get(i).copied().flatten();
        sent.kind == Some(*kind)
            && waits(self.hold, *kind, param, value(values), value(&sent.params))
    }

    /// Hält die Werte zurück, die `hold` nennt, `None` gibt sie mit dem nächsten Abgleich frei.
    pub fn set_hold(&mut self, hold: Option<Hold>) {
        self.dirty |= hold.is_none() && self.hold.is_some();
        self.hold = hold;
    }

    /// Übernimmt Art und Bypass aller Spuren aus dem Modell. Spuren, die fehlen, haben nur leere
    /// Plätze. Reglerwerte eines Platzes, dessen Art sich geändert hat oder der leer ist, gelten
    /// nicht mehr.
    pub fn set_model(&mut self, tracks: Vec<TrackInserts>) {
        self.model = tracks.into_iter().map(|t| (t.track, t.slots)).collect();
        let model = &self.model;
        self.params.retain(|(track, slot), (kind, _)| {
            model
                .get(track)
                .and_then(|slots| slots.get(*slot).copied().flatten())
                .is_some_and(|(k, _)| k == *kind)
        });
        self.dirty = true;
        self.learn = true;
    }

    /// Alle Tune mit den Inserts ihrer Spur, wenn sich seit dem letzten Aufruf etwas geändert
    /// hat oder `anyway`.
    pub fn tunes(&mut self, anyway: bool) -> Option<Vec<(Place, Vec<InsertSetting>)>> {
        if !std::mem::take(&mut self.learn) && !anyway {
            return None;
        }
        let mut out = Vec::new();
        for (&track, slots) in &self.model {
            let tunes = (slots.iter().enumerate())
                .filter(|(_, s)| s.is_some_and(|(kind, _)| kind == TUNE))
                .map(|(slot, _)| (track, slot));
            for place in tunes {
                out.push((place, self.settings(track, slots)));
            }
        }
        Some(out)
    }

    /// Die eingebauten Effekte der Spur mit allen Reglerwerten.
    fn settings(&self, track: TrackId, slots: &[SlotState; INSERT_SLOTS]) -> Vec<InsertSetting> {
        let known = |slot, kind, param: u8| {
            let (of, values) = self.params.get(&(track, slot))?;
            (*of == kind).then(|| values.get(usize::from(param)).copied().flatten())?
        };
        (slots.iter().enumerate())
            .filter_map(|(slot, s)| s.map(|(kind, bypass)| (slot, kind, bypass)))
            .filter(|(_, kind, _)| !matches!(kind, InsertKind::External(_)))
            .map(|(slot, kind, bypass)| InsertSetting {
                slot,
                kind,
                bypass,
                values: (0..kind.param_count())
                    .map(|p| known(slot, kind, p).or_else(|| param_start(kind, p)))
                    .map(Option::unwrap_or_default)
                    .collect(),
                plugin: None,
                miss: self.misses.get(&(track, slot)).copied(),
            })
            .collect()
    }

    /// Setzt das Wissen über die Stimme, `None` lässt Tune selbst hören.
    pub fn set_miss(&mut self, place: Place, miss: Option<f32>) {
        let old = match miss {
            Some(miss) => self.misses.insert(place, miss),
            None => self.misses.remove(&place),
        };
        self.dirty |= old != miss;
    }

    #[cfg(test)]
    pub(crate) fn miss(&self, place: Place) -> Option<f32> {
        self.misses.get(&place).copied()
    }

    /// Merkt einen Reglerwert der Oberfläche für Spur, Platz und Art. Werte einer anderen Art im
    /// selben Platz fallen weg. Ein Parameter jenseits der Art, ein Platz außerhalb oder ein
    /// nicht endlicher Wert wird ignoriert.
    pub fn set_param(
        &mut self,
        track: TrackId,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        if slot >= INSERT_SLOTS || param >= kind.param_count() || !value.is_finite() {
            return;
        }
        let entry = self
            .params
            .entry((track, slot))
            .or_insert_with(|| (kind, Vec::new()));
        if entry.0 != kind {
            *entry = (kind, Vec::new());
        }
        let values = &mut entry.1;
        if values.len() < usize::from(kind.param_count()) {
            values.resize(usize::from(kind.param_count()), None);
        }
        if let Some(v) = values.get_mut(usize::from(param)) {
            *v = Some(value);
        }
        self.dirty = true;
        self.learn |= (self.model.get(&track))
            .is_some_and(|slots| slots.iter().flatten().any(|(kind, _)| *kind == TUNE));
    }

    /// Holt den festen Wert eines Parameters in die Engine zurück, nachdem eine Automation Lane ihn
    /// dort verstellt hat (ADR 0040): der Ist Stand des Parameters gilt als unbekannt, der
    /// nächste Abgleich schickt den letzten Wert der Oberfläche neu.
    ///
    /// Kennt die Oberfläche den Wert nicht (der Regler wurde nie bewegt), geht mit `start` der
    /// Startwert des Effekts hin, ohne bleibt der Wert der Lane stehen. Ein Platz ohne Kette oder
    /// ohne Effekt tut nichts.
    pub fn restore_param(&mut self, track: TrackId, slot: usize, param: u8, start: bool) {
        let Some(sent) = self
            .chains
            .get(&track)
            .and_then(|&c| self.engine.get_mut(c))
            .and_then(|slots| slots.get_mut(slot))
        else {
            return;
        };
        let known = self.params.get(&(track, slot)).is_some_and(|(kind, v)| {
            sent.kind == Some(*kind) && v.get(usize::from(param)).copied().flatten().is_some()
        });
        if known {
            if let Some(v) = sent.params.get_mut(usize::from(param)) {
                *v = None;
            }
        } else if start
            && let Some(kind) = sent.kind
            // Regler einer neuen Art, die gleich in den Platz kommt, bleiben.
            && self.params.get(&(track, slot)).is_none_or(|(k, _)| *k == kind)
            && let Some(value) = param_start(kind, param)
        {
            self.set_param(track, slot, kind, param, value);
        } else {
            return;
        }
        self.dirty = true;
    }

    /// Trägt die Kette jeder Spur in den Plan ein, `tracks` ist die `TrackId` je Plan Spur. Eine
    /// Spur, die schon eine Kette hat, behält sie, eine neue bekommt eine freie (bevorzugt eine,
    /// die im laufenden Plan der Engine niemandem gehört). Spuren, die im Plan fehlen, geben ihre
    /// Kette frei. Spuren ab Index `PLAN_MIX_TRACKS` haben keinen Bus und keine Kette.
    pub fn assign(&mut self, plan: &mut Plan, tracks: &[TrackId]) {
        let live: HashSet<TrackId> = tracks.iter().take(PLAN_MIX_TRACKS).copied().collect();
        self.chains.retain(|track, _| live.contains(track));
        for (index, &track) in tracks.iter().enumerate().take(PLAN_MIX_TRACKS) {
            let chain = match self.chains.get(&track) {
                Some(&chain) => Some(chain),
                None => self.free_chain(),
            };
            if let Some(chain) = chain {
                self.chains.insert(track, chain);
            }
            if let Some(t) = plan.tracks.get_mut(index) {
                t.inserts = chain;
            }
        }
    }

    /// Eine Kette ohne Spur, zuerst eine, die in der Engine leer ist und im laufenden Plan
    /// niemandem gehört, dann eine, die im laufenden Plan niemandem gehört, dann irgendeine.
    fn free_chain(&self) -> Option<usize> {
        let taken: HashSet<usize> = self.chains.values().copied().collect();
        let free = |c: &usize| !taken.contains(c);
        let unowned = |c: &usize| self.owners.get(*c).is_some_and(Option::is_none);
        let empty = |c: &usize| self.engine_owner.get(*c).is_some_and(Option::is_none);
        (0..PLAN_MIX_TRACKS)
            .filter(free)
            .find(|c| unowned(c) && empty(c))
            .or_else(|| (0..PLAN_MIX_TRACKS).filter(free).find(unowned))
            .or_else(|| (0..PLAN_MIX_TRACKS).find(free))
    }

    /// Der Plan mit den Spuren `tracks` ist bei der Engine angekommen (nach
    /// [`InsertMirror::assign`] und erfolgreichem `set_plan`). Ab jetzt gehört jede Kette der
    /// Spur, die sie in diesem Plan nimmt.
    pub fn delivered(&mut self, tracks: &[TrackId]) {
        self.owners.fill(None);
        for &track in tracks.iter().take(PLAN_MIX_TRACKS) {
            if let Some(owner) = self
                .chains
                .get(&track)
                .and_then(|&c| self.owners.get_mut(c))
            {
                *owner = Some(track);
            }
        }
        self.dirty = true;
    }

    /// Die Kette der Spur, `None` ohne Kette.
    pub fn chain_of(&self, track: TrackId) -> Option<usize> {
        self.chains.get(&track).copied()
    }

    /// Eine neue Engine hängt ein, ihre Ketten sind leer. Die Vergabe der Ketten bleibt, der
    /// nächste Abgleich baut alles wieder auf.
    pub fn engine_reset(&mut self) {
        for chain in &mut self.engine {
            for slot in chain.iter_mut() {
                *slot = Sent::default();
            }
        }
        self.engine_owner.fill(None);
        self.dirty = true;
    }

    /// Schickt den Unterschied zwischen Soll und Ist an die Engine, siehe Moduldoku. Kehrt ohne
    /// Arbeit sofort zurück, wenn sich seit dem letzten vollständigen Abgleich nichts geändert
    /// hat.
    ///
    /// Plugins kommen aus `rack`. Ohne Rack bleiben ihre Plätze leer.
    pub fn reconcile(&mut self, tx: &mut CommandSender, rack: Option<&PluginRack>) {
        let revision = rack.map_or(0, PluginRack::revision);
        if !self.dirty && self.rack_revision == revision {
            return;
        }
        self.rack_revision = revision;
        let mut complete = true;
        for (chain, ((owner, sent), built_for)) in self
            .owners
            .iter()
            .zip(self.engine.iter_mut())
            .zip(self.engine_owner.iter_mut())
            .enumerate()
        {
            if *built_for != *owner {
                if !clear_chain(tx, chain, sent) {
                    complete = false;
                    continue;
                }
                *built_for = *owner;
            }
            let model = owner.and_then(|t| self.model.get(&t));
            for (slot, sent) in sent.iter_mut().enumerate() {
                let want = model.and_then(|slots| slots.get(slot).copied().flatten());
                let params = owner.and_then(|t| self.params.get(&(t, slot)));
                if !sync_slot(
                    tx,
                    rack,
                    InsertTarget::Plan(chain),
                    slot,
                    want,
                    params,
                    self.hold,
                    sent,
                ) {
                    complete = false;
                    continue;
                }
                let miss = owner.and_then(|t| self.misses.get(&(t, slot)).copied());
                if sent.kind == Some(TUNE) && sent.miss != miss {
                    let cmd = Command::SetInsertMiss {
                        target: InsertTarget::Plan(chain),
                        slot,
                        semis: miss,
                    };
                    if tx.send(cmd).is_ok() {
                        sent.miss = miss;
                    } else {
                        complete = false;
                    }
                }
            }
        }
        self.dirty = !complete;
    }
}

/// Leert alle belegten Plätze einer Kette, bevor sie eine andere Spur bekommt. `false`, wenn ein
/// Befehl nicht in den Ring passte (die schon geleerten Plätze bleiben als leer vermerkt).
fn clear_chain(tx: &mut CommandSender, chain: usize, sent: &mut [Sent]) -> bool {
    for (slot, sent) in sent.iter_mut().enumerate() {
        if sent.kind.is_some() {
            let cmd = Command::SetInsertKind {
                target: InsertTarget::Plan(chain),
                slot,
                kind: None,
            };
            if tx.send(cmd).is_err() {
                return false;
            }
            sent.kind = None;
        }
        sent.params.clear();
        sent.miss = None;
    }
    true
}

/// Die Art, die in der Engine stecken soll: bei einem Plugin die laufende Instanz.
pub(crate) fn resolve(rack: Option<&PluginRack>, kind: InsertKind) -> Option<InsertKind> {
    match kind {
        InsertKind::External(instance) => rack?.kind(instance),
        built_in => Some(built_in),
    }
}

/// Ob der Wert `want` des Parameters wegen `hold` wartet, die Engine also noch einen anderen hat.
pub(crate) fn waits(
    hold: Option<Hold>,
    kind: InsertKind,
    param: u8,
    want: Option<f32>,
    sent: Option<f32>,
) -> bool {
    let held = hold.is_some_and(|held| held(kind, param));
    // Nie gesendet: die Instanz hat ihren Startwert.
    held && want.is_some() && want != sent.or_else(|| param_start(kind, param))
}

/// Setzt `kind` (aus [`resolve`]) in den Platz, `model` ist die Art im Modell. `false`, wenn der
/// Befehl nicht in den Ring passte oder die Instanz des Plugins gerade nicht zu haben ist.
pub(crate) fn install(
    tx: &mut CommandSender,
    rack: Option<&PluginRack>,
    target: InsertTarget,
    slot: usize,
    model: Option<InsertKind>,
    kind: Option<InsertKind>,
) -> bool {
    match (model, kind) {
        (Some(InsertKind::External(instance)), Some(kind)) => rack
            .and_then(|r| r.take(instance, kind))
            .is_some_and(|fx| tx.install_external(target, slot, fx).is_ok()),
        _ => tx
            .send(Command::SetInsertKind { target, slot, kind })
            .is_ok(),
    }
}

/// Gleicht einen Platz ab. `false`, wenn ein Befehl nicht in den Ring passte.
#[allow(clippy::too_many_arguments)]
fn sync_slot(
    tx: &mut CommandSender,
    rack: Option<&PluginRack>,
    target: InsertTarget,
    slot: usize,
    want: SlotState,
    params: Option<&Knobs>,
    hold: Option<Hold>,
    sent: &mut Sent,
) -> bool {
    let kind = want.and_then(|(k, _)| resolve(rack, k));
    let fresh = sent.kind != kind;
    if fresh {
        if !install(tx, rack, target, slot, want.map(|(k, _)| k), kind) {
            return false;
        }
        sent.kind = kind;
        sent.params.clear();
        sent.miss = None;
    }
    let (Some(kind), Some((_, bypass))) = (kind, want) else {
        return true;
    };
    if sent.bypass != bypass {
        if tx
            .send(Command::SetInsertBypass {
                target,
                slot,
                bypass,
            })
            .is_err()
        {
            return false;
        }
        sent.bypass = bypass;
    }
    let Some((_, values)) = params.filter(|(k, _)| *k == kind) else {
        return true;
    };
    if sent.params.len() < values.len() {
        sent.params.resize(values.len(), None);
    }
    for (param, (&value, sent)) in values.iter().zip(sent.params.iter_mut()).enumerate() {
        let Some(value) = value.filter(|&v| *sent != Some(v)) else {
            continue;
        };
        let Ok(param) = u8::try_from(param) else {
            continue;
        };
        if !fresh && hold.is_some_and(|held| held(kind, param)) {
            continue;
        }
        if tx
            .send(Command::SetInsertParam {
                target,
                slot,
                param,
                value,
            })
            .is_err()
        {
            return false;
        }
        *sent = Some(value);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{COMMAND_CAPACITY, CommandReceiver, PlanTrack, command_queue};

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
        m.reconcile(&mut tx, None);
        assert_eq!(
            text(&received(&mut rx)),
            [
                kind(c, 0, Some(InsertKind::Eq)),
                kind(c, 7, Some(InsertKind::Delay)),
                bypass(c, 7, true),
            ]
        );
        m.reconcile(&mut tx, None);
        assert!(received(&mut rx).is_empty(), "nichts doppelt");
    }

    #[test]
    fn knob_values_follow_their_kind_and_wait_for_it() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        let _ = deliver(&mut m, &[2]);
        let c = m.chain_of(TrackId(2)).expect("Kette");
        // Der Regler kommt vor dem Modell: erst mit der Art geht er hinaus.
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 3, 0.7);
        m.reconcile(&mut tx, None);
        assert!(received(&mut rx).is_empty());
        m.set_model(vec![model(2, &[(3, InsertKind::Reverb, false)])]);
        m.reconcile(&mut tx, None);
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 3, Some(InsertKind::Reverb)), param(c, 3, 3, 0.7)]
        );
        // Ein neuer Wert geht live hinaus, ohne neue Instanz.
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 3, 0.2);
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 99, 0.2);
        m.set_param(TrackId(2), 3, InsertKind::Reverb, 0, f32::NAN);
        m.reconcile(&mut tx, None);
        assert_eq!(text(&received(&mut rx)), [param(c, 3, 3, 0.2)]);
        // Eine andere Art im Platz: die alten Werte gelten nicht mehr.
        m.set_model(vec![model(2, &[(3, InsertKind::Delay, false)])]);
        m.reconcile(&mut tx, None);
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 3, Some(InsertKind::Delay))]
        );
        m.set_param(TrackId(2), 3, InsertKind::Delay, 0, 250.0);
        m.reconcile(&mut tx, None);
        assert_eq!(text(&received(&mut rx)), [param(c, 3, 0, 250.0)]);
    }

    #[test]
    fn a_plan_swap_keeps_the_chains_of_unchanged_tracks() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![
            model(1, &[(0, InsertKind::Eq, false)]),
            model(2, &[(1, InsertKind::Gate, false)]),
        ]);
        let _ = deliver(&mut m, &[1, 2]);
        m.set_param(TrackId(1), 0, InsertKind::Eq, 2, 6.0);
        m.reconcile(&mut tx, None);
        let (a, b) = (m.chain_of(TrackId(1)), m.chain_of(TrackId(2)));
        assert_eq!(received(&mut rx).len(), 3);
        // Umsortiert und eine neue Spur dazwischen: keine Befehle, dieselben Ketten.
        let p = deliver(&mut m, &[2, 7, 1]);
        m.reconcile(&mut tx, None);
        assert!(received(&mut rx).is_empty(), "der Zustand bleibt");
        assert_eq!(p.tracks[0].inserts, b);
        assert_eq!(p.tracks[2].inserts, a);
        let c = p.tracks[1].inserts.expect("die neue Spur hat eine Kette");
        assert!(Some(c) != a && Some(c) != b);
    }

    #[test]
    fn a_deleted_track_clears_its_chain_and_a_new_track_starts_empty() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(1, &[(4, InsertKind::Chorus, true)])]);
        let _ = deliver(&mut m, &[1]);
        m.reconcile(&mut tx, None);
        let a = m.chain_of(TrackId(1)).expect("Kette");
        received(&mut rx);
        m.set_model(Vec::new());
        let _ = deliver(&mut m, &[]);
        m.reconcile(&mut tx, None);
        assert_eq!(text(&received(&mut rx)), [kind(a, 4, None)]);
        assert_eq!(m.chain_of(TrackId(1)), None);
        // Eine neue Spur bekommt die Kette wieder, ohne alten Inhalt. Der Bypass der Engine
        // steht noch, er wird mit der neuen Art passend gesetzt.
        m.set_model(vec![model(8, &[(4, InsertKind::Eq, false)])]);
        let _ = deliver(&mut m, &[8]);
        m.reconcile(&mut tx, None);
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
    fn a_new_engine_gets_every_insert_again() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(3, &[(9, InsertKind::Compressor, true)])]);
        let _ = deliver(&mut m, &[3]);
        m.set_param(TrackId(3), 9, InsertKind::Compressor, 0, -30.0);
        m.reconcile(&mut tx, None);
        let first = text(&received(&mut rx));
        assert_eq!(first.len(), 3);
        // Neue Engine, neue Warteschlange: alles noch einmal, in derselben Reihenfolge.
        let (mut tx, mut rx) = command_queue(44_100.0);
        m.engine_reset();
        m.reconcile(&mut tx, None);
        assert_eq!(text(&received(&mut rx)), first);
    }

    #[test]
    fn a_full_queue_loses_nothing() {
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        m.set_model(vec![model(1, &[(0, InsertKind::Eq, true)])]);
        let _ = deliver(&mut m, &[1]);
        for _ in 0..COMMAND_CAPACITY {
            tx.send(Command::Play).unwrap();
        }
        m.reconcile(&mut tx, None);
        assert_eq!(received(&mut rx).len(), COMMAND_CAPACITY);
        m.reconcile(&mut tx, None);
        let c = m.chain_of(TrackId(1)).expect("Kette");
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 0, Some(InsertKind::Eq)), bypass(c, 0, true)]
        );
    }

    #[test]
    fn a_reused_chain_never_hands_the_old_instance_to_the_new_track() {
        // Alle Ketten vergeben, eine Spur mit Delay geht, eine neue mit Delay im selben Platz
        // kommt in derselben Übergabe: sie bekommt die Kette der alten. Der Ring ist voll, das
        // Leeren scheitert erst. Danach muss die Kette erst geleert werden, bevor die neue Spur
        // ihre eigene (frische) Instanz bekommt, sonst erbte sie Puffer und Werte der alten.
        let (mut tx, mut rx) = command_queue(48_000.0);
        let mut m = InsertMirror::new();
        let all: Vec<u32> = (0..PLAN_MIX_TRACKS as u32).collect();
        m.set_model(vec![model(5, &[(2, InsertKind::Delay, false)])]);
        let _ = deliver(&mut m, &all);
        m.set_param(TrackId(5), 2, InsertKind::Delay, 0, 900.0);
        m.reconcile(&mut tx, None);
        let c = m.chain_of(TrackId(5)).expect("Kette");
        received(&mut rx);
        // Eine Spur, die es in `all` nicht gibt, egal wie gross der Mixer ist.
        let new = PLAN_MIX_TRACKS as u32 + 100;
        let mut next: Vec<u32> = all.iter().copied().filter(|&t| t != 5).collect();
        next.push(new);
        m.set_model(vec![model(new, &[(2, InsertKind::Delay, false)])]);
        let _ = deliver(&mut m, &next);
        assert_eq!(m.chain_of(TrackId(new)), Some(c), "die einzige freie Kette");
        for _ in 0..COMMAND_CAPACITY {
            tx.send(Command::Play).unwrap();
        }
        m.reconcile(&mut tx, None);
        received(&mut rx);
        m.reconcile(&mut tx, None);
        assert_eq!(
            text(&received(&mut rx)),
            [kind(c, 2, None), kind(c, 2, Some(InsertKind::Delay))],
            "erst leeren, dann frisch einsetzen, ohne die Werte der alten Spur"
        );
    }

    #[test]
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
