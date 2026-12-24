//! Die Controller des MIDI Eingangs für die Oberfläche (MIDI Learn, ADR 0071).
//!
//! Der MIDI Thread schreibt, die Oberfläche liest einmal je Bild. Dazwischen liegt je Kanal und
//! Controller genau ein Platz mit dem letzten Wert und einem Bit "neu": die Größe ist fest,
//! niemand wartet, und kommt die Oberfläche nicht nach, gehen nur Zwischenwerte verloren. Der
//! Audio Thread kommt nicht vor.
//!
//! Hier steht auch, welche Controller die Oberfläche beansprucht. Nur sie (und beim Lernen alle)
//! landen in den Plätzen, die anderen gehen weiter an das Instrument.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};

use crate::midi_input::PITCH;

/// Ein Controller: Kanal 0 bis 15 und Nummer 0 bis 119 oder das Pitch Rad (129).
pub type Controller = (u8, u8);

const CHANNELS: usize = 16;
/// Plätze je Kanal: Controller 0 bis 119 und das Pitch Rad als letzter.
const PER_CHANNEL: usize = 121;
const SLOTS: usize = CHANNELS * PER_CHANNEL;
const WORDS: usize = SLOTS.div_ceil(64);

/// Letzter Wert je Controller, siehe Modultext.
pub struct ControlSurface {
    values: [AtomicU16; SLOTS],
    /// Die wievielte Bewegung den Platz zuerst als neu markierte, seit er geholt wurde.
    order: [AtomicU64; SLOTS],
    moves: AtomicU64,
    fresh: [AtomicU64; WORDS],
    claimed: [AtomicU64; WORDS],
    learning: AtomicBool,
    /// Zählt die geöffneten Eingänge.
    epoch: AtomicU64,
}

impl Default for ControlSurface {
    fn default() -> Self {
        Self {
            values: [const { AtomicU16::new(0) }; SLOTS],
            order: [const { AtomicU64::new(0) }; SLOTS],
            moves: AtomicU64::new(0),
            fresh: [const { AtomicU64::new(0) }; WORDS],
            claimed: [const { AtomicU64::new(0) }; WORDS],
            learning: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
        }
    }
}

/// Der Platz des Controllers, `None` für alles, was sich nicht zuweisen lässt (Druck,
/// Betriebsarten).
fn slot_of((channel, number): Controller) -> Option<usize> {
    let place = match usize::from(number) {
        place if place < PER_CHANNEL - 1 => place,
        _ if number == PITCH => PER_CHANNEL - 1,
        _ => return None,
    };
    let channel = usize::from(channel);
    (channel < CHANNELS).then_some(channel * PER_CHANNEL + place)
}

fn controller_at(slot: usize) -> Controller {
    let place = slot % PER_CHANNEL;
    let number = if place == PER_CHANNEL - 1 {
        PITCH
    } else {
        place as u8
    };
    ((slot / PER_CHANNEL) as u8, number)
}

impl ControlSurface {
    /// Bietet eine Stellung an (MIDI Thread). `false`, wenn die Oberfläche den Controller nicht
    /// will, dann gehört er dem Instrument.
    pub fn offer(&self, control: Controller, value: u16) -> bool {
        let Some(slot) = slot_of(control) else {
            return false;
        };
        let (word, bit) = (slot / 64, 1u64 << (slot % 64));
        let wanted = self.learning.load(Ordering::Acquire)
            || self.claimed[word].load(Ordering::Acquire) & bit != 0;
        if wanted {
            self.values[slot].store(value, Ordering::Relaxed);
            if self.fresh[word].load(Ordering::Relaxed) & bit == 0 {
                let order = self.moves.fetch_add(1, Ordering::Relaxed);
                self.order[slot].store(order, Ordering::Relaxed);
            }
            self.fresh[word].fetch_or(bit, Ordering::Release);
        }
        wanted
    }

    /// Beansprucht genau diese Controller, beim Lernen zusätzlich alle (Oberfläche). Das Lernen
    /// endet erst, wenn die Ansprüche stehen, sonst entwischte dem neuen Controller ein Wert.
    pub fn claim(&self, controls: &[Controller], learning: bool) {
        let mut words = [0u64; WORDS];
        for slot in controls.iter().filter_map(|&c| slot_of(c)) {
            words[slot / 64] |= 1 << (slot % 64);
        }
        for (claimed, word) in self.claimed.iter().zip(words) {
            claimed.store(word, Ordering::Release);
        }
        self.learning.store(learning, Ordering::Release);
    }

    /// Ein anderer oder neu verbundener Eingang beginnt (Oberfläche, vor dem Verbinden): was der
    /// alte noch meldete, gilt nicht mehr, seine Regler können jetzt anders stehen.
    pub fn restart(&self) {
        for fresh in &self.fresh {
            fresh.store(0, Ordering::Relaxed);
        }
        self.epoch.fetch_add(1, Ordering::Release);
    }

    /// Ändert sich mit jedem [`Self::restart`].
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Die seit dem letzten Aufruf bewegten Controller mit ihrer letzten Stellung, 0 bis 1
    /// (Oberfläche), der zuerst bewegte zuerst.
    pub fn take(&self) -> Vec<(Controller, f32)> {
        let mut out = Vec::new();
        for (word, fresh) in self.fresh.iter().enumerate() {
            let mut bits = fresh.swap(0, Ordering::Acquire);
            while bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let control = controller_at(slot);
                let top = if control.1 == PITCH { 16383.0 } else { 127.0 };
                let value = self.values[slot].load(Ordering::Relaxed);
                let order = self.order[slot].load(Ordering::Relaxed);
                out.push((order, (control, f32::from(value) / top)));
            }
        }
        out.sort_unstable_by_key(|&(order, _)| order);
        out.into_iter().map(|(_, moved)| moved).collect()
    }
}

#[cfg(test)]
mod tests;
