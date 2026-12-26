use super::*;
use crate::synth::Synth;

const SR: f32 = 48_000.0;

/// Der Klang vor der Tabelle, Wert fuer Wert.
fn before() -> SynthParams {
    SynthParams {
        osc1_wave: Waveform::Triangle,
        osc2_wave: Waveform::Sine,
        osc2_detune_cents: 0.0,
        osc2_semitones: 12.0,
        osc_mix: 0.25,
        filter_mode: FilterMode::LowPass,
        cutoff_hz: 6000.0,
        resonance: 0.1,
        filter_env_amount: 0.0,
        amp_env: AdsrParams {
            attack: 0.003,
            decay: 0.25,
            sustain: 0.7,
            release: 0.15,
        },
        velocity_amount: 0.7,
        gain: 0.25,
        stereo_spread: 0.0,
        ..SynthParams::default()
    }
}

#[test]
fn without_values_the_sound_is_the_old_one() {
    assert_eq!(synth_params(&[]), before());
    let defaults: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    assert_eq!(synth_params(&defaults), before());
    assert_eq!(synth_params(&[f32::NAN; 30]), before());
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
            ("Osz 1", 0.0, 3.0, 1.0),
            ("Osz 2", 0.0, 3.0, 0.0),
            ("Mischung", 0.0, 1.0, 0.25),
            ("Halbtöne", -24.0, 24.0, 12.0),
            ("Verstimmung", -100.0, 100.0, 0.0),
            ("Pulsbreite", 0.05, 0.95, 0.5),
            ("Breite", 0.0, 1.0, 0.0),
            ("Filtertyp", 0.0, 2.0, 0.0),
            ("Cutoff", 20.0, 20_000.0, 6_000.0),
            ("Resonanz", 0.0, 1.0, 0.1),
            ("Hüllkurve", -8.0, 8.0, 0.0),
            ("F Attack", 1.0, 10_000.0, 5.0),
            ("F Decay", 1.0, 20_000.0, 300.0),
            ("F Sustain", 0.0, 1.0, 0.3),
            ("F Release", 1.0, 20_000.0, 200.0),
            ("Attack", 1.0, 10_000.0, 3.0),
            ("Decay", 1.0, 20_000.0, 250.0),
            ("Sustain", 0.0, 1.0, 0.7),
            ("Release", 1.0, 20_000.0, 150.0),
            ("LFO Form", 0.0, 4.0, 0.0),
            ("LFO Tempo", 0.05, 30.0, 5.0),
            ("LFO Tonhöhe", 0.0, 200.0, 0.0),
            ("LFO Filter", 0.0, 4.0, 0.0),
            ("Stimmen", 0.0, 2.0, 0.0),
            ("Gleiten", 0.0, 1_000.0, 0.0),
            ("Punch", 0.0, 48.0, 0.0),
            ("Punch Zeit", 5.0, 1_000.0, 50.0),
            ("Drive", 0.0, 1.0, 0.0),
            ("Dynamik", 0.0, 1.0, 0.7),
            ("Lautstärke", -36.0, 12.0, 0.0),
        ]
    );
}

#[test]
fn values_reach_their_parameter_and_stay_in_range() {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[OSC1] = 2.0;
    v[FILTER] = 1.0;
    v[CUTOFF] = 99_999.0;
    v[AMP_ADSR + 3] = 500.0;
    v[FILTER_ADSR] = 20.0;
    v[LFO_PITCH] = 50.0;
    v[VOICES] = 2.0;
    v[LEVEL] = -20.0;
    let p = synth_params(&v);
    assert_eq!(p.osc1_wave, Waveform::Saw);
    assert_eq!(p.filter_mode, FilterMode::HighPass);
    assert_eq!(p.cutoff_hz, 20_000.0);
    assert_eq!(p.amp_env.release, 0.5);
    assert_eq!(p.filter_env.attack, 0.02);
    assert_eq!(p.lfo_to_pitch, 0.5);
    assert_eq!(p.voice_mode, VoiceMode::Legato);
    assert!((p.gain - 0.025).abs() < 1e-6);
}

/// Jeder Regler an beiden Enden, mit lautem Akkord: endlich und nicht masslos.
#[test]
fn every_knob_at_both_ends_stays_finite_and_ends() {
    for (i, param) in PARAMS.iter().enumerate() {
        for end in [param.min, param.max] {
            let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
            v[i] = end;
            let mut s = Synth::<8>::new(SR);
            s.set_params(&synth_params(&v));
            let mut l = vec![0.0; 4_800];
            let mut r = vec![0.0; 4_800];
            for note in [36, 48, 60, 67] {
                s.note_on(note, 1.0, 0);
                s.note_off(note, 3_000);
            }
            s.render(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", param.name);
            let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(peak < 8.0, "{} bei {end}: Spitze {peak}", param.name);
            s.release_all_in(0.005);
            s.render(&mut l, &mut r);
            assert_eq!(s.active_voices(), 0, "{} bei {end}", param.name);
        }
    }
}

/// Jeder Regler springt schnell hin und her, waehrend zwei Toene klingen. Steiler als der steilste
/// der Klaenge, zwischen denen er springt, darf es dabei kaum werden.
#[test]
fn no_knob_clicks_when_it_is_turned_fast() {
    const PIECE: usize = 256;
    let run = |sounds: &[Vec<f32>]| {
        let mut s = Synth::<8>::new(SR);
        s.set_params(&synth_params(&sounds[0]));
        s.note_on(45, 1.0, 0);
        s.note_on(52, 1.0, 0);
        let mut out = Vec::new();
        for i in 0..150 {
            s.change_params(&synth_params(&sounds[i % sounds.len()]));
            let (mut l, mut r) = ([0.0; PIECE], [0.0; PIECE]);
            s.render(&mut l, &mut r);
            out.extend(l);
        }
        crate::testutil::max_step(&out[4_800..])
    };
    let mut base: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    base[OSC1] = 0.0;
    base[SEMITONES] = 0.0;
    base[AMP_ADSR + 2] = 1.0;
    for (i, param) in PARAMS.iter().enumerate() {
        let sounds: Vec<Vec<f32>> = [0.0, 1.0, 0.3, 0.8, 0.5]
            .map(|t| {
                let mut v = base.clone();
                v[i] = param.min + (param.max - param.min) * t;
                v
            })
            .into();
        let steepest = sounds
            .iter()
            .chain([&base])
            .map(|s| run(std::slice::from_ref(s)))
            .fold(0.0, f32::max);
        let turned = run(&sounds);
        assert!(
            turned < 2.0 * steepest + 0.002,
            "{}: {turned} statt {steepest}",
            param.name
        );
    }
}
