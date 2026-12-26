//! Pruefstand fuer "Ziel" auf Melodie: Stimmen, die eine bekannte Melodie falsch singen.

use super::Tuner;
use super::bench::{Lead, Note, Style, cases, clicks, sing};
use super::probe::{cents_off, db, level_at, note_hz, rms, run, voice};
use crate::effect::Effect;
use crate::rack::RackEffect;
use crate::rack::cue::{Cue, NoteStep, Span};
use crate::testutil::SR;

/// Geschriebene Note mit Beginn und Ende in Samples.
type Written = (usize, usize, i32);

/// Eine Melodie ueber neun Halbtoene: Schritte, Spruenge und eine Pause. Laenge in Sekunden.
const TUNE: [(i32, f64, Lead); 14] = [
    (0, 0.5, Lead::Hiss),
    (2, 0.25, Lead::Legato),
    (4, 0.25, Lead::Stop),
    (7, 0.5, Lead::Hiss),
    (4, 0.25, Lead::Legato),
    (9, 0.5, Lead::Stop),
    (7, 0.25, Lead::Legato),
    (5, 0.25, Lead::Legato),
    (4, 0.6, Lead::Hiss),
    (0, 0.4, Lead::Breath),
    (5, 0.25, Lead::Stop),
    (7, 0.25, Lead::Legato),
    (2, 0.4, Lead::Stop),
    (0, 0.7, Lead::Legato),
];

/// Eine andere Melodie, nach der nichts eingestellt ist: kleine und weite Schritte, drei schnelle
/// Noten, viel Gebundenes.
const OTHER: [(i32, f64, Lead); 13] = [
    (7, 0.45, Lead::Stop),
    (5, 0.3, Lead::Legato),
    (3, 0.3, Lead::Legato),
    (0, 0.55, Lead::Breath),
    (8, 0.4, Lead::Legato),
    (7, 0.18, Lead::Legato),
    (5, 0.18, Lead::Legato),
    (3, 0.35, Lead::Legato),
    (10, 0.5, Lead::Hiss),
    (8, 0.25, Lead::Hiss),
    (12, 0.6, Lead::Legato),
    (3, 0.35, Lead::Stop),
    (5, 0.8, Lead::Breath),
];

/// Wie gesungen wird.
#[derive(Clone, Copy, Debug)]
pub enum Miss {
    /// Jede Note so viele Cent daneben, mal darueber, mal darunter.
    Cents(f64),
    /// Fast eintoenig: von der Bewegung der Melodie bleibt dieser Teil.
    Flat(f64),
}

/// Singt die Melodie um `root` falsch. Dazu die Noten, die `early` Sekunden spaeter beginnen als
/// der Gesang.
fn take(root: i32, miss: Miss, early: f64, style: Style, seed: u32) -> (Vec<f32>, Vec<Written>) {
    take_of(&TUNE, root, miss, early, style, seed)
}

fn take_of(
    tune: &[(i32, f64, Lead)],
    root: i32,
    miss: Miss,
    early: f64,
    style: Style,
    seed: u32,
) -> (Vec<f32>, Vec<Written>) {
    let mut side = seed;
    let mut at = 2_400;
    let mut written = Vec::new();
    let sung: Vec<Note> = tune
        .iter()
        .enumerate()
        .map(|(i, &(up, secs, lead))| {
            side = side.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let off = match miss {
                Miss::Cents(c) if side >> 30 & 1 == 0 => c / 100.0,
                Miss::Cents(c) => -c / 100.0,
                Miss::Flat(part) => (f64::from(up) - 4.0) * (part - 1.0),
            };
            let rest = match lead {
                Lead::Legato => 0.0,
                Lead::Hiss => 0.12,
                Lead::Stop => 0.07,
                Lead::Breath => 0.3,
            };
            let start = at + (rest * f64::from(SR)) as usize;
            at = start + (secs * f64::from(SR)) as usize;
            let shift = (early * f64::from(SR)) as isize;
            let moved = |v: usize| v.saturating_add_signed(shift);
            written.push((moved(start), moved(at), root + up));
            Note {
                midi: f64::from(root + up) + off,
                secs,
                vowel: i % 6,
                lead,
            }
        })
        .collect();
    (sing(&sung, style, seed).x, written)
}

