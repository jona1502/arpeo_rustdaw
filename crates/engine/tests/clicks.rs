//! Kein Effekt darf knacksen: jede Art in einer Insert Kette, jeder Regler mitten im Ton sprunghaft
//! und langsam, Bypass, Einsatz aus Stille und Ende in Stille, wechselnde Blockgroessen.
//!
//! Ein Knackser ist ein Sprung im Signal oder in seiner Steigung, der aus dem Verlauf herausfaellt.
//! Verglichen wird deshalb jede ms mit den 60 ms davor und danach: Obertoene, die ein Effekt in
//! jeder Schwingung erzeugt, sind dort auch, ein einzelner Knackser nicht. Folgen sie dicht
//! aufeinander, gelten sie dort aber selbst als Verlauf. Beim Drehen zaehlt deshalb auch der
//! Vergleich mit demselben Klang bei stehendem Regler. Dass der Pruefer Knackser wirklich findet,
//! pruefen die ersten beiden Tests.
//!
//! Die Toene sind krumm: 200 ms sind bei 40 oder 220 Hz ganze Schwingungen, ein Sprung um eine
//! solche Zeit faellt dann nicht auf.

use rustdaw_dsp::rack::{Map, RackKind};
use rustdaw_engine::{InsertChain, InsertFx, InsertKind};
use std::cell::OnceCell;
use std::f64::consts::TAU;

const SR: f32 = 48_000.0;
/// Laenge eines Stuecks fuer den Vergleich, 1 ms.
const PART: usize = 48;
/// So viele Stuecke davor und danach zaehlen zum Verlauf.
const AROUND: usize = 60;
/// Ein Stueck darf so viel mal groessere Spruenge haben als der Verlauf, dazu ein fester Rest,
/// Anteil der Spitze in der Umgebung, der unter dem Ton nicht zu hoeren ist.
const RATIO: f32 = 4.0;
const FLOOR: [f32; 2] = [0.014, 0.02];

/// Was der Vergleich von einem Klang braucht, je Stueck.
#[derive(Clone)]
struct Shape {
    /// Groesster Sprung im Signal und in seiner Steigung.
    rough: [Vec<f32>; 2],
    peaks: Vec<f32>,
}

impl Shape {
    fn new(y: &[f32]) -> Self {
        assert!(y.iter().all(|v| v.is_finite()), "kein endlicher Wert");
        let count = (y.len() - 2) / PART;
        let mut rough = [vec![0.0f32; count], vec![0.0f32; count]];
        for p in 0..count {
            let (mut jump, mut bend) = (0.0f32, 0.0f32);
            // Je drei Samples, das dritte gehoert zum Stueck danach.
            for w in y[p * PART..(p + 1) * PART + 2].windows(3) {
                let step = w[2] - w[1];
                jump = jump.max(step.abs());
                bend = bend.max((w[2] - 2.0 * w[1] + w[0]).abs());
            }
            (rough[0][p], rough[1][p]) = (jump, bend);
        }
        let peaks = y
            .chunks(PART)
            .map(|c| c.iter().fold(0.0f32, |a, v| a.max(v.abs())))
            .collect();
        Self { rough, peaks }
    }

    /// Ohne die letzten `parts` Stuecke.
    fn without_tail(&self, parts: usize) -> Self {
        let cut = |x: &[f32]| x[..self.peaks.len() - parts].to_vec();
        // Das letzte Stueck hat keine zwei Samples Nachbarn.
        let shorter = |x: &[f32]| x[..self.peaks.len() - parts - 1].to_vec();
        Self {
            rough: self.rough.each_ref().map(|x| shorter(x)),
            peaks: cut(&self.peaks),
        }
    }

    /// Groesste Spitze um das Stueck `part`.
    fn peak(&self, part: usize) -> f32 {
        let end = (part + 20).min(self.peaks.len());
        most(&self.peaks[part.saturating_sub(20)..end]).max(0.1)
    }

