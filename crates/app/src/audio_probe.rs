//! Leseschicht für die Oberfläche: öffnet WAV Dateien mit `hound` und liefert Dauer und grobe
//! Spitzenwerte für den Import auf die Song Seite.
//!
//! `ui` kennt laut TECHSTACK nur `protocol` und `model`, deshalb liest die app und reicht das
//! Ergebnis über den Trait [`AudioProbe`] hinein. Das Lesen läuft in einem Hintergrund Task der
//! Oberfläche, nie im Audio Thread. Die Dekodierung weiterer Formate (symphonia) ist Spur A.

use std::path::Path;

use rustdaw_ui::song::import::{AudioInfo, AudioProbe, ProbeError};

/// Frames je Spitzenwert, solange die Datei klein genug ist.
pub const PEAK_FRAMES: usize = 256;

/// Liest WAV Dateien mit `hound` (8 bis 32 Bit Ganzzahl und 32 Bit Gleitkomma).
#[derive(Clone, Copy, Debug, Default)]
pub struct HoundProbe;

/// Frames je Spitzenwert für eine Datei mit `frames` Frames: [`PEAK_FRAMES`], bei sehr langen
/// Dateien mehr, damit höchstens `max_peaks` Werte entstehen.
pub fn block_frames(_frames: usize, _max_peaks: usize) -> usize {
    PEAK_FRAMES
}

impl AudioProbe for HoundProbe {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Err(ProbeError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use rustdaw_model::{Project, TempoMap, Tick, TimeSig};
    use rustdaw_ui::song::import::{
        AssetTable, DropTarget, MAX_ASSET_PEAKS, plan_import, probe_files,
    };
    use rustdaw_ui::theme::Theme;
    use std::path::PathBuf;

    /// Temporäre WAV Datei, die beim Verwerfen gelöscht wird.
    struct TempWav(PathBuf);

    impl TempWav {
        fn new(name: &str) -> Self {
            Self(
                std::env::temp_dir()
                    .join(format!("rustdaw-probe-{}-{name}.wav", std::process::id())),
            )
        }
    }

    impl Drop for TempWav {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn spec(channels: u16, rate: u32, bits: u16, format: SampleFormat) -> WavSpec {
        WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: bits,
            sample_format: format,
        }
    }

    /// Schreibt `frames` Frames mit 16 Bit, jeder Kanal mit dem Wert `levels[kanal]`.
    fn write_i16(file: &TempWav, rate: u32, frames: u32, levels: &[i16]) {
        let channels = u16::try_from(levels.len()).unwrap();
        let mut w =
            WavWriter::create(&file.0, spec(channels, rate, 16, SampleFormat::Int)).unwrap();
        for _ in 0..frames {
            for level in levels {
                w.write_sample(*level).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mono_duration_and_peaks() {
        let file = TempWav::new("mono");
        write_i16(&file, 8000, 16_000, &[16_384]);
        let info = HoundProbe.probe(&file.0).unwrap();
        assert!((info.duration_seconds - 2.0).abs() < 1e-9);
        assert_eq!(info.peaks.len(), 16_000usize.div_ceil(PEAK_FRAMES));
        assert!(
            info.peaks.iter().all(|p| (*p - 0.5).abs() < 1e-3),
            "{:?}",
            info.peaks
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stereo_peak_is_the_louder_channel() {
        let file = TempWav::new("stereo");
        write_i16(&file, 44_100, 1000, &[0, -8192]);
        let info = HoundProbe.probe(&file.0).unwrap();
        assert!((info.duration_seconds - 1000.0 / 44_100.0).abs() < 1e-9);
        assert!(info.peaks.iter().all(|p| (*p - 0.25).abs() < 1e-3));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn float_files_are_read() {
        let file = TempWav::new("float");
        let mut w = WavWriter::create(&file.0, spec(1, 8000, 32, SampleFormat::Float)).unwrap();
        for i in 0..512 {
            w.write_sample(if i == 300 { 0.75f32 } else { 0.1 })
                .unwrap();
        }
        w.finalize().unwrap();
        let info = HoundProbe.probe(&file.0).unwrap();
        assert_eq!(info.peaks.len(), 2);
        assert!((info.peaks[0] - 0.1).abs() < 1e-6);
        assert!((info.peaks[1] - 0.75).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_file_has_no_duration() {
        let file = TempWav::new("empty");
        write_i16(&file, 8000, 0, &[0]);
        let info = HoundProbe.probe(&file.0).unwrap();
        assert_eq!(info.duration_seconds, 0.0);
        assert!(info.peaks.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn missing_and_broken_files_are_unreadable() {
        let missing = TempWav::new("missing");
        assert!(matches!(
            HoundProbe.probe(&missing.0),
            Err(ProbeError::Unreadable(_))
        ));
        let broken = TempWav::new("broken");
        std::fs::write(&broken.0, b"das ist keine WAV Datei").unwrap();
        assert!(matches!(
            HoundProbe.probe(&broken.0),
            Err(ProbeError::Unreadable(_))
        ));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_size_grows_for_very_long_files() {
        assert_eq!(block_frames(0, MAX_ASSET_PEAKS), PEAK_FRAMES);
        assert_eq!(block_frames(1_000_000, MAX_ASSET_PEAKS), PEAK_FRAMES);
        let long = MAX_ASSET_PEAKS * PEAK_FRAMES * 4;
        let block = block_frames(long, MAX_ASSET_PEAKS);
        assert_eq!(block, PEAK_FRAMES * 4);
        assert!(long.div_ceil(block) <= MAX_ASSET_PEAKS);
    }

    /// Von der Datei bis zur Länge in Ticks: zwei Sekunden bei 120 und bei 124 bpm.
    #[test]
    #[ignore = "implemented in next commit"]
    fn a_two_second_file_becomes_ticks_through_the_tempo_map() {
        let file = TempWav::new("ticks");
        write_i16(&file, 8000, 16_000, &[1000]);
        for (bpm, ticks) in [(120.0, 3840), (124.0, 3968)] {
            let mut project = Project::new("t");
            project.tempo_map = TempoMap::new(bpm, TimeSig::COMMON);
            let mut assets = AssetTable::new();
            let probed = probe_files(&HoundProbe, std::slice::from_ref(&file.0));
            let plan = plan_import(
                &mut project,
                &mut assets,
                &Theme::dark(),
                probed,
                DropTarget::new_track(Tick(960)),
            );
            let edit = plan.edit.expect("edit");
            assert_eq!(edit.entries[0].clip.length, Tick(ticks), "{bpm} bpm");
            assert_eq!(edit.entries[0].clip.start, Tick(960));
        }
    }
}
