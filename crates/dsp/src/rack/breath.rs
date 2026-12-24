//! Atemgeraeusche zwischen den Worten einer Stimme senken.
//!
//! Das Signal laeuft 3,5 ms verzoegert durch, die Erkennung hoert den unverzoegerten Eingang. Alle
//! 5 ms prueft sie:
//!
//! * Pegel: Atem liegt deutlich unter der Stimme. Bezug ist der Pegel der letzten stimmhaften
//!   Stellen. Bevor eine Stimme zu hoeren war, geschieht nichts.
//! * Einsatz: Seit dem letzten Vokal war es schon einmal deutlich leiser. Gleichmaessiges
//!   Rauschen eines Raums und ausklingender Hall erfuellen das nicht.
//! * Rauschanteil: Die normierte Autokorrelation im Bereich der Stimmlagen (80 bis 400 Hz) ist
//!   bei Vokalen nahe 1 und bei Atem klein.
//! * Spektrum: Atem hat seine Leistung unter etwa 4 kHz. Zischlaute wie s und f liegen darueber
//!   oder reichen gleichmaessig bis ganz nach oben.
//!
//! Erst was all das 160 ms lang erfuellt, gilt als Atem. Laute wie h, ch und sch sind kuerzer und
//! bleiben deshalb ganz. Nach einer Pause genuegen 100 ms, wenn das Geraeusch auch dumpfer als ein
//! sch ist, denn ein ach folgt nie auf eine Pause. So viel vom Anfang eines Atems bleibt stehen,
//! dann senkt der Fade den Rest. Was laenger als 1,2 s anhaelt, ist kein Atem, sondern der Raum,
//! und wird wieder geoeffnet.
//!
//! Waehrend der Absenkung vergleicht ein schneller Pruefer dreimal je ms Mitten und Hoehen mit dem
//! Atem. Springt eines davon nach oben, beginnt ein Laut. Bis er am Ausgang ankommt, ist der Fade
//! wieder offen, dafuer sind die 3,5 ms da.
//!
//! Empfindl. weitet den Bereich des Pegels und die Grenze des Rauschanteils, Schutz verschiebt die
//! Grenze zu den Zischlauten. Nur Atem gibt aus, was sonst wegfaellt, zum Einstellen.
//!
//! Grenzen: gedacht fuer eine einzelne, trockene Stimme. Atem vor dem ersten Ton und kurzes
//! Schnappen unter 160 ms bleiben stehen, ebenso Atem, der ohne jede Luecke am Vokal klebt.
//! Gefluesterte Worte sind von Atem nicht zu unterscheiden.

use super::amp::clean_input;
use super::util::{Knobs, Steps, aim, db_gain, smoothstep, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};
use std::f32::consts::FRAC_1_SQRT_2;

const SENSITIVITY: usize = 0;
const DEPTH: usize = 1;
const FADE: usize = 2;
const PROTECT: usize = 3;
const LISTEN: usize = 4;

/// Regler von [`Breath`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 5] = [
    Param::percent("Empfindl.", 0.5),
    Param::linear("Absenkung", (0.0, 40.0), 14.0, Unit::Db),
    Param::log("Fade", (5.0, 100.0), 20.0, Unit::Ms),
    Param::percent("Schutz", 0.5),
    Param::toggle("Nur Atem", false),
];

