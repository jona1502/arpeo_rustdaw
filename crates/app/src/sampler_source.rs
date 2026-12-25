//! Samples für den Sampler einer Spur (ADR 0077): aus der geladenen Datei wird einmal ein
//! [`Sample`], das alle Pläne und Spuren teilen.
//!
//! Die Vorbereitung rechnet je Sekunde Audio einige Millisekunden und läuft beim Bau des Plans,
//! also im Thread des Songs, des Exports oder des Einfrierens, nie im Audio Thread. Gemerkt wird
//! nur schwach: solange ein Plan oder die Engine das Sample hält, findet es der nächste Bau wieder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use rustdaw_dsp::sample_player::Sample;
use rustdaw_engine::ClipAudio;

use crate::clip_loader::Source;

/// So viel einer Datei hält der Sampler im Speicher. Von längeren spielt er nur den Anfang.
pub const MAX_SAMPLE_SECONDS: u32 = 60;

/// Woraus ein Sample entstand.
enum Origin {
    Memory(Weak<ClipAudio>),
    File { path: PathBuf, rate: u32 },
}

impl Origin {
    fn of(source: &Source) -> Self {
        match source {
            Source::Memory(audio) => Self::Memory(Arc::downgrade(audio)),
            Source::Stream(info) => Self::File {
                path: info.path.clone(),
                rate: info.rate,
            },
        }
    }

    fn is(&self, source: &Source) -> bool {
        match (self, source) {
            (Self::Memory(known), Source::Memory(audio)) => {
                std::ptr::eq(known.as_ptr(), Arc::as_ptr(audio))
            }
            (Self::File { path, rate }, Source::Stream(info)) => {
                *path == info.path && *rate == info.rate
            }
            _ => false,
        }
    }
}

static KNOWN: Mutex<Vec<(Origin, Weak<Sample>)>> = Mutex::new(Vec::new());

/// Das Sample zur Quelle in der Rate `rate` der Engine, `None`, wenn eine lange Datei sich nicht
/// lesen lässt.
pub fn sample_of(source: &Source, rate: u32) -> Option<Arc<Sample>> {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.retain(|(_, sample)| sample.strong_count() > 0);
    let found = known.iter().find(|(origin, _)| origin.is(source));
    if let Some(sample) = found.and_then(|(_, sample)| sample.upgrade()) {
        return Some(sample);
    }
    let limit = MAX_SAMPLE_SECONDS as usize * rate as usize;
    let total = usize::try_from(source.len()).unwrap_or(usize::MAX);
    let head = |x: &[f32]| x.get(..limit.min(x.len())).unwrap_or(x).to_vec();
    let (left, right) = match source {
        Source::Memory(audio) => (head(audio.left()), head(audio.right())),
        Source::Stream(info) => {
            let frames = limit.min(total);
            rustdaw_io::read_span_resampled(&info.path, info.rate, 0, frames).ok()?
        }
    };
    // Die Quelle hat schon die Rate der Engine.
    let sample = Arc::new(Sample::new(&left, &right, 1.0, total));
    known.push((Origin::of(source), Arc::downgrade(&sample)));
    Some(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(len: usize) -> Source {
        Source::Memory(Arc::new(ClipAudio::mono(vec![0.25; len])))
    }

    #[test]
    fn plans_share_a_sample_while_someone_holds_it() {
        let source = memory(4_800);
        let first = sample_of(&source, 48_000).unwrap();
        let again = sample_of(&source, 48_000).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(first.frames(), 4_800);
        let other = sample_of(&memory(4_800), 48_000).unwrap();
        assert!(!Arc::ptr_eq(&first, &other), "andere Datei");
        let weak = Arc::downgrade(&first);
        drop((first, again));
        assert_eq!(weak.strong_count(), 0, "die Merkliste hält nichts fest");
    }

    #[test]
    fn a_long_file_keeps_only_its_beginning() {
        let sample = sample_of(&memory(7_000), 100).unwrap();
        assert_eq!(sample.frames(), 6_000);
    }
}
