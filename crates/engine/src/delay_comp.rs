//! Latenzausgleich der Plan Spuren (ADR 0055).
//!
//! **Rechnung.** `A(i)` ist die Ankunft an Spur `i`: die groesste Latenz aller Wege, die in ihren
//! Bus fuehren (Ausgaenge und Sends), 0 ohne Eingang. Hinter ihrer Insert Kette ist das Signal
//! `O(i) = A(i) + Kette(i)` alt. Der eigene Inhalt eines Busses wird vor der Summe um `A(i)`
//! verzoegert, jede Kante nach `b` um `A(b) - O(i)`, jede Kante in die Summe um `M - O(i)`, mit
//! `M` als laengstem Weg. So treffen an jeder Summe alle Signale gleich alt ein.
//!
//! **Leitungen.** Je Spur gibt es eine Leitung fuer den eigenen Inhalt, eine hinter dem Fader
//! (Ausgang und Post Sends) und eine davor (Pre Sends). Sie gehoeren zur Nummer der Insert Kette
//! und nicht zum Index im Plan: ein neuer Plan mit anderer Reihenfolge behaelt so die Signale.
//! Alles wird beim Anlegen reserviert.
//!
//! **Uebergaenge.** Aendert sich die Latenz einer Kette, schalten die Abgriffe erst um, wenn die
//! Aenderung an ihrer Stelle ankommt: nach der Latenz des neuen Effekts, hinter einem Weg, der
//! schon verzoegert, dazu dessen Verzoegerung. Eine neue Spur und ein neuer Send beginnen gleich
//! an ihrem Ziel. Weitere Ausgaenge von Plugins haben eigene Leitungen (`delay_taps`), sie zaehlen
//! mit der Latenz der Kette bis zu ihrem Platz. Ein Schluessel trifft vor seinem Platz auf dieselbe
//! Stelle des Songs: kommt die Quelle spaeter, wartet die Spur, sonst der Schluessel. Eine geloeschte Spur spielt aus, was in ihren Leitungen steckt (`delay_removed`).
//!
//! **Ohne latente Effekte** sind alle Verzoegerungen 0, [`Compensation::begin`] liefert `false`
//! und die Mischung geht den Weg ohne Leitungen: bitgleich und ohne messbare Kosten.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::delay_line::{Line, Tap};
use crate::delay_removed::{Exit, Removed};
use crate::delay_taps::TapDelays;
use crate::notes::NOTE_BLOCK;
use crate::plan::{MAX_SENDS, Plan, PlanKey};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Groesste Verzoegerung je Leitung in Frames (rund 170 ms bei 48 kHz, acht
/// Rauschunterdrueckungen in Reihe). Ein groesserer Unterschied wird nur bis hierhin
/// ausgeglichen und gemeldet ([`LatencyReader::saturated`]).
pub const MAX_COMPENSATION_FRAMES: usize = 8192;

#[derive(Debug, Default)]
struct Cell {
    frames: AtomicU32,
    saturated: AtomicBool,
}

/// Lesezugriff auf die Latenz der Engine, fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone, Default)]
pub struct LatencyReader {
    cell: Arc<Cell>,
}

impl LatencyReader {
    /// Latenz des Ausgangs in Frames, wie `Engine::latency_samples` nach dem letzten Block.
    pub fn frames(&self) -> u32 {
        self.cell.frames.load(Ordering::Relaxed)
    }

    /// Ob ein Weg mehr als [`MAX_COMPENSATION_FRAMES`] braeuchte und deshalb nicht ganz
    /// ausgeglichen ist.
    pub fn saturated(&self) -> bool {
        self.cell.saturated.load(Ordering::Relaxed)
    }

    pub(crate) fn publish(&self, frames: usize, saturated: bool) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.cell.frames.store(frames, Ordering::Relaxed);
        self.cell.saturated.store(saturated, Ordering::Relaxed);
    }
}

/// Die Leitungen einer Stelle im Signalweg, eine je Platz (`PLAN_MIX_TRACKS`).
fn bank() -> Box<[Line]> {
    (0..PLAN_MIX_TRACKS)
        .map(|_| Line::new(MAX_COMPENSATION_FRAMES, NOTE_BLOCK))
        .collect()
}

