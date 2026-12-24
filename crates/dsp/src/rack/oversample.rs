//! Doppelte Abtastrate fuer Kennlinien mit wenigen Samples Verzoegerung.
//!
//! Ein linearphasiges Filter verzoegert um seine halbe Laenge. Hier ist die Verzoegerung dagegen
//! vorgegeben und viel kuerzer als das Filter: Die Stuetzstellen sind die Loesung kleinster
//! Quadrate zu "im Durchlass eine reine Verzoegerung, im Sperrbereich nichts". Bis 0,41 der
//! Abtastrate (19,7 kHz bei 48 kHz) bleiben Betrag und Phase so gerade, dass sich das Ergebnis
//! ohne Kammfilter mit dem verzoegerten Eingang mischen laesst. Darueber, im Unhoerbaren, hebt das
//! Filter bis etwa 4 dB an, das ist der Preis der kurzen Verzoegerung.

/// Gewicht des Sperrbereichs gegen den Durchlass. Der Uebergang zaehlt kaum, aber ohne Gewicht
/// darin hebt das Filter dort stark an.
const STOP_WEIGHT: f64 = 1_000.0;
const BETWEEN_WEIGHT: f64 = 1e-4;

/// Skalarprodukt in Achtergruppen, damit der Compiler es vektorisieren kann.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for ((s, a), b) in acc.iter_mut().zip(a).zip(b) {
            *s += a * b;
        }
    }
    acc.iter().sum()
}

/// Integral von `cos(2 pi f m)` ueber `f` von `from` bis `to`.
fn cosine_area(m: f64, (from, to): (f64, f64)) -> f64 {
    if m.abs() < 1e-9 {
        return to - from;
    }
    let w = std::f64::consts::TAU * m;
    ((w * to).sin() - (w * from).sin()) / w
}

/// Filter mit `N` Stuetzstellen, das um `delay` Samples verzoegert. `pass` und `stop` sind die
/// Bandgrenzen als Anteil der Rate, mit der das Filter laeuft.
pub(super) fn design<const N: usize>(delay: f64, pass: f64, stop: f64) -> [f64; N] {
    // Normalgleichungen, geloest mit Cholesky: die Matrix ist symmetrisch und positiv.
    let weight = |m: f64| {
        cosine_area(m, (0.0, pass))
            + BETWEEN_WEIGHT * cosine_area(m, (pass, stop))
            + STOP_WEIGHT * cosine_area(m, (stop, 0.5))
    };
    let mut low = [[0.0f64; N]; N];
    for i in 0..N {
        for j in 0..=i {
            let before: f64 = (0..j).map(|k| low[i][k] * low[j][k]).sum();
            let rest = weight((i - j) as f64) - before;
            low[i][j] = if i == j {
                rest.max(1e-30).sqrt()
            } else {
                rest / low[j][j]
            };
        }
    }
    let mut x = [0.0f64; N];
    for i in 0..N {
        let known: f64 = (0..i).map(|k| low[i][k] * x[k]).sum();
        x[i] = (cosine_area(i as f64 - delay, (0.0, pass)) - known) / low[i][i];
    }
    for i in (0..N).rev() {
        let known: f64 = (i + 1..N).map(|k| low[k][i] * x[k]).sum();
        x[i] = (x[i] - known) / low[i][i];
    }
    x
}

/// Die letzten `N` Werte als zusammenhaengendes Stueck, der neueste zuletzt.
struct History<const N: usize> {
    buf: [[f32; N]; 2],
    pos: usize,
}

impl<const N: usize> History<N> {
    const EMPTY: Self = Self {
        buf: [[0.0; N]; 2],
        pos: 0,
    };

    fn push(&mut self, x: f32) {
        self.pos = if self.pos + 1 < N { self.pos + 1 } else { 0 };
        self.buf[0][self.pos] = x;
        self.buf[1][self.pos] = x;
    }

    fn window(&self) -> &[f32] {
        &self.buf.as_flattened()[self.pos + 1..=self.pos + N]
    }

    /// Der Wert vor `ago` Samples, `ago` kleiner als `N`.
    fn ago(&self, ago: usize) -> f32 {
        self.buf.as_flattened()[self.pos + N - ago]
    }
}

/// Verdoppelt die Abtastrate und halbiert sie wieder, `HALF` Stuetzstellen je Halbfilter.
pub(crate) struct Oversampler<const HALF: usize> {
    /// Gerade und ungerade Stuetzstellen, die spaeteste zuerst.
    taps: [[f32; HALF]; 2],
    input: History<HALF>,
    pair: [History<HALF>; 2],
    delay: usize,
}

/// Von der Abtastrate des Effekts auf die doppelte, 8 Samples hin und zurueck.
pub(crate) type First = Oversampler<24>;
/// Von der doppelten auf die vierfache Rate, 2 Samples der doppelten hin und zurueck. Oberhalb
/// des Hoerbaren ist dort viel Platz, deshalb reicht ein kurzes Filter.
pub(crate) type Second = Oversampler<8>;

impl First {
    pub(crate) fn first() -> Self {
        let h = design::<48>(8.5, 0.205, 0.295);
        Self::build(8, |i| h[i])
    }
}