/// Abstand zweier Pruefungen in Sekunden.
const HOP_SECS: f32 = 0.005;
/// Vorausschau in Sekunden und damit Latenz.
const LOOK_SECS: f32 = 0.003_5;
/// So viele Pruefungen muss ein Atem dauern, 160 ms, und so viele hoechstens, 1,2 s.
const CONFIRM: u32 = 32;
/// Nach einer Pause von `PAUSE` Pruefungen genuegen weniger, 100 ms, wenn die Hoehen um mindestens
/// `DULL_DB` unter den Mitten liegen.
const CONFIRM_PAUSE: u32 = 20;
const PAUSE: u32 = 6;
const DULL_DB: f32 = -9.0;
/// So nah an der leisesten Stelle gilt eine Stelle als Pause, in dB.
const PAUSE_DB: f32 = 6.0;
const LONGEST: u32 = 240;
/// So viele Pruefungen in Folge duerfen in einem Atem danebenliegen.
const SLIPS: u32 = 2;
/// Ein Laut beginnt, wenn Mitten oder Hoehen so viel lauter werden als der Atem, in dB. Gemittelt
/// wird dafuer ueber diese Zeit, der Atem selbst ueber die laengere.
const ONSET_DB: f32 = 8.0;
const ONSET_SECS: f32 = 0.000_7;
const NORM_SECS: f32 = 0.040;
/// Nach einem Einsatz, der keiner war, muessen so viele Pruefungen in Folge wieder Atem sein.
const AGAIN: u32 = 12;
/// So viel muss ein Atem ueber der leisesten Stelle seit dem letzten Vokal liegen, in dB.
const RISE_DB: f32 = 9.0;
/// So viel muss er ueber einem erkannten Raumrauschen liegen, und so schnell sinkt dessen
/// gemerkter Pegel je Pruefung.
const OVER_ROOM_DB: f32 = 6.0;
const ROOM_FALL_DB: f32 = 0.005;
/// Dauer des Oeffnens in Sekunden.
const OPEN_SECS: f32 = 0.001_7;
/// Bandgrenzen fuer den Vergleich im Spektrum in Hz.
const MID_HZ: (f32, f32) = (300.0, 3_000.0);
const HIGH_HZ: f32 = 4_500.0;
/// Rate, mit der die Autokorrelation etwa rechnet, ihr Fenster und die Stimmlagen.
const SLOW_RATE: f32 = 8_000.0;
const SLOW_CUTOFF: f32 = 2_500.0;
const WINDOW_SECS: f32 = 0.020;
const PITCH_HZ: (f32, f32) = (80.0, 400.0);
/// Ab dieser Korrelation zaehlt eine Stelle als Stimme und stellt den Bezug.
const VOICED: f32 = 0.75;
const LEARN_SECS: f32 = 0.150;
/// So viele stimmhafte Pruefungen in Folge braucht es fuer die erste Stimme.
const FIRST_VOICE: u32 = 8;
/// Leiser ist kein Atem, sondern Grundrauschen oder Stille.
const SILENCE_DB: f32 = -95.0;

fn power_db(power: f32) -> f32 {
    10.0 * power.max(1e-12).log10()
}

/// Ringspeicher mit fester Laenge.
struct Line {
    buf: Vec<f32>,
    pos: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self {
            buf: prefaulted_line(len.max(1)),
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    /// Schreibt `x` und liefert den Wert, der `len` Samples alt ist.
    fn swap(&mut self, x: f32) -> f32 {
        let old = self
            .buf
            .get_mut(self.pos)
            .map_or(0.0, |slot| std::mem::replace(slot, x));
        self.pos = if self.pos + 1 < self.buf.len() {
            self.pos + 1
        } else {
            0
        };
        old
    }

    /// Kopiert den Inhalt, der aelteste Wert zuerst.
    fn unroll(&self, out: &mut [f32]) {
        let (new, old) = self.buf.split_at(self.pos.min(self.buf.len()));
        for (o, v) in out.iter_mut().zip(old.iter().chain(new)) {
            *o = *v;
        }
    }
}

/// Hoert auf einen Kanal: Leistung je Band und langsames Signal fuer die Autokorrelation.
struct Ear {
    mid: [Biquad; 2],
    high: [Biquad; 2],
    slow: [Biquad; 2],
    /// Letzte Werte mit niedriger Rate.
    recent: Line,
    /// Quadratsummen seit der letzten Pruefung: ganz, Mitten, Hoehen.
    sums: [f32; 3],
    /// Dasselbe fuer Mitten und Hoehen seit dem letzten Rechenschritt.
    short: [f32; 2],
}

impl Ear {
    fn new(sr: f32, recent: usize) -> Self {
        let filter = |kind, hz| Biquad::new(sr, kind, hz, FRAC_1_SQRT_2, 0.0);
        Self {
            mid: [
                filter(FilterKind::HighPass, MID_HZ.0),
                filter(FilterKind::LowPass, MID_HZ.1),
            ],
            high: [
                filter(FilterKind::HighPass, HIGH_HZ),
                filter(FilterKind::HighPass, HIGH_HZ),
            ],
            slow: [
                filter(FilterKind::LowPass, SLOW_CUTOFF),
                filter(FilterKind::LowPass, SLOW_CUTOFF),
            ],
            recent: Line::new(recent),
            sums: [0.0; 3],
            short: [0.0; 2],
        }
    }

    fn reset(&mut self) {
        let pairs = [&mut self.mid, &mut self.high, &mut self.slow];
        pairs.into_iter().flatten().for_each(Biquad::reset);
        self.recent.reset();
        self.sums = [0.0; 3];
        self.short = [0.0; 2];
    }

