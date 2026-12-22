//! Geloeschte Spuren im Latenzausgleich (ADR 0055).
//!
//! Verschwindet eine Spur aus dem Plan, steckt in ihren Leitungen noch bis zu einer Verzoegerung
//! lang Signal, das niemand gehoert hat. Ihre Leitungen und Abgriffe bleiben deshalb, bis es
//! ausgespielt ist, auf einem Index hinter den Spuren des Plans und mit dem Weg, den die Spur
//! zuletzt hatte. Ein Weg zu einem Bus, den es nicht mehr gibt, geht in die Summe (Ausgang) oder
//! entfaellt (Send).
//!
//! Wege stehen hier als Plaetze und nicht als Index, sie ueberleben so einen Planwechsel.

use crate::plan::{MAX_SENDS, PlanTrack};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Kein Ziel: der Ausgang geht in die Summe.
const MASTER: usize = usize::MAX;

/// Weg und Zustand je Platz, beim Anlegen reserviert.
pub(crate) struct Removed {
    /// Ob der Platz noch die Fahne einer geloeschten Spur ausspielt.
    draining: Box<[bool]>,
    /// Platz des Ausgangsziels.
    out: Box<[usize]>,
    /// `MAX_SENDS` je Platz: Platz des Ziels und ob der Send vor dem Fader abgreift.
    sends: Box<[Option<(usize, bool)>]>,
}

impl Removed {
    pub(crate) fn new() -> Self {
        Self {
            draining: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            out: vec![MASTER; PLAN_MIX_TRACKS].into_boxed_slice(),
            sends: vec![None; PLAN_MIX_TRACKS * MAX_SENDS].into_boxed_slice(),
        }
    }

    pub(crate) fn draining(&self, slot: usize) -> bool {
        self.draining.get(slot).copied().unwrap_or(false)
    }

    pub(crate) fn set_draining(&mut self, slot: usize, on: bool) {
        if let Some(d) = self.draining.get_mut(slot) {
            *d = on;
        }
    }

    /// Ob der Send auf Platz `k` beim letzten [`Removed::remember`] schon da war.
    pub(crate) fn had_send(&self, slot: usize, k: usize) -> bool {
        self.sends
            .get(slot * MAX_SENDS + k)
            .is_some_and(Option::is_some)
    }

    /// Merkt den Weg der Spur auf Platz `slot`. `slot_of` liefert den Platz einer Spur, `None`
    /// fuer ein Ziel, das es nicht gibt.
    pub(crate) fn remember(
        &mut self,
        slot: usize,
        track: &PlanTrack,
        slot_of: impl Fn(usize) -> Option<usize>,
    ) {
        if let Some(out) = self.out.get_mut(slot) {
            *out = track.output.and_then(&slot_of).unwrap_or(MASTER);
        }
        let at = slot * MAX_SENDS;
        let Some(sends) = self.sends.get_mut(at..at + MAX_SENDS) else {
            return;
        };
        for (kept, send) in sends.iter_mut().zip(track.sends.iter()) {
            *kept = send.and_then(|s| Some((slot_of(s.target)?, s.pre_fader)));
        }
    }

    /// Ausgang des Platzes als Index im Plan, `None` fuer die Summe. `index_of` liefert den Index
    /// der Spur auf einem Platz, `None`, wenn dort keine Spur des Plans liegt.
    pub(crate) fn output(
        &self,
        slot: usize,
        index_of: impl Fn(usize) -> Option<usize>,
    ) -> Option<usize> {
        self.out.get(slot).and_then(|&s| index_of(s))
    }

    /// Sends des Platzes mit Zielen als Index im Plan.
    pub(crate) fn sends(
        &self,
        slot: usize,
        index_of: impl Fn(usize) -> Option<usize>,
    ) -> [Option<(usize, bool)>; MAX_SENDS] {
        std::array::from_fn(|k| {
            let (target, pre) = self.sends.get(slot * MAX_SENDS + k).copied().flatten()?;
            Some((index_of(target)?, pre))
        })
    }
}
