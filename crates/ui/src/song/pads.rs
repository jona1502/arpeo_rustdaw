//! Scratch Pads in der Song Seite (ADR 0039, Schritt 5), ohne gpui: die Änderungen an den Pads
//! als Edits, "Übernehmen" und wie Abspielkopf und Sprünge während eines Pads zu lesen sind.
//!
//! **Was spielt.** Ist ein Pad gewählt, läuft die Engine auf der Zeitleiste des Pads (siehe
//! `rustdaw_app::pad_plan`). Die Zeitleiste der Seite bleibt die des Arrangements: ihr
//! Abspielkopf steht an der Stelle, die gerade klingt ([`shown_tick`]), ein Sprung geht an die
//! erste Stelle im Pad, die sie spielt ([`engine_tick`]), Stellen außerhalb des Pads gibt es
//! nicht. Eine Schleife gibt es dabei nicht.

use std::collections::BTreeSet;

use rustdaw_model::{
    AssetId, ClipContent, MoveMode, PadId, PadItem, Project, ScratchPad, Section, SectionId,
    SectionMove, Tick,
};

use crate::history::{Commands, Edit};
use crate::history_size;
use crate::timeline::arrange::{SECTION_COLOR, bar_floor};

/// Größte Zahl an Wiederholungen eines Eintrags.
pub const MAX_REPEAT: u16 = 99;

/// Was die Spurliste nicht zulässt, solange ein Pad spielt.
pub const READ_ONLY_NOTE: &str =
    "Ein Scratch Pad spielt: die Spuren sind nur lesbar (Pads, dann Arrangement wählen)";

/// Die Bereiche der Zeitleiste, die das gewählte Pad nacheinander spielt, `None` ohne
/// gewähltes Pad. Dieselbe Regel wie im Plan Bauer.
pub fn pad_ranges(project: &Project) -> Option<Vec<(Tick, Tick)>> {
    let pad = project.pad(project.active_pad?)?;
    let mut out = Vec::new();
    for (section, repeat) in items(project, pad) {
        out.extend((0..repeat).map(|_| (section.start, section.end())));
    }
    Some(out)
}

/// Die Einträge eines Pads mit vorhandenem, nicht leerem Abschnitt.
fn items<'a>(
    project: &'a Project,
    pad: &'a ScratchPad,
) -> impl Iterator<Item = (&'a Section, u16)> {
    pad.items.iter().filter_map(|item| {
        let section = project.sections.iter().find(|s| s.id == item.section)?;
        (section.length > Tick::ZERO).then_some((section, item.repeat.clamp(1, MAX_REPEAT)))
    })
}

/// Stelle der Zeitleiste zur Stelle `engine` der Wiedergabe. Ohne Pad dieselbe, hinter dem Ende
/// des Pads dessen Ende.
pub fn shown_tick(project: &Project, engine: Tick) -> Tick {
    let Some(ranges) = pad_ranges(project) else {
        return engine;
    };
    let mut start = 0u64;
    for &(from, to) in &ranges {
        let length = to.0.saturating_sub(from.0);
        if engine.0 < start.saturating_add(length) {
            return Tick(from.0 + (engine.0 - start));
        }
        start = start.saturating_add(length);
    }
    ranges.last().map_or(Tick::ZERO, |r| r.1)
}

/// Stelle der Wiedergabe zur Stelle `source` der Zeitleiste, `None` wenn das Pad sie nicht
/// spielt. Ohne Pad dieselbe.
pub fn engine_tick(project: &Project, source: Tick) -> Option<Tick> {
    let Some(ranges) = pad_ranges(project) else {
        return Some(source);
    };
    let mut start = 0u64;
    for (from, to) in ranges {
        if from <= source && source < to {
            return Some(Tick(start.saturating_add(source.0 - from.0)));
        }
        start = start.saturating_add(to.0.saturating_sub(from.0));
    }
    None
}