/// Verzoegerungen, Leitungen und Abgriffe, gehoert dem Mixer (Audio Thread).
pub(crate) struct Compensation {
    content: Box<[Line]>,
    post: Box<[Line]>,
    pre: Box<[Line]>,
    /// Fuer das, was ohne Bus direkt in die Summe geht (Spuren ab `PLAN_MIX_TRACKS`).
    direct: Line,
    content_taps: Box<[Tap]>,
    out_taps: Box<[Tap]>,
    /// `MAX_SENDS` je Platz hintereinander.
    send_taps: Box<[Tap]>,
    direct_tap: Tap,
    /// Platz der Leitungen je Spur (Index im Plan), eine Anordnung aller Plaetze.
    slot: Box<[usize]>,
    /// Plaetze vor dem letzten Planwechsel.
    slot_was: Box<[usize]>,
    /// Je Spur der Index, den ihre Leitungen vor dem letzten [`Compensation::recompute`] hatten.
    from: Box<[usize]>,
    /// Umkehrung: je Index von davor der Index danach.
    to: Box<[usize]>,
    /// Plaetze, die eine Spur des Plans belegt, jetzt und vor dem letzten Planwechsel.
    used: Box<[bool]>,
    used_was: Box<[bool]>,
    /// Latenz der Kette je Platz beim letzten [`Compensation::recompute`].
    chain: Box<[usize]>,
    /// Weitere Ausgaenge von Plugins.
    cables: TapDelays,
    /// Schluessel, eine Leitung je Kabel.
    keys: TapDelays,
    /// Wege und Fahnen geloeschter Spuren.
    removed: Removed,
    /// Spuren des Plans, so weit sie ueber Busse laufen. Die geloeschten liegen dahinter.
    mixed: usize,
    /// Frames, bis die Abgriffe nach der letzten Aenderung einer Kette umschalten.
    wait: usize,
    arrival: Box<[usize]>,
    /// Ankunft ohne die Schluessel.
    sounding: Box<[usize]>,
    goal_content: Box<[usize]>,
    goal_out: Box<[usize]>,
    goal_send: Box<[usize]>,
    goal_direct: usize,
    /// Laengster Weg in die Summe in Frames.
    longest: usize,
    saturated: bool,
    /// Ob irgendein Ziel groesser als 0 ist.
    wanted: bool,
    /// Ob noch Abgriffe verzoegern.
    active: bool,
    /// Ob schon ein Stueck lief. Davor springen die Abgriffe auf ihr Ziel.
    started: bool,
    fade_len: u32,
}

impl Compensation {
    pub(crate) fn new(fade_len: u32) -> Self {
        let zero = || vec![0; PLAN_MIX_TRACKS].into_boxed_slice();
        let taps = |n: usize| vec![Tap::default(); n].into_boxed_slice();
        Self {
            content: bank(),
            post: bank(),
            pre: bank(),
            direct: Line::new(MAX_COMPENSATION_FRAMES, NOTE_BLOCK),
            content_taps: taps(PLAN_MIX_TRACKS),
            out_taps: taps(PLAN_MIX_TRACKS),
            send_taps: taps(PLAN_MIX_TRACKS * MAX_SENDS),
            direct_tap: Tap::default(),
            slot: (0..PLAN_MIX_TRACKS).collect(),
            slot_was: (0..PLAN_MIX_TRACKS).collect(),
            from: (0..PLAN_MIX_TRACKS).collect(),
            to: (0..PLAN_MIX_TRACKS).collect(),
            used: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            used_was: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            chain: zero(),
            cables: TapDelays::new(),
            keys: TapDelays::new(),
            removed: Removed::new(),
            mixed: 0,
            wait: 0,
            arrival: zero(),
            sounding: zero(),
            goal_content: zero(),
            goal_out: zero(),
            goal_send: vec![0; PLAN_MIX_TRACKS * MAX_SENDS].into_boxed_slice(),
            goal_direct: 0,
            longest: 0,
            saturated: false,
            wanted: false,
            active: false,
            started: false,
            fade_len,
        }
    }

    /// So alt ist das Signal am Eingang der Kette von Spur `i`. Mit `live` wartet sie nicht auf
    /// ihre Schluessel.
    pub(crate) fn arrival(&self, i: usize, live: bool) -> usize {
        let all = if live { &self.sounding } else { &self.arrival };
        all.get(i).copied().unwrap_or(0)
    }

    /// Laengster Weg durch die Plan Spuren in Frames.
    pub(crate) fn longest(&self) -> usize {
        self.longest
    }

    pub(crate) fn saturated(&self) -> bool {
        self.saturated
    }

