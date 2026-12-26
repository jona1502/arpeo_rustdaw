//! Noten anhören, ohne gpui: welche Tonhöhen gerade zum Probehören klingen und wann sie enden.
//!
//! Ein Druck (Taste der Klaviatur, Note) spielt seine Tonhöhen, bis die Maus loslässt, mindestens
//! aber [`MIN_SOUND`], sonst wäre ein schneller Klick kaum zu hören. Beim Ziehen klingt jede neue
//! Tonhöhe einmal an, die vorige endet. Jede Änderung liefert die Töne für das Instrument, das Aus
//! steht dabei immer vor dem nächsten Ein, so bleibt keine Stimme hängen.

use std::time::{Duration, Instant};

/// So lange klingt eine angetippte Note mindestens.
pub const MIN_SOUND: Duration = Duration::from_millis(250);

/// Ein Ton für das Instrument, `velocity` 0 beendet ihn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    /// MIDI Tonhöhe.
    pub pitch: u8,
    /// Anschlagstärke, 0 beim Loslassen.
    pub velocity: u8,
}

/// Die Tonhöhen, die gerade zum Probehören klingen.
#[derive(Clone, Debug, Default)]
pub struct Audition {
    sounding: Vec<u8>,
    held: bool,
    since: Option<Instant>,
}

impl Audition {
    /// Spielt `pitches` an und hält sie bis [`Audition::release`]. Was noch klingt, endet.
    pub fn press(&mut self, pitches: &[u8], velocity: u8, now: Instant) -> Vec<Tone> {
        let mut out = self.stop();
        for pitch in pitches {
            if !self.sounding.contains(pitch) {
                self.sounding.push(*pitch);
                out.push(Tone {
                    pitch: *pitch,
                    velocity: velocity.max(1),
                });
            }
        }
        self.held = true;
        self.since = Some(now);
        out
    }

    /// Der gehaltene Druck steht nun auf `pitches`. Dieselben Tonhöhen klingen nicht neu an.
    pub fn glide(&mut self, pitches: &[u8], velocity: u8, now: Instant) -> Vec<Tone> {
        if !self.held || self.sounding == pitches {
            return Vec::new();
        }
        self.press(pitches, velocity, now)
    }

    /// Losgelassen: endet sofort oder, wenn es zu kurz klang, mit [`Audition::tick`].
    pub fn release(&mut self, now: Instant) -> Vec<Tone> {
        self.held = false;
        self.tick(now)
    }

    /// Beendet losgelassene Töne, deren Zeit um ist.
    pub fn tick(&mut self, now: Instant) -> Vec<Tone> {
        let over = self
            .since
            .is_none_or(|since| now.saturating_duration_since(since) >= MIN_SOUND);
        if self.held || !over {
            return Vec::new();
        }
        self.stop()
    }

    /// Beendet alles sofort.
    pub fn stop(&mut self) -> Vec<Tone> {
        self.held = false;
        self.since = None;
        self.sounding
            .drain(..)
            .map(|pitch| Tone { pitch, velocity: 0 })
            .collect()
    }

    /// Die klingenden Tonhöhen.
    pub fn pitches(&self) -> &[u8] {
        &self.sounding
    }

    /// Ob etwas klingt.
    pub fn is_sounding(&self) -> bool {
        !self.sounding.is_empty()
    }
}

#[cfg(test)]
#[path = "audition_tests.rs"]
mod tests;