    fn feed(&mut self, x: f32, keep: bool) {
        let run = |pair: &mut [Biquad; 2]| pair.iter_mut().fold(x, |v, f| f.process_sample(v));
        let (mid, high, slow) = (run(&mut self.mid), run(&mut self.high), run(&mut self.slow));
        for (sum, v) in self.sums.iter_mut().zip([x, mid, high]) {
            *sum += v * v;
        }
        for (sum, v) in self.short.iter_mut().zip([mid, high]) {
            *sum += v * v;
        }
        if keep {
            self.recent.swap(slow);
        }
    }
}

/// Skalarprodukt in Achtergruppen, damit der Compiler es vektorisieren kann.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (a, b) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    for (a, b) in a.0.iter().zip(b.0) {
        for ((s, a), b) in acc.iter_mut().zip(a).zip(b) {
            *s += a * b;
        }
    }
    let rest: f32 = a.1.iter().zip(b.1).map(|(a, b)| a * b).sum();
    acc.iter().sum::<f32>() + rest
}

/// Groesste normierte Korrelation des letzten Fensters mit sich selbst, um eine Periode versetzt.
fn periodicity(x: &[f32], window: usize, min_lag: usize) -> f32 {
    let Some(start) = x.len().checked_sub(window) else {
        return 0.0;
    };
    let (_, now) = x.split_at(start);
    let own = dot(now, now);
    let mut best = 0.0f32;
    for lag in min_lag..=start {
        let Some(then) = x.get(start - lag..start - lag + window) else {
            break;
        };
        let scale = own * dot(then, then);
        if scale > 1e-18 {
            best = best.max(dot(now, then) / scale.sqrt());
        }
    }
    best
}

/// Senkt Atemgeraeusche einer Stimme, siehe Moduldoku.
pub struct Breath {
    sr: f32,
    steps: Steps,
    knobs: Knobs<5>,
    ears: [Ear; 2],
    lines: [Line; 2],
    /// Arbeitsspeicher der Autokorrelation, aelteste Werte zuerst.
    scratch: Vec<f32>,
    window: usize,
    min_lag: usize,
    /// Jedes wievielte Sample in die Autokorrelation geht.
    keep_every: u32,
    until_keep: u32,
    hop: u32,
    count: u32,
    /// Pegel der Stimme in dB, sobald eine zu hoeren war.
    voice_db: Option<f32>,
    voiced_run: u32,
    /// Pegel der letzten Pruefungen und der leiseste seit dem letzten Vokal.
    recent_db: [f32; 4],
    dip_db: f32,
    /// Pegel eines erkannten Raumrauschens.
    room_db: f32,
    /// Laenge der Stelle, die Atem sein kann, und Fehlgriffe zuletzt.
    streak: u32,
    slips: u32,
    /// Pruefungen in Folge nahe an der leisesten Stelle, und wie viele es vor dem Atem waren.
    still: u32,
    pause: u32,
    breathing: bool,
    /// Leistung der Mitten und Hoehen: gerade jetzt und im Atem.
    fast: [f32; 2],
    norm: [f32; 2],
    fast_k: f32,
    /// Weg des Fades, 0 offen und 1 gesenkt.
    fade: f32,
    gain: Ramp,
    listen: Ramp,
}

