//! Kanalwahl des Eingangs (ADR 0027, Nachtrag): welche Kanäle des Eingabegeräts aufgenommen und
//! mitgehört werden.
//!
//! Ein USB Interface hat oft ein Mikro nur auf Eingang 1. Ohne Wahl käme ein Stereo Clip mit
//! einer stummen Seite heraus. Die Wahl ist global, steht in `audio.conf` (`input_channels`)
//! und nicht im Modell. Die Auswahl der Kanäle ([`Extractor`]) läuft im Eingabe Callback in
//! einem vorab angelegten Puffer, ohne Allokation, Sperre oder Ausgabe.

/// Welche Kanäle des Geräts gelten. Die Zahl ist der erste Kanal, null basiert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputChannels {
    /// Ein Kanal, einkanalige Aufnahme (wird mittig gespielt).
    Mono(u16),
    /// Zwei benachbarte Kanäle, zweikanalige Aufnahme.
    Stereo(u16),
}

impl InputChannels {
    /// Voreinstellung: Mono 1 bei genau einem Kanal, sonst Stereo 1+2.
    pub fn default_for(device_channels: u16) -> Self {
        let _ = device_channels;
        todo!()
    }

    /// Alle Möglichkeiten eines Geräts: Mono je Kanal, dann Stereo Paare (1+2, 3+4, …).
    pub fn options(device_channels: u16) -> Vec<Self> {
        let _ = device_channels;
        todo!()
    }

    /// Schlüssel in `audio.conf`: `mono1`, `mono2`, `stereo1`, `stereo3` (eins basiert).
    pub fn key(&self) -> String {
        todo!()
    }

    /// Gegenstück zu [`Self::key`], `None` bei Unbrauchbarem.
    pub fn from_key(key: &str) -> Option<Self> {
        let _ = key;
        todo!()
    }

    /// Text für das Auswahlfeld, etwa "Mono Eingang 2" oder "Stereo 1+2".
    pub fn label(&self) -> String {
        todo!()
    }

    /// Kanäle der Aufnahme und des Monitorings (1 oder 2).
    pub fn out_channels(&self) -> u16 {
        todo!()
    }

    /// Wie viele Gerätekanäle mindestens nötig sind.
    pub fn needed(&self) -> u16 {
        todo!()
    }

    /// Die gewählte Möglichkeit, wenn das Gerät sie hat, sonst die Voreinstellung.
    pub fn resolve(wanted: Option<Self>, device_channels: u16) -> Self {
        let _ = (wanted, device_channels);
        todo!()
    }

    /// Schreibt die gewählten Kanäle von `data` (interleaved, `device_channels` Kanäle) in `out`
    /// und liefert die Zahl der Frames. Es werden höchstens so viele Frames geschrieben, wie in
    /// `out` passen.
    pub fn extract(&self, data: &[f32], device_channels: usize, out: &mut [f32]) -> usize {
        let _ = (data, device_channels, out);
        todo!()
    }
}

/// Wählt im Eingabe Callback die Kanäle. Der Puffer entsteht vorher.
pub struct Extractor {
    sel: InputChannels,
    device_channels: usize,
    scratch: Vec<f32>,
}

impl Extractor {
    /// Legt den Puffer für Blöcke bis `max_frames` Frames an (größere Blöcke gehen in Stücken).
    pub fn new(sel: InputChannels, device_channels: u16, max_frames: usize) -> Self {
        let _ = (sel, max_frames);
        Self {
            sel,
            device_channels: usize::from(device_channels),
            scratch: Vec::new(),
        }
    }

    /// Kanäle der Ausgabe.
    pub fn out_channels(&self) -> u16 {
        self.sel.out_channels()
    }

    /// Ruft `f` mit den gewählten Kanälen von `data`, interleaved. Audio Thread: keine
    /// Allokation.
    pub fn for_each_block(&mut self, data: &[f32], mut f: impl FnMut(&[f32])) {
        let _ = (data, &mut f, self.device_channels, &self.scratch);
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEREO_DATA: [f32; 8] = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];

    #[test]
    fn default_is_mono_1_for_one_channel_else_stereo_1_2() {
        assert_eq!(InputChannels::default_for(1), InputChannels::Mono(0));
        assert_eq!(InputChannels::default_for(2), InputChannels::Stereo(0));
        assert_eq!(InputChannels::default_for(8), InputChannels::Stereo(0));
    }

    #[test]
    fn options_list_every_mono_then_the_pairs() {
        assert_eq!(
            InputChannels::options(1),
            [InputChannels::Mono(0)],
            "ein Kanal: kein Paar"
        );
        let two: Vec<String> = InputChannels::options(2)
            .iter()
            .map(|o| o.label())
            .collect();
        assert_eq!(two, ["Mono Eingang 1", "Mono Eingang 2", "Stereo 1+2"]);
        let four: Vec<String> = InputChannels::options(4)
            .iter()
            .map(|o| o.label())
            .collect();
        assert_eq!(
            four,
            [
                "Mono Eingang 1",
                "Mono Eingang 2",
                "Mono Eingang 3",
                "Mono Eingang 4",
                "Stereo 1+2",
                "Stereo 3+4"
            ]
        );
        assert!(InputChannels::options(0).is_empty());
    }