fn steps(written: &[Written]) -> Vec<NoteStep> {
    let mut steps: Vec<NoteStep> = Vec::new();
    for &(from, to, pitch) in written {
        if steps.last().is_some_and(|s| s.at == from as u64) {
            steps.pop();
        }
        let notes = 1u128 << pitch;
        steps.push(NoteStep {
            at: from as u64,
            notes,
        });
        steps.push(NoteStep {
            at: to as u64,
            notes: 0,
        });
    }
    steps
}

/// Laesst `fx` ueber die Stimme laufen, der Song beginnt mit ihr. Ohne `steps` ohne Melodie.
fn play(fx: &mut Tuner, x: &[f32], steps: &[NoteStep]) -> Vec<f32> {
    let spans = [Span {
        at: 0,
        song: Some(0),
    }];
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
        fx.process_cued(l, r, &Cue::new(steps, &spans, 64 * n as i64));
    }
    l.drain(..fx.latency_samples());
    l
}

fn build(hard: bool, live: bool, melody: bool) -> Tuner {
    let mut fx = Tuner::new(SR);
    for (i, on) in [
        (super::MODE, hard),
        (super::LIVE, live),
        (super::GOAL, melody),
    ] {
        fx.set_param(i, f32::from(on));
    }
    // Der Vergleich kennt die richtige Tonart.
    fx.set_param(super::SCALE, 1.0);
    fx.set_param(super::SOURCE, 1.0);
    fx
}

/// Tonhoehe je Millisekunde in Halbtoenen, 0 ohne Stimme. Misst mit der Erkennung des Effekts, die
/// selbst gegen bekannte Stimmen geprueft ist, und gleicht ihren Rueckstand aus.
fn pitches(x: &[f32]) -> Vec<f32> {
    const LAG: usize = 12;
    let mut fx = Tuner::new(SR);
    let mut x = x.to_vec();
    x.extend([0.0; 48 * LAG]);
    let mut other = x.clone();
    let shown = x.chunks_mut(48).zip(other.chunks_mut(48)).map(|(l, r)| {
        fx.process(l, r);
        fx.reading().tone.map_or(0.0, |t| t.pitch)
    });
    shown.skip(LAG).collect()
}

/// Was von der Melodie ankommt.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    /// Anteil der gesungenen Zeit in Prozent, in der die richtige Note klingt, in irgendeiner
    /// Oktave. Richtig ist die Note, die dran ist, und die, die zur gesungenen Silbe gehoert.
    pub right: f64,
    /// Anteil der Noten in Prozent, deren Schritt zur vorigen genau stimmt, also ohne falsche
    /// Oktave.
    pub moves: f64,
    /// Abstand zur Note in der zweiten Haelfte der Toene in Cent, Mitte.
    pub cents: f64,
    /// Zeit vom Beginn der Note bis zur richtigen Tonhoehe in ms: Mitte und 90 %.
    pub wait: (f64, f64),
    pub clicks: usize,
}

fn middle(values: &mut [f64], part: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let at = (values.len() as f64 * part) as usize;
    values
        .get(at.min(values.len().saturating_sub(1)))
        .copied()
        .unwrap_or(999.0)
}

