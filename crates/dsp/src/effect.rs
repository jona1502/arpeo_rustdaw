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
