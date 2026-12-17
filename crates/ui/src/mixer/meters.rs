//! Pegelanzeige des Mixers ohne gpui: Peak Hold, Zahlenanzeige, Clip Anzeige und dB Skala.
//!
//! Alle Zeiten kommen von außen als `dt` in Sekunden, nichts liest eine Uhr. Pegel sind
//! intern in dB, stumm ist minus unendlich. Die Balkenhöhe nutzt die Kennlinie des Faders
//! ([`crate::mixer::db_to_position`]), damit Meter, Skala und Fader zusammenpassen.

use std::collections::HashMap;

use rustdaw_model::TrackId;
use rustdaw_protocol::{Event, Level, MeterTarget};

use crate::mixer::db_to_position;

/// So lange bleibt die Peak Linie auf dem Maximum, bevor sie fällt, in Sekunden.
pub const HOLD_S: f32 = 1.5;
/// So schnell fällt die Peak Linie nach der Haltezeit, in dB pro Sekunde.
pub const HOLD_FALL_DB_PER_S: f32 = 20.0;
/// So schnell fallen Spitzen und RMS Balken, in dB pro Sekunde.
pub const BAR_FALL_DB_PER_S: f32 = 36.0;
/// Ab diesem Spitzenpegel in dBFS gilt ein Kanal als übersteuert.
pub const CLIP_DB: f32 = -0.1;
/// Alles darunter gilt als Stille (minus unendlich).
pub const SILENCE_DB: f32 = -90.0;
/// Die Marken der dB Skala, von oben nach unten.
pub const SCALE_TICKS_DB: [f32; 6] = [0.0, -3.0, -6.0, -12.0, -24.0, -48.0];

/// Rechnet eine lineare Amplitude in dBFS um. Null, negative und nicht endliche Werte ergeben
/// minus unendlich, ebenso alles unter [`SILENCE_DB`].
pub fn linear_to_db(linear: f32) -> f32 {
    if !(linear.is_finite() && linear > 0.0) {
        return f32::NEG_INFINITY;
    }
    let db = 20.0 * linear.log10();
    if db < SILENCE_DB {
        f32::NEG_INFINITY
    } else {
        db
    }
}

/// Lässt einen Pegel `dt` Sekunden mit `rate` dB pro Sekunde fallen. Unter [`SILENCE_DB`]
/// wird er minus unendlich, minus unendlich bleibt es.
fn fall(db: f32, dt: f32, rate: f32) -> f32 {
    if !db.is_finite() {
        return db;
    }
    let lowered = db - rate * dt;
    if lowered < SILENCE_DB {
        f32::NEG_INFINITY
    } else {
        lowered
    }
}

/// Ob `dt` ein brauchbarer Zeitschritt ist: endlich und größer als null.
fn valid_dt(dt: f32) -> bool {
    dt.is_finite() && dt > 0.0
}

/// Pegel als Text für die Zahlenanzeige mit einer Nachkommastelle und deutschem Komma:
/// "-3,2", "0,0", "+1,5". Minus unendlich und NaN ergeben "-∞".
pub fn format_peak_db(db: f32) -> String {
    if !db.is_finite() {
        return "-∞".to_string();
    }
    // `+ 0.0` macht aus -0,0 eine 0, damit nie "-0,0" erscheint.
    let rounded = (db * 10.0).round() / 10.0 + 0.0;
    let text = format!("{rounded:.1}").replace('.', ",");
    if rounded > 0.0 {
        format!("+{text}")
    } else {
        text
    }
}

/// Beschriftung einer Skalenmarke: ganze dB, etwa "0" oder "-12".
pub fn format_tick_label(db: f32) -> String {
    format!("{}", db.round() as i32)
}

/// Abstand von der Oberkante eines Meters der Höhe `height` bis zur Marke `db`.
pub fn tick_y(db: f32, height: f32) -> f32 {
    (1.0 - db_to_position(db)) * height
}

/// Alle Marken der Skala als (dB, Abstand von oben) für einen Meter der Höhe `height`.
pub fn scale_ticks(height: f32) -> Vec<(f32, f32)> {
    SCALE_TICKS_DB
        .iter()
        .map(|&db| (db, tick_y(db, height)))
        .collect()
}