    /// Rechnet alle Verzoegerungen aus `plan` neu. `latency(i)` ist die Latenz der Insert Kette
    /// der Spur `i`, `through(i, s)` nur die bis einschliesslich Platz `s`. Ohne Allokation.
    pub(crate) fn recompute(
        &mut self,
        plan: &Plan,
        latency: impl Fn(usize) -> usize,
        through: impl Fn(usize, usize) -> usize,
    ) {
        let mixed = plan.tracks.len().min(PLAN_MIX_TRACKS);
        let valid = plan.mix_order.len() == mixed;
        self.slot_was.copy_from_slice(&self.slot);
        self.used_was.copy_from_slice(&self.used);
        self.mixed = mixed;
        self.assign_slots(plan, mixed);
        for (from, slot) in self.from.iter_mut().zip(self.slot.iter()) {
            *from = self.slot_was.iter().position(|s| s == slot).unwrap_or(0);
        }
        for (now, &from) in self.from.iter().enumerate() {
            if let Some(to) = self.to.get_mut(from) {
                *to = now;
            }
        }
        self.arrival.fill(0);
        self.sounding.fill(0);
        // Latenz der Plaetze vor dem des Schluessels.
        let before = |k: &PlanKey| k.slot.checked_sub(1).map_or(0, |s| through(k.track, s));
        self.longest = 0;
        for pos in 0..mixed {
            let i = if valid {
                plan.mix_order.get(pos).copied().unwrap_or(pos)
            } else {
                pos
            };
            let Some(track) = plan.tracks.get(i) else {
                continue;
            };
            let start = self.arrival.get(i).copied().unwrap_or(0);
            let heard = self.sounding.get(i).copied().unwrap_or(0);
            let out = start + latency(i);
            let raise = |all: &mut [usize], to: usize, at: usize| {
                if let Some(a) = all.get_mut(to) {
                    *a = (*a).max(at);
                }
            };
            match track.output.filter(|&b| valid && b < mixed) {
                Some(b) => {
                    raise(&mut self.arrival, b, out);
                    raise(&mut self.sounding, b, heard + latency(i));
                }
                None => self.longest = self.longest.max(out),
            }
            for s in track.sends.iter().flatten() {
                if valid && s.target < mixed {
                    raise(&mut self.arrival, s.target, out);
                    raise(&mut self.sounding, s.target, heard + latency(i));
                }
            }
            // Ein weiterer Ausgang verlaesst die Kette hinter seinem Platz.
            for tap in plan.taps.iter().filter(|t| valid && t.track == i) {
                let part = through(i, tap.slot);
                raise(&mut self.arrival, tap.target, start + part);
                raise(&mut self.sounding, tap.target, heard + part);
            }
            for key in plan.keys.iter().filter(|k| valid && k.source == i) {
                raise(
                    &mut self.arrival,
                    key.track,
                    out.saturating_sub(before(key)),
                );
            }
        }
        let mut saturated = false;
        let mut wanted = false;
        let mut clamp = |frames: usize| {
            saturated |= frames > MAX_COMPENSATION_FRAMES;
            wanted |= frames > 0;
            frames.min(MAX_COMPENSATION_FRAMES)
        };
        let longest = self.longest;
        let arrival = &self.arrival;
        let (slot, removed) = (&self.slot, &self.removed);
        let (out_taps, send_taps) = (&self.out_taps, &self.send_taps);
        let at = |i: usize| arrival.get(i).copied().unwrap_or(0);
        for (i, ((content, out), sends)) in self
            .goal_content
            .iter_mut()
            .zip(self.goal_out.iter_mut())
            .zip(self.goal_send.chunks_mut(MAX_SENDS))
            .enumerate()
        {
            let track = plan.tracks.get(i).filter(|_| i < mixed);
            // Eine Spur, die der Plan nicht kennt (Monitoring), geht ohne Kette in die Summe.
            let Some(track) = track else {
                *content = 0;
                // Eine geloeschte Spur spielt mit ihren Verzoegerungen aus.
                let s = slot.get(i).copied().unwrap_or(0);
                if i >= mixed && removed.draining(s) {
                    *out = out_taps.get(s).map_or(0, Tap::target);
                    for (k, goal) in sends.iter_mut().enumerate() {
                        *goal = send_taps.get(s * MAX_SENDS + k).map_or(0, Tap::target);
                    }
                    continue;
                }
                *out = clamp(longest);
                sends.fill(0);
                continue;
            };
            let own = at(i) + latency(i);
            *content = clamp(at(i));
            *out = clamp(match track.output.filter(|&b| valid && b < mixed) {
                Some(b) => at(b).saturating_sub(own),
                None => longest.saturating_sub(own),
            });
            for (goal, send) in sends.iter_mut().zip(track.sends.iter()) {
                *goal = match send {
                    Some(s) if valid && s.target < mixed => clamp(at(s.target).saturating_sub(own)),
                    _ => 0,
                };
            }
        }
        for tap in plan.taps.iter().filter(|_| valid) {
            clamp(at(tap.target).saturating_sub(at(tap.track) + through(tap.track, tap.slot)));
        }
        let key_delay = |k: &PlanKey| {
            (at(k.track) + before(k)).saturating_sub(at(k.source) + latency(k.source))
        };
        for key in plan.keys.iter().filter(|_| valid) {
            clamp(key_delay(key));
        }
        let place = |i: usize| slot.get(i).copied().unwrap_or(0);
        self.keys
            .assign(if valid { plan.keys.len() } else { 0 }, |k| {
                let key = plan.keys.get(k)?;
                let id = (place(key.source), key.slot, 0, place(key.track));
                Some((id, key_delay(key).min(MAX_COMPENSATION_FRAMES)))
            });
        self.cables
            .assign(if valid { plan.taps.len() } else { 0 }, |k| {
                let t = plan.taps.get(k)?;
                let own = at(t.track) + through(t.track, t.slot);
                let goal = at(t.target).saturating_sub(own);
                let id = (place(t.track), t.slot, t.output, place(t.target));
                Some((id, goal.min(MAX_COMPENSATION_FRAMES)))
            });
        self.goal_direct = clamp(longest);
        self.saturated = saturated;
        self.wanted = wanted;
        self.follow_chains(mixed, &latency);
        self.start_new(plan, mixed);
    }