/// `early` ist der Vorsprung des Gesangs in Sekunden.
fn judge(out: &[f32], x: &[f32], written: &[Written], early: f64) -> Score {
    let (heard, sung) = (pitches(out), pitches(x));
    let away = |ms: usize, note: i32| {
        let off = heard[ms] - note as f32;
        off - 12.0 * (off / 12.0).round()
    };
    let due = |ms: usize, note: i32| heard[ms] > 0.0 && away(ms, note).abs() < 0.5;
    let shift = -(early * 1e3) as isize;
    // Wann eine Silbe gesungen wird, in ms.
    let sang = |w: &Written| {
        let end = (w.1 / 48).min(heard.len());
        (w.0 / 48).saturating_add_signed(shift)..end.saturating_add_signed(shift).min(heard.len())
    };
    let (mut voiced, mut right) = (0, 0);
    for ms in (0..heard.len()).filter(|&ms| sung[ms] > 0.0) {
        let on = |w: &&Written| (w.0 / 48..w.1 / 48).contains(&ms) || sang(w).contains(&ms);
        let mut meant = written.iter().filter(on).peekable();
        voiced += usize::from(meant.peek().is_some());
        right += usize::from(meant.any(|w| due(ms, w.2)));
    }
    let (mut waits, mut cents, mut offsets) = (Vec::new(), Vec::new(), Vec::new());
    for w in written {
        let (note, sang) = (w.2, sang(w));
        let (from, to) = (sang.start.max(w.0 / 48), sang.end.min(w.1 / 48));
        let (mut first, mut good) = (None, 0);
        let (mut started, mut sum) = (None, Vec::new());
        for ms in from..to {
            if sung[ms] == 0.0 {
                continue;
            }
            let started = *started.get_or_insert(ms);
            good = if due(ms, note) { good + 1 } else { 0 };
            if good == 15 && first.is_none() {
                first = Some((ms + 1).saturating_sub(good).saturating_sub(started));
            }
            if 2 * ms > from + to && heard[ms] > 0.0 {
                sum.push(f64::from(heard[ms]) - f64::from(note));
            }
        }
        if started.is_none() {
            continue;
        }
        waits.push(first.map_or(999.0, |ms| ms as f64));
        let offset = middle(&mut sum, 0.5);
        offsets.push(offset);
        cents.push(100.0 * (offset - 12.0 * (offset / 12.0).round()).abs());
    }
    let same = |w: &&[f64]| (w[1] - w[0]).abs() < 0.5;
    let moves = offsets.windows(2).filter(same).count();
    Score {
        right: 100.0 * right as f64 / voiced.max(1) as f64,
        moves: 100.0 * moves as f64 / (offsets.len() - 1) as f64,
        cents: middle(&mut cents, 0.5),
        wait: (middle(&mut waits, 0.5), middle(&mut waits, 0.9)),
        clicks: clicks(out, x),
    }
}

fn real() -> Style {
    Style {
        off: 0.0,
        ..cases()[1].1
    }
}

fn score(hard: bool, live: bool, melody: bool, miss: Miss, early: f64, root: i32) -> Score {
    let (x, written) = take(root, miss, early, real(), root as u32 * 7 + 3);
    let y = play(&mut build(hard, live, melody), &x, &steps(&written));
    judge(&y, &x, &written, early)
}

#[test]
fn a_voice_far_off_lands_on_the_melody() {
    for (hard, live) in [(true, false), (true, true), (false, false), (false, true)] {
        for miss in [Miss::Cents(300.0), Miss::Flat(0.1)] {
            let with = score(hard, live, true, miss, 0.0, 50);
            let without = score(hard, live, false, miss, 0.0, 50);
            println!("Hart {hard}, Live {live}, {miss:?}: {with:.1?} statt {without:.1?}");
            assert!(with.right > 85.0 && with.right > without.right + 30.0);
            assert!(with.moves == 100.0 && with.cents < 12.0, "{with:?}");
            assert_eq!(with.clicks, 0);
        }
    }
}

#[test]
fn singing_a_little_early_or_late_does_not_touch_the_neighbour() {
    for live in [false, true] {
        for early in [0.1, -0.1] {
            let (x, written) = take(50, Miss::Cents(150.0), early, real(), 5);
            let fx = &mut build(true, live, true);
            let y = play(fx, &x, &steps(&written));
            let heard = pitches(&y);
            // Der Ton nach der Atempause steht frei: er darf nie eine andere Note streifen.
            let (from, to, note) = written[9];
            let shift = (early * 48_000.0) as isize;
            let sung = |v: usize| v.saturating_add_signed(-shift) / 48;
            // Live hoert den Ton erst, wenn er schon klingt.
            let found = if live { 45 } else { 25 };
            let wrong = (sung(from) + found..sung(to) - 60)
                .filter(|&ms| heard[ms] > 0.0)
                .filter(|&ms| {
                    let off = heard[ms] - note as f32;
                    (off - 12.0 * (off / 12.0).round()).abs() > 0.6
                })
                .count();
            println!("Live {live}, {early} s zu frueh: {wrong} ms daneben");
            assert_eq!(wrong, 0);
        }
    }
}