/// Ein Kanal: Spitzen und RMS Balken mit Abfall und die Peak Linie mit Haltezeit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelMeter {
    peak_db: f32,
    rms_db: f32,
    hold_db: f32,
    hold_left: f32,
}

impl Default for ChannelMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl ChannelMeter {
    /// Kanal in Stille.
    pub fn new() -> Self {
        Self {
            peak_db: f32::NEG_INFINITY,
            rms_db: f32::NEG_INFINITY,
            hold_db: f32::NEG_INFINITY,
            hold_left: 0.0,
        }
    }

    /// Übernimmt lineare Messwerte. Höhere Werte wirken sofort, tiefere erst durch den Abfall.
    pub fn push(&mut self, peak: f32, rms: f32) {
        let peak = linear_to_db(peak);
        self.peak_db = self.peak_db.max(peak);
        self.rms_db = self.rms_db.max(linear_to_db(rms));
        if peak.is_finite() && peak >= self.hold_db {
            self.hold_db = peak;
            self.hold_left = HOLD_S;
        }
    }

    /// Lässt alles um `dt` Sekunden altern. Ungültige Zeiten ändern nichts.
    pub fn tick(&mut self, dt: f32) {
        if !valid_dt(dt) {
            return;
        }
        self.peak_db = fall(self.peak_db, dt, BAR_FALL_DB_PER_S);
        self.rms_db = fall(self.rms_db, dt, BAR_FALL_DB_PER_S);
        // Erst läuft die Haltezeit ab, was von `dt` übrig bleibt, lässt die Linie fallen.
        let held = dt.min(self.hold_left);
        self.hold_left -= held;
        self.hold_db = fall(self.hold_db, dt - held, HOLD_FALL_DB_PER_S);
    }

    /// Setzt die Peak Linie zurück.
    pub fn reset_hold(&mut self) {
        self.hold_db = f32::NEG_INFINITY;
        self.hold_left = 0.0;
    }

    /// Spitzenpegel des Balkens in dB.
    pub fn peak_db(&self) -> f32 {
        self.peak_db
    }

    /// RMS Pegel des Balkens in dB.
    pub fn rms_db(&self) -> f32 {
        self.rms_db
    }

    /// Gehaltener Pegel der Peak Linie in dB, minus unendlich ohne Wert.
    pub fn hold_db(&self) -> f32 {
        self.hold_db
    }

    /// Höhe des Spitzenbalkens, 0 bis 1.
    pub fn peak_frac(&self) -> f32 {
        db_to_position(self.peak_db)
    }

    /// Höhe des RMS Balkens, 0 bis 1.
    pub fn rms_frac(&self) -> f32 {
        db_to_position(self.rms_db)
    }

    /// Höhe der Peak Linie, 0 bis 1, `None` ohne gehaltenen Wert.
    pub fn hold_frac(&self) -> Option<f32> {
        self.hold_db
            .is_finite()
            .then(|| db_to_position(self.hold_db))
    }
}

/// Ein Kanalzug: zwei Kanäle, Zahlenanzeige des Maximums und die Clip Anzeige.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripMeter {
    /// Linker Kanal.
    pub left: ChannelMeter,
    /// Rechter Kanal.
    pub right: ChannelMeter,
    max_db: f32,
    clipped: bool,
}

impl Default for StripMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl StripMeter {
    /// Kanalzug in Stille, ohne Clip.
    pub fn new() -> Self {
        Self {
            left: ChannelMeter::new(),
            right: ChannelMeter::new(),
            max_db: f32::NEG_INFINITY,
            clipped: false,
        }
    }

    /// Übernimmt die Messwerte eines [`Event::Level`].
    pub fn push(&mut self, level: Level) {
        self.left.push(level.peak_l, level.rms_l);
        self.right.push(level.peak_r, level.rms_r);
        let top = linear_to_db(level.peak_l).max(linear_to_db(level.peak_r));
        self.max_db = self.max_db.max(top);
        if top >= CLIP_DB {
            self.clipped = true;
        }
    }

