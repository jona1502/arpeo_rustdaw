use super::*;
use crate::{ProjectDocument, Repair, Rgb, Track, TrackId, TrackKind};

fn track() -> Track {
    Track::new(TrackId(0), "Bass", Rgb(1, 2, 3), TrackKind::Midi)
}

#[test]
fn a_track_without_an_own_sound_does_not_write_the_field() {
    let text = serde_json::to_string(&track()).expect("schreiben");
    assert!(!text.contains("instrument"), "{text}");
    let old: Track = serde_json::from_str(&text).expect("lesen");
    assert_eq!(old.instrument, None);
}

#[test]
fn kind_and_values_survive_the_file() {
    let mut track = track();
    track.instrument = Some(Instrument {
        kind: InstrumentKind::Synth,
        values: vec![2.0, 0.1, -12.5],
        ..Instrument::default()
    });
    let text = serde_json::to_string(&track).expect("schreiben");
    assert!(
        text.contains(r#""instrument":{"kind":"synth","values":[2.0,0.1,-12.5]}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Track>(&text).expect("lesen"), track);
}

#[test]
fn an_instrument_from_a_newer_version_costs_only_itself() {
    for kind in [r#""Orgel""#, r#"{"Orgel":{"zug":3}}"#, "7"] {
        let mut track = serde_json::to_value(track()).expect("schreiben");
        track["instrument"] =
            serde_json::from_str(&format!(r#"{{"kind":{kind},"values":[1.0],"neu":[1,2]}}"#))
                .expect("JSON");
        let mut doc = ProjectDocument::default();
        doc.project
            .tracks
            .push(serde_json::from_value(track).expect("die Spur bleibt lesbar"));
        assert_eq!(doc.repair(), [Repair::Instrument(TrackId(0))], "{kind}");
        assert_eq!(doc.project.tracks[0].instrument, None);
        assert_eq!(doc.repair(), []);
    }
}

#[test]
fn values_that_are_no_numbers_are_treated_like_insert_values() {
    let mut doc = ProjectDocument::default();
    let mut track = track();
    track.instrument = Some(Instrument {
        values: vec![1.0, f32::NAN],
        ..Instrument::default()
    });
    doc.project.tracks.push(track);
    assert!(doc.check().is_err());
    doc.sanitize_numbers();
    assert_eq!(doc.check(), Ok(()));
    let instrument = doc.project.tracks[0].instrument.as_ref().expect("bleibt");
    assert_eq!(instrument.values, [1.0, 0.0]);
}

#[test]
fn a_sampler_names_its_file_and_the_file_counts_as_used() {
    let mut track = track();
    track.instrument = Some(Instrument {
        kind: InstrumentKind::Sampler,
        values: Vec::new(),
        sample: Some(AssetId(7)),
    });
    let text = serde_json::to_string(&track).expect("schreiben");
    assert!(
        text.contains(r#""kind":"sampler","values":[],"sample":7"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Track>(&text).expect("lesen"), track);
    assert_eq!(track.assets().collect::<Vec<_>>(), [AssetId(7)]);
    let mut doc = ProjectDocument::default();
    doc.project.tracks.push(track);
    assert_eq!(doc.next_asset_id(), AssetId(8));
    doc.project.tracks[0]
        .instrument
        .as_mut()
        .expect("Sampler")
        .sample = Some(AssetId(u32::MAX));
    assert!(doc.check().is_err(), "Kennung zu groß");
}