#[test]
fn a_low_voice_sings_a_high_melody_in_its_own_octave() {
    let (x, written) = take(43, Miss::Cents(80.0), 0.0, real(), 9);
    let high: Vec<Written> = written.iter().map(|w| (w.0, w.1, w.2 + 24)).collect();
    let y = play(&mut build(true, false, true), &x, &steps(&high));
    let s = judge(&y, &x, &written, 0.0);
    assert!(s.right > 90.0 && s.moves == 100.0, "{s:?}");
    // Genau: dieselbe Melodie eine Oktave darueber.
    let up: Vec<Written> = written.iter().map(|w| (w.0, w.1, w.2 + 12)).collect();
    let mut fx = build(true, false, true);
    fx.set_param(super::OCTAVE, 1.0);
    let held = voice(SR, 0.6, |_| note_hz(51.0));
    let step = [NoteStep {
        at: 0,
        notes: 1 << up[1].2,
    }];
    let y = play(&mut fx, &held, &step);
    let hz = note_hz(f64::from(up[1].2));
    assert!(cents_off(&y[14_400..24_000], SR, hz).abs() < 3.0);
}

/// Wer eintoenig singt, folgt auch einem weiten Sprung in die richtige Richtung.
#[test]
fn a_wide_leap_goes_the_way_the_melody_goes() {
    let written: Vec<Written> = [50, 57, 50, 43, 50, 58, 50]
        .iter()
        .enumerate()
        .map(|(i, &n)| (i * 19_200, (i + 1) * 19_200, n))
        .collect();
    let x = voice(SR, 2.8, |_| note_hz(50.3));
    for live in [false, true] {
        let y = play(&mut build(true, live, true), &x, &steps(&written));
        for &(from, to, note) in &written {
            let off = cents_off(&y[from + 4_800..to - 2_400], SR, note_hz(f64::from(note)));
            assert!(off.abs() < 6.0, "Live {live}, {note}: {off}");
        }
    }
}

/// Fuer das Fenster: Ton, Zielnote und nur die Note der Melodie als erlaubt.
#[test]
fn the_display_shows_the_note_of_the_melody() {
    let x = voice(SR, 0.6, |_| note_hz(52.6));
    for (melody, notes, target) in [(true, 1 << 7, 55.0), (false, 0b1010_1011_0101, 53.0)] {
        let mut fx = build(true, false, melody);
        assert_eq!(fx.pitch_reading().unwrap().tone, None);
        play(&mut fx, &x, &steps(&[(0, x.len(), 55)]));
        let r = fx.pitch_reading().unwrap();
        let tone = r.tone.unwrap();
        assert_eq!((r.notes, tone.target), (notes, target));
        assert!((tone.pitch - 52.6).abs() < 0.05, "{tone:?}");
        assert!((tone.pitch + tone.cents / 100.0 - target).abs() < 0.05);
    }
}

#[test]
fn of_several_notes_the_one_nearest_to_the_voice_counts() {
    let chord = [NoteStep {
        at: 0,
        notes: 1 << 60 | 1 << 64 | 1 << 67,
    }];
    for (sung, want) in [(48.8, 48.0), (51.2, 52.0), (54.4, 55.0), (58.6, 60.0)] {
        let x = voice(SR, 0.6, |_| note_hz(sung));
        let y = play(&mut build(true, false, true), &x, &chord);
        let off = cents_off(&y[14_400..24_000], SR, note_hz(want));
        assert!(off.abs() < 3.0, "{sung}: {off}");
    }
}

#[test]
fn without_a_note_the_key_decides_as_before() {
    let x = take(50, Miss::Cents(80.0), 0.0, real(), 3).0;
    let mut plain = build(false, false, false);
    let (want, _) = run(&mut plain, &x);
    for melody in [false, true] {
        let y = play(&mut build(false, false, melody), &x, &[]);
        assert!(y == want[plain.latency_samples()..], "{melody}");
    }
}

/// Ein neuer Ton in der Pause der Melodie folgt der Tonart, ein gehaltener bleibt auf der Note.
#[test]
fn a_held_tone_outlasts_its_note_and_a_new_one_does_not() {
    let mut x = voice(SR, 1.0, |_| note_hz(57.0));
    x.extend([0.0; 9_600]);
    x.extend(voice(SR, 0.5, |_| note_hz(57.0)));
    let end = 19_200;
    let steps = steps(&[(0, end, 60)]);
    let y = play(&mut build(true, false, true), &x, &steps);
    let hz = [note_hz(60.0), note_hz(57.0)];
    assert!(cents_off(&y[end + 9_600..45_000], SR, hz[0]).abs() < 3.0);
    assert!(cents_off(&y[67_200..79_000], SR, hz[1]).abs() < 3.0);
}