    /// Lässt die Anzeige um `dt` Sekunden altern. Gibt `true` zurück, wenn sich etwas
    /// Sichtbares geändert hat.
    pub fn tick(&mut self, dt: f32) -> bool {
        let before = *self;
        self.left.tick(dt);
        self.right.tick(dt);
        *self != before
    }

    /// Setzt Zahlenanzeige und Peak Linien zurück. Die Clip Anzeige bleibt.
    pub fn reset_peak(&mut self) {
        self.max_db = f32::NEG_INFINITY;
        self.left.reset_hold();
        self.right.reset_hold();
    }

    /// Löscht die Clip Anzeige.
    pub fn reset_clip(&mut self) {
        self.clipped = false;
    }

    /// Ob seit dem letzten Löschen übersteuert wurde.
    pub fn clipped(&self) -> bool {
        self.clipped
    }

    /// Größter Spitzenpegel seit dem letzten Zurücksetzen in dB.
    pub fn max_db(&self) -> f32 {
        self.max_db
    }

    /// Text der Zahlenanzeige, siehe [`format_peak_db`].
    pub fn readout(&self) -> String {
        format_peak_db(self.max_db)
    }
}

/// Die Meter aller Kanalzüge und des Masters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerMeters {
    tracks: HashMap<TrackId, StripMeter>,
    master: StripMeter,
}

impl MixerMeters {
    /// Alles in Stille.
    pub fn new() -> Self {
        Self::default()
    }

    /// Übernimmt [`Event::Level`], andere Ereignisse ändern nichts.
    pub fn apply(&mut self, event: &Event) {
        let Event::Level { target, level } = *event else {
            return;
        };
        match target {
            MeterTarget::Master => self.master.push(level),
            MeterTarget::Track(id) => self.tracks.entry(id).or_default().push(level),
        }
    }

    /// Lässt alles um `dt` Sekunden altern. `true`, wenn sich etwas Sichtbares geändert hat.
    pub fn tick(&mut self, dt: f32) -> bool {
        let mut changed = self.master.tick(dt);
        for strip in self.tracks.values_mut() {
            changed |= strip.tick(dt);
        }
        changed
    }

    /// Zustand der Zahlenanzeigen und Clip Lampen, `None` ist der Master. Gleicher Wert vor und
    /// nach einem Takt heißt: außer den Balken muss nichts neu gezeichnet werden.
    pub fn readout_state(&self) -> HashMap<Option<TrackId>, (bool, String)> {
        let mut state: HashMap<_, _> = self
            .tracks
            .iter()
            .map(|(id, s)| (Some(*id), (s.clipped(), s.readout())))
            .collect();
        state.insert(None, (self.master.clipped(), self.master.readout()));
        state
    }

    /// Der Meter einer Spur, `None` solange noch kein Pegel kam.
    pub fn track(&self, id: TrackId) -> Option<&StripMeter> {
        self.tracks.get(&id)
    }

    /// Der Meter des Masters.
    pub fn master(&self) -> &StripMeter {
        &self.master
    }

    /// Setzt die Zahlenanzeige und Peak Linien eines Ziels zurück.
    pub fn reset_peak(&mut self, target: MeterTarget) {
        if let Some(strip) = self.strip_mut(target) {
            strip.reset_peak();
        }
    }

    /// Löscht die Clip Anzeige eines Ziels.
    pub fn reset_clip(&mut self, target: MeterTarget) {
        if let Some(strip) = self.strip_mut(target) {
            strip.reset_clip();
        }
    }

    /// Löscht alle Clip Anzeigen, auch die des Masters.
    pub fn reset_all_clips(&mut self) {
        self.master.reset_clip();
        for strip in self.tracks.values_mut() {
            strip.reset_clip();
        }
    }