    #[test]
    fn keys_round_trip_and_bad_keys_fail() {
        for sel in InputChannels::options(6) {
            assert_eq!(InputChannels::from_key(&sel.key()), Some(sel));
        }
        assert_eq!(InputChannels::Mono(1).key(), "mono2");
        assert_eq!(InputChannels::Stereo(2).key(), "stereo3");
        for bad in [
            "", "mono", "mono0", "stereo", "stereo0", "quad1", "mono-1", "mono1x",
        ] {
            assert_eq!(InputChannels::from_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn out_channels_and_needed() {
        assert_eq!(InputChannels::Mono(1).out_channels(), 1);
        assert_eq!(InputChannels::Stereo(0).out_channels(), 2);
        assert_eq!(InputChannels::Mono(1).needed(), 2);
        assert_eq!(InputChannels::Stereo(2).needed(), 4);
    }

    #[test]
    fn resolve_keeps_a_fitting_choice_and_falls_back_otherwise() {
        let m2 = InputChannels::Mono(1);
        assert_eq!(InputChannels::resolve(Some(m2), 2), m2);
        assert_eq!(
            InputChannels::resolve(Some(m2), 1),
            InputChannels::Mono(0),
            "Eingang 2 gibt es nicht"
        );
        assert_eq!(
            InputChannels::resolve(Some(InputChannels::Stereo(2)), 2),
            InputChannels::Stereo(0)
        );
        assert_eq!(InputChannels::resolve(None, 2), InputChannels::Stereo(0));
    }

    #[test]
    fn extracts_mono_from_channel_1() {
        let mut out = [0.0; 4];
        let n = InputChannels::Mono(0).extract(&STEREO_DATA, 2, &mut out);
        assert_eq!((n, &out[..n]), (4, &[0.1, 0.3, 0.5, 0.7][..]));
    }

    #[test]
    fn extracts_mono_from_channel_2() {
        let mut out = [0.0; 4];
        let n = InputChannels::Mono(1).extract(&STEREO_DATA, 2, &mut out);
        assert_eq!((n, &out[..n]), (4, &[0.2, 0.4, 0.6, 0.8][..]));
    }

    #[test]
    fn extracts_a_stereo_pair_from_a_wider_device() {
        // Vier Kanäle, zwei Frames.
        let data = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let mut out = [0.0; 4];
        let n = InputChannels::Stereo(2).extract(&data, 4, &mut out);
        assert_eq!((n, &out[..2 * n]), (2, &[3.0, 4.0, 7.0, 8.0][..]));
        let n = InputChannels::Stereo(0).extract(&data, 4, &mut out);
        assert_eq!((n, &out[..2 * n]), (2, &[1.0, 2.0, 5.0, 6.0][..]));
    }

    #[test]
    fn extract_never_writes_past_out_and_never_panics_on_odd_input() {
        let mut small = [0.0; 2];
        assert_eq!(
            InputChannels::Mono(0).extract(&STEREO_DATA, 2, &mut small),
            2
        );
        // Gerät hat weniger Kanäle als gewählt: nichts wird geschrieben.
        assert_eq!(
            InputChannels::Mono(3).extract(&STEREO_DATA, 2, &mut small),
            0
        );
        assert_eq!(
            InputChannels::Mono(0).extract(&STEREO_DATA, 0, &mut small),
            0
        );
        // Halber Frame am Ende wird übergangen.
        assert_eq!(
            InputChannels::Mono(0).extract(&[1.0, 2.0, 3.0], 2, &mut small),
            1
        );
    }

    #[test]
    fn the_extractor_chunks_large_blocks_and_keeps_every_frame() {
        let data: Vec<f32> = (0..2 * 100).map(|i| i as f32).collect();
        let mut ex = Extractor::new(InputChannels::Mono(1), 2, 16);
        let mut got = Vec::new();
        let mut calls = 0;
        ex.for_each_block(&data, |block| {
            calls += 1;
            assert!(block.len() <= 16);
            got.extend_from_slice(block);
        });
        let want: Vec<f32> = (0..100).map(|f| (2 * f + 1) as f32).collect();
        assert_eq!(got, want);
        assert_eq!(calls, 7, "100 Frames in Stücken zu 16");
        assert_eq!(ex.out_channels(), 1);
    }

    #[test]
    fn the_extractor_passes_a_matching_block_through() {
        let mut ex = Extractor::new(InputChannels::Stereo(0), 2, 4);
        let mut got = Vec::new();
        ex.for_each_block(&STEREO_DATA, |b| got.extend_from_slice(b));
        assert_eq!(got, STEREO_DATA);
        assert_eq!(ex.out_channels(), 2);
    }
}