impl Breath {
    /// Baut den Effekt, hier wird allokiert.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let keep_every = (sr / SLOW_RATE).round().max(1.0) as u32;
        let slow = sr / keep_every as f32;
        let window = (WINDOW_SECS * slow) as usize;
        let recent = window + (slow / PITCH_HZ.0).ceil() as usize;
        let hop = ramp_len(HOP_SECS, sr);
        let look = (LOOK_SECS * sr) as usize;
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            ears: [Ear::new(sr, recent), Ear::new(sr, recent)],
            lines: [Line::new(look), Line::new(look)],
            scratch: prefaulted_line(recent),
            window,
            min_lag: (slow / PITCH_HZ.1) as usize,
            keep_every,
            until_keep: 0,
            hop,
            count: 0,
            voice_db: None,
            voiced_run: 0,
            recent_db: [SILENCE_DB; 4],
            dip_db: 0.0,
            room_db: SILENCE_DB,
            streak: 0,
            slips: 0,
            still: 0,
            pause: 0,
            breathing: false,
            fast: [0.0; 2],
            norm: [0.0; 2],
            fast_k: coef(ONSET_SECS, steps.rate(sr)),
            fade: 0.0,
            gain: steps.ramp(1.0),
            listen: steps.ramp(0.0),
        }
    }

    /// Prueft die letzten 5 ms.
    fn detect(&mut self) {
        let count = std::mem::take(&mut self.count).max(1) as f32;
        let mut power = [0.0; 3];
        for ear in &mut self.ears {
            for (p, sum) in power.iter_mut().zip(std::mem::take(&mut ear.sums)) {
                *p += 0.5 * sum / count;
            }
        }
        // Verglichen werden die Mitten, dort stoeren Brummen und Rumpeln nicht.
        let [level, mid, high] = power.map(power_db);
        // Der Kanal mit mehr Energie, sonst koennte sich Gegenphasiges ausloeschen.
        let mut voiced = 0.0f32;
        if level > SILENCE_DB {
            for ear in &self.ears {
                ear.recent.unroll(&mut self.scratch);
                voiced = voiced.max(periodicity(&self.scratch, self.window, self.min_lag));
            }
        }
        self.learn(mid, voiced);
        let good = self.sounds_like_breath(mid, high, voiced);
        self.mark(good, mid, high);
    }

    /// Prueft in jedem Rechenschritt, ob mitten im Atem ein Laut beginnt.
    fn watch(&mut self) {
        let [a, b] = &mut self.ears;
        let short = [&mut a.short, &mut b.short].map(std::mem::take);
        let [a, b] = short;
        for ((fast, a), b) in self.fast.iter_mut().zip(a).zip(b) {
            *fast = flush_denormal(*fast + self.fast_k * (a + b - *fast));
        }
        let louder = |(fast, norm): (&f32, &f32)| {
            power_db(*fast) > power_db(*norm).max(SILENCE_DB) + ONSET_DB
        };
        if self.breathing && self.fast.iter().zip(&self.norm).any(louder) {
            self.breathing = false;
            self.streak = self.streak.min(self.needed().saturating_sub(AGAIN));
        }
    }

    /// So viele Pruefungen muss die Stelle dauern, bis sie als Atem gilt.
    fn needed(&self) -> u32 {
        let [mid, high] = self.norm.map(power_db);
        if self.pause >= PAUSE && high - mid < DULL_DB {
            CONFIRM_PAUSE
        } else {
            CONFIRM
        }
    }

    /// Fuehrt den Bezug und die leiseste Stelle nach.
    fn learn(&mut self, mid: f32, voiced: f32) {
        self.recent_db.rotate_left(1);
        self.recent_db[3] = mid;
        self.room_db = (self.room_db - ROOM_FALL_DB).max(SILENCE_DB);
        let sings = voiced > VOICED && mid > SILENCE_DB;
        self.voiced_run = if sings {
            self.voiced_run.saturating_add(1)
        } else {
            0
        };
        match &mut self.voice_db {
            Some(voice) if sings && mid > *voice - 25.0 => {
                *voice += coef(LEARN_SECS, 1.0 / HOP_SECS) * (mid - *voice);
            }
            None if self.voiced_run >= FIRST_VOICE => self.voice_db = Some(mid),
            _ => {}
        }
        let loud = self.voice_db.is_none_or(|voice| mid > voice - 12.0);
        self.dip_db = if sings && loud {
            mid
        } else {
            self.dip_db.min(mid)
        };
        self.still = if !(sings && loud) && mid < self.dip_db + PAUSE_DB {
            self.still.saturating_add(1)
        } else {
            0
        };
    }

    fn sounds_like_breath(&self, mid: f32, high: f32, voiced: f32) -> bool {
        let Some(voice) = self.voice_db else {
            return false;
        };
        let open = self.knobs.get(SENSITIVITY);
        let below = mid - voice;
        let calm = self.recent_db.iter().sum::<f32>() / self.recent_db.len() as f32;
        let quiet_enough = below < -16.0 + 12.0 * open;
        let loud_enough = below > -25.0 - 30.0 * open && mid > SILENCE_DB;
        let begins = calm > self.dip_db + RISE_DB && calm > self.room_db + OVER_ROOM_DB;
        let noisy = voiced < 0.45 + 0.3 * open;
        let dull = high - mid < 4.0 - 10.0 * self.knobs.get(PROTECT);
        quiet_enough && loud_enough && begins && noisy && dull
    }

    /// Zaehlt, wie lange eine Stelle schon Atem sein kann.
    fn mark(&mut self, good: bool, mid: f32, high: f32) {
        if self.streak == 0 && self.still > 0 {
            self.pause = self.still;
        }
        if !good {
            self.slips += 1;
            if self.slips > SLIPS || self.streak == 0 {
                (self.streak, self.slips) = (0, 0);
                self.breathing = false;
            }
            return;
        }
        // Die Leistung eines Rechenschritts, damit sie zu `fast` passt.
        let scale = 2.0 * self.sr / self.steps.rate(self.sr);
        let now = [mid, high].map(|db| scale * 10.0f32.powf(db / 10.0));
        let k = if self.streak == 0 {
            1.0
        } else {
            coef(NORM_SECS, 1.0 / HOP_SECS)
        };
        for (norm, now) in self.norm.iter_mut().zip(now) {
            *norm += k * (now - *norm);
        }
        self.streak = self.streak.saturating_add(1 + self.slips);
        self.slips = 0;
        if self.streak > LONGEST {
            self.room_db = self.room_db.max(mid);
            self.streak = 0;
            self.breathing = false;
        } else if self.streak >= self.needed() {
            self.breathing = true;
        }
    }

    /// Ein Rechenschritt: Regler und Fade.
    fn step(&mut self) {
        self.watch();
        let (_, jump) = self.knobs.advance();
        let rate = self.steps.rate(self.sr);
        let secs = self.knobs.get(FADE) * 0.001;
        let step = if self.breathing {
            1.0 / (secs * rate)
        } else {
            -1.0 / (secs.min(OPEN_SECS) * rate)
        };
        self.fade = (self.fade + step).clamp(0.0, 1.0);
        let gain = db_gain(-self.knobs.get(DEPTH) * smoothstep(self.fade));
        aim(&mut self.gain, gain, jump);
        aim(&mut self.listen, self.knobs.get(LISTEN), jump);
    }
}

