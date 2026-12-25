//! Filter, Huellkurven, Oszillatoren, Effekte und Instrumente.

/// Arpeggiator mit Tempo Sync, sieben Modi, Oktaven, Gate, Swing und Latch.
pub mod arp;
/// Biquad Filter nach dem RBJ Cookbook, mono und stereo.
pub mod biquad;
/// Bitcrusher mit Bittiefe, Abtastraten Reduktion und Mischung.
pub mod bitcrusher;
/// Stereo Chorus mit zwei oder drei modulierten Stimmen pro Seite.
pub mod chorus;
/// Stereo Kompressor mit weichem Knie, externem Sidechain und Parallelmix.
pub mod compressor;
/// De Esser mit Detektor Band, Wideband und Split Modus und Hoermodus.
pub mod deesser;
/// Stereo Delay mit Tempo Sync und Ping Pong.
pub mod delay;
/// Spektrale Rauschunterdrueckung mit einem Regler (STFT, Minimum Statistik).
pub mod denoise;
/// Denormale im Audio Thread abschalten (FTZ und DAZ).
pub mod denormal;
/// Gemeinsame Schnittstelle `Effect` fuer Stereo Effekte.
pub mod effect;
/// ADSR Huellkurve, auch fuer andere Instrumente wiederverwendbar.
pub mod envelope;
/// Parametrischer Equalizer aus fuenf Biquad Baendern.
pub mod eq;
/// Ereigniswarteschlange fester Groesse mit Sample Versatz.
pub mod events;
/// Flanger mit Rueckkopplung (auch negativ) und Tempo Sync der LFO Rate.
pub mod flanger;
/// Pegelregler in dB mit geglaettetem Uebergang.
pub mod gain;
/// Noise Gate und Expander mit Hold, Hysterese und externem Schluessel.
pub mod gate;
/// Niederfrequenz Oszillator fuer Modulation, mit Tempo Sync.
pub mod lfo;
/// Lookahead Peak Limiter.
pub mod limiter;
/// Bandbegrenzte Oszillatoren (PolyBLEP), Sinus, Saege, Rechteck, Dreieck.
pub mod osc;
/// Phaser aus 4 bis 12 Allpass Stufen mit Rueckkopplung und LFO.
pub mod phaser;
/// Reglertabelle des Samplers, so wie das Projekt seine Werte speichert.
pub mod player_table;
/// Studio Effekte mit gemeinsamer Reglertabelle.
pub mod rack;
/// Algorithmischer Stereo Hall.
pub mod reverb;
/// Sampler einer Spur: eine Datei folgt den Noten, bandbegrenzt in jeder Tonhoehe.
pub mod sample_player;
/// Sampler des Testmusters mit Tonhoehe, Huellkurve, One Shot, Gate und Loop.
pub mod sampler;
/// Vorgerechnete Klangquellen wie Drum Samples.
pub mod samples;
/// Absicherung gegen NaN, inf und Denormale.
pub mod sanitize;
/// Saettigung mit Soft, Hard, Tube und Foldback, Tone Filter und 2x Oversampling.
pub mod saturation;
/// Parameter Glaettung und Eingabepruefung fuer Modulationseffekte.
pub mod smooth;
/// Zustandsvariabler Filter (TPT) mit Tiefpass, Hochpass, Bandpass.
pub mod svf;
/// Subtraktiver Synth mit Stimmen, Filter, Huellkurven und LFO.
pub mod synth;
/// Reglertabelle des Synths, so wie das Projekt seine Werte speichert.
pub mod synth_table;
/// Zeit Dehnung (WSOLA), offline, ohne Tonhoehen Aenderung.
pub mod timestretch;
/// Zeit Dehnung Version 2, Phasen Vocoder mit Phase Locking und Einsatz Erhalt.
pub mod timestretch_pv;
/// Stimmen Verwaltung mit fester Groesse und Stimmen Klau.
pub mod voices;

#[cfg(test)]
mod testutil;