/// Schleife, Sprung und Stop mitten im Ton, dazu ploetzlich keine Noten mehr.
#[test]
fn jumps_of_the_song_do_not_click() {
    let x: Vec<f32> = voice(SR, 4.0, |t| note_hz(55.3 + 0.2 * (5.0 * t).sin()));
    let written: Vec<Written> = (0..40)
        .map(|i| (i * 4_800, i * 4_800 + 4_000, 48 + (i as i32 * 7) % 24))
        .collect();
    let steps = steps(&written);
    for (hard, live) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut fx = build(hard, live, true);
        let (mut l, mut r) = (x.clone(), x.clone());
        let mut seed = 1u32;
        let mut spans = vec![Span {
            at: 0,
            song: Some(0),
        }];
        for (n, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = 256 * n as i64;
            if n % 9 == 8 {
                let song = (n % 4 != 0).then_some(u64::from(seed >> 15));
                spans.push(Span { at, song });
            }
            fx.process_cued(l, r, &Cue::new(&steps, &spans, at));
        }
        let found = clicks(&l[4_800..], &x[4_800..]);
        assert_eq!(found, 0, "Hart {hard}, Live {live}");
    }
}

/// Schiefe Stimmen in allen Lagen, waehrend jemand an den Reglern dreht und das Ziel umschaltet.
#[test]
fn turning_knobs_during_the_melody_does_not_click() {
    use super::{FLEX, FORMANT, GOAL, MODE, NATURAL, OCTAVE, TEMPO};
    for live in [false, true] {
        for (root, miss) in [(41, 300.0), (50, 150.0), (60, 80.0)] {
            let (x, written) = take(root, Miss::Cents(miss), 0.0, real(), root as u32);
            let steps = steps(&written);
            let mut fx = build(false, live, true);
            let spans = [Span {
                at: 0,
                song: Some(0),
            }];
            let mut y = x.clone();
            for (n, l) in y.chunks_mut(240).enumerate() {
                if n % 20 == 19 {
                    let turn = n / 20;
                    let on = f32::from(u8::from(turn / 7 % 2 == 0));
                    let (knob, value) = [
                        (GOAL, 1.0 - on),
                        (MODE, on),
                        (GOAL, on),
                        (OCTAVE, on),
                        // Hellere Formanten knicken von sich aus schaerfer, der Pruefer sieht dann Knackser.
                        (FORMANT, -4.0 * on),
                        (TEMPO, 200.0 * on),
                        ([NATURAL, FLEX][turn / 7 % 2], on),
                    ][turn % 7];
                    fx.set_param(knob, value);
                }
                let mut r = l.to_vec();
                fx.process_cued(l, &mut r, &Cue::new(&steps, &spans, 240 * n as i64));
            }
            let found = clicks(&y, &x);
            assert_eq!(found, 0, "Live {live}, {root}");
        }
    }
}

#[test]
#[ignore = "Messung"]
fn melody_table() {
    let misses = [
        Miss::Cents(0.0),
        Miss::Cents(80.0),
        Miss::Cents(150.0),
        Miss::Cents(300.0),
        Miss::Flat(0.1),
    ];
    let mean =
        |all: &[Score], f: fn(&Score) -> f64| all.iter().map(f).sum::<f64>() / all.len() as f64;
    for (hard, live) in [(false, false), (false, true), (true, false), (true, true)] {
        println!("== Hart {hard}, Live {live}");
        for (early, misses) in [
            (0.0, &misses[..]),
            (0.1, &misses[2..3]),
            (-0.1, &misses[2..3]),
        ] {
            for &miss in misses {
                for melody in [false, true] {
                    let all: Vec<Score> = [41, 48, 53, 60]
                        .map(|root| score(hard, live, melody, miss, early, root))
                        .to_vec();
                    println!(
                        "{miss:?} {early:+.1} s Melodie {melody:5}: richtig {:5.1} % Schritte {:5.1} % Cent {:4.1} Zeit {:3.0}/{:3.0} ms Knackser {}",
                        mean(&all, |s| s.right),
                        mean(&all, |s| s.moves),
                        mean(&all, |s| s.cents),
                        mean(&all, |s| s.wait.0),
                        mean(&all, |s| s.wait.1),
                        all.iter().map(|s| s.clicks).sum::<usize>(),
                    );
                }
            }
        }
    }
}

