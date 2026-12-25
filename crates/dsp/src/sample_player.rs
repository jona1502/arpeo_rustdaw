//! Sampler als Spur Instrument: eine Datei folgt den Noten (ADR 0077), ohne Allokation und ohne
//! Sperren im Audio Thread.
//!
//! **Tonhoehe.** Die Stimme liest das Sample mit einem gefensterten Sinc aus einer Tabelle, die
//! beim ersten Sample entsteht. Beim Hochspielen wird sein Durchlass enger, damit nichts ueber die halbe Abtastrate geraet und sich zurueck spiegelt.
//! Ab dem doppelten Tempo liest sie aus einer Fassung mit halber Rate ([`Sample::new`] rechnet
//! sie ausserhalb des Audio Threads), so bleibt der Aufwand je Ton begrenzt.
//!
//! **Ausblenden.** Eine verdraengte Stimme (gleiche Taste, Klau, Mono, neues Sample) blendet in
//! `FADE_SECONDS` in einem festen Feld aus, die neue Note beginnt sample genau daneben.
//!
//! **Neues Sample.** [`SamplePlayer::swap_sample`] tauscht nur Zeiger. Das alte bleibt liegen, bis
//! seine Stimmen ausgeblendet sind, und geht mit dem naechsten Tausch an den Aufrufer zurueck, der
//! es ausserhalb des Audio Threads freigibt.
//!
//! Stetige Werte (Lautstaerke, Filter, Drive, Feinstimmung) laufen in `MORPH_SECONDS` zum Ziel.
//! Anfang und Grundton gelten ab der naechsten Note. Ende, Schleife und Filtertyp gelten sofort,
//! wo die Stimme dafuer springen muss, blendet sie auf sich selbst ueber.

use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};

use crate::envelope::{Adsr, AdsrParams};
use crate::events::EventQueue;
use crate::svf::{FilterMode, Svf};
use crate::synth::shape;
use crate::voices::{AssignKind, NoteOff, StealPolicy, VoiceMode, VoicePool};

const EVENT_CAP: usize = 256;
const CHUNK: usize = 64;
/// Ausblenden verdraengter Stimmen und am Ende des Bereichs.
const FADE_SECONDS: f32 = 0.004;
/// So lange braucht ein stetiger Wert zu seinem Ziel.
const MORPH_SECONDS: f32 = 0.02;
/// So kurz wird es um die Naht einer Schleife leise, wenn vor ihr nichts zum Ueberblenden liegt.
const DIP_SECONDS: f32 = 0.002;
/// Plaetze fuer verdraengte Stimmen.
const FADE_VOICES: usize = 8;
/// Groesste Verschiebung in Halbtoenen.
const MAX_SEMITONES: f32 = 72.0;
/// Ab dieser Grenzfrequenz ist der Tiefpass aus.
const OPEN_HZ: f32 = 19_999.0;

/// Werte des Samples je Ausgabe Sample.
const TAPS: usize = 32;
/// Stellungen zwischen zwei Werten, dazwischen linear.
const PHASES: usize = 256;
/// Kerne je Oktave, jeder mit etwas engerem Durchlass.
const WIDTHS: usize = 8;
/// Durchlass des weitesten Kerns, Anteil der halben Abtastrate.
const PASS: f32 = 0.92;
/// Fenster nach Kaiser, rund 80 dB Daempfung.
const BETA: f32 = 8.0;
/// Fassungen mit halber Rate, jede fuer eine weitere Oktave nach oben.
const LEVELS: usize = 6;

/// Modifizierte Besselfunktion erster Art, Ordnung 0.
fn bessel(x: f32) -> f32 {
    let (mut sum, mut term) = (1.0f32, 1.0f32);
    for k in 1..32 {
        term *= (x / 2.0 / k as f32).powi(2);
        sum += term;
    }
    sum
}

type Row = [f32; TAPS];

