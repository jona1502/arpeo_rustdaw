//! Pruefstand fuer die Tonhoehen Korrektur: eine nachgebildete Gesangsstimme mit den Unarten echter
//! Stimmen, dazu Kennzahlen gegen die bekannte Tonhoehe.
//!
//! Quelle und Filter getrennt: ein Stimmband Impuls mit Schwankungen je Periode regt vier
//! Formanten an. Dazu kommen Hauch, Konsonanten, Atem, Raum und Uebersprechen.

use super::Tuner;
use super::probe::{cents_off, db, note_hz, rms};
use crate::effect::Effect;
use crate::rack::RackEffect;
use crate::testutil::SR;
use std::f64::consts::TAU;

const RATE: f64 = SR as f64;

/// Formanten der Vokale a, i, u, e, o und des Summens in Hz.
const VOWELS: [[f64; 4]; 6] = [
    [730.0, 1_090.0, 2_440.0, 3_400.0],
    [280.0, 2_250.0, 2_900.0, 3_500.0],
    [310.0, 870.0, 2_250.0, 3_300.0],
    [500.0, 1_800.0, 2_500.0, 3_400.0],
    [540.0, 850.0, 2_400.0, 3_300.0],
    [260.0, 1_000.0, 2_200.0, 3_200.0],
];
const WIDTHS: [f64; 4] = [80.0, 100.0, 130.0, 200.0];

/// Was vor einem Ton klingt.
#[derive(Clone, Copy, PartialEq)]
pub enum Lead {
    /// Gebunden, die Stimme gleitet vom vorigen Ton.
    Legato,
    /// Zischlaut.
    Hiss,
    /// Verschluss mit Knall.
    Stop,
    /// Pause mit Atem.
    Breath,
}

#[derive(Clone, Copy)]
pub struct Note {
    pub midi: f64,
    pub secs: f64,
    pub vowel: usize,
    pub lead: Lead,
}

/// Eigenheiten der Stimme und der Aufnahme.
#[derive(Clone, Copy)]
pub struct Style {
    /// Schwankung der Periode und der Staerke je Impuls (Standardabweichung).
    pub jitter: f64,
    pub shimmer: f64,
    pub breath: f64,
    /// Vibrato in Halbtoenen, die Rate wandert um 5.5 Hz.
    pub vibrato: f64,
    /// Einschwingen von unten in Halbtoenen.
    pub scoop: f64,
    /// Verstimmung in Cent.
    pub off: f64,
    /// Jeder zweite Impuls schwaecher und versetzt am Ende der Toene.
    pub creak: f64,
    pub room: f64,
    pub bleed: f64,
    /// Pegel springt von Ton zu Ton um so viele dB.
    pub jumps: f64,
    /// So viele Halbtoene rutscht ein Ton bis zu seinem Ende weg, abwechselnd nach unten und oben.
    pub slide: f64,
    /// Unregelmaessiges Zittern der Tonhoehe in Halbtoenen (Standardabweichung).
    pub shake: f64,
}

pub const CLEAN: Style = Style {
    jitter: 0.002,
    shimmer: 0.02,
    breath: 0.01,
    vibrato: 0.0,
    scoop: 0.0,
    off: 0.0,
    creak: 0.0,
    room: 0.0,
    bleed: 0.0,
    jumps: 0.0,
    slide: 0.0,
    shake: 0.0,
};

pub struct Take {
    pub x: Vec<f32>,
    /// Gesungene Tonhoehe je Sample in Halbtoenen, 0 ohne Stimme.
    pub pitch: Vec<f32>,
    /// Gemeinte Note, 0 ohne Stimme.
    pub want: Vec<f32>,
}

/// Reproduzierbarer Zufall von -1 bis 1.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }

    /// Ungefaehr normalverteilt mit Streuung 1.
    fn bell(&mut self) -> f64 {
        (0..4).map(|_| self.roll()).sum::<f64>() * 0.866
    }
}