/// Eine Absicht aus der Pad Ansicht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PadRequest {
    /// Neues leeres Pad.
    Create,
    /// Pad umbenennen.
    Rename {
        /// Das Pad.
        pad: PadId,
        /// Neuer Name.
        name: String,
    },
    /// Pad löschen.
    Delete {
        /// Das Pad.
        pad: PadId,
    },
    /// Abschnitt hinten anhängen.
    Add {
        /// Das Pad.
        pad: PadId,
        /// Der Abschnitt.
        section: SectionId,
    },
    /// Eintrag entfernen.
    Remove {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
    },
    /// Eintrag um eine Stelle verschieben.
    Move {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
        /// Nach vorn statt nach hinten.
        up: bool,
    },
    /// Eine Wiederholung mehr oder weniger.
    Repeat {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
        /// Mehr statt weniger.
        more: bool,
    },
    /// Wählt, was spielt: ein Pad oder mit `None` das Arrangement.
    Activate(Option<PadId>),
    /// "Übernehmen": die Reihenfolge des Pads ins Arrangement schreiben.
    Apply {
        /// Das Pad.
        pad: PadId,
    },
}

impl PadRequest {
    /// Ob sich dadurch ändert, was gerade spielt.
    pub fn changes_playback(&self, active: Option<PadId>) -> bool {
        match self {
            Self::Activate(to) => *to != active,
            Self::Apply { .. } => true,
            Self::Create | Self::Rename { .. } => false,
            Self::Delete { pad }
            | Self::Add { pad, .. }
            | Self::Remove { pad, .. }
            | Self::Move { pad, .. }
            | Self::Repeat { pad, .. } => Some(*pad) == active,
        }
    }

    /// Macht aus der Absicht einen Edit, der noch nicht angewendet sein muss. `Ok(None)`, wenn
    /// sich nichts ändert, `Err` mit dem Grund für die Statuszeile, wenn es nicht geht.
    pub fn into_edit(self, project: &mut Project) -> Result<Option<PadEdit>, &'static str> {
        let before = PadState::of(project);
        let mut after = before.clone();
        let mut moves = Vec::new();
        let label = match self {
            Self::Create => {
                let id = project.next_pad_id();
                let name = format!("Pad {}", after.pads.len() + 1);
                after.pads.push(ScratchPad {
                    id,
                    name: name.clone(),
                    items: Vec::new(),
                });
                format!("{name} anlegen")
            }
            Self::Rename { pad, name } => {
                let name = name.trim();
                let Some(found) = after.pad(pad) else {
                    return Ok(None);
                };
                if name.is_empty() {
                    return Ok(None);
                }
                let label = format!("{} in {name} umbenennen", found.name);
                found.name = name.to_owned();
                label
            }
            Self::Delete { pad } => {
                let Some(name) = after.pad(pad).map(|p| p.name.clone()) else {
                    return Ok(None);
                };
                after.pads.retain(|p| p.id != pad);
                if after.active == Some(pad) {
                    after.active = None;
                }
                format!("{name} löschen")
            }
            Self::Add { pad, section } => {
                let Some(found) = after.pad(pad) else {
                    return Ok(None);
                };
                if project.sections.iter().all(|s| s.id != section) {
                    return Ok(None);
                }
                found.items.push(PadItem { section, repeat: 1 });
                format!("Abschnitt in {} aufnehmen", found.name)
            }
            Self::Remove { pad, index } => {
                let Some(found) = after.pad(pad).filter(|p| index < p.items.len()) else {
                    return Ok(None);
                };
                found.items.remove(index);
                format!("Abschnitt aus {} entfernen", found.name)
            }
            Self::Move { pad, index, up } => {
                let Some(found) = after.pad(pad) else {
                    return Ok(None);
                };
                let other = if up {
                    index.checked_sub(1)
                } else {
                    index.checked_add(1)
                };
                let Some(other) =
                    other.filter(|&o| o < found.items.len() && index < found.items.len())
                else {
                    return Ok(None);
                };
                found.items.swap(index, other);
                format!("Reihenfolge in {} ändern", found.name)
            }
            Self::Repeat { pad, index, more } => {
                let Some(found) = after.pad(pad) else {
                    return Ok(None);
                };
                let name = found.name.clone();
                let Some(item) = found.items.get_mut(index) else {
                    return Ok(None);
                };
                item.repeat = if more {
                    item.repeat.saturating_add(1)
                } else {
                    item.repeat.saturating_sub(1)
                }
                .clamp(1, MAX_REPEAT);
                format!("Wiederholungen in {name} ändern")
            }
            Self::Activate(to) => {
                if to.is_some_and(|id| project.pad(id).is_none()) {
                    return Ok(None);
                }
                after.active = to;
                match to.and_then(|id| project.pad(id)) {
                    Some(pad) => format!("{} spielen", pad.name),
                    None => "Arrangement spielen".to_owned(),
                }
            }
            Self::Apply { pad } => {
                let Some(name) = project.pad(pad).map(|p| p.name.clone()) else {
                    return Ok(None);
                };
                moves = write_into_arrangement(project, pad)?;
                after = PadState::of(project);
                after.active = None;
                format!("{name} ins Arrangement übernehmen")
            }
        };
        if moves.is_empty() && before == after {
            return Ok(None);
        }
        Ok(Some(PadEdit {
            moves,
            before,
            after,
            label,
        }))
    }
}