/// Alle Kerne hintereinander, je `PHASES + 1` Zeilen. Kern `w` laesst `2^(-w / WIDTHS)` durch.
fn kernels() -> &'static [Row] {
    static KERNELS: OnceLock<Vec<Row>> = OnceLock::new();
    KERNELS.get_or_init(|| {
        let full = bessel(BETA);
        let row = |width: usize, phase: usize| {
            let pass = PASS * (-(width as f32) / WIDTHS as f32).exp2();
            let half = TAPS as f32 / 2.0;
            let mut row: Row = std::array::from_fn(|i| {
                let x = i as f32 - (half - 1.0) - phase as f32 / PHASES as f32;
                let edge = (x / half).abs().min(1.0);
                let window = bessel(BETA * (1.0 - edge * edge).sqrt()) / full;
                let arg = PI * x * pass;
                let sinc = if arg.abs() < 1e-6 {
                    1.0
                } else {
                    arg.sin() / arg
                };
                sinc * window * pass
            });
            // Gleichanteil genau 1, sonst atmete der Pegel mit der Stellung.
            let sum: f32 = row.iter().sum();
            row.iter_mut().for_each(|v| *v /= sum);
            row
        };
        (0..=WIDTHS)
            .flat_map(|w| (0..=PHASES).map(move |p| (w, p)))
            .map(|(w, p)| row(w, p))
            .collect()
    })
}

/// Ein Kanalpaar in einer Fassung.
#[derive(Debug)]
struct Level {
    left: Vec<f32>,
    right: Vec<f32>,
}

/// Ein Sample, fertig zum Abspielen in jeder Tonhoehe. Unveraenderlich und geteilt.
#[derive(Debug)]
pub struct Sample {
    levels: Vec<Level>,
    kernels: &'static [Row],
    /// Laenge der ganzen Datei in Frames, auch wenn nur ihr Anfang geladen ist.
    total: usize,
    /// Rate des Samples geteilt durch die der Engine.
    ratio: f32,
}

impl Sample {
    /// Bereitet `left` und `right` vor, ausserhalb des Audio Threads. `ratio` ist die Rate des
    /// Samples geteilt durch die der Engine, `total` die Laenge der ganzen Datei in Frames.
    #[must_use]
    pub fn new(left: &[f32], right: &[f32], ratio: f32, total: usize) -> Self {
        let frames = left.len().min(right.len());
        let clean = |x: &[f32]| -> Vec<f32> {
            let finite = |v: &f32| if v.is_finite() { *v } else { 0.0 };
            x.iter().take(frames).map(finite).collect()
        };
        let kernels = kernels();
        let mut levels = vec![Level {
            left: clean(left),
            right: clean(right),
        }];
        while levels.len() < LEVELS {
            let Some(last) = levels.last().filter(|l| l.left.len() > 1) else {
                break;
            };
            let frames = last.left.len().div_ceil(2);
            let mut next = Level {
                left: Vec::with_capacity(frames),
                right: Vec::with_capacity(frames),
            };
            for i in 0..frames {
                let [l, r] = last.read(kernels, WIDTHS, i as f64 * 2.0);
                next.left.push(l);
                next.right.push(r);
            }
            levels.push(next);
        }
        Self {
            levels,
            kernels,
            total: total.max(frames),
            ratio: if ratio.is_finite() {
                ratio.clamp(0.01, 100.0)
            } else {
                1.0
            },
        }
    }

    /// Geladene Frames.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.levels.first().map_or(0, |l| l.left.len())
    }
}

impl Level {
    /// Beide Kanaele an der Stelle `pos` mit dem Kern `width`. Ausserhalb ist Stille.
    fn read(&self, kernels: &[Row], width: usize, pos: f64) -> [f32; 2] {
        let base = pos.floor();
        let phase = (pos - base) as f32 * PHASES as f32;
        let row = (phase as usize).min(PHASES - 1);
        let t = phase - row as f32;
        let at = width * (PHASES + 1) + row;
        let Some([a, b]) = kernels.get(at..at + 2).and_then(|r| r.first_chunk()) else {
            return [0.0; 2];
        };
        let kernel: Row = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let first = base as isize - (TAPS as isize / 2 - 1);
        [&self.left, &self.right].map(|x| {
            let inside = usize::try_from(first).ok();
            let whole = inside.and_then(|f| x.get(f..)?.first_chunk::<TAPS>());
            match whole {
                Some(x) => dot(x, &kernel),
                None => {
                    let at = |i: usize| {
                        let i = first.checked_add_unsigned(i);
                        let i = i.and_then(|i| usize::try_from(i).ok());
                        i.and_then(|i| x.get(i)).copied().unwrap_or(0.0)
                    };
                    dot(&std::array::from_fn(at), &kernel)
                }
            }
        })
    }
}

