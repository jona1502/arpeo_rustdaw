//! Gemeinsame Schnittstelle fuer Effekte im Audio Thread.

/// Ein Stereo Effekt, der Puffer an Ort und Stelle bearbeitet.
///
/// Implementierungen allozieren nach der Konstruktion nicht mehr, sperren
/// nicht und paniken nicht. Alle Ausgaenge sind endlich (kein NaN, kein inf).
pub trait Effect {
    /// Loescht den internen Zustand (Filterspeicher, Glaettung, Hallfahne).
    fn reset(&mut self);

    /// Stellt die Abtastrate ein. Ungueltige Werte werden ignoriert.
    fn set_sample_rate(&mut self, sr: f32);

    /// Bearbeitet beide Kanaele. Bei ungleicher Laenge zaehlt die kuerzere.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
}

/// Legt eine Verzoegerungsleitung aus `len` Nullen an und beschreibt jede Seite einmal.
///
/// `vec![0; n]` holt grosse Puffer als nur reservierte Seiten, die das System erst beim
/// ersten Zugriff einblendet. Ohne dieses Vorbeschreiben passierte das im Audio Thread.
/// `black_box` verbirgt die Herkunft des Speichers, damit der Compiler das Fuellen nicht
/// als ueberfluessig streicht.
pub(crate) fn prefaulted_line<T: Copy + Default>(len: usize) -> Vec<T> {
    let mut buf = vec![T::default(); len];
    std::hint::black_box(buf.as_mut_slice()).fill(T::default());
    buf
}
