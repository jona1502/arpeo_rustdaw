//! Zeit und Tempo für die Transportleiste, reine Funktionen ohne gpui.

use rustdaw_model::{PPQ, TempoMap, Tick, TimeSig};

/// Ticks eines Sechzehntels, auf das der Step Raster des Sequencers zählt.
pub const TICKS_PER_STEP: u64 = PPQ / 4;

/// Tick zu einem Step des Sequencers (Index ab 0, ein Step ist ein Sechzehntel).
pub fn step_to_tick(step: u16) -> Tick {
    Tick(u64::from(step) * TICKS_PER_STEP)
}

/// Position als "003.2.01": Takt, Zählzeit und Sechzehntel in der Zählzeit, alles ab 1, der
/// Takt dreistellig, das Sechzehntel zweistellig. Die Taktart kommt aus der Tempo Karte.
pub fn format_position(tick: Tick, map: &TempoMap) -> String {
    let pos = map.tick_to_barbeat(tick);
    // TICKS_PER_STEP ist eine Konstante größer 0, `unwrap_or` greift nie.
    let sixteenth = u64::from(pos.tick).checked_div(TICKS_PER_STEP).unwrap_or(0) + 1;
    format!("{:03}.{}.{:02}", pos.bar, pos.beat, sixteenth)
}

/// Wie die Transportleiste die Position zeigt. Ein Klick auf die Zeitanzeige schaltet weiter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeFormat {
    /// Takt, Zählzeit und Sechzehntel, etwa "003.2.01".
    #[default]
    BarBeat,
    /// Minuten, Sekunden und Millisekunden, etwa "01:05.250".
    Clock,
}

impl TimeFormat {
    /// Das nächste Format beim Klick.
    pub fn next(self) -> Self {
        match self {
            TimeFormat::BarBeat => TimeFormat::Clock,
            TimeFormat::Clock => TimeFormat::BarBeat,
        }
    }
}

/// Position als "01:05.250": Minuten (mindestens zweistellig), Sekunden und Millisekunden.
/// Die Zeit kommt aus der Tempo Karte, Tempowechsel zählen also mit.
pub fn format_clock(tick: Tick, map: &TempoMap) -> String {
    let seconds = map.tick_to_seconds(tick);
    // Nicht endliche oder negative Zeiten gibt die Tempo Karte nicht her, sicher ist sicher.
    let ms = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0).round() as u64
    } else {
        0
    };
    format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Position im gewählten Format.
pub fn format_time(tick: Tick, map: &TempoMap, format: TimeFormat) -> String {
    match format {
        TimeFormat::BarBeat => format_position(tick, map),
        TimeFormat::Clock => format_clock(tick, map),
    }
}

/// Tempo als "124.00", immer mit zwei Nachkommastellen. Nicht endliche Werte zeigen "–".
pub fn bpm_text(bpm: f32) -> String {
    if bpm.is_finite() {
        format!("{bpm:.2}")
    } else {
        "–".to_owned()
    }
}

/// Taktart als "4/4".
pub fn sig_text(sig: TimeSig) -> String {
    format!("{}/{}", sig.num(), sig.den())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(step: u16, sig: TimeSig) -> String {
        format_position(step_to_tick(step), &TempoMap::new(124.0, sig))
    }

    fn three_four() -> TimeSig {
        TimeSig::new(3, 4).expect("3/4 ist gültig")
    }

    #[test]
    fn start_is_001_1_01() {
        assert_eq!(pos(0, TimeSig::COMMON), "001.1.01");
        assert_eq!(
            format_position(Tick::ZERO, &TempoMap::default()),
            "001.1.01"
        );
    }

    #[test]
    fn a_step_is_one_sixteenth() {
        assert_eq!(pos(1, TimeSig::COMMON), "001.1.02");
        assert_eq!(pos(3, TimeSig::COMMON), "001.1.04");
        assert_eq!(pos(4, TimeSig::COMMON), "001.2.01");
        assert_eq!(pos(15, TimeSig::COMMON), "001.4.04");
    }

    #[test]
    fn bar_changes_after_sixteen_steps_in_4_4() {
        assert_eq!(pos(16, TimeSig::COMMON), "002.1.01");
        assert_eq!(pos(32, TimeSig::COMMON), "003.1.01");
        assert_eq!(pos(36, TimeSig::COMMON), "003.2.01");
    }

    #[test]
    fn bar_changes_after_twelve_steps_in_3_4() {
        assert_eq!(pos(11, three_four()), "001.3.04");
        assert_eq!(pos(12, three_four()), "002.1.01");
        assert_eq!(pos(13, three_four()), "002.1.02");
    }

    #[test]
    fn bar_number_has_at_least_three_digits_and_grows_past_999() {
        let map = TempoMap::default();
        let bar_1000 = map.bar_start_tick(1000);
        assert_eq!(format_position(bar_1000, &map), "1000.1.01");
        let bar_12 = map.bar_start_tick(12);
        assert_eq!(format_position(bar_12, &map), "012.1.01");
    }

    #[test]
    fn ticks_inside_a_sixteenth_round_down() {
        let map = TempoMap::default();
        assert_eq!(format_position(Tick(TICKS_PER_STEP - 1), &map), "001.1.01");
        assert_eq!(format_position(Tick(TICKS_PER_STEP), &map), "001.1.02");
    }

    #[test]
    fn bpm_has_two_decimals() {
        assert_eq!(bpm_text(124.0), "124.00");
        assert_eq!(bpm_text(120.0), "120.00");
        assert_eq!(bpm_text(99.5), "99.50");
        assert_eq!(bpm_text(20.0), "20.00");
        assert_eq!(bpm_text(123.456), "123.46");
    }

    #[test]
    fn garbage_bpm_shows_a_dash() {
        assert_eq!(bpm_text(f32::NAN), "–");
        assert_eq!(bpm_text(f32::INFINITY), "–");
    }

    #[test]
    fn signature_is_num_slash_den() {
        assert_eq!(sig_text(TimeSig::COMMON), "4/4");
        assert_eq!(sig_text(three_four()), "3/4");
    }

    #[test]
    fn format_toggles_between_bar_beat_and_clock() {
        assert_eq!(TimeFormat::default(), TimeFormat::BarBeat);
        assert_eq!(TimeFormat::BarBeat.next(), TimeFormat::Clock);
        assert_eq!(TimeFormat::Clock.next(), TimeFormat::BarBeat);
    }

    #[test]
    fn clock_shows_minutes_seconds_and_milliseconds() {
        // 120 BPM: eine Viertel ist eine halbe Sekunde.
        let map = TempoMap::new(120.0, TimeSig::COMMON);
        assert_eq!(format_clock(Tick::ZERO, &map), "00:00.000");
        assert_eq!(format_clock(Tick(PPQ), &map), "00:00.500");
        assert_eq!(format_clock(Tick(PPQ * 3), &map), "00:01.500");
        // 130 Viertel sind 65 Sekunden.
        assert_eq!(format_clock(Tick(PPQ * 130), &map), "01:05.000");
        // 100 Minuten bleiben lesbar.
        assert_eq!(format_clock(Tick(PPQ * 12_000), &map), "100:00.000");
    }

    #[test]
    fn format_time_picks_the_format() {
        let map = TempoMap::new(120.0, TimeSig::COMMON);
        let tick = Tick(PPQ * 5);
        assert_eq!(format_time(tick, &map, TimeFormat::BarBeat), "002.2.01");
        assert_eq!(format_time(tick, &map, TimeFormat::Clock), "00:02.500");
    }
}