impl Effect for Breath {
    fn reset(&mut self) {
        self.ears.iter_mut().for_each(Ear::reset);
        self.lines.iter_mut().for_each(Line::reset);
        (self.until_keep, self.count, self.streak, self.slips) = (0, 0, 0, 0);
        (self.voice_db, self.voiced_run) = (None, 0);
        self.recent_db = [SILENCE_DB; 4];
        (self.dip_db, self.room_db) = (0.0, SILENCE_DB);
        (self.still, self.pause) = (0, 0);
        (self.fast, self.norm) = ([0.0; 2], [0.0; 2]);
        self.breathing = false;
        self.fade = 0.0;
        self.steps = Steps::new(self.sr);
        let mut knobs = Knobs::new(&PARAMS, self.steps.rate(self.sr));
        knobs.restart(&self.knobs);
        self.knobs = knobs;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            let mut next = Self::new(sr);
            next.knobs.restart(&self.knobs);
            *self = next;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let input = [clean_input(*l), clean_input(*r)];
            let keep = self.until_keep == 0;
            self.until_keep = if keep {
                self.keep_every
            } else {
                self.until_keep
            }
            .saturating_sub(1);
            for (ear, x) in self.ears.iter_mut().zip(input) {
                ear.feed(x, keep);
            }
            self.count += 1;
            if self.count >= self.hop {
                self.detect();
            }
            let gain = self.gain.tick();
            // Normal wirkt die Verstaerkung, beim Hoeren der Rest zu 1.
            let factor = gain + self.listen.tick() * (1.0 - 2.0 * gain);
            for ((io, line), x) in [l, r].into_iter().zip(&mut self.lines).zip(input) {
                *io = sanitize(flush_denormal(line.swap(x) * factor));
            }
        }
    }
}

impl RackEffect for Breath {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn latency_samples(&self) -> usize {
        self.lines[0].buf.len()
    }

    fn silent_gap_ms(&self) -> f32 {
        1_000.0 * self.latency_samples() as f32 / self.sr
    }
}

