//! Tests der Plätze zwischen MIDI Thread und Oberfläche.

use super::*;

fn cc(channel: u8, number: u8) -> Controller {
    (channel, number)
}

#[test]
fn every_controller_has_its_own_slot() {
    let mut seen = std::collections::HashSet::new();
    for channel in 0..16 {
        for number in (0..120).chain([PITCH]) {
            let control = cc(channel, number);
            let slot = slot_of(control).unwrap();
            assert!(slot < SLOTS && seen.insert(slot));
            assert_eq!(controller_at(slot), control);
        }
    }
    assert_eq!(seen.len(), SLOTS);
    for other in [cc(0, 120), cc(0, 128), cc(0, 255), cc(16, 1)] {
        assert_eq!(slot_of(other), None);
    }
}

#[test]
fn only_claimed_controllers_are_taken() {
    let s = ControlSurface::default();
    assert!(!s.offer(cc(0, 21), 5));
    s.claim(&[cc(0, 21)], false);
    assert!(s.offer(cc(0, 21), 5));
    assert!(!s.offer(cc(1, 21), 5), "anderer Kanal");
    s.claim(&[], false);
    assert!(!s.offer(cc(0, 21), 5));
}

#[test]
fn learning_takes_everything_until_it_ends() {
    let s = ControlSurface::default();
    s.claim(&[], true);
    assert!(s.offer(cc(3, 64), 127));
    s.claim(&[cc(3, 64)], false);
    assert!(s.offer(cc(3, 64), 0));
    assert!(!s.offer(cc(3, 1), 0));
}

#[test]
fn an_overrun_keeps_the_last_value_only() {
    let s = ControlSurface::default();
    s.claim(&[cc(0, 7), cc(0, PITCH)], false);
    for i in 0..100_000u32 {
        s.offer(cc(0, 7), (i % 128) as u16);
    }
    s.offer(cc(0, 7), 127);
    s.offer(cc(0, PITCH), 0);
    assert_eq!(s.take(), [(cc(0, 7), 1.0), (cc(0, PITCH), 0.0)]);
    assert!(s.take().is_empty(), "nur einmal");
}

#[test]
fn the_last_value_survives_two_threads() {
    let s = std::sync::Arc::new(ControlSurface::default());
    s.claim(&[cc(0, 7)], false);
    let writer = {
        let s = std::sync::Arc::clone(&s);
        std::thread::spawn(move || {
            for i in 0..50_000u32 {
                s.offer(cc(0, 7), (i % 100) as u16);
            }
            s.offer(cc(0, 7), 127);
        })
    };
    let mut last = 0.0;
    while !writer.is_finished() {
        last = s.take().last().map_or(last, |m| m.1);
    }
    writer.join().unwrap();
    last = s.take().last().map_or(last, |m| m.1);
    assert_eq!(last, 1.0);
}

#[test]
fn the_controllers_come_in_the_order_they_were_moved() {
    let s = ControlSurface::default();
    s.claim(&[], true);
    for (control, value) in [(cc(3, 90), 1), (cc(0, 7), 2), (cc(3, 90), 3), (cc(1, 1), 4)] {
        s.offer(control, value);
    }
    let order = |s: &ControlSurface| s.take().iter().map(|m| m.0).collect::<Vec<_>>();
    assert_eq!(order(&s), [cc(3, 90), cc(0, 7), cc(1, 1)]);
    s.offer(cc(1, 1), 5);
    s.offer(cc(3, 90), 5);
    assert_eq!(order(&s), [cc(1, 1), cc(3, 90)], "je Abholen neu");
}