    fn strip_mut(&mut self, target: MeterTarget) -> Option<&mut StripMeter> {
        match target {
            MeterTarget::Master => Some(&mut self.master),
            MeterTarget::Track(id) => self.tracks.get_mut(&id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn level(peak_l: f32, peak_r: f32, rms_l: f32, rms_r: f32) -> Level {
        Level {
            peak_l,
            peak_r,
            rms_l,
            rms_r,
        }
    }

    fn lvl(peak: f32) -> Level {
        level(peak, peak, 0.0, 0.0)
    }

    fn event(target: MeterTarget, level: Level) -> Event {
        Event::Level { target, level }
    }

    // --- Umrechnung und Formate ---

    #[test]
    fn linear_to_db_handles_unity_half_and_silence() {
        assert!(close(linear_to_db(1.0), 0.0));
        assert!(close(linear_to_db(0.5), -6.0206));
        assert_eq!(linear_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(linear_to_db(1e-9), f32::NEG_INFINITY);
        for x in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(linear_to_db(x), f32::NEG_INFINITY, "{x}");
        }
    }

    #[test]
    fn readout_uses_german_comma_and_infinity() {
        assert_eq!(format_peak_db(-3.2), "-3,2");
        assert_eq!(format_peak_db(-12.0), "-12,0");
        assert_eq!(format_peak_db(0.0), "0,0");
        assert_eq!(format_peak_db(1.54), "+1,5");
        assert_eq!(format_peak_db(f32::NEG_INFINITY), "-∞");
        assert_eq!(format_peak_db(f32::NAN), "-∞");
    }

    #[test]
    fn readout_never_shows_minus_zero() {
        assert_eq!(format_peak_db(-0.04), "0,0");
        assert_eq!(format_peak_db(-0.0), "0,0");
    }

    #[test]
    fn tick_labels_are_whole_numbers() {
        assert_eq!(format_tick_label(0.0), "0");
        assert_eq!(format_tick_label(-3.0), "-3");
        assert_eq!(format_tick_label(-48.0), "-48");
    }

    // --- Skala ---

    #[test]
    fn ticks_follow_the_fader_curve() {
        // 0 dB liegt bei drei Vierteln der Bahn, also ein Viertel von oben.
        assert!(close(tick_y(0.0, 200.0), 50.0));
        // -12 dB liegt auf halber Höhe.
        assert!(close(tick_y(-12.0, 200.0), 100.0));
        assert!(close(tick_y(f32::NEG_INFINITY, 200.0), 200.0));
    }

    #[test]
    fn scale_has_all_ticks_top_to_bottom() {
        let ticks = scale_ticks(180.0);
        let dbs: Vec<f32> = ticks.iter().map(|t| t.0).collect();
        assert_eq!(dbs, SCALE_TICKS_DB);
        for pair in ticks.windows(2) {
            assert!(pair[0].1 < pair[1].1, "{pair:?}");
        }
        assert!(ticks.iter().all(|t| (0.0..=180.0).contains(&t.1)));
    }

    #[test]
    fn readout_state_ignores_bar_only_changes() {
        let mut m = MixerMeters::new();
        m.apply(&Event::Level {
            target: MeterTarget::Master,
            level: lvl(0.5),
        });
        let before = m.readout_state();
        assert_eq!(before.len(), 1);
        m.tick(0.01);
        assert_eq!(m.readout_state(), before);
        m.apply(&Event::Level {
            target: MeterTarget::Master,
            level: lvl(1.5),
        });
        assert_ne!(m.readout_state(), before);
    }

    // --- Peak Hold ---

    #[test]
    fn hold_line_rises_at_once_and_stays_for_the_hold_time() {
        let mut c = ChannelMeter::new();
        c.push(0.5, 0.0);
        let at = c.hold_frac();
        assert!(at.is_some());
        c.tick(HOLD_S - 0.01);
        assert_eq!(c.hold_frac(), at);
    }

    #[test]
    fn hold_line_falls_after_the_hold_time() {
        let mut c = ChannelMeter::new();
        c.push(1.0, 0.0);
        c.tick(HOLD_S);
        let top = c.hold_frac().expect("gehalten");
        c.tick(1.0);
        let lower = c.hold_frac().expect("gehalten");
        assert!(lower < top);
    }

    #[test]
    fn hold_fall_uses_the_constant_rate_and_ends_in_silence() {
        let mut c = ChannelMeter::new();
        c.push(1.0, 0.0); // 0 dB
        c.tick(HOLD_S + 1.0);
        // Nach einer Sekunde Abfall liegt die Linie HOLD_FALL_DB_PER_S unter 0 dB.
        let expected = crate::mixer::db_to_position(-HOLD_FALL_DB_PER_S);
        assert!(close(c.hold_frac().unwrap_or(-1.0), expected));
        c.tick(1000.0);
        assert_eq!(c.hold_frac(), None);
    }

    #[test]
    fn hold_time_can_end_inside_one_tick() {
        let mut a = ChannelMeter::new();
        a.push(1.0, 0.0);
        a.tick(HOLD_S + 0.5);
        let mut b = ChannelMeter::new();
        b.push(1.0, 0.0);
        b.tick(HOLD_S);
        b.tick(0.5);
        assert_eq!(a, b);
    }

    #[test]
    fn new_peak_restarts_the_hold_and_lower_ones_do_not() {
        let mut c = ChannelMeter::new();
        c.push(0.5, 0.0);
        c.tick(1.0);
        c.push(0.1, 0.0); // tiefer: ändert die Haltezeit nicht
        c.tick(0.6);
        let falling = c.hold_frac().expect("gehalten");
        assert!(falling < crate::mixer::db_to_position(linear_to_db(0.5)));
        c.push(0.8, 0.0);
        assert!(close(
            c.hold_frac().unwrap_or(-1.0),
            crate::mixer::db_to_position(linear_to_db(0.8))
        ));
        c.tick(HOLD_S - 0.1);
        assert!(close(
            c.hold_frac().unwrap_or(-1.0),
            crate::mixer::db_to_position(linear_to_db(0.8))
        ));
    }

    #[test]
    fn bars_fall_faster_than_they_rise() {
        let mut c = ChannelMeter::new();
        c.push(1.0, 0.5);
        assert!(close(c.peak_frac(), crate::mixer::db_to_position(0.0)));
        assert!(close(c.rms_frac(), crate::mixer::db_to_position(-6.0206)));
        c.tick(0.5);
        assert!(close(c.peak_db(), -BAR_FALL_DB_PER_S * 0.5));
        c.tick(1000.0);
        assert_eq!(c.peak_frac(), 0.0);
        assert_eq!(c.rms_frac(), 0.0);
    }

    #[test]
    fn bad_time_steps_and_bad_levels_change_nothing() {
        let mut c = ChannelMeter::new();
        c.push(0.5, 0.2);
        let before = c;
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            c.tick(dt);
            assert_eq!(c, before, "{dt}");
        }
        c.push(f32::NAN, -1.0);
        assert_eq!(c, before);
    }

    #[test]
    fn reset_hold_clears_only_the_line() {
        let mut c = ChannelMeter::new();
        c.push(0.5, 0.0);
        c.reset_hold();
        assert_eq!(c.hold_frac(), None);
        assert!(c.peak_frac() > 0.0);
    }

    // --- Zahlenanzeige und Clip ---

    #[test]
    fn readout_shows_the_maximum_of_both_channels_until_reset() {
        let mut s = StripMeter::new();
        assert_eq!(s.readout(), "-∞");
        s.push(level(0.5, 0.7, 0.0, 0.0));
        assert_eq!(s.readout(), "-3,1");
        s.tick(100.0);
        assert_eq!(s.readout(), "-3,1", "bleibt stehen");
        s.push(lvl(0.25));
        assert_eq!(s.readout(), "-3,1", "tieferer Wert ändert nichts");
        s.reset_peak();
        assert_eq!(s.readout(), "-∞");
        assert_eq!(s.left.hold_frac(), None);
        assert_eq!(s.right.hold_frac(), None);
    }

    #[test]
    fn clip_latches_at_minus_point_one_db_and_survives_quiet_signal() {
        let mut s = StripMeter::new();
        s.push(lvl(0.98));
        assert!(!s.clipped(), "-0,18 dB liegt unter -0,1 dB");
        s.push(lvl(0.9886)); // knapp über -0,1 dB
        assert!(s.clipped());
        s.push(lvl(0.0));
        s.tick(100.0);
        assert!(s.clipped(), "bleibt bis zum Klick");
    }

    #[test]
    fn clip_on_one_channel_is_enough_and_values_above_zero_count() {
        let mut s = StripMeter::new();
        s.push(level(0.1, 1.0, 0.0, 0.0));
        assert!(s.clipped());
        let mut s = StripMeter::new();
        s.push(lvl(2.0));
        assert!(s.clipped());
        assert_eq!(s.readout(), "+6,0");
    }

    #[test]
    fn reset_clip_clears_only_the_clip_flag() {
        let mut s = StripMeter::new();
        s.push(lvl(1.0));
        s.reset_clip();
        assert!(!s.clipped());
        assert_eq!(s.readout(), "0,0");
        s.push(lvl(1.0));
        assert!(s.clipped(), "ein neuer Clip lässt es wieder aufleuchten");
    }

    #[test]
    fn tick_reports_visible_changes_only() {
        let mut s = StripMeter::new();
        assert!(!s.tick(0.1), "Stille bleibt Stille");
        s.push(lvl(1.0));
        assert!(s.tick(0.1));
        assert!(s.tick(100.0));
        assert!(!s.tick(0.1), "alles abgefallen");
    }

    // --- Alle Meter ---

    #[test]
    fn level_events_go_to_their_target() {
        let mut m = MixerMeters::new();
        assert!(m.track(TrackId(1)).is_none());
        m.apply(&event(MeterTarget::Track(TrackId(1)), lvl(0.5)));
        m.apply(&event(MeterTarget::Master, lvl(1.0)));
        assert_eq!(
            m.track(TrackId(1)).map(StripMeter::readout).as_deref(),
            Some("-6,0")
        );
        assert_eq!(m.master().readout(), "0,0");
        assert!(m.track(TrackId(2)).is_none());
    }

    #[test]
    fn other_events_change_nothing() {
        let mut m = MixerMeters::new();
        m.apply(&Event::Playhead { step: 3 });
        assert_eq!(m, MixerMeters::new());
    }

    #[test]
    fn reset_all_clips_clears_tracks_and_master_but_keeps_readouts() {
        let mut m = MixerMeters::new();
        m.apply(&event(MeterTarget::Track(TrackId(0)), lvl(1.0)));
        m.apply(&event(MeterTarget::Master, lvl(1.0)));
        m.reset_all_clips();
        assert!(!m.master().clipped());
        assert!(m.track(TrackId(0)).is_some_and(|s| !s.clipped()));
        assert_eq!(m.master().readout(), "0,0");
    }

    #[test]
    fn single_target_resets_leave_the_others_alone() {
        let mut m = MixerMeters::new();
        m.apply(&event(MeterTarget::Track(TrackId(0)), lvl(1.0)));
        m.apply(&event(MeterTarget::Master, lvl(1.0)));
        m.reset_clip(MeterTarget::Master);
        assert!(!m.master().clipped());
        assert!(m.track(TrackId(0)).is_some_and(StripMeter::clipped));
        m.reset_peak(MeterTarget::Track(TrackId(0)));
        assert_eq!(
            m.track(TrackId(0)).map(StripMeter::readout).as_deref(),
            Some("-∞")
        );
        assert_eq!(m.master().readout(), "0,0");
        // Unbekannte Spur: kein Fehler, kein neuer Eintrag.
        m.reset_clip(MeterTarget::Track(TrackId(9)));
        m.reset_peak(MeterTarget::Track(TrackId(9)));
        assert!(m.track(TrackId(9)).is_none());
    }

    #[test]
    fn mixer_tick_ages_every_strip() {
        let mut m = MixerMeters::new();
        assert!(!m.tick(0.1));
        m.apply(&event(MeterTarget::Track(TrackId(0)), lvl(1.0)));
        assert!(m.tick(0.1));
        m.tick(1000.0);
        assert!(!m.tick(0.1));
    }
}
