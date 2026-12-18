//! Zerlegung von Tempo Rampen in konstante Abschnitte (ADR 0041, Schritt 4).
//!
//! Die `TempoTable` der Engine kennt nur konstante Abschnitte. Hier wird jede
//! [`TempoCurve::Linear`] Strecke der `TempoMap` in kurze Stücke geschnitten, jedes mit einem
//! konstanten Tempo. Das Tempo eines Stücks ist das **mittlere** Tempo über das Stück: Seine
//! Dauer ist die exakte Dauer aus [`TempoMap::tick_to_seconds`], an den Stückgrenzen stimmt die
//! Zeit also exakt, und es läuft kein Fehler auf. Reine Funktion, keine Allokation außer dem
//! Ergebnis, keine Panics.

use rustdaw_model::{TempoCurve, TempoMap, Tick, TimeSig};

/// Höchstens 1/64 Note je Stück (PPQ/16 Ticks).
const MAX_PIECE_DIVISOR: u64 = 16;
/// Höchstens so viele Stücke je Rampe, darüber werden die Stücke gröber.
pub const MAX_PIECES_PER_RAMP: u64 = 2048;

/// Tempo Wechsel `(tick, bpm)` für `TempoTable::from_bpm`, Rampen in Stücke zerlegt.
///
/// Punkte mit `Step` (und der letzte Punkt) bleiben unverändert.
#[must_use]
pub fn tempo_changes(map: &TempoMap, ppq: u64) -> Vec<(u64, f64)> {
    let points = map.tempo_points();
    let max_piece = (ppq / MAX_PIECE_DIVISOR).max(1);
    let mut out = Vec::with_capacity(points.len());
    // Sekunden bis zum Anfang des aktuellen Abschnitts, in derselben Reihenfolge aufsummiert wie
    // in `TempoMap::tick_to_seconds`. So bleibt das Ergebnis bitgleich, kostet aber je Abschnitt
    // nur O(1) statt einen Lauf über alle früheren Punkte.
    let mut base = 0.0_f64;
    for (i, p) in points.iter().enumerate() {
        let next = points.get(i + 1);
        // Der Abschnitt allein als Mini Karte (Punkt bei 0, Ziel bei `span`): Ihre Rechnung ist
        // dieselbe wie die des Abschnitts in der vollen Karte.
        let section = next.map(|n| {
            let mut m = TempoMap::new(p.bpm, TimeSig::COMMON);
            m.set_tempo(Tick(n.tick.0.saturating_sub(p.tick.0)), n.bpm);
            m.set_curve(Tick::ZERO, p.curve);
            m
        });
        let section_end = section
            .as_ref()
            .zip(next)
            .map(|(m, n)| m.tick_to_seconds(Tick(n.tick.0.saturating_sub(p.tick.0))));
        let (start, end) = match (p.curve, next) {
            (TempoCurve::Linear, Some(n)) => (p.tick.0, n.tick.0),
            _ => {
                out.push((p.tick.0, p.bpm));
                base += section_end.unwrap_or(0.0);
                continue;
            }
        };
        let span = end.saturating_sub(start);
        if span == 0 {
            out.push((p.tick.0, p.bpm));
            base += section_end.unwrap_or(0.0);
            continue;
        }
        let local = section.as_ref();
        let pieces = span.div_ceil(max_piece).clamp(1, MAX_PIECES_PER_RAMP);
        for k in 0..pieces {
            // u128 gegen Überlauf bei sehr langen Rampen.
            let t0 = start + (u128::from(span) * u128::from(k) / u128::from(pieces)) as u64;
            let t1 = start + (u128::from(span) * u128::from(k + 1) / u128::from(pieces)) as u64;
            if t1 <= t0 {
                continue;
            }
            let at = |t: u64| base + local.map_or(0.0, |m| m.tick_to_seconds(Tick(t - start)));
            let secs = at(t1) - at(t0);
            let bpm = if secs.is_finite() && secs > 0.0 {
                (t1 - t0) as f64 * 60.0 / (ppq as f64 * secs)
            } else {
                map.tempo_at(Tick(t0))
            };
            out.push((t0, bpm));
        }
        base += section_end.unwrap_or(0.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::TempoTable;
    use rustdaw_model::{PPQ, TimeSig};

    const SR: u32 = 48_000;

    /// Die bisherige Rechnung (je Stück zweimal `tick_to_seconds` von vorn) als Referenz.
    #[must_use]
    fn tempo_changes_reference(map: &TempoMap, ppq: u64) -> Vec<(u64, f64)> {
        let points = map.tempo_points();
        let max_piece = (ppq / MAX_PIECE_DIVISOR).max(1);
        let mut out = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            let next = points.get(i + 1);
            let (start, end) = match (p.curve, next) {
                (TempoCurve::Linear, Some(n)) => (p.tick.0, n.tick.0),
                _ => {
                    out.push((p.tick.0, p.bpm));
                    continue;
                }
            };
            let span = end.saturating_sub(start);
            if span == 0 {
                out.push((p.tick.0, p.bpm));
                continue;
            }
            let pieces = span.div_ceil(max_piece).clamp(1, MAX_PIECES_PER_RAMP);
            for k in 0..pieces {
                // u128 gegen Überlauf bei sehr langen Rampen.
                let t0 = start + (u128::from(span) * u128::from(k) / u128::from(pieces)) as u64;
                let t1 = start + (u128::from(span) * u128::from(k + 1) / u128::from(pieces)) as u64;
                if t1 <= t0 {
                    continue;
                }
                let secs = map.tick_to_seconds(Tick(t1)) - map.tick_to_seconds(Tick(t0));
                let bpm = if secs.is_finite() && secs > 0.0 {
                    (t1 - t0) as f64 * 60.0 / (ppq as f64 * secs)
                } else {
                    map.tempo_at(Tick(t0))
                };
                out.push((t0, bpm));
            }
        }
        out
    }

    /// Einfacher Zufallsgenerator (xorshift), damit der Test ohne Abhängigkeit reproduzierbar ist.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn random_map(rng: &mut Rng, points: usize) -> TempoMap {
        let mut m = TempoMap::new(60.0 + (rng.next() % 120) as f64, TimeSig::COMMON);
        let mut tick = 0u64;
        for _ in 0..points {
            tick += 1 + rng.next() % (40 * PPQ);
            let bpm = 20.0 + (rng.next() % 3800) as f64 / 10.0;
            m.set_tempo(Tick(tick), bpm);
        }
        let ticks: Vec<Tick> = m.tempo_points().iter().map(|p| p.tick).collect();
        for t in ticks {
            if !rng.next().is_multiple_of(3) {
                m.set_curve(t, TempoCurve::Linear);
            }
        }
        m
    }

    #[test]
    fn matches_the_reference_on_random_tempo_maps() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for n in 0..300 {
            let map = random_map(&mut rng, n % 40);
            for ppq in [PPQ, 96, 15] {
                assert_eq!(
                    tempo_changes(&map, ppq),
                    tempo_changes_reference(&map, ppq),
                    "Karte {n}, ppq {ppq}"
                );
            }
        }
    }

    /// Messung: `cargo test --release -p rustdaw-app tempo_ramp::tests::timing -- --ignored --nocapture`
    #[test]
    #[ignore = "Messung, kein Test"]
    fn timing() {
        let mut rng = Rng(42);
        for ramps in [500usize, 2000] {
            let mut m = TempoMap::new(120.0, TimeSig::COMMON);
            for i in 1..=ramps {
                m.set_tempo(Tick(i as u64 * 16 * PPQ), 60.0 + (rng.next() % 120) as f64);
            }
            let ticks: Vec<Tick> = m.tempo_points().iter().map(|p| p.tick).collect();
            for t in ticks {
                m.set_curve(t, TempoCurve::Linear);
            }
            let t0 = std::time::Instant::now();
            let new = tempo_changes(&m, PPQ);
            let d_new = t0.elapsed();
            let t0 = std::time::Instant::now();
            let old = tempo_changes_reference(&m, PPQ);
            let d_old = t0.elapsed();
            assert_eq!(new, old);
            eprintln!("{ramps} Rampen: aktuell {d_new:?}, Referenz {d_old:?}");
        }
    }

    fn table(map: &TempoMap) -> TempoTable {
        TempoTable::from_bpm(SR, PPQ as u32, &tempo_changes(map, PPQ))
    }

    fn ramp(a: f64, b: f64, beats: u64) -> TempoMap {
        let mut m = TempoMap::new(a, TimeSig::COMMON);
        m.set_tempo(Tick(beats * PPQ), b);
        m.set_curve(Tick::ZERO, TempoCurve::Linear);
        m
    }

    /// Größter Abstand in Samples zwischen Tabelle und exakter Rechnung, je Schlag.
    fn max_error(map: &TempoMap, beats: u64) -> f64 {
        let t = table(map);
        (0..=beats + 4)
            .map(|b| {
                let tick = b * PPQ;
                let exact = map.tick_to_seconds(Tick(tick)) * f64::from(SR);
                (t.tick_to_sample(tick) as f64 - exact).abs()
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn step_maps_stay_unchanged() {
        let mut m = TempoMap::new(120.0, TimeSig::COMMON);
        m.set_tempo(Tick(3840), 90.0);
        m.set_tempo(Tick(7680), 140.0);
        assert_eq!(
            tempo_changes(&m, PPQ),
            vec![(0, 120.0), (3840, 90.0), (7680, 140.0)]
        );
    }

    #[test]
    fn linear_on_the_last_point_stays_constant() {
        let mut m = TempoMap::new(120.0, TimeSig::COMMON);
        m.set_curve(Tick::ZERO, TempoCurve::Linear);
        assert_eq!(tempo_changes(&m, PPQ), vec![(0, 120.0)]);
    }

    #[test]
    fn piece_count_follows_the_limits() {
        // 4 Schläge = 3840 Ticks, Stück 60 Ticks -> 64 Stücke, dazu der Zielpunkt.
        assert_eq!(tempo_changes(&ramp(60.0, 180.0, 4), PPQ).len(), 64 + 1);
        // Lange Rampe: auf 2048 Stücke begrenzt.
        assert_eq!(
            tempo_changes(&ramp(60.0, 180.0, 1000), PPQ).len() as u64,
            MAX_PIECES_PER_RAMP + 1
        );
    }

    #[test]
    fn piece_boundaries_are_strictly_increasing_and_end_at_the_target() {
        let c = tempo_changes(&ramp(60.0, 180.0, 7), PPQ);
        assert!(c.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(c.last(), Some(&(7 * PPQ, 180.0)));
        assert_eq!(c[0].0, 0);
    }

    #[test]
    fn ramp_up_and_down_match_the_exact_duration() {
        for (a, b) in [(60.0, 180.0), (180.0, 60.0), (100.0, 100.0), (20.0, 400.0)] {
            let m = ramp(a, b, 16);
            let err = max_error(&m, 16);
            eprintln!("{a}->{b} über 16 Schläge: max Fehler {err:.4} Samples");
            assert!(err < 1.0, "{a}->{b}: Fehler {err} Samples");
        }
    }

    #[test]
    fn measured_error_is_bounded_on_long_ramps() {
        // 1000 Schläge über 2048 Stücke (gröber als 1/64): Der Fehler innerhalb eines Stücks ist
        // gemessen etwa 3 Samples (Rampe 60 -> 180 bpm), die Grenzen selbst sind exakt.
        let m = ramp(60.0, 180.0, 1000);
        let err = max_error(&m, 1000);
        eprintln!("max Fehler Samples: {err}");
        assert!(err < 4.0, "Fehler {err} Samples");
    }

    #[test]
    fn ramp_with_following_step_points_keeps_later_positions_exact() {
        let mut m = ramp(80.0, 160.0, 8);
        m.set_tempo(Tick(16 * PPQ), 90.0);
        let t = table(&m);
        let tick = 20 * PPQ;
        let exact = m.tick_to_seconds(Tick(tick)) * f64::from(SR);
        assert!((t.tick_to_sample(tick) as f64 - exact).abs() < 1.0);
    }
}