    /// Groesstes Verhaeltnis zum Erlaubten, `usual` nennt den Verlauf je Mass und Stueck.
    fn worst(&self, usual: impl Fn(usize, usize, &[f32]) -> f32) -> (usize, f32) {
        let mut worst = (0, 0.0);
        for (m, (parts, floor)) in self.rough.iter().zip(FLOOR).enumerate() {
            for (p, &here) in parts.iter().enumerate() {
                let share = here / (RATIO * usual(m, p, parts) + floor * self.peak(p));
                if share > worst.1 {
                    worst = (p * PART, share);
                }
            }
        }
        worst
    }
}

fn most(parts: &[f32]) -> f32 {
    parts.iter().fold(0.0, |a, &b| a.max(b))
}

/// Staerkster Knackser: Stelle und Verhaeltnis zum Erlaubten, ab 1 zaehlt er.
fn worst_click(y: &Shape) -> (usize, f32) {
    // Was schon ohne Verlauf klein ist, braucht ihn nicht.
    let alone = y.worst(|_, _, _| 0.0);
    if alone.1 <= 0.5 {
        return alone;
    }
    y.worst(|_, p, parts| {
        let before = &parts[p.saturating_sub(AROUND)..p.saturating_sub(1)];
        let after = &parts[(p + 2).min(parts.len())..(p + AROUND).min(parts.len())];
        most(before).max(most(after))
    })
}

/// Wie [`worst_click`], der Verlauf kommt aber aus denselben 120 ms von `still`, dem Klang ohne
/// Drehen bei verschiedenen Werten. So fallen auch dichte Folgen auf. Das gilt, solange der Ton
/// klingt ([`TAIL`]): danach dreht niemand mehr, und die Fahne eines Echos klingt je nach frueherer
/// Stellung zu anderen Zeiten. Dort bleibt [`worst_click`].
fn worst_against<'a>(y: &Shape, still: impl FnOnce() -> Vec<&'a Shape>) -> (usize, f32) {
    let y = y.without_tail(TAIL / PART);
    // Was schon ohne Verlauf unter der Grenze liegt, braucht den Vergleich nicht.
    let alone = y.worst(|_, _, _| 0.0);
    if alone.1 <= 1.0 {
        return alone;
    }
    let still = still();
    y.worst(|m, p, parts| {
        let range = p.saturating_sub(AROUND)..(p + AROUND).min(parts.len());
        still
            .iter()
            .map(|s| most(&s.rough[m][range.clone()]))
            .fold(0.0, f32::max)
    })
}

/// Stille am Ende jedes Klangs.
const TAIL: usize = 9_600;

