//! Transienten auf der Song Seite: die Erkennung läuft in einem Hintergrund Task je Datei und
//! Empfindlichkeitsstufe, das Ergebnis liegt im Cache, die Zeitleiste bekommt die Einsätze als
//! Karte auf der Zeitleiste (siehe [`crate::song::transient_feed`]).

use super::*;
use crate::song::transient_feed::{build_map, wanted_keys};
use crate::timeline::transients::TransientMap;
use crate::transients::{TransientDetector, TransientKey, TransientSet, sensitivity_of};

impl SongPage {
    /// Setzt die Erkennung der Einsätze (siehe [`TransientDetector`]). Ohne sie findet die
    /// Anzeige nichts.
    pub fn set_transient_detector(&mut self, detector: Arc<dyn TransientDetector>) {
        self.transient_detector = detector;
    }

    /// Ob die Transienten Anzeige an ist.
    pub fn transients_on(&self, cx: &App) -> bool {
        self.timeline.read(cx).transients_on()
    }

    /// Befehl "Transienten anzeigen": schaltet die Anzeige um.
    pub fn toggle_transients(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.toggle_transients(cx));
    }

    /// Befehl "An Transienten teilen": teilt die gewählten Audio Clips.
    pub fn split_at_transients(&mut self, cx: &mut Context<Self>) {
        self.timeline.update(cx, |timeline, cx| {
            timeline.split_selection_at_transients(cx)
        });
    }

    /// Befehl "Quantisieren an Raster": rückt die Teile auf das Raster.
    pub fn quantize_audio(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.quantize_selection(cx));
    }

    /// Die Anzeige oder Empfindlichkeit hat sich geändert: fehlende Erkennungen starten, die
    /// Karte der Zeitleiste neu bauen.
    pub(super) fn request_transients(
        &mut self,
        on: bool,
        sensitivity: f32,
        cx: &mut Context<Self>,
    ) {
        self.transient_on = on;
        self.transient_sensitivity = sensitivity;
        self.start_transient_jobs(cx);
        self.refresh_transient_map(cx);
    }

    /// Startet die Erkennung für jede Datei der Clips, die der Cache noch nicht kennt.
    pub(super) fn start_transient_jobs(&mut self, cx: &mut Context<Self>) {
        if !self.transient_on {
            return;
        }
        let keys = wanted_keys(
            &self.project,
            &self.assets.borrow(),
            self.transient_sensitivity,
        );
        for key in keys {
            if !self.transient_cache.borrow_mut().request(&key) {
                continue;
            }
            let detector = self.transient_detector.clone();
            let path = key.path.clone();
            let sensitivity = sensitivity_of(key.step);
            let work = cx.background_spawn(async move { detector.detect(&path, sensitivity) });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                // Schlägt das fehl, ist die Seite weg und das Ergebnis wird nicht mehr gebraucht.
                this.update(cx, |page, cx| page.finish_transients(key, result, cx))
                    .ok();
            })
            .detach();
        }
    }

    fn finish_transients(
        &mut self,
        key: TransientKey,
        result: Result<TransientSet, String>,
        cx: &mut Context<Self>,
    ) {
        self.transient_cache.borrow_mut().finish(&key, result);
        self.refresh_transient_map(cx);
    }

    /// Baut die Einsätze auf der Zeitleiste aus Projekt, Dateitabelle und Cache neu.
    pub(super) fn refresh_transient_map(&mut self, cx: &mut Context<Self>) {
        let map = if self.transient_on {
            build_map(
                &self.project,
                &self.assets.borrow(),
                &self.transient_cache.borrow(),
                self.transient_sensitivity,
            )
        } else {
            TransientMap::default()
        };
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_transient_map(Arc::new(map), cx)
        });
    }
}