/// Skalarprodukt in acht Bahnen, das rechnet der Compiler parallel.
fn dot(x: &Row, kernel: &Row) -> f32 {
    let mut lanes = [0.0f32; 8];
    for (x, k) in x.as_chunks::<8>().0.iter().zip(kernel.as_chunks::<8>().0) {
        for i in 0..8 {
            lanes[i] += x[i] * k[i];
        }
    }
    lanes.iter().sum()
}

/// Wie schnell eine Stimme liest, und woraus.
#[derive(Clone, Copy, Debug)]
struct Speed {
    /// Frames des Samples je Sample der Engine.
    rate: f64,
    /// Fassung, in der sie hoechstens doppelt so schnell liest, und deren Massstab.
    level: usize,
    shrink: f64,
    /// Der Kern dazu.
    width: usize,
}

impl Speed {
    fn new(rate: f64, levels: usize) -> Self {
        let (mut level, mut shrink) = (0, 1.0);
        while rate * shrink >= 2.0 && level + 1 < levels {
            shrink *= 0.5;
            level += 1;
        }
        let octaves = ((rate * shrink) as f32).log2();
        Self {
            rate,
            level,
            shrink,
            width: ((octaves * WIDTHS as f32 - 0.01).ceil().max(0.0) as usize).min(WIDTHS),
        }
    }
}

/// Wie eine Note das Sample abspielt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayMode {
    /// Immer bis zum Ende, Loslassen wirkt nicht.
    OneShot,
    /// Bis zum Ende oder zum Loslassen.
    Held,
    /// Die Schleife laeuft bis zum Loslassen.
    Loop,
}

/// Alle Klangparameter des Samplers. Stellen im Sample sind Anteile der ganzen Datei.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerParams {
    pub mode: PlayMode,
    /// Note, bei der das Sample in seiner eigenen Tonhoehe klingt.
    pub root: u8,
    pub tune_cents: f32,
    pub start: f32,
    pub end: f32,
    /// Anfang der Schleife, sie reicht bis `end`.
    pub loop_start: f32,
    /// Laenge der Ueberblendung am Ende der Schleife. Sie braucht Material vor `loop_start` und
    /// ist sonst kuerzer.
    pub loop_fade_seconds: f32,
    pub voice_mode: VoiceMode,
    /// Gleiten zwischen ueberlappenden Noten in Mono und Legato.
    pub glide_seconds: f32,
    pub amp_env: AdsrParams,
    pub filter_mode: FilterMode,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub drive: f32,
    pub velocity_amount: f32,
    pub gain: f32,
}

impl Default for PlayerParams {
    fn default() -> Self {
        Self {
            mode: PlayMode::OneShot,
            root: 60,
            tune_cents: 0.0,
            start: 0.0,
            end: 1.0,
            loop_start: 0.0,
            loop_fade_seconds: 0.02,
            voice_mode: VoiceMode::Poly,
            glide_seconds: 0.0,
            amp_env: AdsrParams {
                attack: 0.0005,
                decay: 1.0,
                sustain: 1.0,
                release: 0.05,
            },
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            drive: 0.0,
            velocity_amount: 0.5,
            gain: 1.0,
        }
    }
}