/// Teiltoene gegen eine Stimme, die gleich auf der Zielnote gesungen haette, Reste dazwischen.
#[test]
#[ignore = "Messung"]
fn melody_colour() {
    for live in [false, true] {
        for shift in [0.4, 1.0, 2.0, 3.0, 5.0, 7.0, 9.0] {
            for up in [1.0, -1.0] {
                let (mut worst, mut mean, mut dirt, mut gain) = (0.0f64, 0.0, -99.0f64, 0.0f64);
                for goal in [48, 55, 62] {
                    let hz = note_hz(f64::from(goal));
                    let x = voice(SR, 1.2, |_| note_hz(f64::from(goal) - up * shift));
                    let step = [NoteStep {
                        at: 0,
                        notes: 1 << goal,
                    }];
                    let mut fx = build(true, live, true);
                    fx.set_param(super::OCTAVE, 1.0);
                    let y = play(&mut fx, &x, &step);
                    let ideal = voice(SR, 1.2, |_| hz);
                    let (y, ideal) = (&y[24_000..48_000], &ideal[24_000..48_000]);
                    let all: Vec<f64> = (1..=14)
                        .map(|k| hz * f64::from(k))
                        .filter(|f| *f < 6_000.0)
                        .map(|f| db(level_at(y, SR, f) / level_at(ideal, SR, f)))
                        .collect();
                    worst = all.iter().fold(worst, |m, v| m.max(v.abs()));
                    mean +=
                        (all.iter().map(|v| v * v).sum::<f64>() / all.len() as f64).sqrt() / 3.0;
                    dirt = dirt.max(super::probe::off_grid_db(y, SR, hz));
                    let off = db(rms(y) / rms(&x[24_000..48_000]));
                    gain = if off.abs() > gain.abs() { off } else { gain };
                }
                println!(
                    "Live {live} {:+.1} Halbtoene: Teiltoene {mean:.1} dB, hoechstens {worst:.1} dB, Reste {dirt:.0} dB, Pegel {gain:+.1} dB",
                    up * shift
                );
            }
        }
    }
}

/// "Natuerlich" kommt bei bekannter Note fast so schnell an wie "Hart", auch wer zu frueh oder zu
/// spaet ist. Gebundene Toene fallen nicht auf die alte Note zurueck.
#[test]
fn natural_reaches_the_note_of_the_melody_in_time() {
    for (live, least) in [(false, 95.0), (true, 92.5)] {
        for early in [0.0, 0.1, -0.1] {
            let all = [41, 53].map(|r| score(false, live, true, Miss::Cents(150.0), early, r));
            let right = (all[0].right + all[1].right) / 2.0;
            println!("Live {live}, {early:+} s: {right:.1} %");
            assert!(right > least, "Live {live}, {early}: {right:.1} %");
            assert!(all.iter().all(|s| s.clicks == 0));
        }
    }
}

/// Kurze Noten mit Pausen dazwischen, die Stimme haelt einfach durch: sie macht jede mit.
#[test]
fn a_held_voice_follows_short_notes_with_rests() {
    let x = voice(SR, 2.4, |_| note_hz(52.3));
    for (secs, rest) in [(0.1, 0.06), (0.12, 0.1), (0.1, 0.2)] {
        let (long, gap) = ((secs * 48e3) as usize, (rest * 48e3) as usize);
        let notes: Vec<Written> = [52, 55, 57, 53, 50, 55, 48]
            .iter()
            .enumerate()
            .map(|(i, &n)| (9_600 + i * (long + gap), 9_600 + i * (long + gap) + long, n))
            .collect();
        for (hard, live) in [(true, false), (true, true), (false, false), (false, true)] {
            let y = play(&mut build(hard, live, true), &x, &steps(&notes));
            let heard = pitches(&y);
            for &(_, to, note) in &notes {
                // Die letzten 20 ms der Note.
                let end = &heard[to / 48 - 20..to / 48];
                let on = end.iter().filter(|&&v| (v - note as f32).abs() < 0.5);
                let on = on.count();
                assert!(
                    on >= 15,
                    "Hart {hard}, Live {live}, {secs} s: {note} nur {on} ms"
                );
            }
            assert_eq!(clicks(&y, &x), 0, "Hart {hard}, Live {live}");
        }
    }
}

