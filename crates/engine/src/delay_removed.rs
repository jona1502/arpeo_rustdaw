//! Geloeschte Spuren im Latenzausgleich (ADR 0055).
//!
//! Verschwindet eine Spur aus dem Plan, steckt in ihren Leitungen noch bis zu einer Verzoegerung
//! lang Signal, das niemand gehoert hat. Ihre Leitungen und Abgriffe bleiben deshalb, bis es
//! ausgespielt ist, auf einem Index hinter den Spuren des Plans und mit dem Weg, den die Spur
//! zuletzt hatte. Ein Send in einen Bus, den es nicht mehr gibt, entfaellt. Ist das Ziel des
//! Ausgangs selbst geloescht (Gruppe samt Mitglied), spielt es mit aus: der Ausgang blendet ueber
//! dessen Fader kurz aus. An der Gruppe vorbei in die Summe geht nichts, das waere lauter als
//! vorher.
//!
//! Wege stehen hier als Plaetze und nicht als Index, sie ueberleben so einen Planwechsel.

use crate::engine::PLAN_FADE_FRAMES;
use crate::plan::{MAX_SENDS, PlanTrack};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Kein Ziel: der Ausgang geht in die Summe.
const MASTER: usize = usize::MAX;
/// Das Ziel gibt es nicht mehr und sein Platz ist vergeben: der Ausgang entfaellt.
const LOST: usize = usize::MAX - 1;

/// Wohin der Ausgang einer geloeschten Spur geht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    Master,
    /// Index einer Spur des Plans.
    Bus(usize),
    /// Index eines selbst geloeschten Ziels, der Ausgang blendet dorthin aus.
    Fading(usize),
    Dropped,
}

/// Weg und Zustand je Platz, beim Anlegen reserviert.
pub(crate) struct Removed {
    /// Ob der Platz noch die Fahne einer geloeschten Spur ausspielt.
    draining: Box<[bool]>,
    /// Platz des Ausgangsziels.
    out: Box<[usize]>,
    /// `MAX_SENDS` je Platz: Platz des Ziels und ob der Send vor dem Fader abgreift.
    sends: Box<[Option<(usize, bool)>]>,
    /// Verbleibende Frames der Ausblendung in ein geloeschtes Ziel.
    fade: Box<[u32]>,
}

impl Removed {
    pub(crate) fn new() -> Self {
        Self {
            draining: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            out: vec![MASTER; PLAN_MIX_TRACKS].into_boxed_slice(),
            sends: vec![None; PLAN_MIX_TRACKS * MAX_SENDS].into_boxed_slice(),
            fade: vec![0; PLAN_MIX_TRACKS].into_boxed_slice(),
        }
    }

    pub(crate) fn draining(&self, slot: usize) -> bool {
        self.draining.get(slot).copied().unwrap_or(false)
    }

    pub(crate) fn set_draining(&mut self, slot: usize, on: bool) {
        if let Some(d) = self.draining.get_mut(slot) {
            if on
                && !*d
                && let Some(f) = self.fade.get_mut(slot)
            {
                *f = PLAN_FADE_FRAMES;
            }
            *d = on;
        }
    }

    /// Verbleibende Frames der Ausblendung, danach um `n` weniger.
    pub(crate) fn take_fade(&mut self, slot: usize, n: usize) -> u32 {
        self.fade.get_mut(slot).map_or(0, |f| {
            let left = *f;
            *f = left.saturating_sub(n as u32);
            left
        })
    }

    /// Der Platz `target` gehoert nicht mehr dem Ziel: Ausgaenge dorthin entfallen.
    pub(crate) fn lose_target(&mut self, target: usize) {
        self.out
            .iter_mut()
            .filter(|out| **out == target)
            .for_each(|out| *out = LOST);
    }

    /// Nimmt in `gone` auch die Ziele der ausspielenden Plaetze auf, die `vanished` sind.
    /// Liefert je Platz, wie viele solche Ziele hinter ihm liegen: die Quellen mit dem hoechsten
    /// Wert muessen zuerst gemischt werden.
    pub(crate) fn keep_targets(
        &self,
        gone: &mut [bool; PLAN_MIX_TRACKS],
        vanished: impl Fn(usize) -> bool,
    ) -> [usize; PLAN_MIX_TRACKS] {
        let next = |s: usize| {
            self.out
                .get(s)
                .copied()
                .filter(|&t| t < PLAN_MIX_TRACKS && t != s)
        };
        for s in 0..PLAN_MIX_TRACKS {
            if !gone.get(s).copied().unwrap_or(false) {
                continue;
            }
            let mut at = s;
            while let Some(t) = next(at)
                && vanished(t)
                && let Some(g) = gone.get_mut(t)
                && !*g
            {
                *g = true;
                at = t;
            }
        }
        std::array::from_fn(|s| {
            let (mut at, mut depth) = (s, 0);
            // Die Schranke haelt auch einen Kreis aus alten Wegen auf.
            while depth < PLAN_MIX_TRACKS
                && let Some(t) = next(at)
                && gone.get(t).copied().unwrap_or(false)
            {
                at = t;
                depth += 1;
            }
            depth
        })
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

    /// Ausgang des Platzes. `planned` liefert den Index der Spur des Plans auf einem Platz,
    /// `draining` den Index, auf dem ein geloeschter Platz ausspielt.
    pub(crate) fn output(
        &self,
        slot: usize,
        planned: impl Fn(usize) -> Option<usize>,
        draining: impl Fn(usize) -> Option<usize>,
    ) -> Exit {
        match self.out.get(slot).copied() {
            Some(MASTER) => Exit::Master,
            Some(t) => planned(t)
                .map(Exit::Bus)
                .or_else(|| draining(t).map(Exit::Fading))
                .unwrap_or(Exit::Dropped),
            None => Exit::Dropped,
        }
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