    /// Merkt, wie lange die Abgriffe nach einer geaenderten Kette warten: bis ein neuer Effekt
    /// Signal liefert, und hinter einem schon verzoegerten Weg, bis die Aenderung dort ankommt.
    fn follow_chains(&mut self, mixed: usize, latency: &impl Fn(usize) -> usize) {
        for i in 0..mixed {
            let s = self.slot_of(i);
            let known = self.used_was.get(s).copied().unwrap_or(false);
            let Some(kept) = self.chain.get_mut(s) else {
                continue;
            };
            let now = latency(i);
            let old = if known { *kept } else { 0 };
            *kept = now;
            if now == old {
                continue;
            }
            let path = if known {
                self.out_taps.get(s).map_or(0, Tap::current)
            } else {
                0
            };
            let wait = match now.checked_sub(old) {
                // Die Ueberblendung der Kette liegt ganz vor der des Abgriffs.
                Some(added) => added.max(path + added.min(self.fade_len as usize)),
                None => path,
            };
            self.wait = self.wait.max(wait);
        }
    }

    /// Eine neue Spur und ein neuer Send haben nichts Gehoertes: ihre Abgriffe beginnen am Ziel.
    fn start_new(&mut self, plan: &Plan, mixed: usize) {
        for (i, track) in plan.tracks.iter().enumerate().take(mixed) {
            let s = self.slot_of(i);
            let new_track = !self.used_was.get(s).copied().unwrap_or(false);
            if self.started {
                if new_track {
                    if let (Some(tap), Some(&goal)) =
                        (self.content_taps.get_mut(s), self.goal_content.get(i))
                    {
                        tap.snap(goal);
                    }
                    if let (Some(tap), Some(&goal)) =
                        (self.out_taps.get_mut(s), self.goal_out.get(i))
                    {
                        tap.snap(goal);
                    }
                }
                for (k, send) in track.sends.iter().enumerate() {
                    if send.is_some()
                        && (new_track || !self.removed.had_send(s, k))
                        && let (Some(tap), Some(&goal)) = (
                            self.send_taps.get_mut(s * MAX_SENDS + k),
                            self.goal_send.get(i * MAX_SENDS + k),
                        )
                    {
                        tap.snap(goal);
                    }
                }
            }
            let slot = &self.slot;
            self.removed.remember(s, track, |t| {
                (t < mixed).then(|| slot.get(t).copied()).flatten()
            });
        }
    }

    /// Index der Spur des Plans auf Platz `s`.
    fn index_of(&self, s: usize) -> Option<usize> {
        self.slot.iter().take(self.mixed).position(|&x| x == s)
    }

    /// Die Indizes hinter dem Plan, auf denen geloeschte Spuren ausspielen koennen.
    pub(crate) fn removed_range(&self) -> std::ops::Range<usize> {
        self.mixed..PLAN_MIX_TRACKS
    }

    /// Ob auf Index `i` eine geloeschte Spur ausspielt.
    pub(crate) fn is_removed(&self, i: usize) -> bool {
        i >= self.mixed && self.removed.draining(self.slot_of(i))
    }

