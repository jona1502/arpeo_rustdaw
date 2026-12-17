#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_analysis::{Chord, ChordSegment, Key, Mode, Quality};

    fn segment(start: f64, end: f64, chord: Option<Chord>) -> ChordSegment {
        ChordSegment {
            start_sec: start,
            end_sec: end,
            chord,
            confidence: 0.7,
        }
    }

    #[test]
    fn names_follow_the_spelling_of_the_key() {
        let analysis = ChordAnalysis {
            segments: vec![
                segment(
                    0.0,
                    1.0,
                    Some(Chord {
                        root: 10,
                        quality: Quality::Major,
                    }),
                ),
                segment(1.0, 2.0, None),
            ],
            key: Some(Key {
                tonic: 5,
                mode: Mode::Major,
                correlation: 0.9,
            }),
        };
        let report = report_from(&analysis);
        assert_eq!(report.key.as_deref(), Some("F Dur"));
        assert_eq!(report.spans[0].label.as_deref(), Some("Bb"));
        assert_eq!(report.spans[1].label, None);
        assert_eq!((report.spans[1].start_sec, report.spans[1].end_sec), (1.0, 2.0));
        assert!((report.spans[0].confidence - 0.7).abs() < f32::EPSILON);
    }

    #[test]
    fn slicing_takes_the_requested_range() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32).collect();
        assert_eq!(slice_range(&samples, 10, 2.0, 3.0).first(), Some(&20.0));
        assert_eq!(slice_range(&samples, 10, 2.0, 3.0).len(), 30);
    }

    #[test]
    fn slicing_past_the_end_is_empty_or_short() {
        let samples = vec![0.0f32; 100];
        assert!(slice_range(&samples, 10, 20.0, 1.0).is_empty());
        assert_eq!(slice_range(&samples, 10, 9.0, 5.0).len(), 10);
    }
}
