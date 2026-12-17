//! Spektrum Rechnung fuer die Anzeige im EQ Fenster: 4096 Punkte, Hann Fenster, dBFS.

use rustdaw_analysis::spectrum::{BINS, FFT_SIZE, FLOOR_DB, HOP, SpectrumAnalyzer};

const SR: f32 = 48_000.0;

fn sine(bin: usize, amp: f32, n: usize, offset: usize) -> Vec<f32> {
    // Frequenz genau auf einer Bin Mitte, damit kein Scalloping das Ergebnis verschiebt.
    let freq = bin as f32 * SR / FFT_SIZE as f32;
    (offset..offset + n)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / SR).sin())
        .collect()
}

#[test]
fn sizes_follow_the_documented_constants() {
    assert_eq!(FFT_SIZE, 4096);
    assert_eq!(BINS, 2049);
    assert_eq!(HOP, 1024);
}

#[test]
fn not_ready_before_a_full_window() {
    let mut a = SpectrumAnalyzer::new();
    a.push(&sine(100, 0.5, FFT_SIZE - 1, 0));
    assert!(!a.ready());
    a.push(&[0.0]);
    assert!(a.ready());
}

#[test]
fn a_bin_centred_sine_reads_its_amplitude_in_dbfs_at_its_bin() {
    let mut a = SpectrumAnalyzer::new();
    a.push(&sine(96, 0.5, FFT_SIZE, 0));
    let mags = a.compute().to_vec();
    assert_eq!(mags.len(), BINS);
    let (peak, db) = mags
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.total_cmp(y.1))
        .unwrap();
    assert_eq!(peak, 96);
    assert!((db - (-6.02)).abs() < 0.1, "{db}");
    // Weit weg vom Ton liegt der Hann Seitenzipfel tief unten.
    assert!(mags[600] < -80.0, "{}", mags[600]);
}

#[test]
fn full_scale_is_zero_db_and_silence_is_the_floor() {
    let mut a = SpectrumAnalyzer::new();
    a.push(&sine(200, 1.0, FFT_SIZE, 0));
    let db = a.compute()[200];
    assert!(db.abs() < 0.1, "{db}");
    let mut s = SpectrumAnalyzer::new();
    s.push(&vec![0.0; FFT_SIZE]);
    assert!(s.compute().iter().all(|&d| d == FLOOR_DB));
}

#[test]
fn computing_waits_for_the_next_hop_and_uses_the_newest_samples() {
    let mut a = SpectrumAnalyzer::new();
    a.push(&sine(96, 0.5, FFT_SIZE, 0));
    a.compute();
    assert!(!a.ready(), "nach dem Rechnen erst wieder nach einem Hop");
    a.push(&sine(96, 0.5, HOP - 1, FFT_SIZE));
    assert!(!a.ready());
    a.push(&[0.0]);
    assert!(a.ready());
    // Ein Ton auf einem anderen Bin ersetzt den alten, sobald ein ganzes Fenster davon da ist.
    a.push(&sine(300, 0.5, 3 * FFT_SIZE, 0));
    let mags = a.compute();
    assert!(mags[300] > -7.0);
    assert!(mags[96] < -60.0);
}

#[test]
fn non_finite_samples_do_not_poison_the_result() {
    let mut a = SpectrumAnalyzer::new();
    let mut x = sine(96, 0.5, FFT_SIZE, 0);
    x[10] = f32::NAN;
    x[20] = f32::INFINITY;
    a.push(&x);
    assert!(a.compute().iter().all(|d| d.is_finite()));
}