fn finite(v: f32, default: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

impl PlayerParams {
    fn clean(&self) -> Self {
        Self {
            tune_cents: finite(self.tune_cents, 0.0, -2400.0, 2400.0),
            start: finite(self.start, 0.0, 0.0, 1.0),
            end: finite(self.end, 1.0, 0.0, 1.0),
            loop_start: finite(self.loop_start, 0.0, 0.0, 1.0),
            loop_fade_seconds: finite(self.loop_fade_seconds, 0.0, 0.0, 10.0),
            glide_seconds: finite(self.glide_seconds, 0.0, 0.0, 10.0),
            cutoff_hz: finite(self.cutoff_hz, 20_000.0, 5.0, 20_000.0),
            resonance: finite(self.resonance, 0.0, 0.0, 1.0),
            drive: finite(self.drive, 0.0, 0.0, 1.0),
            velocity_amount: finite(self.velocity_amount, 0.0, 0.0, 1.0),
            gain: finite(self.gain, 0.0, 0.0, 8.0),
            ..*self
        }
    }

    /// Der Stand bei `t` (0 bis 1) auf dem Weg zu `to`, Stufen und Zeiten gelten sofort.
    fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            tune_cents: mix(self.tune_cents, to.tune_cents),
            cutoff_hz: self.cutoff_hz * (to.cutoff_hz / self.cutoff_hz).powf(t),
            resonance: mix(self.resonance, to.resonance),
            drive: mix(self.drive, to.drive),
            gain: mix(self.gain, to.gain),
            ..*to
        }
    }
}

/// Bereich und Schleife in Frames des geladenen Samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Region {
    start: f64,
    end: f64,
    /// Anfang und Laenge der Schleife, `None` ohne.
    looped: Option<(f64, f64)>,
    /// Laenge der Ueberblendung in Frames.
    fade: f64,
    /// Fehlt das Material dafuer, wird die Stimme um die Naht so viele Frames lang leise.
    dip: f64,
}