    /// Ausgang der geloeschten Spur auf Index `i`.
    pub(crate) fn removed_output(&self, i: usize) -> Exit {
        self.removed.output(
            self.slot_of(i),
            |s| self.index_of(s),
            |s| {
                self.removed_range()
                    .find(|&g| self.slot_of(g) == s && self.removed.draining(s))
            },
        )
    }

    /// Verbleibende Frames der Ausblendung auf Index `i`, danach um `n` weniger.
    pub(crate) fn take_fade(&mut self, i: usize, n: usize) -> u32 {
        self.removed.take_fade(self.slot_of(i), n)
    }

    /// Sends der geloeschten Spur auf Index `i`: Ziel und Abgriff vor dem Fader.
    pub(crate) fn removed_sends(&self, i: usize) -> [Option<(usize, bool)>; MAX_SENDS] {
        self.removed.sends(self.slot_of(i), |s| self.index_of(s))
    }

    /// Die geloeschte Spur auf Index `i` ist ausgespielt.
    pub(crate) fn finish_removed(&mut self, i: usize) {
        let s = self.slot_of(i);
        self.removed.set_draining(s, false);
        self.removed.lose_target(s);
        self.reset_slot(s);
    }

    /// Ob die Leitungen des Platzes noch Signal tragen, das ein Abgriff verzoegert liest.
    fn holds(&self, s: usize) -> bool {
        let filled = |bank: &[Line]| bank.get(s).is_some_and(|l| l.filled() > 0);
        let out = self.out_taps.get(s).is_some_and(Tap::busy);
        let sends = self
            .send_taps
            .get(s * MAX_SENDS..(s + 1) * MAX_SENDS)
            .is_some_and(|t| t.iter().any(Tap::busy));
        (filled(&self.post) || filled(&self.pre)) && (out || sends)
    }

    /// Legt Werte je Spur (`stride` je Spur hintereinander) nach einem Planwechsel so um, dass
    /// sie ihren Leitungen folgen, `was` ist gleich gross. Sonst wirkte die Rampe einer anderen
    /// Spur auf das Signal und knackte verzoegert aus der Leitung. Ohne Latenzausgleich bleibt
    /// alles, wie es ist.
    pub(crate) fn follow<T: Copy>(&self, values: &mut [T], was: &mut [T], stride: usize) {
        if (!self.wanted && !self.active) || values.len() != was.len() || stride == 0 {
            return;
        }
        was.copy_from_slice(values);
        for (now, &from) in values.chunks_mut(stride).zip(self.from.iter()) {
            if let Some(old) = was.get(from * stride..from * stride + now.len()) {
                now.copy_from_slice(old);
            }
        }
    }

    /// Wohin der Inhalt gehoert, den der alte Plan fuer seinen Index `old` liefert (Ausblendung
    /// beim Planwechsel): zur selben Spur im neuen Plan, bei einer geloeschten dorthin, wo sie
    /// ausspielt. So liegt die Ausblendung in der Leitung genau hinter dem, was schon drin ist.
    /// Ohne Latenzausgleich bleibt der Index.
    pub(crate) fn moved_to(&self, old: usize) -> usize {
        if !self.wanted && !self.active {
            return old;
        }
        self.to.get(old).copied().unwrap_or(old)
    }