impl Second {
    pub(crate) fn second() -> Self {
        let h = design::<16>(2.5, 0.105, 0.395);
        Self::build(2, |i| h[i])
    }
}

impl<const HALF: usize> Oversampler<HALF> {
    /// `delay` gilt hin und zurueck in Samples der einfachen Rate. Jedes der beiden Filter
    /// verzoegert um einen halben mehr als `delay` in Samples der doppelten, denn das Paar endet
    /// eine halbe Periode nach dem Eingang.
    fn build(delay: usize, taps: impl Fn(usize) -> f64) -> Self {
        Self {
            taps: [0, 1].map(|p| std::array::from_fn(|k| taps(2 * (HALF - 1 - k) + p) as f32)),
            input: History::EMPTY,
            pair: [History::EMPTY; 2],
            delay,
        }
    }

    pub(crate) fn latency(&self) -> usize {
        self.delay
    }

    pub(crate) fn reset(&mut self) {
        self.input = History::EMPTY;
        self.pair = [History::EMPTY; 2];
    }

    /// Zwei Samples der doppelten Rate.
    pub(crate) fn up(&mut self, x: f32) -> [f32; 2] {
        self.input.push(x);
        let window = self.input.window();
        self.taps.each_ref().map(|taps| 2.0 * dot(taps, window))
    }

    /// Zurueck auf ein Sample.
    pub(crate) fn down(&mut self, pair: [f32; 2]) -> f32 {
        for (line, x) in self.pair.iter_mut().zip(pair) {
            line.push(x);
        }
        let [even, odd] = &self.pair;
        dot(&self.taps[0], odd.window()) + dot(&self.taps[1], even.window())
    }

    /// Der Eingang von [`Oversampler::up`], passend zu [`Oversampler::down`] verzoegert.
    pub(crate) fn dry(&self) -> f32 {
        self.input.ago(self.delay)
    }
}

#[cfg(test)]
mod tests {
    use super::super::amp::{soft_clip, tests::tone_db};
    use super::*;
    use crate::testutil::{sine, to_db};

    fn run<const HALF: usize>(
        os: &mut Oversampler<HALF>,
        input: &[f32],
        curve: impl Fn(f32) -> f32,
    ) -> Vec<f32> {
        os.reset();
        input
            .iter()
            .map(|x| {
                let pair = os.up(*x).map(&curve);
                os.down(pair)
            })
            .collect()
    }

    /// Groesster Fehler gegen den verzoegerten Eingang in dB.
    fn error_db<const HALF: usize>(os: &mut Oversampler<HALF>, freq: f32) -> f32 {
        let input = sine(freq, 2_000);
        let out = run(os, &input, |x| x);
        let d = os.latency();
        to_db((200..2_000).fold(0.0, |m, i| m.max((out[i] - input[i - d]).abs())))
    }

    #[test]
    fn the_round_trip_is_a_pure_delay_in_the_audible_band() {
        let mut first = First::first();
        assert_eq!(first.latency(), 8);
        for (freq, limit) in [
            (50.0, -40.0),
            (1_000.0, -40.0),
            (10_000.0, -40.0),
            (17_000.0, -38.0),
            (19_000.0, -33.0),
        ] {
            let db = error_db(&mut first, freq);
            assert!(db < limit, "{freq}: {db}");
        }
        // Die zweite Stufe sieht die doppelte Rate, 10 kHz hier sind dort also 20 kHz.
        let mut second = Second::second();
        assert_eq!(second.latency(), 2);
        for freq in [50.0, 1_000.0, 5_000.0, 10_000.0] {
            let db = error_db(&mut second, freq);
            assert!(db < -28.0, "{freq}: {db}");
        }
    }

    #[test]
    fn the_dry_signal_is_the_delayed_input() {
        let mut os = First::first();
        let input = sine(440.0, 100);
        for (i, x) in input.iter().enumerate() {
            os.up(*x);
            assert_eq!(os.dry(), if i < 8 { 0.0 } else { input[i - 8] });
        }
    }

    #[test]
    fn mirrors_stay_as_low_as_with_a_long_filter() {
        // Ein linearphasiges Filter mit 31 Samples Verzoegerung kommt auf -104,8, -77,1 und
        // -63,3 dB. Den Rest bestimmt die doppelte Rate, nicht das Filter.
        let curve = |x: f32| soft_clip(x * 8.0 + 0.3) - soft_clip(0.3);
        for (freq, limit) in [(5_100.0, -104.0), (7_300.0, -76.5), (9_700.0, -63.0)] {
            let input: Vec<f32> = sine(freq, 14_400).iter().map(|v| v * 0.25).collect();
            let out = run(&mut First::first(), &input, curve);
            let worst = (1..180)
                .map(|k| k as f32 * 100.0)
                .filter(|f| f % freq != 0.0)
                .map(|f| tone_db(&out[4_800..], f, freq))
                .fold(f32::MIN, f32::max);
            println!("{freq}: {worst:.1} dB");
            assert!(worst < limit, "{freq}: {worst}");
        }
    }
}
