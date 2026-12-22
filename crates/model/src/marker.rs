//! Marker des Songs: Name an einem Tick, nach Tick sortiert, je Tick höchstens einer.

use serde::{Deserialize, Serialize};

use crate::id::MarkerId;
use crate::time::Tick;

/// Ein Marker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// Kennung, im Projekt eindeutig.
    pub id: MarkerId,
    /// Anzeigename.
    #[serde(default)]
    pub name: String,
    /// Position.
    #[serde(default)]
    pub tick: Tick,
}

/// Die Marker eines Projekts samt Zähler für die nächste Kennung.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Markers {
    items: Vec<Marker>,
    next_id: u32,
}

/// Name für einen neuen Marker: "Marker n" mit der kleinsten Zahl ab 1, die noch frei ist.
#[must_use]
pub fn next_marker_name(markers: &[Marker]) -> String {
    let n = (1u32..)
        .find(|n| {
            let name = format!("Marker {n}");
            !markers.iter().any(|m| m.name == name)
        })
        .unwrap_or(1);
    format!("Marker {n}")
}

impl Markers {
    /// Leere Liste.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Alle Marker, nach Tick sortiert.
    #[must_use]
    pub fn all(&self) -> &[Marker] {
        &self.items
    }

    /// Der Marker mit dieser Kennung.
    #[must_use]
    pub fn get(&self, id: MarkerId) -> Option<&Marker> {
        self.items.iter().find(|m| m.id == id)
    }

    /// Legt einen Marker mit dem nächsten freien Namen bei `tick` an. Steht dort schon einer,
    /// geschieht nichts und das Ergebnis ist `None`.
    pub fn add(&mut self, tick: Tick) -> Option<MarkerId> {
        if self.items.iter().any(|m| m.tick == tick) {
            return None;
        }
        let id = MarkerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let name = next_marker_name(&self.items);
        self.items.push(Marker { id, name, tick });
        self.items.sort_by_key(|m| m.tick);
        Some(id)
    }

    /// Entfernt einen Marker. `true`, wenn er existierte.
    pub fn remove(&mut self, id: MarkerId) -> bool {
        let before = self.items.len();
        self.items.retain(|m| m.id != id);
        self.items.len() != before
    }

    /// Benennt um. Leerer (nach dem Kürzen) oder unveränderter Name ändert nichts: `false`.
    pub fn rename(&mut self, id: MarkerId, name: &str) -> bool {
        let name = name.trim();
        match self.items.iter_mut().find(|m| m.id == id) {
            Some(m) if !name.is_empty() && m.name != name => {
                m.name = name.to_string();
                true
            }
            _ => false,
        }
    }

    /// Verschiebt einen Marker und hält die Reihenfolge. Ein Tick, an dem schon ein anderer
    /// steht, wird abgelehnt: `false`, nichts ändert sich.
    pub fn move_to(&mut self, id: MarkerId, tick: Tick) -> bool {
        if self.items.iter().any(|m| m.tick == tick) {
            return false;
        }
        let Some(m) = self.items.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        m.tick = tick;
        self.items.sort_by_key(|m| m.tick);
        true
    }

    /// Tick des letzten Markers echt vor `tick`.
    #[must_use]
    pub fn prev_before(&self, tick: Tick) -> Option<Tick> {
        self.items
            .iter()
            .rev()
            .find(|m| m.tick < tick)
            .map(|m| m.tick)
    }

    /// Tick des ersten Markers echt nach `tick`.
    #[must_use]
    pub fn next_after(&self, tick: Tick) -> Option<Tick> {
        self.items.iter().find(|m| m.tick > tick).map(|m| m.tick)
    }

    /// Der nächsten freien Kennung für eine Kopie.
    pub(crate) fn fresh_id(&mut self) -> MarkerId {
        let id = MarkerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Nimmt die Marker in `[start, end)` heraus.
    pub(crate) fn take_range(&mut self, start: Tick, end: Tick) -> Vec<Marker> {
        let from = self.items.partition_point(|m| m.tick < start);
        let to = self.items.partition_point(|m| m.tick < end);
        self.items.drain(from..to).collect()
    }

    /// Wendet `map` auf alle Marker ab `from` an. `map` muss die Reihenfolge erhalten.
    pub(crate) fn map_from(&mut self, from: Tick, map: impl Fn(Tick) -> Tick) {
        for marker in self.items.iter_mut().filter(|m| m.tick >= from) {
            marker.tick = map(marker.tick);
        }
    }

    /// Setzt `marker` ein, ein vorhandener an seiner Stelle weicht.
    pub(crate) fn place(&mut self, marker: Marker) {
        self.items.retain(|m| m.tick != marker.tick);
        self.items.push(marker);
        self.items.sort_by_key(|m| m.tick);
    }

    /// Stellt nach dem Laden die Regeln her: sortiert, je Tick nur der erste, Zähler über der
    /// höchsten Kennung. Liefert die entfernten Marker.
    pub(crate) fn tidy(&mut self) -> Vec<MarkerId> {
        self.items.sort_by_key(|m| m.tick);
        let mut removed = Vec::new();
        self.items.dedup_by(|later, earlier| {
            let same = later.tick == earlier.tick;
            if same {
                removed.push(later.id);
            }
            same
        });
        let above = self.items.iter().map(|m| m.id.0.saturating_add(1)).max();
        self.next_id = self.next_id.max(above.unwrap_or(0));
        removed
    }
}