/// Klang mit weichem Einsatz nach 100 ms und weichem Ende, danach Stille.
fn shaped(len: usize, tone: impl Fn(f64) -> f64) -> Vec<f32> {
    let end = len - TAIL;
    (0..len)
        .map(|i| {
            let edge = |d: usize| {
                let t = (d as f64 / 960.0).min(1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let gain = edge(i.saturating_sub(4_800)) * edge(end.saturating_sub(i));
            (gain * tone(i as f64 / f64::from(SR))) as f32
        })
        .collect()
}

fn sine(len: usize) -> Vec<f32> {
    shaped(len, |t| 0.3 * (TAU * 223.7 * t).sin())
}

fn bass(len: usize) -> Vec<f32> {
    shaped(len, |t| 0.4 * (TAU * 41.3 * t).sin())
}

/// Wie eine Stimme: Obertonreihe mit zwei Formanten und Vibrato.
fn voice(len: usize) -> Vec<f32> {
    shaped(len, |t| {
        let phase = 141.7 * t + 0.13 * (TAU * 5.0 * t).sin();
        (1..=24)
            .map(|k| {
                let hz = 141.7 * f64::from(k);
                let near = |centre: f64, width: f64| (-((hz - centre) / width).powi(2)).exp();
                let gain =
                    0.25 / f64::from(k) + 0.12 * near(600.0, 250.0) + 0.05 * near(2_400.0, 400.0);
                0.35 * gain * (TAU * phase * f64::from(k)).sin()
            })
            .sum()
    })
}

const BUILT_IN: [InsertKind; 13] = [
    InsertKind::Eq,
    InsertKind::Delay,
    InsertKind::Reverb,
    InsertKind::Limiter,
    InsertKind::Compressor,
    InsertKind::Chorus,
    InsertKind::Flanger,
    InsertKind::Phaser,
    InsertKind::Saturation,
    InsertKind::Bitcrusher,
    InsertKind::Gate,
    InsertKind::DeEsser,
    InsertKind::Denoise,
];

fn kinds() -> impl Iterator<Item = InsertKind> {
    let rack = RackKind::ALL.iter().map(|&k| InsertKind::Rack(k));
    BUILT_IN.into_iter().chain(rack)
}

/// Ein Regler: Grenzen, ob logarithmisch, und bei Wahlstufen ihre Zahl.
#[derive(Clone, Copy, Debug)]
struct Knob {
    min: f32,
    max: f32,
    log: bool,
    steps: usize,
}

impl Knob {
    /// Wert bei `t` von 0 bis 1.
    fn at(self, t: f32) -> f32 {
        if self.steps > 0 {
            let top = (self.steps - 1) as f32;
            return self.min + (self.max - self.min) * (t * top).round() / top;
        }
        if self.log {
            self.min * (self.max / self.min).powf(t)
        } else {
            self.min + (self.max - self.min) * t
        }
    }
}

fn knobs(kind: InsertKind) -> Vec<Knob> {
    let lin = |min: f32, max: f32| Knob {
        min,
        max,
        log: false,
        steps: 0,
    };
    let log = |min: f32, max: f32| Knob {
        log: true,
        ..lin(min, max)
    };
    let steps = |min: f32, max: f32, steps: usize| Knob {
        steps,
        ..lin(min, max)
    };
    let keep = |value: f32| lin(value, value);
    let toggle = steps(0.0, 1.0, 2);
    let unit = lin(0.0, 1.0);
    match kind {
        InsertKind::Eq => (0..15)
            .map(|i| match i % 3 {
                0 => log(20.0, 20_000.0),
                1 => log(0.1, 20.0),
                _ => lin(-36.0, 36.0),
            })
            .chain([toggle; 5])
            .collect(),
        InsertKind::Delay => vec![
            log(1.0, 2_000.0),
            lin(0.0, 0.95),
            unit,
            toggle,
            log(100.0, 20_000.0),
        ],
        InsertKind::Reverb => vec![unit, unit, unit, unit, lin(0.0, 200.0)],
        InsertKind::Limiter => vec![lin(-60.0, 0.0), log(1.0, 2_000.0)],
        InsertKind::Compressor => vec![
            lin(-80.0, 0.0),
            log(1.0, 100.0),
            lin(0.0, 48.0),
            // Kuerzer heisst ausdruecklich: der Pegel springt innerhalb weniger Samples.
            log(1.0, 500.0),
            log(1.0, 5_000.0),
            lin(-24.0, 36.0),
            unit,
            toggle,
            toggle,
            toggle,
            log(20.0, 2_000.0),
            unit,
        ],
        InsertKind::Chorus => vec![
            log(0.05, 10.0),
            unit,
            lin(5.0, 30.0),
            lin(-0.8, 0.8),
            unit,
            unit,
            steps(2.0, 3.0, 2),
        ],
        InsertKind::Flanger => vec![
            log(0.01, 20.0),
            unit,
            log(0.2, 8.0),
            lin(-0.95, 0.95),
            unit,
            unit,
        ],
        InsertKind::Phaser => vec![
            log(0.01, 20.0),
            unit,
            log(100.0, 8_000.0),
            lin(-0.95, 0.95),
            unit,
            unit,
            steps(4.0, 12.0, 5),
        ],
        InsertKind::Saturation => vec![
            steps(0.0, 3.0, 4),
            lin(0.0, 40.0),
            lin(-24.0, 12.0),
            unit,
            log(200.0, 20_000.0),
            toggle,
        ],
        // Die Stufen von Bittiefe und Abtastrate sind der Effekt, ihr Wechsel klingt wie sie. Nur
        // die Mischung muss glatt sein.
        InsertKind::Bitcrusher => vec![keep(8.0), keep(12_000.0), unit],
        InsertKind::Gate => vec![
            lin(-80.0, 0.0),
            lin(0.0, 80.0),
            log(1.0, 100.0),
            // Ein Gate, das in 1 ms oeffnet, schneidet hoerbar in einen Bass. Das ist die Wahl des
            // Nutzers, geprueft wird mit einem weichen Anstieg.
            log(20.0, 500.0),
            log(0.1, 2_000.0),
            log(20.0, 5_000.0),
            lin(0.0, 24.0),
            log(20.0, 2_000.0),
            log(200.0, 20_000.0),
        ],
        InsertKind::DeEsser => vec![
            log(1_000.0, 16_000.0),
            log(0.3, 10.0),
            toggle,
            lin(-60.0, 0.0),
            log(1.0, 100.0),
            log(5.0, 50.0),
            log(1.0, 1_000.0),
            toggle,
            toggle,
        ],
        InsertKind::Denoise => vec![unit, unit],
        InsertKind::Rack(kind) => kind
            .params()
            .iter()
            .map(|p| match p.map {
                Map::Linear => lin(p.min, p.max),
                Map::Log => log(p.min, p.max),
                Map::Toggle => toggle,
                Map::Choice(labels) => steps(p.min, p.max, labels.len()),
            })
            .collect(),
        InsertKind::External(_) => Vec::new(),
    }
}

/// Der Effekt mit seinen Startwerten. Gate und De Esser greifen ab Werk in unter 1 ms zu, um
/// Schlaege und S Laute zu treffen, das schneidet hoerbar in einen Bass und ist ihr Zweck. Hier
/// zaehlen nur Knackser daneben, darum mit weichem Anstieg.
fn gentle(kind: InsertKind) -> InsertFx {
    let mut chain = InsertChain::new(SR);
    chain.install(0, Box::new(InsertFx::new(kind, SR)));
    match kind {
        InsertKind::Gate => chain.set_param(0, 3, 20.0),
        InsertKind::DeEsser => chain.set_param(0, 5, 5.0),
        _ => true,
    };
    *chain.clear(0).expect("gerade eingesetzt")
}

fn chain(kind: InsertKind) -> InsertChain {
    let mut chain = InsertChain::new(SR);
    chain.install(0, Box::new(gentle(kind)));
    chain
}

const LEN: usize = 96_000;

/// Stellungen des stehenden Reglers, mit denen der bewegte verglichen wird.
const STILL: [f32; 3] = [0.0, 0.5, 1.0];

/// Wie sich ein Regler bewegt, `at` geht von 0 bis 1.
#[derive(Clone, Copy)]
enum Move {
    /// Sprung nach oben und nach unten, langsam nach oben, dann schnell hin und her.
    Turn,
    Still(f32),
}

impl Move {
    /// Neue Stellung vor dem Block `n` zu 64 Frames.
    fn at(self, n: usize) -> Option<f32> {
        match (self, n) {
            (Self::Still(at), 0) => Some(at),
            (Self::Turn, 0 | 480) => Some(0.0),
            // 0,4 und 0,64 s.
            (Self::Turn, 300) => Some(1.0),
            // 0,85 bis 1,2 s.
            (Self::Turn, 640..=900) => Some((n - 640) as f32 / 260.0),
            // 1,3 bis 1,7 s, von Block zu Block bis zu zwei Drittel des Wegs.
            (Self::Turn, 975..=1_275) => Some((n as f32 * 0.7).sin().abs()),
            _ => None,
        }
    }
}

/// Bewegt einen Regler.
/// Die anderen stehen auf ihren Startwerten oder, mit `busy`, alle bei 70 %.
fn turned(kind: InsertKind, index: u8, busy: bool, input: &[f32], way: Move) -> [Vec<f32>; 2] {
    let mut chain = chain(kind);
    let knobs = knobs(kind);
    let knob = knobs[usize::from(index)];
    if busy {
        for (i, k) in (0..).zip(&knobs) {
            // Das Gate des Kanalzugs oeffnet in unter 1 ms, damit Schlaege ganz bleiben.
            let gate = kind == InsertKind::Rack(RackKind::ChannelStrip) && i == 2;
            chain.set_param(0, i, k.at(if gate { 0.0 } else { 0.7 }));
        }
    }
    if busy && kind == InsertKind::Gate && index != 3 {
        chain.set_param(0, 3, 20.0);
    }
    if busy && kind == InsertKind::DeEsser && index != 5 {
        chain.set_param(0, 5, 5.0);
    }
    let (mut l, mut r) = (
        input.to_vec(),
        input.iter().map(|v| v * 0.6).collect::<Vec<_>>(),
    );
    for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
        if let Some(at) = way.at(n) {
            chain.set_param(0, index, knob.at(at));
        }
        chain.process(l, r);
    }
    [l, r]
}

fn sounds() -> [(&'static str, Vec<f32>); 3] {
    [
        ("Sinus", sine(LEN)),
        ("Bass", bass(LEN)),
        ("Stimme", voice(LEN)),
    ]
}

/// So viele Teile, in denen die Arten gleichzeitig geprueft werden.
const SHARES: usize = 4;

/// Jede Art dieses Teils mit jedem Klang, `run` liefert Ergebnisse mit Beschreibung. Sammelt alles,
/// was ueber `limit` liegt, damit ein Fehlschlag gleich die ganze Liste zeigt.
fn check_all(
    share: usize,
    limit: f32,
    run: impl Fn(InsertKind, usize, &[f32]) -> Vec<(String, (usize, f32))>,
) {
    let sounds = sounds();
    let mut found = Vec::new();
    for kind in kinds().skip(share).step_by(SHARES) {
        for (index, (sound, x)) in sounds.iter().enumerate() {
            for (what, (at, size)) in run(kind, index, x) {
                if size > limit {
                    found.push(format!("{kind:?} {what} {sound}: {size:.2} bei {at}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Je Teil der Arten ein eigener Test, sie laufen gleichzeitig.
macro_rules! in_shares {
    ($check:ident: $($name:ident $share:literal),*) => {
        $(#[test]
        fn $name() {
            $check($share);
        })*
    };
}

#[test]
fn the_check_finds_clicks_and_ignores_tones() {
    for (name, x) in sounds() {
        let own = worst_click(&Shape::new(&x));
        assert!(own.1 < 0.7, "{name}: {own:?}");
        // Unter den vielen Obertoenen der Stimme faellt erst ein groesserer Knackser auf.
        let size = if name == "Stimme" { 0.15 } else { 0.03 };
        for at in [20_011, 30_500, 41_237] {
            let mut step = x.clone();
            step[at..].iter_mut().for_each(|v| *v += size);
            let mut spike = x.clone();
            spike[at] += size;
            // Aussetzer: 0,7 ms fehlen.
            let mut dropped = x.clone();
            dropped[at..at + 32].fill(0.0);
            // Die Lautstaerke springt.
            let mut louder = x.clone();
            louder[at..].iter_mut().for_each(|v| *v *= 0.5);
            let hit = x[at].abs() > 2.0 * size;
            for (kind, y, audible) in [
                ("Sprung", step, true),
                ("Spitze", spike, true),
                // In der Naehe eines Nulldurchgangs springt dabei nichts.
                ("Loch", dropped, hit),
                ("Pegel", louder, hit),
            ] {
                let (found, share) = worst_click(&Shape::new(&y));
                assert!(
                    !audible || (share > 1.0 && found.abs_diff(at) < 100),
                    "{name}, {kind} bei {at}: {share:.2} bei {found}"
                );
            }
        }
    }
}

#[test]
fn the_check_finds_clicks_in_quick_succession() {
    for (name, x) in sounds() {
        let still = Shape::new(&x);
        let same = worst_against(&still, || vec![&still]);
        assert!(same.1 < 0.7, "{name}: {same:?}");
        let size = if name == "Stimme" { 0.15 } else { 0.05 };
        let mut dense = x.clone();
        for (n, part) in dense[30_000..60_000].chunks_mut(64).enumerate() {
            let step = size * (n as f32 * 0.7).sin();
            part.iter_mut().for_each(|v| *v += step);
        }
        let dense = Shape::new(&dense);
        let found = worst_against(&dense, || vec![&still]);
        assert!(found.1 > 1.0, "{name}: {found:?}");
        if name != "Stimme" {
            assert!(
                worst_click(&dense).1 < 1.0,
                "{name}: der eigene Verlauf reicht doch"
            );
        }
    }
}

/// So viele Teile fuer die Regler. Ein Teil bekommt reihum einzelne Regler statt ganzer Arten, denn
/// einige Arten rechnen ein Vielfaches der anderen.
const KNOB_SHARES: usize = 8;

/// Dreht jeden Regler dieses Teils. Ohne `full` hoert jeder Lauf nur einen der drei Klaenge, reihum.
fn turn_all(share: usize, full: bool) {
    let sounds = sounds();
    let jobs = kinds().flat_map(|kind| {
        (0..knobs(kind).len()).flat_map(move |i| [false, true].map(|busy| (kind, i, busy)))
    });
    let mut found = Vec::new();
    for (kind, index, busy) in jobs.skip(share).step_by(KNOB_SHARES) {
        let name = match kind {
            InsertKind::Rack(kind) => kind.params()[index].name,
            _ => "",
        };
        for (n, (sound, x)) in sounds.iter().enumerate() {
            if !full && (index + usize::from(busy)) % 3 != n {
                continue;
            }
            let play = |way| {
                let pair = turned(kind, index as u8, busy, x, way);
                pair.map(|y| Shape::new(&y))
            };
            let still = OnceCell::new();
            for (side, y) in play(Move::Turn).iter().enumerate() {
                let own = worst_click(y);
                let other = worst_against(y, || {
                    let all = still.get_or_init(|| STILL.map(|at| play(Move::Still(at))));
                    all.iter().map(|pair| &pair[side]).collect()
                });
                let (at, size) = if other.1 > own.1 { other } else { own };
                if size > 1.0 {
                    let what = format!("Regler {index} {name}, belegt {busy}");
                    found.push(format!("{kind:?} {what} {sound}: {size:.2} bei {at}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

fn no_knob_clicks(share: usize) {
    turn_all(share, false);
}

in_shares!(no_knob_clicks: no_knob_clicks_1 0, no_knob_clicks_2 1, no_knob_clicks_3 2, no_knob_clicks_4 3, no_knob_clicks_5 4, no_knob_clicks_6 5, no_knob_clicks_7 6, no_knob_clicks_8 7);

#[test]
#[ignore = "dauert Minuten: cargo test --release --test clicks -- --ignored"]
fn no_knob_clicks_with_any_sound() {
    std::thread::scope(|scope| {
        for share in 0..KNOB_SHARES {
            scope.spawn(move || turn_all(share, true));
        }
    });
}

/// Ein Regler steht neben den Startwerten.
type Change = (u8, f32);

/// Die Einstellungen, mit denen geschaltet und eingesetzt wird: Startwerte und jeder Regler an
/// beiden Enden, `Pitch` dazu mit ueblichen Tonhoehen. Reihum mit einem der drei Klaenge.
fn settings(kind: InsertKind, sound: usize) -> Vec<Option<Change>> {
    let mut list = vec![None];
    if kind == InsertKind::Rack(RackKind::PitchShifter) {
        list.extend([-12.0, -5.0, 7.0, 12.0].map(|shift| Some((0, shift))));
    }
    let ends = (0..).zip(knobs(kind)).flat_map(|(i, k)| {
        [0.0, 1.0]
            .into_iter()
            .enumerate()
            .filter(move |(end, _)| (usize::from(i) + end) % 3 == sound)
            .map(move |(_, t)| Some((i, k.at(t))))
    });
    list.extend(ends);
    list
}

fn changed(chain: &mut InsertChain, change: Option<Change>) {
    if let Some((index, value)) = change {
        chain.set_param(0, index, value);
    }
}

/// So viel des Klangs reicht fuer Schalten und Einsetzen.
const SHORT: usize = 38_400;

/// Schaltet den Bypass bei wechselnden Blockgroessen, einmal schneller als die Blende, einmal mit
/// laengeren Pausen.
fn bypass_does_not_click(share: usize) {
    check_all(share, 1.0, |kind, sound, x| {
        let run = |every: usize, change: Option<Change>| {
            let mut chain = chain(kind);
            changed(&mut chain, change);
            let (mut l, mut r) = (x[..SHORT].to_vec(), x[..SHORT].to_vec());
            let sizes = [32, 64, 1_024, 37, 256, 1, 512, 128, 480];
            let (mut at, mut n) = (0, 0);
            for len in sizes.into_iter().cycle() {
                let end = (at + len).min(l.len());
                n += 1;
                if n % every == 0 {
                    let bypass = !chain.bypassed(0);
                    chain.set_bypass(0, bypass);
                }
                chain.process(&mut l[at..end], &mut r[at..end]);
                at = end;
                if at == l.len() {
                    break;
                }
            }
            let what = format!("Bypass alle {every} Bloecke, {change:?}");
            (what, worst_click(&Shape::new(&l)))
        };
        let mut runs: Vec<_> = [2, 6, 31].map(|every| run(every, None)).into();
        for (i, change) in settings(kind, sound).into_iter().enumerate().skip(1) {
            runs.push(run([2, 6, 31][i % 3], change));
        }
        runs
    });
}

in_shares!(bypass_does_not_click: bypass_does_not_click_1 0, bypass_does_not_click_2 1, bypass_does_not_click_3 2, bypass_does_not_click_4 3);

/// Setzt den Effekt mitten im Ton ein und nimmt ihn wieder heraus. Beim Entfernen eines Effekts mit
/// Latenz springt die Zeit des Signals. Der Sprung im Pegel ist ausgeglichen, ein leichter Knick in
/// der Steigung bleibt.
fn inserting_and_removing_does_not_click(share: usize) {
    check_all(share, 1.5, |kind, sound, x| {
        let run = |change: Option<Change>| {
            let mut chain = InsertChain::new(SR);
            let (mut l, mut r) = (x[..SHORT].to_vec(), x[..SHORT].to_vec());
            for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                match n {
                    230 => {
                        drop(chain.install(0, Box::new(gentle(kind))));
                        changed(&mut chain, change);
                    }
                    430 => drop(chain.clear(0)),
                    _ => {}
                }
                chain.process(l, r);
            }
            let what = format!("Einsetzen und Entfernen, {change:?}");
            (what, worst_click(&Shape::new(&l)))
        };
        settings(kind, sound).into_iter().map(run).collect()
    });
}

in_shares!(inserting_and_removing_does_not_click: inserting_does_not_click_1 0, inserting_does_not_click_2 1, inserting_does_not_click_3 2, inserting_does_not_click_4 3);

/// Umsortieren auf Master oder Spur: zwei Plaetze tauschen mitten im Ton Art, Werte und Bypass,
/// alles vor demselben Block, wie die app es schickt.
#[test]
fn swapping_two_effects_does_not_click() {
    type Setting = (InsertKind, &'static [(u8, f32)], bool);
    let eq: Setting = (InsertKind::Eq, &[(2, 9.0), (5, -6.0)], false);
    let pairs: [(Setting, Setting); 4] = [
        (eq, (InsertKind::Compressor, &[(0, -30.0), (5, 6.0)], false)),
        // Mit Latenz und mit Bypass.
        (
            (InsertKind::Rack(RackKind::Maximizer), &[(0, -6.0)], false),
            (InsertKind::Rack(RackKind::SoftClip), &[(0, 6.0)], false),
        ),
        (eq, (InsertKind::Saturation, &[(1, 12.0)], true)),
        ((InsertKind::Reverb, &[], false), eq),
    ];
    let put = |chain: &mut InsertChain, slot, (kind, values, bypass): Setting| {
        chain.install(slot, Box::new(InsertFx::new(kind, SR)));
        chain.set_bypass(slot, bypass);
        for &(param, value) in values {
            chain.set_param(slot, param, value);
        }
    };
    for (a, b) in pairs {
        for (name, input) in sounds() {
            for block in [37, 512] {
                let mut chain = InsertChain::new(SR);
                put(&mut chain, 0, a);
                put(&mut chain, 1, b);
                let (mut l, mut r) = (input.clone(), input.clone());
                let blocks = l.chunks_mut(block).zip(r.chunks_mut(block));
                for (n, (l, r)) in blocks.enumerate() {
                    if n == 24_000 / block {
                        put(&mut chain, 0, b);
                        put(&mut chain, 1, a);
                    }
                    if n == 40_000 / block {
                        put(&mut chain, 0, a);
                        put(&mut chain, 1, b);
                    }
                    chain.process(l, r);
                }
                let (at, share) = worst_click(&Shape::new(&l));
                println!("{:?} {:?} {name} {block}: {share:.2}", a.0, b.0);
                assert!(
                    share < 1.0,
                    "{:?} {:?} {name} {block}: {share} bei {at}",
                    a.0,
                    b.0
                );
            }
        }
    }
}