/// Grund, warum `request` jetzt nicht geht: während einer Aufnahme bleibt, was spielt.
pub fn refusal(
    request: &PadRequest,
    active: Option<PadId>,
    recording: bool,
) -> Option<&'static str> {
    (recording && request.changes_playback(active))
        .then_some("Während der Aufnahme bleibt unverändert, was spielt")
}

/// Ende von allem, was auf der Zeitleiste liegt, auf den nächsten Takt aufgerundet.
fn content_end(project: &Project) -> Tick {
    let tracks = project.tracks.iter();
    let lanes = tracks
        .clone()
        .flat_map(|t| &t.lanes)
        .chain(&project.master_lanes)
        .filter_map(|l| l.points.last().map(|p| p.tick.saturating_add(Tick(1))));
    let end = tracks
        .clone()
        .flat_map(|t| &t.clips)
        .map(|c| c.end())
        .chain(tracks.flat_map(|t| &t.take_groups).map(|g| g.end()))
        .chain(project.sections.iter().map(Section::end))
        .chain(project.chords.iter().map(|c| c.end()))
        .chain(project.keys.iter().map(|k| k.at.saturating_add(Tick(1))))
        .chain(
            project
                .markers
                .all()
                .iter()
                .map(|m| m.tick.saturating_add(Tick(1))),
        )
        .chain(lanes)
        .max()
        .unwrap_or(Tick::ZERO);
    let floor = bar_floor(project, end);
    if floor == end {
        return end;
    }
    let map = &project.tempo_map;
    map.bar_start_tick(map.tick_to_barbeat(end).bar.saturating_add(1))
}

