//! Die Spektrum Bruecke zwischen Engine Abgriff und Oberflaeche (ADR 0049).

use rustdaw_analysis::spectrum::BINS;
use rustdaw_app::spectrum_port::SpectrumPort;
use rustdaw_engine::{Command, CommandSender, Engine, InsertKind, InsertTarget, demo_engine};

const SR: f32 = 48_000.0;

fn setup(gain_db: f32) -> (Engine, CommandSender, SpectrumPort) {
    let (mut engine, mut tx) = demo_engine(SR);
    let port = SpectrumPort::new(engine.take_analysis_tap().unwrap());
    tx.send(Command::SetBpm(400.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Master,
        slot: 0,
        kind: Some(InsertKind::Eq),
    })
    .unwrap();
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Master,
        slot: 0,
        param: 2,
        value: gain_db,
    })
    .unwrap();
    tx.send(Command::Play).unwrap();
    (engine, tx, port)
}

fn render(engine: &mut Engine, frames: usize) {
    let mut buf = vec![0.0f32; 2 * 512];
    for _ in 0..frames.div_ceil(512) {
        engine.render(&mut buf);
    }
}

#[test]
fn without_a_request_there_is_no_spectrum() {
    let (mut engine, _tx, mut port) = setup(0.0);
    render(&mut engine, 20_000);
    assert!(port.poll().is_none());
    assert_eq!(port.dropped_frames(), 0);
}

#[test]
fn a_requested_slot_yields_spectra_of_input_and_output_at_the_engine_rate() {
    let (mut engine, _tx, mut port) = setup(12.0);
    port.set_request(Some((InsertTarget::Master, 0)));
    render(&mut engine, 12_000);
    let s = port.poll().expect("nach mehr als einem Fenster");
    assert_eq!(s.sample_rate, SR);
    assert_eq!(s.pre_db.len(), BINS);
    assert_eq!(s.post_db.len(), BINS);
    assert!(s.pre_db.iter().chain(&s.post_db).all(|d| d.is_finite()));
    // Low Shelf +12 dB hebt die Tiefen an und laesst die Hoehen.
    let sum = |v: &[f32], from: usize, to: usize| v[from..to].iter().sum::<f32>();
    assert!(sum(&s.post_db, 1, 20) > sum(&s.pre_db, 1, 20) + 20.0);
    // Ohne neue Frames kein neues Bild.
    assert!(port.poll().is_none());
    render(&mut engine, 4096);
    assert!(port.poll().is_some());
}

#[test]
fn changing_or_clearing_the_request_forgets_old_audio() {
    let (mut engine, _tx, mut port) = setup(6.0);
    port.set_request(Some((InsertTarget::Master, 0)));
    render(&mut engine, 8192);
    port.set_request(None);
    assert!(port.poll().is_none());
    render(&mut engine, 8192);
    assert!(port.poll().is_none());
    // Neu angefordert braucht es wieder ein ganzes Fenster.
    port.set_request(Some((InsertTarget::Master, 0)));
    render(&mut engine, 2048);
    assert!(port.poll().is_none());
    render(&mut engine, 8192);
    assert!(port.poll().is_some());
}

#[test]
fn a_slow_ui_loses_audio_but_never_blocks_and_the_loss_is_counted() {
    let (mut engine, _tx, mut port) = setup(6.0);
    port.set_request(Some((InsertTarget::Master, 0)));
    render(&mut engine, 200_000);
    assert!(port.dropped_frames() > 0);
    assert!(port.poll().is_some());
}
