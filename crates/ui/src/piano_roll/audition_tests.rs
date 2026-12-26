use super::*;

fn on(pitch: u8) -> Tone {
    Tone {
        pitch,
        velocity: 90,
    }
}

fn off(pitch: u8) -> Tone {
    Tone { pitch, velocity: 0 }
}

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

#[test]
fn a_short_click_still_sounds_for_the_minimum() {
    let t = Instant::now();
    let mut a = Audition::default();
    assert_eq!(a.press(&[60], 90, t), vec![on(60)]);
    assert_eq!(a.release(t + ms(20)), vec![], "zu kurz, klingt weiter");
    assert_eq!(a.tick(t + MIN_SOUND - ms(1)), vec![]);
    assert_eq!(a.tick(t + MIN_SOUND), vec![off(60)]);
    assert_eq!(a.tick(t + ms(9000)), vec![], "nur ein Aus");
    assert!(!a.is_sounding());
}

#[test]
fn a_held_key_sounds_until_it_is_let_go() {
    let t = Instant::now();
    let mut a = Audition::default();
    a.press(&[60], 90, t);
    assert_eq!(a.tick(t + ms(5000)), vec![]);
    assert_eq!(a.release(t + ms(5000)), vec![off(60)]);
}

#[test]
fn gliding_plays_every_pitch_once_and_leaves_none_behind() {
    let t = Instant::now();
    let mut a = Audition::default();
    let mut all = a.press(&[60], 90, t);
    for (i, pitch) in [60, 61, 61, 65, 65, 64].into_iter().enumerate() {
        all.extend(a.glide(&[pitch], 90, t + ms(i as u64)));
    }
    assert_eq!(
        all,
        vec![on(60), off(60), on(61), off(61), on(65), off(65), on(64)]
    );
    assert_eq!(a.stop(), vec![off(64)]);
    assert_eq!(a.stop(), vec![]);
}

#[test]
fn gliding_without_a_press_is_silent() {
    let mut a = Audition::default();
    assert_eq!(a.glide(&[60], 90, Instant::now()), vec![]);
}

#[test]
fn a_new_press_ends_the_ringing_one() {
    let t = Instant::now();
    let mut a = Audition::default();
    a.press(&[60, 64, 60], 90, t);
    assert_eq!(a.pitches(), [60, 64]);
    a.release(t);
    assert_eq!(
        a.press(&[64], 90, t + ms(10)),
        vec![off(60), off(64), on(64)]
    );
    // Das Ende zählt ab dem neuen Anschlag.
    a.release(t + ms(11));
    assert_eq!(a.tick(t + MIN_SOUND), vec![]);
    assert_eq!(a.tick(t + ms(10) + MIN_SOUND), vec![off(64)]);
}