#[cfg(test)]
mod tests {
    use super::super::tuner::probe;
    use super::super::util::probe::{scaled, secs};
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};
    use std::f32::consts::TAU;

    fn breath(settings: &[(usize, f32)]) -> Breath {
        let mut fx = Breath::new(SR);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    /// Filter: Art, Hz, Guete.
    type Shape = (FilterKind, f32, f32);

    /// Rauschen durch Filter, mit weichen Raendern und dem Effektivwert `db`.
    fn hiss(sr: f32, secs: f32, db: f32, seed: u32, shape: &[Shape]) -> Vec<f32> {
        let n = (secs * sr) as usize;
        let mut x = noise(n, seed);
        for (kind, hz, q) in shape {
            Biquad::new(sr, *kind, *hz, *q, 0.0).process(&mut x);
        }
        let x = scaled(&x, db - to_db(rms(&x)));
        edges(&x, 0.012 * sr)
    }

    /// Weiche Raender von `len` Samples.
    fn edges(x: &[f32], len: f32) -> Vec<f32> {
        let fade = |i: usize| smoothstep(i as f32 / len);
        x.iter()
            .enumerate()
            .map(|(i, v)| v * fade(i) * fade(x.len() - 1 - i))
            .collect()
    }

    /// Einatmen: gefaerbtes Rauschen mit der Resonanz des Mundraums.
    fn inhale(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        use FilterKind::{HighPass, LowPass};
        let shape = [(HighPass, 400.0, 0.7), (LowPass, 2_200.0, 1.2)];
        hiss(sr, secs, db, 11, &shape)
    }

    fn sound_s(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        use FilterKind::HighPass;
        let shape = [(HighPass, 4_500.0, 1.0), (HighPass, 3_500.0, 0.7)];
        hiss(sr, secs, db, 21, &shape)
    }

    /// Ein f: schwaches, fast weisses Rauschen.
    fn sound_f(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        hiss(sr, secs, db, 31, &[(FilterKind::HighPass, 1_000.0, 0.7)])
    }

    /// Ein Vokal, der wie jeder gesungene Ton kurz ein und ausschwingt.
    fn vowel(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        let x = probe::voice(sr, secs, |t| 170.0 + 25.0 * t);
        edges(&scaled(&x, db - to_db(rms(&x))), 0.008 * sr)
    }

    /// Ein Atem in zwei Teilen: die ersten 200 ms, in denen er noch ein Laut sein koennte, und der
    /// Rest, der gesenkt sein muss.
    fn split(x: Vec<f32>, sr: f32) -> [Vec<f32>; 2] {
        let (a, b) = x.split_at((0.2 * sr) as usize);
        [a.to_vec(), b.to_vec()]
    }

    /// Spielt `parts` hintereinander und liefert je Teil die Aenderung des Pegels in dB.
    fn changes(mut fx: Breath, sr: f32, parts: &[Vec<f32>]) -> Vec<f32> {
        fx.set_sample_rate(sr);
        let delay = fx.latency_samples();
        let mut x = parts.concat();
        let whole = x.clone();
        x.extend(vec![0.0; delay]);
        let (y, _) = probe::run(&mut fx, &x);
        let mut at = 0;
        parts
            .iter()
            .map(|p| {
                let span = at..at + p.len();
                at = span.end;
                to_db(rms(&y[span.start + delay..span.end + delay]) / rms(&whole[span]))
            })
            .collect()
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Breath::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Breath::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| breath(&[(DEPTH, 30.0), (SENSITIVITY, 1.0)]));
    }

    #[test]
    fn voice_passes_bit_for_bit_after_the_latency_in_any_block() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = Breath::new(sr);
            let d = fx.latency_samples();
            assert_eq!(d, (0.003_5 * sr) as usize);
            let x = vowel(sr, 0.2, -18.0);
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut at = 0;
            for len in [0, 1, 7, 2_048, x.len() - 2_056] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            assert!(l[..d].iter().all(|v| *v == 0.0));
            assert!(l[d..] == x[..x.len() - d] && l == r, "{sr}");
        }
    }

    #[test]
    fn breath_between_words_falls_and_the_words_stay() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let [early, late] = split(inhale(sr, 0.4, -42.0), sr);
            let parts = [vowel(sr, 0.3, -18.0), early, late, vowel(sr, 0.3, -18.0)];
            let db = changes(Breath::new(sr), sr, &parts);
            println!("{sr}: {db:.1?}");
            assert!(db[0].abs() < 0.1 && db[3].abs() < 0.1, "{sr}: {db:?}");
            assert!((-14.1..-13.0).contains(&db[2]), "{sr}: {db:?}");
        }
    }

    #[test]
    fn a_breath_after_a_pause_falls_sooner() {
        // Klebt der Atem am Vokal, koennte er 160 ms lang noch ein ach sein, sonst nur 100 ms.
        let whole = |pause: f32| {
            let gap = vec![0.0; secs(pause)];
            let parts = [vowel(SR, 0.4, -18.0), gap, inhale(SR, 0.5, -42.0)];
            changes(Breath::new(SR), SR, &parts)[2]
        };
        let (at_once, later) = (whole(0.001), whole(0.05));
        println!("{at_once:.1} {later:.1}");
        assert!(at_once < -4.0 && later < -6.0, "{at_once} {later}");
    }

    #[test]
    fn consonants_stay_untouched() {
        let parts = [
            vowel(SR, 0.3, -18.0),
            sound_s(SR, 0.12, -32.0),
            vowel(SR, 0.2, -18.0),
            sound_f(SR, 0.10, -42.0),
            vowel(SR, 0.2, -18.0),
            // Ein gehauchtes h: klingt wie Atem, ist aber kurz.
            inhale(SR, 0.045, -36.0),
            vowel(SR, 0.2, -18.0),
        ];
        let db = changes(breath(&[(DEPTH, 40.0)]), SR, &parts);
        println!("{db:.2?}");
        assert!(db.iter().all(|db| db.abs() < 0.5), "{db:?}");
    }

    #[test]
    fn a_consonant_right_after_a_breath_keeps_its_start() {
        for sound in [sound_s(SR, 0.12, -30.0), sound_f(SR, 0.12, -38.0)] {
            let start = sound[..2_400].to_vec();
            let [early, late] = split(inhale(SR, 0.3, -42.0), SR);
            let parts = [
                vowel(SR, 0.3, -18.0),
                early,
                late,
                start,
                sound[2_400..].to_vec(),
                vowel(SR, 0.2, -18.0),
            ];
            let db = changes(breath(&[(DEPTH, 30.0)]), SR, &parts);
            println!("{db:.1?}");
            assert!(db[2] < -8.0, "{db:?}");
            assert!(db[3..].iter().all(|db| db.abs() < 1.0), "{db:?}");
        }
    }

    #[test]
    fn knobs_do_what_they_say() {
        let fall = |settings: &[(usize, f32)], db| {
            let gap = vec![0.0; secs(0.05)];
            let [early, late] = split(inhale(SR, 0.4, db), SR);
            let parts = [vowel(SR, 0.3, -18.0), gap, early, late];
            changes(breath(settings), SR, &parts)[3]
        };
        // Mehr Tiefe senkt weiter, 0 dB gar nicht.
        assert!(fall(&[(DEPTH, 30.0)], -42.0) < fall(&[(DEPTH, 6.0)], -42.0) - 4.0);
        assert_eq!(fall(&[(DEPTH, 0.0)], -42.0), 0.0);
        // Lauter und sehr leiser Atem braucht mehr Empfindlichkeit.
        for db in [-30.0, -62.0] {
            let (low, high) = (
                fall(&[(SENSITIVITY, 0.0)], db),
                fall(&[(SENSITIVITY, 1.0)], db),
            );
            println!("{db}: {low:.1} {high:.1}");
            assert!(low > -1.0 && high < -7.0, "{db}: {low} {high}");
        }
        // Ein langer Fade laesst mehr vom Anfang stehen.
        let start = |fade: f32| {
            let gap = vec![0.0; secs(0.05)];
            let [early, _] = split(inhale(SR, 0.4, -42.0), SR);
            let parts = [vowel(SR, 0.3, -18.0), gap, early];
            changes(breath(&[(DEPTH, 40.0), (FADE, fade)]), SR, &parts)[2]
        };
        let (slow, fast) = (start(100.0), start(5.0));
        println!("{slow:.1} {fast:.1}");
        assert!(slow > fast + 0.5, "{slow} {fast}");
    }

    #[test]
    fn listening_gives_only_what_is_removed() {
        let [early, late] = split(inhale(SR, 0.4, -42.0), SR);
        let parts = [vowel(SR, 0.3, -18.0), early, late, vowel(SR, 0.3, -18.0)];
        let db = changes(breath(&[(DEPTH, 40.0), (LISTEN, 1.0)]), SR, &parts);
        assert!(db[0] < -60.0 && db[3] < -25.0, "{db:?}");
        assert!(db[2] > -3.0, "{db:?}");
    }

    /// Staerkste Absenkung in 10 ms in dB.
    fn worst(fx: &mut Breath, x: &[f32], span: std::ops::Range<usize>) -> f32 {
        let delay = fx.latency_samples();
        let mut padded = x.to_vec();
        padded.extend(vec![0.0; delay]);
        let (y, _) = probe::run(fx, &padded);
        y[span.start + delay..span.end + delay]
            .chunks(480)
            .zip(x[span].chunks(480))
            .filter(|(_, x)| rms(x) > 1e-5)
            .map(|(y, x)| to_db(rms(y) / rms(x)))
            .fold(0.0, f32::min)
    }

    #[test]
    fn long_breathy_consonants_between_vowels_stay_untouched() {
        use FilterKind::{HighPass, LowPass};
        let sounds: [(&str, f32, [Shape; 2]); 5] = [
            (
                "ach",
                0.12,
                [(HighPass, 700.0, 0.7), (LowPass, 2_000.0, 1.5)],
            ),
            ("h", 0.09, [(HighPass, 400.0, 0.7), (LowPass, 2_500.0, 1.0)]),
            ("h", 0.06, [(HighPass, 400.0, 0.7), (LowPass, 2_500.0, 1.0)]),
            (
                "sch",
                0.15,
                [(HighPass, 1_800.0, 0.9), (LowPass, 5_000.0, 0.9)],
            ),
            (
                "ich",
                0.12,
                [(HighPass, 2_500.0, 1.0), (LowPass, 4_500.0, 1.2)],
            ),
        ];
        for (name, secs, shape) in sounds {
            for db in [-30.0, -36.0, -42.0] {
                let sound = hiss(SR, secs, db, 45, &shape);
                let word = vowel(SR, 0.3, -18.0);
                let span = word.len()..word.len() + sound.len();
                let x = [word.clone(), sound, word].concat();
                let db_cut = worst(&mut Breath::new(SR), &x, span);
                assert!(db_cut > -0.5, "{name} {secs} s {db}: {db_cut:.1} dB");
            }
        }
    }

    #[test]
    fn a_quiet_recording_works_like_a_loud_one() {
        for offset in [0.0, -12.0, -20.0, -32.0] {
            let [early, late] = split(inhale(SR, 0.4, -42.0 + offset), SR);
            let parts = [
                vowel(SR, 0.4, -18.0 + offset),
                early,
                late,
                vowel(SR, 0.3, -18.0 + offset),
            ];
            let db = changes(Breath::new(SR), SR, &parts);
            println!("{offset}: {db:.1?}");
            assert!(db[2] < -8.0, "{offset}: {db:?}");
            assert!(db[0].abs() < 0.1 && db[3].abs() < 0.1, "{offset}: {db:?}");
        }
    }

    #[test]
    fn without_a_voice_nothing_happens() {
        let chord = |freqs: &[f32], db: f32| {
            let x: Vec<f32> = (0..secs(2.0))
                .map(|i| {
                    let tone = |f: &f32| (TAU * (f * i as f32 / SR).fract()).sin();
                    freqs.iter().map(tone).sum()
                })
                .collect();
            scaled(&x, db - to_db(rms(&x)))
        };
        for (name, x) in [
            ("Am7", chord(&[220.0, 261.6, 329.6, 392.0], -40.0)),
            ("C", chord(&[261.6, 329.6, 392.0], -40.0)),
            ("Sekunde", chord(&[440.0, 466.2], -40.0)),
            (
                "Raum",
                hiss(SR, 3.0, -35.0, 9, &[(FilterKind::LowPass, 1_500.0, 0.7)]),
            ),
            (
                "leiser Raum",
                hiss(SR, 3.0, -45.0, 9, &[(FilterKind::LowPass, 1_500.0, 0.7)]),
            ),
        ] {
            let span = 0..x.len();
            let db = worst(&mut Breath::new(SR), &x, span);
            assert!(db > -0.5, "{name}: {db:.1} dB");
        }
    }

    #[test]
    fn steady_room_noise_between_words_is_no_breath() {
        for seed in [9, 10, 11] {
            let word = vowel(SR, 0.4, -18.0);
            let pause = vec![0.0; secs(0.8)];
            let x = [&word[..], &pause, &word, &pause, &word].concat();
            let shape = [(FilterKind::LowPass, 1_500.0, 0.7)];
            let room = hiss(SR, x.len() as f32 / SR, -45.0, seed, &shape);
            let x: Vec<f32> = x.iter().zip(&room).map(|(a, b)| a + b).collect();
            let span = 0..x.len();
            let db = worst(&mut Breath::new(SR), &x, span);
            assert!(db > -0.5, "{seed}: {db:.1} dB");
        }
    }

    #[test]
    fn hum_and_rumble_do_not_hide_a_breath() {
        let [early, late] = split(inhale(SR, 0.4, -42.0), SR);
        let parts = [vowel(SR, 0.4, -18.0), early, late, vowel(SR, 0.3, -18.0)];
        let n = parts.iter().map(Vec::len).sum::<usize>();
        let hum: Vec<f32> = crate::testutil::sine(50.0, n)
            .iter()
            .map(|v| v * 0.002_5)
            .collect();
        let low = [(FilterKind::LowPass, 120.0, 0.7); 2];
        for noise in [hum, hiss(SR, n as f32 / SR, -52.0, 3, &low)] {
            let mut at = 0;
            let parts = parts.clone().map(|p| {
                let from = at;
                at += p.len();
                p.iter().zip(&noise[from..]).map(|(a, b)| a + b).collect()
            });
            let db = changes(Breath::new(SR), SR, &parts);
            assert!(db[2] < -8.0, "{db:?}");
        }
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Breath::new(sr)));
    }
}