/// Ein Ton klingt nach einer Pause der Melodie noch in die naechste Note hinein: er bleibt auf
/// seiner, bis 150 ms vorbei sind.
#[test]
fn a_fading_tone_stays_on_its_note_after_a_rest() {
    let x = voice(SR, 1.5, |_| note_hz(51.0));
    let notes = [(0, 24_000, 52), (28_800, 72_000, 57)];
    for hard in [true, false] {
        let heard = pitches(&play(&mut build(hard, false, true), &x, &steps(&notes)));
        let on = |ms: std::ops::Range<usize>, note: f32| {
            heard[ms].iter().all(|v| (v - note).abs() < 0.5)
        };
        assert!(on(400..690, 52.0), "Hart {hard}: bleibt");
        assert!(on(850..1_400, 57.0), "Hart {hard}: wechselt dann doch");
    }
}

/// Wer kurz vor der naechsten Note neu ansetzt und dann von ihr weg weiter rutscht, bleibt auf ihr.
#[test]
fn a_tone_already_on_the_next_note_does_not_fall_back() {
    let steps = steps(&[(0, 24_000, 52), (24_000, 67_200, 55)]);
    let spans = [Span {
        at: 0,
        song: Some(0),
    }];
    let cue = Cue::new(&steps, &spans, 0);
    let mut guide = super::guide::Guide::default();
    let notes: Vec<Option<i32>> = (0..150)
        .map(|i| {
            // Bei 380 ms hoch gesprungen, das meint die hoehere Note, ab 430 ms hinunter.
            let pitch = [50.0, 53.0, 51.4][usize::from(i >= 76) + usize::from(i >= 86)];
            let at = (&cue, 240 * i, SR);
            guide.follow(at, pitch, (i == 0, 0.0), true, 0.005)
        })
        .collect();
    let first = notes.iter().position(|n| *n == Some(55)).unwrap();
    assert!((76..86).contains(&first), "{first}");
    assert!(notes[first..].iter().all(|n| *n == Some(55)), "{notes:?}");
}

/// Mit einer neuen Note wird der Spielraum enger. Die Stimme mit Vibrato springt dabei nicht, die
/// Korrektur geht kaum groessere Schritte als bei einer ruhigen.
#[test]
fn a_new_note_does_not_jerk_the_vibrato() {
    let worst = |depth: f64| {
        let mut worst = 0.0f32;
        for phase in 0..8 {
            let turn = f64::from(phase) / 8.0;
            let x = voice(SR, 1.6, |t| {
                note_hz(52.0 + depth * (std::f64::consts::TAU * (5.5 * t + turn)).sin())
            });
            let steps = steps(&[(0, 48_000, 53), (48_000, x.len(), 54)]);
            let mut fx = build(false, false, true);
            let spans = [Span {
                at: 0,
                song: Some(0),
            }];
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut last = None;
            for (n, (l, r)) in l.chunks_mut(48).zip(r.chunks_mut(48)).enumerate() {
                fx.process_cued(l, r, &Cue::new(&steps, &spans, 48 * n as i64));
                let now = fx.reading().tone.map(|t| t.cents);
                if let (Some(a), Some(b), true) = (last, now, (900..1_200).contains(&n)) {
                    worst = worst.max(f32::abs(b - a));
                }
                last = now;
            }
        }
        worst
    };
    let (calm, sung) = (worst(0.0), worst(0.4));
    println!("groesster Schritt der Korrektur: {sung:.1} Cent, ruhig {calm:.1}");
    assert!(sung < calm + 10.0, "{sung:.1} statt {calm:.1} Cent");
}

/// Das Vibrato der Stimme bleibt neben der Melodie so gross wie auf ihr.
#[test]
fn vibrato_survives_the_melody() {
    let x = voice(SR, 2.0, |t| {
        note_hz(52.0 + 0.3 * (std::f64::consts::TAU * 5.5 * t).sin())
    });
    let swing = |fx: &mut Tuner| {
        let y = play(fx, &x, &steps(&[(0, x.len(), 55)]));
        let held = &pitches(&y)[800..1_800];
        let (low, high) = (held.iter()).fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        high - low
    };
    let (with, without) = (
        swing(&mut build(false, false, true)),
        swing(&mut build(false, false, false)),
    );
    println!("Ausschlag {with:.2} statt {without:.2} Halbtoene");
    assert!(with > 0.9 * without && without > 0.3);
}