    /// Verteilt die Plaetze der Leitungen: eine Spur mit Insert Kette nimmt deren Nummer, die
    /// anderen die uebrigen. Ein Platz, den eine Spur neu belegt, beginnt leer. Die Plaetze
    /// geloeschter Spuren mit Signal in den Leitungen kommen direkt hinter den Plan.
    fn assign_slots(&mut self, plan: &Plan, mixed: usize) {
        let mut taken = [false; PLAN_MIX_TRACKS];
        let mut placed = [false; PLAN_MIX_TRACKS];
        for (i, t) in plan.tracks.iter().enumerate().take(mixed) {
            if let Some(c) = t.inserts
                && taken.get(c) == Some(&false)
                && let (Some(slot), Some(done), Some(used)) =
                    (self.slot.get_mut(i), placed.get_mut(i), taken.get_mut(c))
            {
                *slot = c;
                *done = true;
                *used = true;
            }
        }
        let mut free = 0;
        // Der eigene Index, wenn er frei ist, sonst der naechste freie Platz.
        let mut pick = |i: usize, taken: &mut [bool; PLAN_MIX_TRACKS]| {
            let at = if taken.get(i) == Some(&false) {
                i
            } else {
                while taken.get(free) == Some(&true) {
                    free += 1;
                }
                free
            };
            if let Some(used) = taken.get_mut(at) {
                *used = true;
            }
            at
        };
        for (i, (slot, &done)) in self
            .slot
            .iter_mut()
            .zip(placed.iter())
            .enumerate()
            .take(mixed)
        {
            if !done {
                *slot = pick(i, &mut taken);
            }
        }
        for (used, &now) in self.used.iter_mut().zip(taken.iter()) {
            *used = now;
        }
        // Uebernimmt eine Spur des Plans den Platz einer ausspielenden, ist diese als Ziel weg.
        for (s, &planned) in taken.iter().enumerate() {
            if planned && self.removed.draining(s) {
                self.removed.lose_target(s);
            }
        }
        let vanished = |s: usize| {
            !taken.get(s).copied().unwrap_or(true)
                && (self.used_was.get(s).copied().unwrap_or(false) || self.removed.draining(s))
        };
        let mut gone: [bool; PLAN_MIX_TRACKS] =
            std::array::from_fn(|s| vanished(s) && self.holds(s));
        let depth = self.removed.keep_targets(&mut gone, vanished);
        for (s, &gone) in gone.iter().enumerate() {
            self.removed.set_draining(s, gone);
        }
        // Quellen vor ihren Zielen: so liegt ihr Signal im Bus, bevor das Ziel ihn ausspielt.
        let mut next = mixed;
        let deepest = depth.iter().copied().max().unwrap_or(0);
        for level in (0..=deepest).rev() {
            for (s, (&gone, &at)) in gone.iter().zip(depth.iter()).enumerate() {
                if gone
                    && at == level
                    && let (Some(slot), Some(used)) = (self.slot.get_mut(next), taken.get_mut(s))
                {
                    *slot = s;
                    *used = true;
                    next += 1;
                }
            }
        }
        for (i, slot) in self.slot.iter_mut().enumerate().skip(next) {
            *slot = pick(i, &mut taken);
        }
        for s in 0..PLAN_MIX_TRACKS {
            let now = self.used.get(s).copied().unwrap_or(false);
            let new = now && !self.used_was.get(s).copied().unwrap_or(false);
            if new || (!now && !self.removed.draining(s)) {
                self.reset_slot(s);
            }
        }
    }

    /// Leert die Leitungen eines Platzes und stellt seine Abgriffe auf 0.
    fn reset_slot(&mut self, slot: usize) {
        for bank in [&mut self.content, &mut self.post, &mut self.pre] {
            if let Some(line) = bank.get_mut(slot) {
                line.clear();
            }
        }
        for tap in [self.content_taps.get_mut(slot), self.out_taps.get_mut(slot)]
            .into_iter()
            .flatten()
        {
            tap.snap(0);
        }
        if let Some(sends) = self
            .send_taps
            .get_mut(slot * MAX_SENDS..(slot + 1) * MAX_SENDS)
        {
            sends.iter_mut().for_each(|tap| tap.snap(0));
        }
    }

