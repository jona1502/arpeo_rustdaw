//! Sampler Instrument, ohne Allokation und ohne Sperren im Audio Thread.
//!
//! Spielt ein geteiltes Sample (planar, zwei Kanaele) mit Tonhoehe ueber die
//! Abspielrate, Hermite Interpolation und Lautstaerke Huellkurve. Betriebsarten
//! sind One Shot, Gate und Loop mit optionalem Crossfade am Loop Ende.
//! Ereignisse tragen einen Sample Versatz wie beim Synth.
//!
//! Das Sample wird ueber [`Sampler::set_sample`] gesetzt. Die Methode gibt das
//! vorherige Sample zurueck, damit der Aufrufer es nicht im Audio Thread
//! freigibt, sondern an einen Collector uebergibt (siehe TECHSTACK, basedrop).
//! Stimmen, die das alte Sample spielen, werden dabei sofort gestoppt.
//!
//! Neustart, Klau und Choke: Die neue Note startet immer exakt auf ihrem Offset.
//! Die verdraengte Stimme wird in einen kleinen, festen Pool von Ausblend
//! Stimmen (`FADE_VOICES`) verschoben und blendet dort in 4 ms aus, waehrend
//! ihr Platz sofort frei ist. Der Pool ist ein festes Array, es gibt keine
//! Allokation. Ist er voll (mehr gleichzeitige Ausblendungen als Platz), wird
//! die leiseste Ausblend Stimme abgeschnitten. Das passiert nur bei Choke mit
//! sehr dichten Folgen und ist dann die am wenigsten hoerbare.

use std::sync::Arc;

use crate::envelope::{Adsr, AdsrParams};
use crate::events::EventQueue;
use crate::sanitize::sanitize_slice;
use crate::voices::{NoteOff, StealPolicy, VoiceMode, VoicePool};

/// Kapazitaet der Ereigniswarteschlange pro Block.
const EVENT_CAP: usize = 256;

/// Begrenzung der Gesamtverschiebung in Halbtoenen, damit `exp2` nie ueberlaeuft.
const MAX_SEMITONES: f64 = 120.0;

/// Dauer des kurzen Ausblendens bei Choke, Klau und Neustart einer Stimme.
const FADE_SECONDS: f32 = 0.004;

/// Plaetze fuer ausblendende Stimmen. Gleich der groessten Stimmenzahl im
/// Projekt (`MAX_VOICES` der Engine), damit ein Choke ueber alle Stimmen
/// passt. Bei 4 ms Fade reicht das auch fuer 16tel bei Tempo 400.
const FADE_VOICES: usize = 8;

/// Sample Daten, planar. Die Puffer sind geteilt und werden nie veraendert.
#[derive(Clone, Debug)]
pub struct SampleData {
    left: Arc<[f32]>,
    right: Arc<[f32]>,
    sample_rate: f32,
}

impl SampleData {
    /// Stereo Sample, `sample_rate` ist die eigene Rate des Samples.
    pub fn new(left: Arc<[f32]>, right: Arc<[f32]>, sample_rate: f32) -> Self {
        Self {
            left,
            right,
            sample_rate: if sample_rate.is_finite() && sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
        }
    }

    /// Mono Sample, beide Kanaele teilen sich denselben Puffer.
    pub fn mono(data: Arc<[f32]>, sample_rate: f32) -> Self {
        Self::new(Arc::clone(&data), data, sample_rate)
    }

    /// Anzahl der Frames, bei ungleichen Kanaelen zaehlt der kuerzere.
    pub fn frames(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    /// Eigene Abtastrate des Samples in Hz.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

/// Betriebsart des Samplers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerMode {
    /// Spielt bis zum Ende, Note aus wirkt nicht (ausser `one_shot_release`).
    OneShot,
    /// Spielt bis zum Ende oder bis Note aus, dann klingt die Huellkurve aus.
    Gate,
    /// Wiederholt den Loop Bereich bis Note aus, dann klingt die Huellkurve aus.
    Loop,
}

/// Alle Klangparameter des Samplers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerParams {
    /// Note, bei der das Sample in Originalgeschwindigkeit klingt.
    pub root_note: u8,
    /// Feinstimmung in Cent.
    pub fine_tune_cents: f32,
    /// Verschiebung in Halbtoenen.
    pub transpose: f32,
    /// Startposition im Sample in Frames.
    pub start_offset: usize,
    pub mode: SamplerMode,
    /// Loop Anfang in Frames.
    pub loop_start: usize,
    /// Loop Ende in Frames (exklusiv), `usize::MAX` heisst Ende des Samples.
    pub loop_end: usize,
    /// Laenge des Crossfades am Loop Ende in Frames. Er braucht Material vor
    /// dem Loop Anfang und ist auf `loop_start` und die Loop Laenge begrenzt.
    pub loop_crossfade: usize,
    /// 0 Anschlagstaerke wirkt nicht, 1 volle Wirkung auf die Lautstaerke.
    pub velocity_amount: f32,
    pub gain: f32,
    pub amp_env: AdsrParams,
    /// One Shot: Note aus startet trotzdem die Release Phase der Huellkurve.
    pub one_shot_release: bool,
    /// Jede neue Note blendet alle anderen Stimmen kurz aus (z. B. Hi Hat).
    pub choke: bool,
    pub steal_policy: StealPolicy,
}

