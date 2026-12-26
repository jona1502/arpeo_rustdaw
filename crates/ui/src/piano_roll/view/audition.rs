//! Noten anhören in der Ansicht: Klaviatur, gesetzte und gezogene Noten spielen kurz über das
//! Instrument der Spur. Die Logik steht in [`super::super::audition`].

use std::time::Instant;

use gpui::Context;
use rustdaw_model::Note;

use super::super::audition::Tone;
use super::super::notes::DEFAULT_VELOCITY;
use super::{PianoRollEvent, PianoRollView};

impl PianoRollView {
    /// Spielt die Taste `pitch` der Klaviatur, bis die Maus loslässt.
    pub(super) fn press_key(&mut self, pitch: u8, cx: &mut Context<Self>) {
        self.key_drag = true;
        self.audition_press(&[pitch], DEFAULT_VELOCITY, cx);
    }

    /// Spielt `pitches` an und hält sie bis [`PianoRollView::audition_release`].
    pub(super) fn audition_press(&mut self, pitches: &[u8], velocity: u8, cx: &mut Context<Self>) {
        if self.audition_on {
            let tones = self.audition.press(pitches, velocity, Instant::now());
            Self::emit_tones(tones, cx);
        }
    }

    /// Tippt die ersten der gewählten Noten kurz an (alle mit dem frühesten Anfang, also einen
    /// Akkord).
    pub(super) fn audition_tap(
        &mut self,
        notes: &[Note],
        selected: &[usize],
        cx: &mut Context<Self>,
    ) {
        let chosen = || selected.iter().filter_map(|i| notes.get(*i));
        let Some(first) = chosen().min_by_key(|n| n.start) else {
            return;
        };
        let pitches: Vec<u8> = chosen()
            .filter(|n| n.start == first.start)
            .map(|n| n.pitch)
            .collect();
        self.audition_press(&pitches, first.velocity, cx);
        self.audition_release(cx);
    }

    /// Beim Ziehen steht der Druck nun auf `pitches`.
    pub(super) fn audition_glide(&mut self, pitches: &[u8], velocity: u8, cx: &mut Context<Self>) {
        let tones = self.audition.glide(pitches, velocity, Instant::now());
        Self::emit_tones(tones, cx);
    }

    /// Die Maus hat losgelassen.
    pub(super) fn audition_release(&mut self, cx: &mut Context<Self>) {
        self.key_drag = false;
        let tones = self.audition.release(Instant::now());
        Self::emit_tones(tones, cx);
    }

    /// Beendet kurz angetippte Töne, der Besitzer ruft das über
    /// [`PianoRollView::set_transport`] in jedem Takt auf.
    pub(super) fn audition_tick(&mut self, cx: &mut Context<Self>) {
        let tones = self.audition.tick(Instant::now());
        Self::emit_tones(tones, cx);
    }

    /// Beendet das Anhören sofort: anderer Clip, Fokus weg, Ansicht verdeckt oder Schalter aus.
    pub fn stop_audition(&mut self, cx: &mut Context<Self>) {
        self.key_drag = false;
        let tones = self.audition.stop();
        Self::emit_tones(tones, cx);
    }

    /// Ob gerade eine Note zum Anhören klingt.
    pub fn is_auditioning(&self) -> bool {
        self.audition.is_sounding()
    }

    /// Stellt den Schalter "Noten anhören", meldet nichts.
    pub fn set_audition(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.audition_on != on {
            self.audition_on = on;
            self.stop_audition(cx);
            cx.notify();
        }
    }

    /// Knopf "Noten anhören", der Besitzer merkt sich den Stand.
    pub(super) fn toggle_audition(&mut self, cx: &mut Context<Self>) {
        self.set_audition(!self.audition_on, cx);
        cx.emit(PianoRollEvent::AuditionChanged(self.audition_on));
    }

    fn emit_tones(tones: Vec<Tone>, cx: &mut Context<Self>) {
        if !tones.is_empty() {
            cx.emit(PianoRollEvent::Audition(tones));
            cx.notify();
        }
    }
}