impl Region {
    fn new(p: &PlayerParams, sample: &Sample, sample_rate: f32) -> Self {
        let frames = sample.frames() as f64;
        let at = |part: f32| (f64::from(part) * sample.total as f64).min(frames);
        let start = at(p.start).min((frames - 1.0).max(0.0));
        let end = at(p.end).max(start + 1.0).min(frames);
        let from = at(p.loop_start).min(end);
        let len = end - from;
        // Kuerzer als ein paar Frames waere nur ein Pfeifen.
        let looped = (p.mode == PlayMode::Loop && len >= 16.0).then_some((from, len));
        let frames_of = |seconds: f32| f64::from(seconds * sample_rate * sample.ratio);
        let wanted = frames_of(p.loop_fade_seconds).min(len * 0.5);
        let short = frames_of(DIP_SECONDS).min(len * 0.125);
        Self {
            start,
            end,
            looped,
            fade: wanted.min(from),
            dip: if wanted >= short && from < short {
                short
            } else {
                0.0
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum EventKind {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
}

/// Eine Stimme.
#[derive(Clone, Debug)]
struct Voice {
    amp: Adsr,
    filter: [Svf; 2],
    /// Filtertyp der Stimme, eine ausblendende behaelt ihren.
    mode: FilterMode,
    pos: f64,
    /// Tonhoehe in Halbtoenen gegen den Grundton, beim Gleiten unterwegs zu `goal`.
    semis: f32,
    goal: f32,
    glide_step: f32,
    glide_left: u32,
    vel_gain: f32,
    active: bool,
    held: bool,
    /// Ob die Schleife schon einmal zurueckgesprungen ist.
    wrapped: bool,
    region: Region,
    /// Blende von 0 bis 1, mit `fading` faellt sie, sonst steigt sie.
    fade: f32,
    fading: bool,
    /// Liest noch das vorige Sample.
    old: bool,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        Self {
            amp: Adsr::new(sample_rate),
            filter: std::array::from_fn(|_| Svf::new(sample_rate)),
            mode: FilterMode::LowPass,
            pos: 0.0,
            semis: 0.0,
            goal: 0.0,
            glide_step: 0.0,
            glide_left: 0,
            vel_gain: 1.0,
            active: false,
            held: false,
            wrapped: false,
            region: Region::default(),
            fade: 1.0,
            fading: false,
            old: false,
        }
    }

    /// Fuehrt die Tonhoehe in `frames` zu `semis`, 0 heisst sofort.
    fn go_to(&mut self, semis: f32, frames: u32) {
        self.goal = semis;
        self.glide_left = frames;
        if frames == 0 {
            self.semis = semis;
        } else {
            self.glide_step = (semis - self.semis) / frames as f32;
        }
    }

    fn stop(&mut self) {
        self.active = false;
        self.held = false;
        self.amp.reset();
    }

    /// Addiert die Stimme auf die Puffer. `flow` liefert je Sample die stetigen Werte.
    fn render(
        &mut self,
        sample: &Sample,
        p: &PlayerParams,
        fade_step: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let filtered = self.mode != FilterMode::LowPass || p.cutoff_hz < OPEN_HZ;
        for f in &mut self.filter {
            f.set_params(p.cutoff_hz, p.resonance);
        }
        let mut speed = self.speed(p, sample);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.glide_left > 0 {
                self.glide_left -= 1;
                self.semis = if self.glide_left == 0 {
                    self.goal
                } else {
                    self.semis + self.glide_step
                };
                speed = self.speed(p, sample);
            }
            let region = self.region;
            match region.looped {
                Some((from, len)) if self.pos >= region.end && !self.fading => {
                    self.pos = from + (self.pos - from) % len;
                    self.wrapped = true;
                }
                // Kurz vor dem Ende beginnt die Ausblendung, so endet auch ein Ton mitten in der
                // Welle ohne Knacken.
                None if (region.end - self.pos) * f64::from(fade_step) <= speed.rate => {
                    self.fading = true;
                }
                _ => {}
            }
            let [mut x, mut y] = self.pair(sample, speed);
            // Der Filter laeuft auch offen mit, sonst sprange er beim Zudrehen an.
            let [a, b] = &mut self.filter;
            let through = (a.process(x), b.process(y));
            if filtered {
                (x, y) = through;
            }
            let gain = self.amp.next_sample() * self.vel_gain * self.fade;
            (x, y) = (x * gain, y * gain);
            if p.drive > 0.0 {
                (x, y) = (shape(x, p.drive), shape(y, p.drive));
            }
            *l += x * p.gain;
            *r += y * p.gain;
            self.pos += speed.rate;
            if self.fading {
                self.fade -= fade_step;
            } else if self.fade < 1.0 {
                self.fade = (self.fade + fade_step).min(1.0);
            }
            if self.fading && self.fade <= 0.0 || !self.amp.is_active() {
                self.stop();
                break;
            }
        }
    }

    fn speed(&self, p: &PlayerParams, sample: &Sample) -> Speed {
        let semis = (self.semis + p.tune_cents / 100.0).clamp(-MAX_SEMITONES, MAX_SEMITONES);
        let rate = f64::from((semis / 12.0).exp2() * sample.ratio);
        Speed::new(rate, sample.levels.len())
    }

    /// Beide Kanaele an der Stelle der Stimme, in der Ueberblendung der Schleife gemischt.
    fn pair(&self, sample: &Sample, speed: Speed) -> [f32; 2] {
        let region = &self.region;
        let Some(data) = sample.levels.get(speed.level) else {
            return [0.0; 2];
        };
        let at = |pos: f64| data.read(sample.kernels, speed.width, pos * speed.shrink);
        let here = at(self.pos);
        if let Some((from, _)) = region.looped
            && region.dip > 0.0
        {
            let left = if self.wrapped {
                (region.end - self.pos).min(self.pos - from)
            } else {
                region.end - self.pos
            };
            let gain = (left / region.dip).clamp(0.0, 1.0) as f32;
            return here.map(|x| x * gain);
        }
        if let Some((_, len)) = region.looped
            && self.pos > region.end - region.fade
        {
            // Eine ausblendende Stimme laeuft ueber das Ende hinaus, dort gilt nur noch der Anfang.
            let into = self.pos - region.end + region.fade;
            let t = if into < region.fade {
                into / region.fade
            } else {
                1.0
            } as f32;
            let back = at(self.pos - len);
            return [0, 1].map(|c| here[c] + (back[c] - here[c]) * t);
        }
        here
    }
}

/// Der Sampler einer Spur mit `N` Stimmen.
#[derive(Debug)]
pub struct SamplePlayer<const N: usize> {
    sample_rate: f32,
    params: PlayerParams,
    /// Stetiger Weg der Werte: Anfang, Ziel und gelaufene Samples.
    morph: Option<(PlayerParams, PlayerParams, u32)>,
    sample: Option<Arc<Sample>>,
    /// Das vorige Sample, solange seine Stimmen ausblenden.
    previous: Option<Arc<Sample>>,
    voices: [Voice; N],
    fading: [Voice; FADE_VOICES],
    pool: VoicePool<N>,
    events: EventQueue<EventKind, EVENT_CAP>,
    /// Note Aus, die nicht mehr in die Warteschlange passten, ein Bit je Tonhoehe.
    late_offs: [u128; 2],
}

impl<const N: usize> SamplePlayer<N> {
    /// Neuer Sampler ohne Sample, er schweigt.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 1.0 {
            sample_rate
        } else {
            44_100.0
        };
        let params = PlayerParams::default();
        let mut player = Self {
            sample_rate,
            params,
            morph: None,
            sample: None,
            previous: None,
            voices: std::array::from_fn(|_| Voice::new(sample_rate)),
            fading: std::array::from_fn(|_| Voice::new(sample_rate)),
            pool: VoicePool::new(params.voice_mode, StealPolicy::Oldest),
            events: EventQueue::new(),
            late_offs: [0; 2],
        };
        player.set_params(&params);
        player
    }