    /// Stellt die Abgriffe der ersten `span` Spuren auf ihre Ziele ein, `pre(i, k)` sagt, ob der
    /// Send vor dem Fader abgreift (`None` fuer einen freien Platz). Eine Spur mit `live(i)` wartet
    /// hinter ihrer Kette auf niemanden (Mithoeren mit 0 ms, ADR 0074). `false`, wenn nichts zu
    /// verzoegern ist: dann gehen alle Wege ohne Leitungen.
    pub(crate) fn begin(
        &mut self,
        span: usize,
        frames: usize,
        pre: impl Fn(usize, usize) -> Option<bool>,
        live: impl Fn(usize) -> bool,
    ) -> bool {
        let started = std::mem::replace(&mut self.started, true);
        // `wait` ist eine Frist: sie gilt auch fuer Ziele, die ein Abgriff erst spaeter bekommt
        // (nach seiner Ueberblendung, durch einen weiteren Planwechsel).
        let wait = self.wait;
        self.wait = wait.saturating_sub(frames);
        if !self.wanted && !self.active {
            return false;
        }
        let set = |tap: &mut Tap, goal: usize, filled: usize| {
            if started {
                tap.retarget(goal, filled, wait);
            } else {
                tap.snap(goal);
            }
        };
        let mut busy = false;
        set(&mut self.direct_tap, self.goal_direct, self.direct.filled());
        busy |= self.direct_tap.busy();
        busy |= self.removed_range().any(|i| self.is_removed(i));
        for i in 0..span.min(PLAN_MIX_TRACKS) {
            // Geloeschte Spuren behalten ihre Verzoegerungen.
            if self.is_removed(i) {
                continue;
            }
            let slot = self.slot_of(i);
            let live = live(i);
            if let (Some(tap), Some(&goal), Some(line)) = (
                self.content_taps.get_mut(slot),
                if live {
                    self.sounding.get(i)
                } else {
                    self.goal_content.get(i)
                },
                self.content.get(slot),
            ) {
                let goal = goal.min(MAX_COMPENSATION_FRAMES);
                set(tap, goal, line.filled());
                busy |= tap.busy();
            }
            if let (Some(tap), Some(&goal), Some(line)) = (
                self.out_taps.get_mut(slot),
                self.goal_out.get(i),
                self.post.get(slot),
            ) {
                set(tap, if live { 0 } else { goal }, line.filled());
                busy |= tap.busy();
            }
            for k in 0..MAX_SENDS {
                let Some(tap) = self.send_taps.get_mut(slot * MAX_SENDS + k) else {
                    continue;
                };
                let Some(is_pre) = pre(i, k) else {
                    tap.snap(0);
                    continue;
                };
                let line = if is_pre { &self.pre } else { &self.post };
                if let (Some(&goal), Some(line)) =
                    (self.goal_send.get(i * MAX_SENDS + k), line.get(slot))
                {
                    set(tap, if live { 0 } else { goal }, line.filled());
                    busy |= tap.busy();
                }
            }
        }
        busy |= self.cables.begin(set);
        busy |= self.keys.begin(set);
        // Zurueck auf 0 und verklungen: die Leitungen vergessen ihren Inhalt.
        if self.active && !busy {
            self.direct.clear();
            for bank in [&mut self.content, &mut self.post, &mut self.pre] {
                bank.iter_mut().for_each(Line::clear);
            }
            self.cables.clear();
            self.keys.clear();
        }
        self.active = busy;
        busy
    }

    /// Ob in der Leitung des Abgriffs `k` im Plan noch etwas steckt, siehe [`TapDelays::holds`].
    pub(crate) fn cable_holds(&mut self, k: usize) -> bool {
        self.cables.holds(k)
    }

    /// Schickt ein Stueck des Abgriffs `k` im Plan durch seine Leitung, siehe [`TapDelays::run`].
    pub(crate) fn run_cable(
        &mut self,
        k: usize,
        signal: Option<(&[f32], &[f32])>,
        n: usize,
        sink: impl FnMut(usize, f32, f32),
    ) -> bool {
        self.cables.run(k, signal, n, self.fade_len, sink)
    }

    /// Schickt ein Stueck des Schluessels `k` im Plan durch seine Leitung nach `sink`, ohne
    /// `signal` Stille. `false`, wenn nichts mehr kommt.
    pub(crate) fn run_key(
        &mut self,
        k: usize,
        signal: Option<(&[f32], &[f32])>,
        n: usize,
        sink: impl FnMut(usize, f32, f32),
    ) -> bool {
        if signal.is_none() && !self.keys.holds(k) {
            return false;
        }
        self.keys.run(k, signal, n, self.fade_len, sink)
    }

    fn slot_of(&self, track: usize) -> usize {
        self.slot.get(track).copied().unwrap_or(0)
    }

    /// Verzoegert, was schon direkt in der Summe liegt, an Ort und Stelle.
    pub(crate) fn delay_direct(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.direct_tap.busy() {
            self.direct.clear();
            return;
        }
        let n = left.len().min(right.len());
        self.direct.write(left, right);
        self.direct_tap
            .read(&self.direct, n, self.fade_len, |k, l, r| {
                if let (Some(dl), Some(dr)) = (left.get_mut(k), right.get_mut(k)) {
                    *dl = l;
                    *dr = r;
                }
            });
    }

    /// Verzoegert den eigenen Inhalt der Spur an Ort und Stelle. `used` sagt, ob der Bus Signal
    /// hat, sonst gilt sein Inhalt als Stille. Liefert `true`, wenn der Bus jetzt das
    /// verzoegerte Signal traegt.
    pub(crate) fn delay_content(
        &mut self,
        track: usize,
        left: &mut [f32],
        right: &mut [f32],
        used: bool,
    ) -> bool {
        let slot = self.slot_of(track);
        let (Some(line), Some(tap)) = (self.content.get_mut(slot), self.content_taps.get_mut(slot))
        else {
            return false;
        };
        if !tap.busy() {
            line.clear();
            return false;
        }
        let n = left.len().min(right.len());
        if used {
            line.write(left, right);
        } else if !line.drain(n, tap.reach()) {
            tap.snap(tap.target());
            return false;
        }
        tap.read(line, n, self.fade_len, |k, l, r| {
            if let (Some(dl), Some(dr)) = (left.get_mut(k), right.get_mut(k)) {
                *dl = l;
                *dr = r;
            }
        });
        true
    }

