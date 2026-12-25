use super::*;

#[test]
fn without_values_the_file_plays_as_it_is() {
    let p = player_params(&[]);
    assert_eq!(p, PlayerParams::default());
    let defaults: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    assert_eq!(player_params(&defaults), p);
}

/// Projekte speichern Index und Wert: diese Liste darf nur hinten wachsen.
#[test]
fn order_ranges_and_defaults_are_part_of_the_project_file() {
    let table: Vec<_> = PARAMS
        .iter()
        .map(|p| (p.name, p.min, p.max, p.default))
        .collect();
    assert_eq!(
        table,
        [
            ("Abspielen", 0.0, 2.0, 0.0),
            ("Grundton", 0.0, 127.0, 60.0),
            ("Feinstimmung", -100.0, 100.0, 0.0),
            ("Anfang", 0.0, 1.0, 0.0),
            ("Ende", 0.0, 1.0, 1.0),
            ("Loop Anfang", 0.0, 1.0, 0.0),
            ("Loop Blende", 0.0, 500.0, 20.0),
            ("Stimmen", 0.0, 2.0, 0.0),
            ("Gleiten", 0.0, 1_000.0, 0.0),
            ("Attack", 0.1, 10_000.0, 0.5),
            ("Decay", 1.0, 20_000.0, 1_000.0),
            ("Sustain", 0.0, 1.0, 1.0),
            ("Release", 1.0, 20_000.0, 50.0),
            ("Filtertyp", 0.0, 2.0, 0.0),
            ("Cutoff", 20.0, 20_000.0, 20_000.0),
            ("Resonanz", 0.0, 1.0, 0.0),
            ("Drive", 0.0, 1.0, 0.0),
            ("Dynamik", 0.0, 1.0, 0.5),
            ("Lautstärke", -36.0, 12.0, 0.0),
        ]
    );
}

#[test]
fn values_reach_their_parameter() {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[MODE] = 2.0;
    v[ROOT] = 28.6;
    v[LOOP_START] = 0.25;
    v[VOICES] = 1.0;
    v[FILTER] = 2.0;
    v[LEVEL] = -20.0;
    let p = player_params(&v);
    assert_eq!((p.mode, p.root), (PlayMode::Loop, 29));
    assert_eq!((p.loop_start, p.voice_mode), (0.25, VoiceMode::Mono));
    assert_eq!(p.filter_mode, FilterMode::BandPass);
    assert!((p.gain - 0.1).abs() < 1e-6);
}