    /// Uebernimmt neue Werte sofort. Ein anderer Stimmen Modus blendet alle Noten aus.
    pub fn set_params(&mut self, params: &PlayerParams) {
        self.morph = None;
        self.take_steps(params.clean());
    }

    /// Uebernimmt neue Werte, ohne dass klingende Stimmen knacken (siehe Moduldoku).
    pub fn change_params(&mut self, params: &PlayerParams) {
        let p = params.clean();
        if self.active_voices() == 0 {
            self.set_params(&p);
            return;
        }
        let from = self.params;
        self.take_steps(from.toward(&p, 0.0));
        self.morph = Some((from, p, 0));
    }

    /// Setzt `p` samt allem, was keine Rampe hat.
    fn take_steps(&mut self, p: PlayerParams) {
        if p.voice_mode != self.params.voice_mode {
            self.retire_all();
            self.pool.set_mode(p.voice_mode);
        }
        if p.filter_mode != self.params.filter_mode {
            for i in 0..N {
                self.splice(i);
            }
        }
        for v in &mut self.voices {
            v.amp.set_params(p.amp_env);
            v.mode = p.filter_mode;
            for f in &mut v.filter {
                f.set_mode(p.filter_mode);
            }
        }
        self.params = p;
    }

    /// Tauscht das Sample gegen das in `slot`, klingende Stimmen blenden aus. Danach liegt in
    /// `slot`, was der Aufrufer ausserhalb des Audio Threads freigeben muss. Dasselbe Sample
    /// aendert nichts.
    pub fn swap_sample(&mut self, slot: &mut Option<Arc<Sample>>) {
        let same = match (&self.sample, &*slot) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            // Ein geteilter Zeiger weniger, das Sample selbst haelt `self`.
            if !self.fading.iter().any(|v| v.active && v.old) {
                *slot = self.previous.take();
            }
            return;
        }
        self.retire_all();
        // Aelter als das vorige ist keine Stimme mehr: ihr Rest von wenigen ms faellt weg.
        for v in &mut self.fading {
            if v.old {
                v.stop();
            }
            v.old = true;
        }
        let new = slot.take();
        let current = std::mem::replace(&mut self.sample, new);
        *slot = std::mem::replace(&mut self.previous, current);
    }

    /// Note an, siehe [`crate::synth::Synth::note_on`].
    pub fn note_on(&mut self, note: u8, velocity: f32, sample_offset: usize) -> bool {
        let velocity = finite(velocity, 0.0, 0.0, 1.0);
        self.events
            .push(sample_offset, EventKind::NoteOn { note, velocity })
    }

    /// Note aus, siehe [`crate::synth::Synth::note_off`].
    pub fn note_off(&mut self, note: u8, sample_offset: usize) {
        if !self.events.push(sample_offset, EventKind::NoteOff { note })
            && let Some(bits) = self.late_offs.get_mut(usize::from(note >> 7))
        {
            *bits |= 1u128 << (note & 127);
        }
    }

    /// Laesst alle Stimmen in `seconds` ausklingen und verwirft wartende Ereignisse.
    pub fn release_all_in(&mut self, seconds: f32) {
        self.events.clear();
        self.late_offs = [0; 2];
        let _ = self.pool.all_notes_off();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.held = false;
            v.amp.release_in(seconds);
        }
    }

    /// Klingende Stimmen, auch die ausblendenden.
    #[must_use]
    pub fn active_voices(&self) -> usize {
        let all = self.voices.iter().chain(&self.fading);
        all.filter(|v| v.active).count()
    }

    /// Verschiebt die Stimme `i` in das Feld der ausblendenden, notfalls statt der leisesten.
    fn retire(&mut self, i: usize) {
        let Some(v) = self.voices.get_mut(i).filter(|v| v.active) else {
            return;
        };
        let level = |v: &Voice| if v.active { v.fade } else { -1.0 };
        let slot = self
            .fading
            .iter_mut()
            .min_by(|a, b| level(a).total_cmp(&level(b)));
        if let Some(slot) = slot {
            slot.clone_from(v);
            slot.fading = true;
        }
        v.stop();
    }

    /// Blendet die Stimme `i` auf sich selbst ueber, sie darf danach springen.
    fn splice(&mut self, i: usize) {
        let Some(v) = self.voices.get(i).filter(|v| v.active) else {
            return;
        };
        let mut next = v.clone();
        self.retire(i);
        if let Some(v) = self.voices.get_mut(i) {
            next.fade = 0.0;
            for f in &mut next.filter {
                f.reset();
            }
            *v = next;
        }
    }

    fn retire_all(&mut self) {
        let _ = self.pool.all_notes_off();
        for i in 0..N {
            self.retire(i);
            self.pool.mark_free(i);
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::NoteOn { note, velocity } => self.start(note, velocity),
            EventKind::NoteOff { note } => match self.pool.note_off(note) {
                NoteOff::Release(voice) => {
                    if let Some(v) = self.voices.get_mut(voice) {
                        v.held = false;
                        if self.params.mode != PlayMode::OneShot {
                            v.amp.gate_off();
                        }
                    }
                }
                NoteOff::Retarget { voice, note } => {
                    // Zurueck zur noch gehaltenen Taste, ohne neuen Anschlag.
                    let semis = f32::from(note) - f32::from(self.params.root);
                    let glide = self.glide_frames();
                    let goes_back = self.params.mode != PlayMode::OneShot;
                    if let Some(v) = self.voices.get_mut(voice).filter(|_| goes_back) {
                        v.go_to(semis, glide);
                    }
                }
                NoteOff::Held(_) | NoteOff::Ignored => {}
            },
        }
    }

    fn glide_frames(&self) -> u32 {
        (self.params.glide_seconds * self.sample_rate) as u32
    }

    fn start(&mut self, note: u8, velocity: f32) {
        let Some(sample) = self.sample.as_ref().filter(|s| s.frames() > 0) else {
            return;
        };
        let region = Region::new(&self.params, sample, self.sample_rate);
        let semis = f32::from(note) - f32::from(self.params.root);
        let a = self.pool.note_on(note);
        let glide = self.glide_frames();
        let Some(v) = self.voices.get(a.voice) else {
            return;
        };
        let from =
            (v.active && v.held && self.params.voice_mode != VoiceMode::Poly).then_some(v.semis);
        let goes_on = a.kind == AssignKind::Legato && v.active;
        if !goes_on && v.active {
            self.retire(a.voice);
        }
        let amount = self.params.velocity_amount;
        let Some(v) = self.voices.get_mut(a.voice) else {
            return;
        };
        if goes_on {
            v.go_to(semis, glide);
            return;
        }
        v.pos = region.start;
        v.wrapped = false;
        v.region = region;
        v.vel_gain = 1.0 - amount + amount * velocity;
        v.fade = 1.0;
        v.fading = false;
        v.old = false;
        v.active = true;
        v.held = true;
        v.semis = from.unwrap_or(semis);
        v.go_to(semis, if from.is_some() { glide } else { 0 });
        for f in &mut v.filter {
            f.reset();
        }
        v.amp.reset();
        v.amp.gate_on();
    }

    /// Rechnet einen Block und ueberschreibt die Puffer.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        left.fill(0.0);
        right.fill(0.0);
        let mut pos = 0;
        while pos < len {
            while let Some(kind) = self.events.pop_due(pos) {
                self.apply(kind);
            }
            let next = self.events.next_offset().unwrap_or(len);
            let end = next.clamp(pos + 1, len);
            while pos < end {
                let n = (end - pos).min(if self.morph.is_some() { 1 } else { CHUNK });
                self.advance_change();
                if let (Some(l), Some(r)) =
                    (left.get_mut(pos..pos + n), right.get_mut(pos..pos + n))
                {
                    self.render_chunk(l, r);
                }
                pos += n;
            }
        }
        self.events.advance(len);
        if self.events.is_empty() && self.late_offs != [0; 2] {
            self.apply_late_offs();
        }
        for s in left.iter_mut().chain(right) {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
    }

    fn apply_late_offs(&mut self) {
        let late = std::mem::take(&mut self.late_offs);
        for (half, mut bits) in (0u8..).zip(late) {
            while bits != 0 {
                let low = bits.trailing_zeros() as u8;
                bits &= bits - 1;
                self.apply(EventKind::NoteOff {
                    note: (half << 7) | low,
                });
            }
        }
    }

    fn advance_change(&mut self) {
        if let Some((from, to, at)) = self.morph {
            let len = (MORPH_SECONDS * self.sample_rate).max(1.0);
            let at = at + 1;
            let done = at as f32 >= len;
            self.params = if done {
                to
            } else {
                from.toward(&to, at as f32 / len)
            };
            self.morph = (!done).then_some((from, to, at));
        }
    }

    fn render_chunk(&mut self, left: &mut [f32], right: &mut [f32]) {
        let p = self.params;
        let fade_step = 1.0 / (FADE_SECONDS * self.sample_rate).max(1.0);
        let region = (self.sample.as_deref()).map(|s| Region::new(&p, s, self.sample_rate));
        for i in 0..N {
            let playing = self.voices.get(i).filter(|v| v.active).map(|v| v.region);
            if let (Some(old), Some(new)) = (playing, region)
                && old != new
            {
                // Ohne Schleife kann nur das Ende ruecken, dafuer blendet die Stimme ohnehin aus.
                if old.looped.is_some() || new.looped.is_some() {
                    self.splice(i);
                }
                if let Some(v) = self.voices.get_mut(i) {
                    v.region = new;
                }
            }
        }
        let sources = [self.sample.as_deref(), self.previous.as_deref()];
        for (i, v) in self.voices.iter_mut().enumerate().filter(|(_, v)| v.active) {
            match sources[0] {
                Some(sample) => v.render(sample, &p, fade_step, left, right),
                None => v.stop(),
            }
            self.pool.set_level(i, v.amp.level());
            if !v.active {
                self.pool.mark_free(i);
            }
        }
        for v in self.fading.iter_mut().filter(|v| v.active) {
            match sources[usize::from(v.old)] {
                Some(sample) => v.render(sample, &p, fade_step, left, right),
                None => v.stop(),
            }
        }
    }
}

#[cfg(test)]
mod tests;