/// Stimmen, Melodie und Lagen, nach denen nichts eingestellt ist, getrennt nach Fall. Dazu, was
/// der Pruefer von einer Stimme haelt, die von sich aus richtig singt.
#[test]
#[ignore = "Messung"]
fn fresh_voices_table() {
    let miss = Miss::Cents(150.0);
    let all = [
        (0.0, Miss::Cents(0.0)),
        (0.0, Miss::Cents(80.0)),
        (0.0, miss),
        (0.0, Miss::Cents(300.0)),
        (0.0, Miss::Flat(0.1)),
        (0.1, miss),
        (-0.1, miss),
        (-0.15, miss),
    ];
    let roots = [43, 50, 55, 62];
    let voices = cases().map(|(name, style)| (name, Style { off: 0.0, ..style }));
    let sung = |root: i32, miss, early, style, turn: u32| {
        take_of(&OTHER, root, miss, early, style, 991 * root as u32 + turn)
    };
    for (name, style) in voices {
        let right = roots.map(|root| {
            let (x, w) = sung(root, Miss::Cents(0.0), 0.0, style, 0);
            judge(&x, &x, &w, 0.0).right
        });
        println!(
            "von sich aus richtig, {name}: {:.1} %",
            right.iter().sum::<f64>() / 4.0
        );
    }
    for (hard, live) in [(false, false), (false, true), (true, false), (true, true)] {
        for (name, style) in voices {
            let mut line = format!("Hart {hard}, Live {live}, {name}:");
            let mut found = 0;
            let mut moves = 100.0f64;
            for (early, miss) in all {
                let scores = roots.map(|root| {
                    let (x, w) = sung(root, miss, early, style, 1);
                    let y = play(&mut build(hard, live, true), &x, &steps(&w));
                    judge(&y, &x, &w, early)
                });
                line += &format!(" {:.1}", scores.iter().map(|s| s.right).sum::<f64>() / 4.0);
                found += scores.iter().map(|s| s.clicks).sum::<usize>();
                if early == 0.0 {
                    moves = scores.iter().fold(moves, |m, s| m.min(s.moves));
                }
            }
            println!("{line} | Schritte ab {moves:.0} % Knackser {found}");
        }
    }
}

/// Eine Melodie weit ueber der Stimme braucht viele Stuecke zugleich. Keines darf fehlen, sonst
/// hat der Pegel Loecher.
#[test]
fn a_melody_far_above_the_voice_leaves_no_holes() {
    let x = voice(SR, 1.2, |_| 110.0);
    for (note, transpose) in [
        (72, 0.0),
        (74, 0.0),
        (79, 0.0),
        (96, 0.0),
        (69, 12.0),
        (76, 12.0),
    ] {
        for (hard, live) in [(true, false), (true, true), (false, false), (false, true)] {
            let mut fx = build(hard, live, true);
            fx.set_param(super::OCTAVE, 1.0);
            fx.set_param(super::TRANSPOSE, transpose);
            let step = [NoteStep {
                at: 0,
                notes: 1 << note,
            }];
            let y = play(&mut fx, &x, &step);
            // Bis zwei Oktaven und eine Terz genau, darueber dieselbe Note in tieferer Oktave.
            let mut goal = f64::from(note) + f64::from(transpose);
            while goal - 45.0 > 28.0 {
                goal -= 12.0;
            }
            let off = cents_off(&y[24_000..52_800], SR, note_hz(goal));
            // Pegel ueber ganze Perioden, rund 10 ms: glatt, ohne Loecher.
            let period = 48_000.0 / note_hz(goal);
            let part = (period * (480.0 / period).round()).round() as usize;
            let levels = y[24_000..52_800].chunks_exact(part).map(rms);
            let (least, most) = levels.fold((f64::MAX, 0.0f64), |(a, b), v| (a.min(v), b.max(v)));
            let hole = db(least / most);
            println!(
                "Note {note}{transpose:+}, Hart {hard}, Live {live}: {hole:.1} dB, {off:.1} Cent"
            );
            assert!(hole > -0.3, "{note}{transpose:+}: {hole:.1} dB");
            assert!(off.abs() < 3.0, "{note}{transpose:+}: {off:.1} Cent");
        }
    }
}