    /// Schreibt das Signal vor (`pre`) oder hinter dem Fader in seine Leitung, `None` ist Stille
    /// von `n` Frames. Liefert, wie die Abgriffe dahinter zu bedienen sind.
    pub(crate) fn feed(
        &mut self,
        track: usize,
        pre: bool,
        sends: impl Fn(usize) -> Option<bool>,
        signal: Option<(&[f32], &[f32])>,
        n: usize,
    ) -> Feed {
        let slot = self.slot_of(track);
        let mut reach = 0;
        if !pre && let Some(tap) = self.out_taps.get(slot) {
            reach = tap.reach();
        }
        for k in 0..MAX_SENDS {
            // Beide Leitungen halten die Vorgeschichte fuer alle Sends: wechselt einer den
            // Abgriff, hat er sie sofort.
            if sends(k).is_some()
                && let Some(tap) = self.send_taps.get(slot * MAX_SENDS + k)
            {
                reach = reach.max(tap.reach());
            }
        }
        let direct = if signal.is_some() {
            Feed::Direct
        } else {
            Feed::Nothing
        };
        let bank = if pre { &mut self.pre } else { &mut self.post };
        let Some(line) = bank.get_mut(slot) else {
            return direct;
        };
        if reach == 0 {
            line.clear();
            return direct;
        }
        match signal {
            Some((l, r)) => {
                line.write(l, r);
                Feed::Delayed
            }
            None if line.drain(n, reach) => Feed::Delayed,
            None => Feed::Nothing,
        }
    }

    /// Liest den Ausgang der Spur aus der Leitung hinter dem Fader, nach [`Feed::Delayed`].
    pub(crate) fn read_out(&mut self, track: usize, n: usize, sink: impl FnMut(usize, f32, f32)) {
        let slot = self.slot_of(track);
        if let (Some(tap), Some(line)) = (self.out_taps.get_mut(slot), self.post.get(slot)) {
            tap.read(line, n, self.fade_len, sink);
        }
    }

    /// Liest den Send `k` der Spur aus der Leitung seines Abgriffs, nach [`Feed::Delayed`].
    /// Frames vor dem Anfang der Leitung bleiben weg: die Rampe des Pegels wartet auf das Signal.
    pub(crate) fn read_send(
        &mut self,
        track: usize,
        k: usize,
        pre: bool,
        n: usize,
        mut sink: impl FnMut(usize, f32, f32),
    ) {
        let slot = self.slot_of(track);
        let bank = if pre { &self.pre } else { &self.post };
        if let (Some(tap), Some(line)) =
            (self.send_taps.get_mut(slot * MAX_SENDS + k), bank.get(slot))
        {
            let heard = line.filled().saturating_sub(tap.current());
            let silent = n.saturating_sub(heard);
            tap.read(line, n, self.fade_len, |f, l, r| {
                if f >= silent {
                    sink(f, l, r);
                }
            });
        }
    }

    /// Ein Send, der still ist, springt auf sein Ziel: es gibt nichts zu ueberblenden.
    pub(crate) fn snap_send(&mut self, track: usize, k: usize) {
        let slot = self.slot_of(track);
        let goal = self.goal_send.get(track * MAX_SENDS + k).copied();
        if let (Some(tap), Some(goal)) = (self.send_taps.get_mut(slot * MAX_SENDS + k), goal) {
            tap.snap(goal);
        }
    }

    /// Die Spur ist still und ihre Leitungen sind leer: die Abgriffe springen auf ihr Ziel.
    pub(crate) fn snap_track(&mut self, track: usize) {
        let slot = self.slot_of(track);
        let goal = self.goal_out.get(track).copied().unwrap_or(0);
        if self.post.get(slot).is_some_and(|l| l.filled() == 0)
            && let Some(tap) = self.out_taps.get_mut(slot)
        {
            tap.snap(goal);
        }
    }
}

/// Wie die Abgriffe einer Leitung zu bedienen sind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Feed {
    /// Nichts verzoegert: die Wege nehmen das Signal selbst.
    Direct,
    /// Die Wege lesen aus der Leitung.
    Delayed,
    /// Kein Signal und nichts mehr in der Leitung.
    Nothing,
}