impl Default for SamplerParams {
    fn default() -> Self {
        Self {
            root_note: 60,
            fine_tune_cents: 0.0,
            transpose: 0.0,
            start_offset: 0,
            mode: SamplerMode::OneShot,
            loop_start: 0,
            loop_end: usize::MAX,
            loop_crossfade: 0,
            velocity_amount: 0.7,
            gain: 1.0,
            amp_env: AdsrParams {
                attack: 0.001,
                decay: 0.1,
                sustain: 1.0,
                release: 0.05,
            },
            one_shot_release: false,
            choke: false,
            steal_policy: StealPolicy::Oldest,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum EventKind {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
}

fn finite_or(v: f32, default: f32) -> f32 {
    if v.is_finite() { v } else { default }
}

/// Aus den Parametern und dem Sample abgeleitete Werte fuer den Block.
#[derive(Clone, Copy, Debug)]
struct Cfg {
    frames: usize,
    start: usize,
    looping: bool,
    loop_start: usize,
    loop_end: usize,
    crossfade: usize,
    root: u8,
    /// Feinstimmung und Transponierung in Halbtoenen.
    tune: f64,
    /// Verhaeltnis Sample Rate zu Engine Rate.
    ratio: f64,
    velocity_amount: f32,
    gain: f32,
    fade_len: f32,
}

impl Cfg {
    /// Abspielrate in Frames pro Ausgabe Sample fuer eine Note.
    fn rate(&self, note: u8) -> f64 {
        let semis = (f64::from(note) - f64::from(self.root) + self.tune)
            .clamp(-MAX_SEMITONES, MAX_SEMITONES);
        (semis / 12.0).exp2() * self.ratio
    }
}

/// Wert eines Kanals an Position `i`, ausserhalb des Samples 0.
fn at(buf: &[f32], frames: usize, i: isize) -> f32 {
    match usize::try_from(i) {
        Ok(i) if i < frames => buf.get(i).copied().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Kubische Hermite Interpolation (Catmull Rom) an der Position `pos`.
fn hermite(buf: &[f32], frames: usize, pos: f64) -> f32 {
    let base = pos.floor();
    let t = (pos - base) as f32;
    let i = base as isize;
    let ym1 = at(buf, frames, i - 1);
    let y0 = at(buf, frames, i);
    let y1 = at(buf, frames, i + 1);
    let y2 = at(buf, frames, i + 2);
    let c1 = 0.5 * (y1 - ym1);
    let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
    let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
    ((c3 * t + c2) * t + c1) * t + y0
}

/// Eine Stimme: Leseposition, Rate, Huellkurve und Ausblenden.
#[derive(Clone, Debug)]
struct Voice {
    amp: Adsr,
    pos: f64,
    rate: f64,
    vel_gain: f32,
    active: bool,
    fading: bool,
    fade_gain: f32,
    fade_step: f32,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        Self {
            amp: Adsr::new(sample_rate),
            pos: 0.0,
            rate: 1.0,
            vel_gain: 1.0,
            active: false,
            fading: false,
            fade_gain: 1.0,
            fade_step: 0.0,
        }
    }

    fn start(&mut self, note: u8, velocity: f32, cfg: &Cfg) {
        let a = cfg.velocity_amount;
        self.rate = cfg.rate(note);
        self.pos = cfg.start as f64;
        self.vel_gain = 1.0 - a + a * velocity;
        self.fading = false;
        self.fade_gain = 1.0;
        self.amp.reset();
        self.amp.gate_on();
        self.active = true;
    }

    /// Blendet die Stimme kurz aus, ein laufendes Ausblenden bleibt bestehen.
    fn begin_fade(&mut self, fade_len: f32) {
        if !self.fading {
            self.fading = true;
            self.fade_step = -self.fade_gain / fade_len.max(1.0);
        }
    }

    /// Ende der Stimme.
    fn finish(&mut self) {
        self.active = false;
        self.amp.reset();
    }

    /// Addiert die Stimme auf die Puffer.
    fn render(&mut self, cfg: &Cfg, data: &SampleData, left: &mut [f32], right: &mut [f32]) {
        let frames = cfg.frames;
        let loop_len = cfg.loop_end.saturating_sub(cfg.loop_start);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if !self.active {
                break;
            }
            if !cfg.looping && self.pos >= frames as f64 {
                self.finish();
                if !self.active {
                    break;
                }
            }
            if cfg.looping && self.pos >= cfg.loop_end as f64 {
                let ls = cfg.loop_start as f64;
                self.pos = ls + (self.pos - ls).rem_euclid(loop_len as f64);
            }

            let mut sl = hermite(&data.left, frames, self.pos);
            let mut sr = hermite(&data.right, frames, self.pos);
            if cfg.looping && cfg.crossfade > 0 {
                let xf = cfg.crossfade as f64;
                let from = cfg.loop_end as f64 - xf;
                if self.pos >= from {
                    // Gegen das Material vor dem Loop Anfang ueberblenden.
                    let t = ((self.pos - from) / xf) as f32;
                    let back = self.pos - loop_len as f64;
                    sl = sl * (1.0 - t) + hermite(&data.left, frames, back) * t;
                    sr = sr * (1.0 - t) + hermite(&data.right, frames, back) * t;
                }
            }

            let g = self.amp.next_sample() * self.vel_gain * cfg.gain * self.fade_gain;
            *l += sl * g;
            *r += sr * g;
            self.pos += self.rate;

            if self.fading {
                self.fade_gain += self.fade_step;
                if self.fade_gain <= 0.0 {
                    self.finish();
                }
            }
            if self.active && !self.amp.is_active() {
                self.active = false;
            }
        }
    }
}

/// Sampler mit `N` Stimmen.
#[derive(Clone, Debug)]
pub struct Sampler<const N: usize> {
    sample_rate: f32,
    params: SamplerParams,
    sample: Option<SampleData>,
    voices: [Voice; N],
    /// Verdraengte Stimmen, die noch ausblenden (siehe Moduldoku).
    fading: [Voice; FADE_VOICES],
    pool: VoicePool<N>,
    events: EventQueue<EventKind, EVENT_CAP>,
}

impl<const N: usize> Sampler<N> {
    /// Neuer Sampler ohne Sample, `sample_rate` ist die Rate der Engine.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 1.0 {
            sample_rate
        } else {
            44_100.0
        };
        let params = SamplerParams::default();
        let mut s = Self {
            sample_rate,
            params,
            sample: None,
            voices: std::array::from_fn(|_| Voice::new(sample_rate)),
            fading: std::array::from_fn(|_| Voice::new(sample_rate)),
            pool: VoicePool::new(VoiceMode::Poly, params.steal_policy),
            events: EventQueue::new(),
        };
        s.set_params(&params);
        s
    }

    /// Uebernimmt neue Parameter. Tonhoehe und Startposition gelten ab der
    /// naechsten Note, Modus, Loop und Huellkurve sofort.
    pub fn set_params(&mut self, params: &SamplerParams) {
        let mut p = *params;
        p.fine_tune_cents = finite_or(p.fine_tune_cents, 0.0);
        p.transpose = finite_or(p.transpose, 0.0);
        p.velocity_amount = finite_or(p.velocity_amount, 0.0).clamp(0.0, 1.0);
        p.gain = finite_or(p.gain, 0.0).clamp(0.0, 4.0);
        self.params = p;
        self.pool.set_policy(p.steal_policy);
        for v in self.voices.iter_mut().chain(self.fading.iter_mut()) {
            v.amp.set_params(p.amp_env);
        }
    }

    /// Setzt oder entfernt das Sample und stoppt alle Stimmen sofort.
    ///
    /// Gibt das vorherige Sample zurueck. Der Aufrufer muss es ausserhalb des
    /// Audio Threads freigeben (Collector), denn die letzte Referenz darf nicht
    /// im Audio Thread fallen gelassen werden.
    #[must_use = "das alte Sample darf nicht im Audio Thread freigegeben werden"]
    pub fn set_sample(&mut self, sample: Option<SampleData>) -> Option<SampleData> {
        self.pool.all_notes_off();
        for (i, v) in self.voices.iter_mut().enumerate() {
            v.active = false;
            v.amp.reset();
            self.pool.mark_free(i);
        }
        for v in self.fading.iter_mut() {
            v.active = false;
            v.amp.reset();
        }
        std::mem::replace(&mut self.sample, sample)
    }

    /// Note an, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    ///
    /// Ist die Warteschlange voll, wird die Note verworfen. Uebernimmt eine
    /// belegte Stimme die Note (Klau, gleiche Note), blendet diese parallel in
    /// 4 ms aus, die neue Note startet trotzdem exakt auf `sample_offset`.
    pub fn note_on(&mut self, note: u8, velocity: f32, sample_offset: usize) {
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        self.events
            .push(sample_offset, EventKind::NoteOn { note, velocity });
    }

    /// Note aus, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    ///
    /// Ist die Warteschlange voll, greift das Ereignis sofort, damit keine Note haengt.
    pub fn note_off(&mut self, note: u8, sample_offset: usize) {
        let kind = EventKind::NoteOff { note };
        if !self.events.push(sample_offset, kind) {
            self.apply(kind);
        }
    }

    /// Laesst alle Noten ueber die Huellkurve ausklingen, in jeder Betriebsart,
    /// und verwirft wartende Ereignisse.
    pub fn all_notes_off(&mut self) {
        self.events.clear();
        let mask = self.pool.all_notes_off();
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1u64 << i) != 0 {
                v.amp.gate_off();
            }
        }
    }

    /// Verwirft wartende Ereignisse und blendet alle klingenden Stimmen in 4 ms aus.
    ///
    /// Anders als `all_notes_off` hoert man hier keine Release Phase der Huellkurve:
    /// die Stimmen wandern in den Ausblend Pool, ihre Plaetze sind sofort frei. Das ist der
    /// Transport Stop, nichts klickt und nichts klingt nach.
    pub fn stop_all(&mut self) {
        self.events.clear();
        let Some(cfg) = self.cfg() else { return };
        self.pool.all_notes_off();
        for i in 0..N {
            self.retire(i, cfg.fade_len);
            self.pool.mark_free(i);
        }
    }

    /// Anzahl der klingenden Stimmen, ohne die ausblendenden.
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Werte fuer den Block, `None` ohne oder mit leerem Sample.
    fn cfg(&self) -> Option<Cfg> {
        let data = self.sample.as_ref()?;
        let frames = data.frames();
        if frames == 0 {
            return None;
        }
        let p = &self.params;
        let loop_end = p.loop_end.min(frames);
        let loop_start = p.loop_start.min(loop_end);
        let looping = p.mode == SamplerMode::Loop && loop_end - loop_start >= 2;
        let crossfade = if looping {
            p.loop_crossfade.min(loop_start).min(loop_end - loop_start)
        } else {
            0
        };
        Some(Cfg {
            frames,
            start: p.start_offset.min(frames - 1),
            looping,
            loop_start,
            loop_end,
            crossfade,
            root: p.root_note,
            tune: f64::from(p.transpose) + f64::from(p.fine_tune_cents) / 100.0,
            ratio: f64::from(data.sample_rate) / f64::from(self.sample_rate),
            velocity_amount: p.velocity_amount,
            gain: p.gain,
            fade_len: (FADE_SECONDS * self.sample_rate).max(1.0),
        })
    }

    /// Fuehrt ein Ereignis aus.
    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::NoteOn { note, velocity } => {
                let Some(cfg) = self.cfg() else { return };
                if self.params.choke {
                    // Alle laufenden Stimmen ausblenden, ihre Plaetze sind sofort frei.
                    self.pool.all_notes_off();
                    for i in 0..N {
                        self.retire(i, cfg.fade_len);
                        self.pool.mark_free(i);
                    }
                }
                let voice = self.pool.note_on(note).voice;
                // Eine belegte Stimme (Klau, gleiche Note) blendet aus, die neue startet jetzt.
                self.retire(voice, cfg.fade_len);
                if let Some(v) = self.voices.get_mut(voice) {
                    v.start(note, velocity, &cfg);
                }
            }
            EventKind::NoteOff { note } => {
                if let NoteOff::Release(voice) = self.pool.note_off(note) {
                    let one_shot = self.params.mode == SamplerMode::OneShot;
                    let release = !one_shot || self.params.one_shot_release;
                    if let Some(v) = self.voices.get_mut(voice).filter(|_| release) {
                        v.amp.gate_off();
                    }
                }
            }
        }
    }

    /// Verschiebt die Stimme `i` (falls klingend) in den Ausblend Pool und macht
    /// ihren Platz frei. Nimmt einen freien Platz, sonst den leisesten.
    fn retire(&mut self, i: usize, fade_len: f32) {
        let Some(v) = self.voices.get_mut(i).filter(|v| v.active) else {
            return;
        };
        let mut old = v.clone();
        old.begin_fade(fade_len);
        v.finish();
        let slot = self
            .fading
            .iter_mut()
            .min_by(|a, b| match (a.active, b.active) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => a.fade_gain.total_cmp(&b.fade_gain),
            });
        if let Some(slot) = slot {
            *slot = old;
        }
    }

    /// Fuehrt alle Ereignisse aus, die bis `pos` faellig sind, in Eingangsreihenfolge.
    fn apply_due(&mut self, pos: usize) {
        while let Some(kind) = self.events.pop_due(pos) {
            self.apply(kind);
        }
    }

    /// Rechnet einen Block und ueberschreibt die Puffer.
    ///
    /// Bei unterschiedlich langen Puffern zaehlt der kuerzere.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        left.fill(0.0);
        right.fill(0.0);

        let mut pos = 0;
        while pos < len {
            self.apply_due(pos);
            let next = self.events.next_offset().unwrap_or(len);
            let end = next.clamp(pos + 1, len);
            if let (Some(l), Some(r)) = (left.get_mut(pos..end), right.get_mut(pos..end)) {
                self.render_range(l, r);
            }
            pos = end;
        }
        // Wartende Ereignisse ruecken in den naechsten Block.
        self.events.advance(len);

        if let Some(l) = left.get_mut(..len) {
            sanitize_slice(l);
        }
        if let Some(r) = right.get_mut(..len) {
            sanitize_slice(r);
        }
    }

    /// Rechnet alle klingenden Stimmen ueber einen Bereich ohne Ereignisse.
    fn render_range(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (Some(cfg), Some(data)) = (self.cfg(), self.sample.as_ref()) else {
            return;
        };
        for (i, v) in self.voices.iter_mut().enumerate() {
            if !v.active {
                continue;
            }
            v.render(&cfg, data, left, right);
            self.pool.set_level(i, v.amp.level());
            if !v.active {
                self.pool.mark_free(i);
            }
        }
        for v in self.fading.iter_mut().filter(|v| v.active) {
            v.render(&cfg, data, left, right);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn env() -> AdsrParams {
        AdsrParams {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.005,
        }
    }

    fn mono(v: Vec<f32>, rate: f32) -> SampleData {
        SampleData::mono(v.into(), rate)
    }

    fn sine(freq: f32, rate: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                (std::f64::consts::TAU * f64::from(freq) * i as f64 / f64::from(rate)).sin() as f32
            })
            .collect()
    }

    fn sampler(data: SampleData, mode: SamplerMode) -> Sampler<4> {
        let mut s = Sampler::new(SR);
        s.set_params(&SamplerParams {
            mode,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        drop(s.set_sample(Some(data)));
        s
    }

    fn block(s: &mut Sampler<4>, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![1.0; n];
        let mut r = vec![1.0; n];
        s.render(&mut l, &mut r);
        (l, r)
    }

    /// Indizes, an denen das Signal von unten nach oben durch 0 geht.
    fn up_crossings(x: &[f32]) -> Vec<usize> {
        (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect()
    }

    /// Vergleich mit Toleranz, die Huellkurve erreicht 1.0 nur auf ein ULP genau.
    fn same(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    fn nonzero(x: &[f32]) -> usize {
        x.iter().filter(|v| **v != 0.0).count()
    }

    #[test]
    fn root_note_plays_original_speed_sample_exact() {
        let src: Vec<f32> = (0..500).map(|i| ((i as f32) * 0.37).sin() * 0.8).collect();
        let mut s = sampler(mono(src.clone(), SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 600);
        assert!(same(&l[..500], &src));
        assert!(same(&r[..500], &src));
        assert!(l[500..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn octave_up_halves_length_and_doubles_frequency() {
        let mut s = sampler(mono(vec![0.5; 4800], SR), SamplerMode::OneShot);
        s.note_on(72, 1.0, 0);
        let (l, _) = block(&mut s, 6000);
        let n = nonzero(&l);
        assert!((2398..=2402).contains(&n), "length {n}");

        let wave = mono(sine(440.0, SR, 9600), SR);
        let mut at_root = sampler(wave.clone(), SamplerMode::OneShot);
        at_root.note_on(60, 1.0, 0);
        let (a, _) = block(&mut at_root, 4800);
        let mut up = sampler(wave, SamplerMode::OneShot);
        up.note_on(72, 1.0, 0);
        let (b, _) = block(&mut up, 4800);
        let (ca, cb) = (up_crossings(&a).len(), up_crossings(&b).len());
        assert!((43..=45).contains(&ca), "{ca}");
        assert!((87..=89).contains(&cb), "{cb}");
    }

    #[test]
    fn sample_rate_conversion_keeps_pitch() {
        let mut s = sampler(
            mono(sine(1000.0, 44_100.0, 22_050), 44_100.0),
            SamplerMode::OneShot,
        );
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 12_000);
        let c = up_crossings(&l);
        assert!(c.len() > 200);
        let span = (c[c.len() - 1] - c[0]) as f32 / SR;
        let freq = (c.len() - 1) as f32 / span;
        assert!((freq - 1000.0).abs() < 5.0, "{freq}");
    }

    #[test]
    fn fine_tune_and_transpose_shift_pitch() {
        let wave = mono(sine(440.0, SR, 9600), SR);
        let count = |transpose: f32, cents: f32| {
            let mut s = sampler(wave.clone(), SamplerMode::OneShot);
            let mut p = SamplerParams {
                mode: SamplerMode::OneShot,
                amp_env: env(),
                ..SamplerParams::default()
            };
            p.transpose = transpose;
            p.fine_tune_cents = cents;
            s.set_params(&p);
            s.note_on(60, 1.0, 0);
            let (l, _) = block(&mut s, 4800);
            up_crossings(&l).len()
        };
        assert!((43..=45).contains(&count(0.0, 0.0)));
        assert!((87..=89).contains(&count(12.0, 0.0)));
        assert!((87..=89).contains(&count(0.0, 1200.0)));
    }

    #[test]
    fn one_shot_plays_to_end_and_ignores_note_off() {
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        s.note_off(60, 100);
        let (l, _) = block(&mut s, 1500);
        assert!(same(&l[..1000], &[0.5; 1000]));
        assert!(l[1000..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn one_shot_release_option_lets_note_off_fade_out() {
        let mut s = sampler(mono(vec![0.5; 20_000], SR), SamplerMode::OneShot);
        let mut p = SamplerParams {
            mode: SamplerMode::OneShot,
            amp_env: env(),
            one_shot_release: true,
            ..SamplerParams::default()
        };
        p.velocity_amount = 0.0;
        s.set_params(&p);
        s.note_on(60, 1.0, 0);
        s.note_off(60, 100);
        let (l, _) = block(&mut s, 1000);
        assert!((l[99] - 0.5).abs() < 1e-6);
        assert!(l[500..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn gate_releases_on_note_off() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::Gate);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 1000);
        assert!(same(&l, &[1.0; 1000]));
        s.note_off(60, 0);
        let (l, _) = block(&mut s, 1000);
        // Release 5 ms sind 240 Samples.
        assert!(l[0] > 0.9 && l[100] < l[0] && l[100] > 0.0);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn gate_stops_at_sample_end() {
        let mut s = sampler(mono(vec![1.0; 300], SR), SamplerMode::Gate);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 600);
        assert_eq!(nonzero(&l), 300);
        assert_eq!(s.active_voices(), 0);
    }

    fn loop_sampler(crossfade: usize) -> Sampler<4> {
        let mut s = sampler(mono(sine(300.0, SR, 4800), SR), SamplerMode::Loop);
        s.set_params(&SamplerParams {
            mode: SamplerMode::Loop,
            amp_env: env(),
            velocity_amount: 0.0,
            loop_start: 1000,
            loop_end: 3000,
            loop_crossfade: crossfade,
            ..SamplerParams::default()
        });
        s
    }

    fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn loop_with_crossfade_has_no_discontinuity() {
        let mut s = loop_sampler(500);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 20_000);
        // Eine Sinus Periode bei 300 Hz springt hoechstens um etwa 0.04 pro Sample.
        assert!(max_step(&l[100..]) < 0.1, "{}", max_step(&l[100..]));
        let tail: f32 = l[19_000..].iter().map(|v| v * v).sum::<f32>() / 1000.0;
        assert!(tail > 0.05, "loop verstummt: {tail}");
        assert_eq!(s.active_voices(), 1);
    }

    #[test]
    fn loop_without_crossfade_clicks_and_release_ends_loop() {
        let mut s = loop_sampler(0);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 8000);
        assert!(max_step(&l[100..]) > 0.5);
        s.note_off(60, 0);
        let (l, _) = block(&mut s, 1000);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn choke_cuts_previous_voice() {
        let run = |choke: bool| {
            let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::Gate);
            s.set_params(&SamplerParams {
                mode: SamplerMode::Gate,
                amp_env: env(),
                velocity_amount: 0.0,
                choke,
                ..SamplerParams::default()
            });
            s.note_on(60, 1.0, 0);
            block(&mut s, 100);
            s.note_on(62, 1.0, 0);
            let (l, _) = block(&mut s, 600);
            (l, s.active_voices())
        };
        let (l, voices) = run(true);
        assert_eq!(voices, 1);
        assert!(l[0] > 1.5, "kurzes Ueberblenden: {}", l[0]);
        assert!(l[300..].iter().all(|v| (*v - 1.0).abs() < 1e-3));
        assert!(l.windows(2).all(|w| w[1] <= w[0] + 1e-3));
        let (l, voices) = run(false);
        assert_eq!(voices, 2);
        assert!(l[300..].iter().all(|v| (*v - 2.0).abs() < 1e-3));
    }

    #[test]
    fn note_at_sample_offset_starts_exactly_there() {
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 100);
        let (l, r) = block(&mut s, 256);
        for x in [&l, &r] {
            assert!(x[..100].iter().all(|v| *v == 0.0));
            assert!((x[100] - 0.5).abs() < 1e-6);
        }
        // Versatz ueber die Blockgrenze hinweg.
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 300);
        let (l, _) = block(&mut s, 256);
        assert!(l.iter().all(|v| *v == 0.0));
        let (l, _) = block(&mut s, 256);
        assert!(l[..44].iter().all(|v| *v == 0.0));
        assert!((l[44] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn more_notes_than_voices_steals() {
        let mut s: Sampler<2> = Sampler::new(SR);
        s.set_params(&SamplerParams {
            mode: SamplerMode::Gate,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        drop(s.set_sample(Some(mono(vec![1.0; 48_000], SR))));
        for n in [60, 62, 64] {
            s.note_on(n, 1.0, 0);
        }
        let mut l = vec![0.0; 1000];
        let mut r = vec![0.0; 1000];
        s.render(&mut l, &mut r);
        assert_eq!(s.active_voices(), 2);
        // Waehrend des Ausblendens klingen kurz drei Stimmen (zwei plus die geklaute).
        assert!(l.iter().all(|v| v.is_finite() && *v <= 3.0 + 1e-3));
        // Die geklaute Stimme blendet aus, die dritte Note startet sofort.
        assert!((l[999] - 2.0).abs() < 1e-3, "{}", l[999]);
        for n in 0..100u8 {
            s.note_on(n, 1.0, 0);
        }
        s.render(&mut l, &mut r);
        assert!(s.active_voices() <= 2);
    }

    #[test]
    fn rehit_starts_exactly_at_offset_while_old_voice_fades() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 100);
        s.note_on(60, 1.0, 10);
        let (l, _) = block(&mut s, 400);
        // Vor dem Versatz klingt nur die alte Stimme in voller Lautstaerke.
        assert!(l[..10].iter().all(|v| (*v - 1.0).abs() < 1e-3));
        // Genau auf dem Versatz setzt die neue Stimme voll ein, die alte blendet parallel aus.
        assert!(l[10] > 1.9, "{}", l[10]);
        // Die alte Stimme ist nach etwa 4 ms (192 Frames) weg, es bleibt nur die neue.
        assert!(l[10..202].windows(2).all(|w| w[1] <= w[0] + 1e-4));
        assert!(l[206..].iter().all(|v| (*v - 1.0).abs() < 1e-3));
    }

    #[test]
    fn rehit_fade_has_no_click() {
        // Tiefe Sinuswelle: ihr Anstieg pro Sample ist klein, ein Sprung faellt sofort auf.
        let wave = mono(sine(200.0, SR, 48_000), SR);
        let mut s = sampler(wave, SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 333);
        s.note_on(60, 1.0, 17);
        let (l, _) = block(&mut s, 600);
        // Zwei Sinuswellen (je hoechstens 0.027 je Sample) plus die Fade Rampe (1/192).
        assert!(max_step(&l) < 0.065, "{}", max_step(&l));
    }

    #[test]
    fn stop_all_drops_queued_notes() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 300);
        block(&mut s, 100);
        s.stop_all();
        let (l, _) = block(&mut s, 1000);
        assert!(l.iter().all(|v| *v == 0.0), "wartende Note klang noch");
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn stop_all_fades_sounding_voices_without_click() {
        let wave = mono(sine(200.0, SR, 48_000), SR);
        let mut s = sampler(wave, SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 333);
        s.stop_all();
        assert_eq!(s.active_voices(), 0);
        let (l, _) = block(&mut s, 600);
        // Ausblenden in 4 ms (192 Frames), danach Stille, kein Sprung.
        assert!(l[0].abs() > 0.0 || l[1].abs() > 0.0, "kein Ausblenden");
        assert!(l[200..].iter().all(|v| *v == 0.0));
        assert!(max_step(&l) < 0.05, "{}", max_step(&l));
    }

    #[test]
    fn steal_with_all_voices_busy_is_still_on_time() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::Gate);
        for n in [60, 61, 62, 63] {
            s.note_on(n, 1.0, 0);
        }
        block(&mut s, 100);
        s.note_on(64, 1.0, 20);
        let (l, _) = block(&mut s, 400);
        assert!((l[19] - 4.0).abs() < 1e-3, "{}", l[19]);
        // Fuenf Stimmen auf dem Versatz: vier alte (eine davon blendet aus) und die neue.
        assert!(l[20] > 4.9, "{}", l[20]);
        assert!((l[300] - 4.0).abs() < 1e-3, "{}", l[300]);
        assert_eq!(s.active_voices(), 4);
    }

    #[test]
    fn choke_with_many_voices_fades_all_and_new_note_is_on_time() {
        let mut s: Sampler<4> = Sampler::new(SR);
        s.set_params(&SamplerParams {
            mode: SamplerMode::Gate,
            amp_env: env(),
            velocity_amount: 0.0,
            choke: true,
            ..SamplerParams::default()
        });
        drop(s.set_sample(Some(mono(vec![1.0; 48_000], SR))));
        // Choke wirkt je Note, also bleibt nach jeder Note eine Stimme plus ihre Fades.
        for (i, n) in [60, 61, 62, 63].into_iter().enumerate() {
            s.note_on(n, 1.0, i * 10);
        }
        let mut l = vec![0.0; 600];
        let mut r = vec![0.0; 600];
        s.render(&mut l, &mut r);
        assert_eq!(s.active_voices(), 1);
        assert!(l[30] > 1.5, "{}", l[30]);
        assert!(l[300..].iter().all(|v| (*v - 1.0).abs() < 1e-3));
    }

    #[test]
    fn empty_or_missing_sample_is_silent_and_safe() {
        let mut s: Sampler<4> = Sampler::new(SR);
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 256);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);

        drop(s.set_sample(Some(mono(Vec::new(), SR))));
        s.note_on(60, 1.0, 0);
        s.note_off(60, 10);
        let (l, r) = block(&mut s, 256);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn start_offset_skips_the_beginning() {
        let src: Vec<f32> = (0..500).map(|i| 0.001 * (i + 1) as f32).collect();
        let mut s = sampler(mono(src.clone(), SR), SamplerMode::OneShot);
        s.set_params(&SamplerParams {
            start_offset: 100,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 600);
        assert!(same(&l[..400], &src[100..]));
        assert!(l[400..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn velocity_scales_amplitude() {
        let mut s = sampler(mono(vec![1.0; 1000], SR), SamplerMode::OneShot);
        s.set_params(&SamplerParams {
            amp_env: env(),
            velocity_amount: 1.0,
            ..SamplerParams::default()
        });
        s.note_on(60, 0.5, 0);
        let (l, _) = block(&mut s, 100);
        assert!((l[50] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn set_sample_returns_old_sample_and_stops_voices() {
        let first = mono(vec![0.5; 1000], SR);
        let mut s = sampler(first, SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 10);
        assert_eq!(s.active_voices(), 1);
        let old = s.set_sample(Some(mono(vec![0.25; 1000], SR)));
        assert_eq!(old.map(|d| d.frames()), Some(1000));
        assert_eq!(s.active_voices(), 0);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 10);
        assert!((l[5] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn all_notes_off_releases_and_unequal_buffers_are_safe() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 100);
        s.all_notes_off();
        let (l, _) = block(&mut s, 600);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);

        s.note_on(60, 1.0, 0);
        let mut l = vec![1.0; 100];
        let mut r = vec![1.0; 60];
        s.render(&mut l, &mut r);
        assert!((l[0] - 1.0).abs() < 1e-6);
        assert!((r[59] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn non_finite_sample_data_is_sanitized() {
        let mut s = sampler(
            mono(vec![f32::NAN, f32::INFINITY, 0.5, 0.5, 0.5], SR),
            SamplerMode::OneShot,
        );
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 64);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }
}