/// Fluss durch die Stimmbaender ueber eine Periode.
fn flow(phase: f64) -> f64 {
    if phase < 0.4 {
        0.5 - 0.5 * (TAU * 0.5 * phase / 0.4).cos()
    } else if phase < 0.58 {
        (TAU * 0.25 * (phase - 0.4) / 0.18).cos()
    } else {
        0.0
    }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Singt eine Tonfolge.
pub fn sing(notes: &[Note], style: Style, seed: u32) -> Take {
    let mut dice = Dice(seed | 1);
    let mut take = Take {
        x: vec![0.0; 2_400],
        pitch: vec![0.0; 2_400],
        want: vec![0.0; 2_400],
    };
    let (mut phase, mut pulse, mut odd) = (0.0, (1.0, 1.0), false);
    let (mut last_flow, mut turn) = (0.0, 0.0);
    let mut state = [[0.0f64; 2]; 4];
    let mut formants = VOWELS[0];
    let (mut last_noise, mut wander) = (0.0, 0.0);
    let mut shake = (0.0, 0.0);
    let mut before: Option<f64> = None;
    let mut level = 1.0;
    for (n, note) in notes.iter().enumerate() {
        let rest = match note.lead {
            Lead::Legato => 0.0,
            Lead::Hiss => 0.12,
            Lead::Stop => 0.07,
            Lead::Breath => 0.3,
        };
        let rest = (rest * RATE) as usize;
        let len = (note.secs * RATE) as usize;
        if rest > 0 {
            before = None;
        }
        let joined = notes.get(n + 1).is_some_and(|n| n.lead == Lead::Legato);
        let goal_level = if n % 2 == 1 {
            (-style.jumps / 20.0 * std::f64::consts::LN_10).exp()
        } else {
            1.0
        };
        let slide = if n % 2 == 1 {
            style.slide
        } else {
            -style.slide
        };
        for i in 0..rest + len {
            let noise = dice.roll();
            let hiss = noise - last_noise;
            last_noise = noise;
            let mut direct = 0.0;
            let mut source = 0.0;
            let mut now = (0.0, 0.0);
            if i < rest {
                let at = i as f64 / rest as f64;
                let hump = (TAU * 0.5 * at).sin();
                match note.lead {
                    Lead::Hiss => direct = 0.05 * hump * hiss,
                    Lead::Stop if at > 0.85 => direct = 0.12 * (1.0 - at) / 0.15 * hiss,
                    Lead::Breath => source = 0.01 * hump * noise,
                    _ => {}
                }
            } else {
                let i = i - rest;
                let t = i as f64 / RATE;
                let left = (len - i) as f64 / RATE;
                let glide = match before {
                    Some(from) => (from - note.midi) * (1.0 - smooth(t / 0.06)),
                    None => -style.scoop * (1.0 - smooth(t / 0.09)),
                };
                turn += TAU * (5.5 + 0.8 * (0.9 * t).sin()) / RATE;
                let sway = style.vibrato * smooth((t - 0.15) / 0.2) * turn.sin();
                wander += (dice.roll() * 0.9 - wander) * 4.0e-5;
                if style.shake > 0.0 {
                    // Zwei Tiefpaesse bei 4 Hz, auf Streuung 1 gebracht.
                    shake.0 += (dice.roll() - shake.0) * 5.2e-4;
                    shake.1 += (shake.0 - shake.1) * 5.2e-4;
                }
                let loose = 152.0 * style.shake * shake.1 + slide * i as f64 / len as f64;
                let sung = note.midi + style.off / 100.0 + glide + sway + 4.0 * wander + loose;
                now = (sung, note.midi);
                phase += pulse.0 * note_hz(sung) / RATE;
                if phase >= 1.0 {
                    phase -= 1.0;
                    odd = !odd;
                    let fading = if joined {
                        0.0
                    } else {
                        smooth((0.14 - left) / 0.06)
                    };
                    let creak = style.creak * fading;
                    let weak = if odd { creak } else { 0.0 };
                    let wobble = 1.0 + (style.jitter + 0.01 * creak) * dice.bell();
                    let loud = 1.0 + style.shimmer * dice.bell();
                    pulse = (wobble, loud * (1.0 - 0.6 * weak));
                }
                let open = flow(phase) * pulse.1;
                // Der Pegel folgt dem Atem, nicht schlagartig.
                level += (goal_level - level) * 1.5e-3;
                let start = if before.is_some() {
                    1.0
                } else {
                    smooth(t / 0.03)
                };
                let end = if joined { 1.0 } else { smooth(left / 0.05) };
                let slope = (open - last_flow) * RATE / note_hz(sung) / 6.0;
                last_flow = open;
                source = level * start * end * (slope + style.breath * noise * (0.3 + open));
            }
            let goal = VOWELS[note.vowel];
            for (f, g) in formants.iter_mut().zip(goal) {
                *f += (g - *f) * 8.0e-4;
            }
            let mut y = source;
            for ((s, f), w) in state.iter_mut().zip(formants).zip(WIDTHS) {
                let r = (-TAU * 0.5 * w / RATE).exp();
                let (b, c) = (2.0 * r * (TAU * f / RATE).cos(), -r * r);
                y = (1.0 - b - c) * y + b * s[0] + c * s[1];
                *s = [y, s[0]];
            }
            take.x.push((0.25 * y + direct) as f32);
            take.pitch.push(now.0 as f32);
            take.want.push(now.1 as f32);
        }
        before = Some(note.midi + slide);
    }
    for v in [&mut take.pitch, &mut take.want, &mut take.x] {
        v.extend([0.0; 4_800]);
    }
    add_room(&mut take.x, style.room);
    add_bleed(&mut take.x, style.bleed);
    take
}

/// Leiser Raum aus vier Echos mit Rueckfuehrung.
fn add_room(x: &mut [f32], amount: f64) {
    if amount == 0.0 {
        return;
    }
    let dry = x.to_vec();
    for delay in [1_423, 1_789, 2_113, 2_399] {
        let mut tail = vec![0.0f32; x.len()];
        for i in delay..x.len() {
            tail[i] = dry[i - delay] + 0.75 * tail[i - delay];
            x[i] += 0.25 * amount as f32 * tail[i];
        }
    }
}

/// Uebersprechen: wechselnde Dreiklaenge und ein Schlag je halbe Sekunde.
fn add_bleed(x: &mut [f32], amount: f64) {
    if amount == 0.0 {
        return;
    }
    let loud = rms(x) * amount;
    let mut dice = Dice(99);
    let mut phases = [0.0f64; 3];
    for (i, v) in x.iter_mut().enumerate() {
        let chord = [[48.0, 55.0, 64.0], [53.0, 57.0, 60.0], [55.0, 59.0, 62.0]][i / 48_000 % 3];
        let mut y = 0.0;
        for (p, n) in phases.iter_mut().zip(chord) {
            *p = (*p + note_hz(n) / RATE).fract();
            y += 2.0 * *p - 1.0;
        }
        let beat = (-((i % 24_000) as f64) / 1_500.0).exp();
        *v += (loud * (y + 2.0 * beat * dice.roll())) as f32;
    }
}

/// Eine Phrase mit allen Vokalen, gebundenen Laeufen und langen Toenen um `root`.
pub fn phrase(root: f64) -> Vec<Note> {
    use Lead::{Breath, Hiss, Legato, Stop};
    [
        (0.0, 0.45, 0, Hiss),
        (4.0, 0.35, 1, Stop),
        (7.0, 0.4, 2, Legato),
        (5.0, 0.12, 3, Legato),
        (4.0, 0.12, 4, Legato),
        (2.0, 0.12, 0, Legato),
        (0.0, 0.5, 2, Breath),
        (-1.0, 0.25, 5, Legato),
        (0.0, 0.5, 1, Legato),
        (12.0, 0.4, 0, Stop),
    ]
    .map(|(up, secs, vowel, lead)| Note {
        midi: root + up,
        secs,
        vowel,
        lead,
    })
    .to_vec()
}

/// Kennzahlen eines Durchlaufs.
#[derive(Debug, Default, Clone, Copy)]
pub struct Score {
    /// Anteile in Prozent der stimmhaften Zeit: Oktave falsch, sonst ueber 0.8 Halbtoene falsch,
    /// kein Ton erkannt, falsche Zielnote.
    pub octave: f64,
    pub gross: f64,
    pub missed: f64,
    pub wrong_note: f64,
    /// Zu viele Wechsel zwischen stimmhaft und stimmlos und zwischen Zielnoten.
    pub flips: usize,
    pub flutter: usize,
    /// Zeit vom Beginn eines Tons bis zur richtigen Zielnote am Ausgang in ms: Mitte und schlechteste.
    pub onset: (f64, f64),
    /// Abstand des Ausgangs von der Zielnote in Cent: Mitte und 95 %.
    pub cents: (f64, f64),
    pub clicks: usize,
    /// Rest gegen das Original in stimmlosen Teilen in dB.
    pub unvoiced: f64,
}

fn percentile(values: &mut [f64], part: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let at = (values.len() as f64 * part) as usize;
    values
        .get(at.min(values.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0)
}

/// Laesst den Effekt laufen und vergleicht mit der Wahrheit. Liefert auch den Ausgang.
pub fn judge(fx: &mut Tuner, take: &Take) -> (Score, Vec<f32>) {
    const HOP: usize = 96;
    const SLACK: usize = 1_440;
    let mut out = take.x.clone();
    let mut other = take.x.clone();
    let latency = fx.latency_samples();
    let mut s = Score::default();
    let (mut voiced, mut held, mut spoken) = (0usize, 0usize, 0usize);
    let (mut octave, mut gross, mut missed, mut wrong) = (0usize, 0usize, 0usize, 0usize);
    let (mut last, mut note, mut switches, mut changes) = (false, 0.0f32, 0i64, 0i64);
    let mut arrivals: Vec<(usize, f32, Option<usize>)> = Vec::new();
    for (i, w) in take.want.windows(2).enumerate() {
        if w[1] > 0.0 && w[1] != w[0] {
            arrivals.push((i + 1, w[1], None));
        }
    }
    let notes = arrivals.len() as i64;
    let voices = take
        .want
        .windows(2)
        .filter(|w| (w[0] > 0.0) != (w[1] > 0.0))
        .count() as i64;
    for (n, (l, r)) in out.chunks_mut(HOP).zip(other.chunks_mut(HOP)).enumerate() {
        fx.process(l, r);
        let end = ((n + 1) * HOP).min(take.x.len());
        let past = &take.pitch[end.saturating_sub(SLACK)..end];
        let reading = fx.reading().tone;
        let all = past.len() == SLACK && past.iter().all(|&p| p > 0.0);
        if reading.is_some() != last {
            last = !last;
            switches += 1;
        }
        voiced += usize::from(all);
        let Some(reading) = reading else {
            missed += usize::from(all);
            continue;
        };
        spoken += 1;
        let off = past
            .iter()
            .step_by(24)
            .filter(|&&p| p > 0.0)
            .map(|p| (p - reading.pitch).abs())
            .fold(f32::MAX, f32::min);
        if off < f32::MAX {
            octave += usize::from((off % 12.0 - 6.0).abs() > 4.5 && off > 6.0);
            gross += usize::from(off > 0.8);
        }
        if reading.note.unwrap_or(0) as f32 != note {
            note = reading.note.unwrap_or(0) as f32;
            changes += 1;
        }
        let want = take.want[end - 1];
        let steady = take.want[end.saturating_sub(4_800)..end]
            .iter()
            .all(|&w| w == want);
        if want > 0.0 && steady {
            held += 1;
            wrong += usize::from(note != want);
        }
        let due = arrivals.iter_mut().rev().find(|a| a.0 < end);
        if let Some(due) = due
            && due.2.is_none()
            && note == due.1
        {
            due.2 = Some(end);
        }
    }
    let share = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
    s.octave = share(octave, spoken);
    s.gross = share(gross, spoken);
    s.missed = share(missed, voiced);
    s.wrong_note = share(wrong, held);
    s.flips = (switches - voices).max(0) as usize;
    s.flutter = (changes - notes).max(0) as usize;
    // Der Ausgang kommt um die Latenz spaeter, so lange darf die Erkennung brauchen.
    let mut waits: Vec<f64> = arrivals
        .iter()
        .map(|a| match a.2 {
            Some(at) => (at as f64 - (a.0 + latency) as f64).max(0.0) / RATE * 1e3,
            None => 999.0,
        })
        .collect();
    s.onset = (percentile(&mut waits, 0.5), percentile(&mut waits, 1.0));
    out.drain(..latency.min(out.len()));
    let mut cents = Vec::new();
    let mut from = 0;
    while from < out.len() {
        let want = take.want[from];
        let len = take.want[from..].iter().take_while(|&&w| w == want).count();
        let to = (from + len).min(out.len());
        let part = 2_880;
        if want > 0.0 {
            let mut at = from + 4_800;
            while at + part + 2_400 < to {
                cents.push(cents_off(&out[at..at + part], SR, note_hz(f64::from(want))).abs());
                at += part / 2;
            }
        }
        from = to.max(from + 1);
    }
    s.cents = (percentile(&mut cents, 0.5), percentile(&mut cents, 0.95));
    s.clicks = clicks(&out, &take.x);
    let (mut rest, mut original) = (Vec::new(), Vec::new());
    for at in (2_400..out.len().saturating_sub(2_400)).step_by(48) {
        if take.want[at - 2_400..at + 2_400].iter().all(|&w| w == 0.0) {
            for i in at..at + 48 {
                rest.push(out[i] - take.x[i]);
                original.push(take.x[i]);
            }
        }
    }
    s.unvoiced = if rest.is_empty() {
        -99.0
    } else {
        db(rms(&rest) / rms(&original).max(1e-9))
    };
    (s, out)
}

/// Stellen, an denen der Ausgang viel schaerfer knickt als das Original in der Naehe.
pub fn clicks(out: &[f32], x: &[f32]) -> usize {
    let bend = |x: &[f32]| -> Vec<f32> {
        x.windows(4)
            .map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs())
            .collect()
    };
    let part = 480;
    let tops = |x: &[f32]| -> Vec<f32> {
        bend(x)
            .chunks(part)
            .map(|c| c.iter().copied().fold(0.0, f32::max))
            .collect()
    };
    let (out, x) = (tops(out), tops(x));
    out.iter()
        .enumerate()
        .filter(|&(i, &v)| {
            let near = &x[i.saturating_sub(3)..(i + 4).min(x.len())];
            v > 2.0 * near.iter().copied().fold(0.0, f32::max) + 5e-4
        })
        .count()
}

/// Die Faelle der Messung: Name, Eigenheiten.
pub fn cases() -> [(&'static str, Style); 9] {
    let real = Style {
        jitter: 0.006,
        shimmer: 0.05,
        breath: 0.04,
        vibrato: 0.3,
        scoop: 1.0,
        off: 15.0,
        ..CLEAN
    };
    [
        ("sauber", CLEAN),
        ("echt", real),
        (
            "hauchig",
            Style {
                breath: 0.2,
                ..real
            },
        ),
        (
            "Vibrato weit",
            Style {
                vibrato: 0.8,
                scoop: 0.0,
                off: 0.0,
                ..real
            },
        ),
        ("Schleifen", Style { scoop: 3.0, ..real }),
        ("Knarren", Style { creak: 1.0, ..real }),
        (
            "Pegelspruenge",
            Style {
                jumps: 15.0,
                ..real
            },
        ),
        ("Raum", Style { room: 0.15, ..real }),
        (
            "Playback -25 dB",
            Style {
                bleed: 0.032,
                ..real
            },
        ),
    ]
}

/// Eine einfache Melodie in Dur ueber `root` mit gehaltenen Toenen und einem Lauf.
pub fn tune(root: f64) -> Vec<Note> {
    use Lead::{Breath, Hiss, Legato, Stop};
    [
        (0.0, 0.6, 0, Hiss),
        (2.0, 0.5, 1, Breath),
        (4.0, 0.8, 2, Stop),
        (5.0, 0.5, 3, Legato),
        (4.0, 0.5, 4, Legato),
        (2.0, 0.9, 0, Breath),
        (7.0, 0.7, 5, Stop),
        (9.0, 0.5, 1, Legato),
        (7.0, 0.5, 2, Legato),
        (5.0, 0.12, 0, Legato),
        (4.0, 0.12, 3, Legato),
        (2.0, 0.12, 1, Legato),
        (0.0, 0.9, 0, Legato),
        (-1.0, 0.4, 5, Breath),
        (0.0, 0.9, 2, Legato),
    ]
    .map(|(up, secs, vowel, lead)| Note {
        midi: root + up,
        secs,
        vowel,
        lead,
    })
    .to_vec()
}

/// Stimmen, die den Ton nicht treffen oder nicht halten.
pub fn untrained() -> [(&'static str, Style); 13] {
    let plain = Style {
        jitter: 0.008,
        shimmer: 0.06,
        breath: 0.05,
        vibrato: 0.1,
        scoop: 0.6,
        ..CLEAN
    };
    let off = |off| Style { off, ..plain };
    [
        ("trifft", plain),
        ("-30 Cent", off(-30.0)),
        ("-50 Cent", off(-50.0)),
        ("-80 Cent", off(-80.0)),
        ("+80 Cent", off(80.0)),
        ("-120 Cent", off(-120.0)),
        (
            "rutscht 50",
            Style {
                slide: 0.5,
                ..plain
            },
        ),
        (
            "rutscht 100",
            Style {
                slide: 1.0,
                ..plain
            },
        ),
        (
            "schleift",
            Style {
                scoop: 2.5,
                ..plain
            },
        ),
        (
            "zittert 20",
            Style {
                shake: 0.2,
                ..plain
            },
        ),
        (
            "zittert 40",
            Style {
                shake: 0.4,
                ..plain
            },
        ),
        (
            "zittert 60",
            Style {
                shake: 0.6,
                ..plain
            },
        ),
        (
            "bruechig, hauchig",
            Style {
                breath: 0.25,
                creak: 0.6,
                jitter: 0.02,
                shake: 0.2,
                ..plain
            },
        ),
    ]
}

/// Eicht den Pruefer: eingesetzte Knackser findet er, eine unveraenderte Stimme hat keine.
#[test]
fn the_click_counter_finds_what_is_put_in() {
    let x = sing(&phrase(50.0)[..6], cases()[1].1, 5).x;
    assert_eq!(clicks(&x, &x), 0);
    for size in [0.02, 0.05, 0.2] {
        for (shape, hit) in [("Sprung", 480), ("Loch", 24), ("Nadel", 1)] {
            let mut y = x.clone();
            let places = [12_345, 30_000, 47_500, 61_111];
            for at in places {
                for v in &mut y[at..at + hit] {
                    *v = if shape == "Loch" { 0.0 } else { *v + size };
                }
            }
            let found = clicks(&y, &x);
            println!("{shape} {size}: {found} von {}", places.len());
            assert!(
                shape == "Loch" || found >= places.len(),
                "{shape} {size}: {found}"
            );
        }
    }
}
