use super::*;

fn key(path: &str, sensitivity: f32) -> TransientKey {
    TransientKey::new(Path::new(path), sensitivity)
}

fn set(frames: &[u64]) -> TransientSet {
    TransientSet {
        sample_rate: 44_100,
        frames: frames.to_vec(),
    }
}

#[test]
fn steps_round_and_clamp() {
    assert_eq!(step_of(0.0), 0);
    assert_eq!(step_of(1.0), SENSITIVITY_STEPS);
    assert_eq!(step_of(0.5), 10);
    assert_eq!(step_of(0.52), 10);
    assert_eq!(step_of(0.53), 11);
    assert_eq!(step_of(-3.0), 0);
    assert_eq!(step_of(9.0), SENSITIVITY_STEPS);
    assert_eq!(step_of(f32::NAN), DEFAULT_STEP);
}

#[test]
fn sensitivity_of_a_step_round_trips() {
    for step in 0..=SENSITIVITY_STEPS {
        assert_eq!(step_of(sensitivity_of(step)), step);
    }
    assert_eq!(sensitivity_of(0), 0.0);
    assert_eq!(sensitivity_of(SENSITIVITY_STEPS), 1.0);
    assert_eq!(sensitivity_of(200), 1.0);
}

#[test]
fn the_key_depends_on_path_and_step_only() {
    assert_eq!(key("/a/kick.wav", 0.50), key("/a/kick.wav", 0.51));
    assert_ne!(key("/a/kick.wav", 0.50), key("/a/kick.wav", 0.60));
    assert_ne!(key("/a/kick.wav", 0.50), key("/b/kick.wav", 0.50));
    assert_eq!(key("/a/kick.wav", f32::NAN).step, DEFAULT_STEP);
}

#[test]
fn a_key_is_requested_once() {
    let mut cache = TransientCache::default();
    let k = key("/a/kick.wav", 0.5);
    assert!(cache.request(&k));
    assert!(cache.is_pending(&k));
    assert!(!cache.request(&k));
    assert_eq!(cache.get(&k), None);
}

#[test]
fn a_finished_key_is_served_from_the_cache() {
    let mut cache = TransientCache::default();
    let k = key("/a/kick.wav", 0.5);
    cache.request(&k);
    cache.finish(&k, Ok(set(&[0, 1000])));
    assert!(!cache.is_pending(&k));
    assert_eq!(cache.get(&k).as_deref(), Some(&set(&[0, 1000])));
    assert!(!cache.request(&k));
}

#[test]
fn other_sensitivities_and_files_are_requested_separately() {
    let mut cache = TransientCache::default();
    assert!(cache.request(&key("/a/kick.wav", 0.5)));
    assert!(cache.request(&key("/a/kick.wav", 0.9)));
    assert!(cache.request(&key("/a/snare.wav", 0.5)));
}

#[test]
fn a_failed_key_is_not_retried_and_has_no_result() {
    let mut cache = TransientCache::default();
    let k = key("/a/bad.wav", 0.5);
    cache.request(&k);
    cache.finish(&k, Err("kaputt".to_string()));
    assert!(!cache.is_pending(&k));
    assert_eq!(cache.get(&k), None);
    assert!(!cache.request(&k));
}

#[test]
fn the_default_detector_finds_nothing() {
    assert!(
        NoTransientDetector
            .detect(Path::new("/a/kick.wav"), 0.5)
            .is_err()
    );
}