/// Baut das Arrangement so um, dass es spielt wie das Pad, mit den Bearbeitungen des Modells:
/// hinter allem Vorhandenen entsteht die Reihenfolge des Pads (das erste Vorkommen eines
/// Abschnitts wird verschoben und behält seine Kennung, jedes weitere ist eine Kopie), dann
/// fällt alles davor weg. Was das Pad nicht spielt, ist danach nicht mehr da.
fn write_into_arrangement(
    project: &mut Project,
    pad: PadId,
) -> Result<Vec<SectionMove>, &'static str> {
    const FAILED: &str = "Das Pad lässt sich nicht übernehmen, der Song wäre zu lang";
    let Some(pad) = project.pad(pad) else {
        return Ok(Vec::new());
    };
    let order: Vec<(SectionId, Tick)> = items(project, pad)
        .flat_map(|(s, repeat)| (0..repeat).map(move |_| (s.id, s.length)))
        .collect();
    if order.is_empty() {
        return Err("Das Pad spielt nichts, es gibt nichts zu übernehmen");
    }
    let base = content_end(project);
    let mut seen = BTreeSet::new();
    let mut dest = base;
    let slots: Vec<(SectionId, Tick, bool)> = order
        .into_iter()
        .map(|(id, length)| {
            let slot = (id, dest, seen.insert(id));
            dest = dest.saturating_add(length);
            slot
        })
        .collect();
    let mut moves = Vec::new();
    // Erst die Kopien, solange die Vorlagen noch an ihrem Platz liegen.
    let copies = slots.iter().filter(|s| !s.2);
    let firsts = slots.iter().filter(|s| s.2);
    for &(id, to, first) in copies.chain(firsts) {
        let done = if first {
            project.move_section(id, to, MoveMode::Overwrite)
        } else {
            project.duplicate_section(id, to, MoveMode::Overwrite)
        };
        match done {
            Some(change) => moves.push(change),
            None => return Err(undo_all(project, &moves, FAILED)),
        }
    }
    // Alles davor wegnehmen: als ein Hilfsabschnitt, der samt Lücke gelöscht wird.
    let helper = project.next_section_id();
    project.sections.push(Section {
        id: helper,
        name: String::new(),
        start: Tick::ZERO,
        length: base,
        color: SECTION_COLOR,
    });
    let Some(mut cut) = project.delete_section(helper, true) else {
        project.sections.retain(|s| s.id != helper);
        return Err(undo_all(project, &moves, FAILED));
    };
    cut.before.sections.retain(|s| s.id != helper);
    cut.before.active_pad = project.active_pad;
    cut.after.active_pad = None;
    project.active_pad = None;
    moves.push(cut);
    Ok(moves)
}

fn undo_all(project: &mut Project, moves: &[SectionMove], why: &'static str) -> &'static str {
    for change in moves.iter().rev() {
        change.revert(project);
    }
    why
}

/// Die Pads und die Wahl, vor oder nach einer Änderung.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PadState {
    pads: Vec<ScratchPad>,
    active: Option<PadId>,
}

impl PadState {
    fn of(project: &Project) -> Self {
        Self {
            pads: project.pads.clone(),
            active: project.active_pad,
        }
    }

    fn pad(&mut self, id: PadId) -> Option<&mut ScratchPad> {
        self.pads.iter_mut().find(|p| p.id == id)
    }

    fn write(&self, project: &mut Project) {
        project.pads.clone_from(&self.pads);
        project.active_pad = self.active;
    }

    fn heap(&self) -> usize {
        std::mem::size_of_val(self.pads.as_slice())
            + self
                .pads
                .iter()
                .map(|p| p.name.len() + std::mem::size_of_val(p.items.as_slice()))
                .sum::<usize>()
    }
}

/// Eine Änderung an den Pads als ein Undo Schritt, bei "Übernehmen" samt Arrangement.
#[derive(Clone, Debug, PartialEq)]
pub struct PadEdit {
    /// Bearbeitungen am Arrangement in ihrer Reihenfolge, leer außer bei "Übernehmen".
    moves: Vec<SectionMove>,
    before: PadState,
    after: PadState,
    label: String,
}

impl Edit for PadEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        for change in &self.moves {
            change.apply(project);
        }
        self.after.write(project);
    }

    fn revert_project(&self, project: &mut Project) {
        for change in self.moves.iter().rev() {
            change.revert(project);
        }
        self.before.write(project);
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for change in &self.moves {
            for track in change.before.tracks.iter().chain(&change.after.tracks) {
                for clip in &track.clips {
                    if let ClipContent::Audio { asset, .. } = clip.content {
                        out.insert(asset);
                    }
                }
                for group in &track.take_groups {
                    out.extend(group.takes.iter().map(|take| take.asset));
                }
            }
        }
    }

    fn approx_bytes(&self) -> usize {
        let moves: usize = self
            .moves
            .iter()
            .map(|m| {
                std::mem::size_of_val(m)
                    + history_size::timeline_heap(&m.before)
                    + history_size::timeline_heap(&m.after)
            })
            .sum();
        std::mem::size_of_val(self)
            + moves
            + self.before.heap()
            + self.after.heap()
            + self.label.len()
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

#[cfg(test)]
mod tests;
