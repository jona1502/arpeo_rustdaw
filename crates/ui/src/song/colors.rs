//! Spurfarben: freie Farbe für neue Spuren und die Logik der Farbauswahl.
//!
//! Jede Spur trägt eine eigene Farbe. Dieser Teil ist reine Logik ohne gpui.

use rustdaw_model::{Project, Rgb};

use crate::theme::Color;

/// Anzahl der Runden abgeleiteter Varianten je Palettenfarbe. Mehr wird nicht mehr sichtbar
/// heller oder dunkler, danach streut [`spread_color`].
const DERIVED_ROUNDS: usize = 6;

/// Schritt in Prozent, um den jede Doppelrunde stärker Weiß oder Schwarz beimischt.
const DERIVED_STEP_PERCENT: u8 = 12;

/// Die Farbe für die nächste neue Spur: die erste Farbe der Palette, die noch keine Spur
/// trägt. Sind alle belegt, eine abgeleitete Variante (heller oder dunkler gemischt), die
/// ebenfalls keine Spur trägt. Das gilt für normale Spuren und Send Spuren gleich.
pub fn next_free_color(project: &Project, palette: &[Color]) -> Rgb {
    let free = |c: Rgb| project.tracks.iter().all(|t| t.color != c);
    if let Some(c) = palette.iter().map(|&c| to_rgb(c)).find(|&c| free(c)) {
        return c;
    }
    for round in 1..=DERIVED_ROUNDS {
        let derived = palette.iter().map(|&c| to_rgb(derived_color(c, round)));
        if let Some(c) = derived.into_iter().find(|&c| free(c)) {
            return c;
        }
    }
    // Sehr viele Spuren: irgendeine freie Farbe. Unter `len + 1` Kandidaten ist immer eine frei.
    (0..=project.tracks.len())
        .map(spread_color)
        .find(|&c| free(c))
        .unwrap_or(Rgb(0, 0, 0))
}

/// Die abgeleitete Variante `round` (ab 1) einer Palettenfarbe: ungerade Runden mischen Weiß
/// bei, gerade Schwarz, jede Doppelrunde etwas stärker.
pub fn derived_color(base: Color, round: usize) -> Color {
    let step = u8::try_from(round.div_ceil(2)).unwrap_or(u8::MAX);
    let percent = step.saturating_mul(DERIVED_STEP_PERCENT);
    if round % 2 == 1 {
        base.mix(Color::hex(0xff_ffff), percent)
    } else {
        base.mix(Color::hex(0x00_0000), percent)
    }
}

/// Der `n`te Wert einer über den ganzen Farbraum gestreuten Folge. Die Multiplikation mit
/// einer ungeraden Zahl modulo 2^24 ist umkehrbar, zwei verschiedene `n` ergeben also nie
/// dieselbe Farbe.
fn spread_color(n: usize) -> Rgb {
    let n = u32::try_from(n).unwrap_or(u32::MAX);
    let v = n.wrapping_mul(0x9E_3779) & 0xFF_FFFF;
    Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Eine Theme Farbe als Spurfarbe des Modells.
fn to_rgb(c: Color) -> Rgb {
    Rgb(c.r, c.g, c.b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use rustdaw_model::{Track, TrackKind};
    use std::collections::HashSet;

    fn rgb(c: Color) -> Rgb {
        Rgb(c.r, c.g, c.b)
    }

    /// Ein Projekt mit je einer Spur pro Eintrag in `colors`, Art und Farbe wie angegeben.
    fn project_with(tracks: &[(TrackKind, Color)]) -> Project {
        let mut p = Project::new("t");
        for (i, (kind, color)) in tracks.iter().enumerate() {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, format!("T{i}"), rgb(*color), *kind));
        }
        p
    }

    fn audio(colors: &[Color]) -> Project {
        let tracks: Vec<_> = colors.iter().map(|c| (TrackKind::Audio, *c)).collect();
        project_with(&tracks)
    }

    fn add(p: &mut Project, color: Rgb) {
        let id = p.next_track_id();
        p.tracks.push(Track::new(id, "x", color, TrackKind::Audio));
    }

    #[test]
    fn an_empty_project_gets_the_first_palette_colour() {
        let palette = Theme::dark().track_palette;
        assert_eq!(
            next_free_color(&Project::new("t"), &palette),
            rgb(palette[0])
        );
    }

    #[test]
    fn used_colours_are_skipped_in_palette_order() {
        let palette = Theme::dark().track_palette;
        let p = audio(&[palette[0], palette[1], palette[3]]);
        assert_eq!(next_free_color(&p, &palette), rgb(palette[2]));
    }

    #[test]
    fn a_freed_early_colour_is_taken_before_later_ones() {
        let palette = Theme::dark().track_palette;
        // Spur 0 hat die Farbe gewechselt, Palettenplatz 0 ist wieder frei.
        let p = audio(&[palette[5], palette[1], palette[2]]);
        assert_eq!(next_free_color(&p, &palette), rgb(palette[0]));
    }

    #[test]
    fn send_and_normal_tracks_share_one_pool() {
        let palette = Theme::dark().track_palette;
        let p = project_with(&[
            (TrackKind::Audio, palette[0]),
            (TrackKind::Bus, palette[1]),
            (TrackKind::Midi, palette[2]),
        ]);
        assert_eq!(next_free_color(&p, &palette), rgb(palette[3]));
        let only_bus = project_with(&[(TrackKind::Bus, palette[0])]);
        assert_eq!(next_free_color(&only_bus, &palette), rgb(palette[1]));
    }

    #[test]
    fn when_all_are_used_a_derived_unused_colour_follows() {
        let palette = Theme::dark().track_palette;
        let p = audio(&palette);
        let c = next_free_color(&p, &palette);
        assert!(palette.iter().all(|&x| rgb(x) != c));
        assert!(p.tracks.iter().all(|t| t.color != c));
        assert_eq!(c, rgb(derived_color(palette[0], 1)));
    }

    #[test]
    fn derived_colours_stay_unique_far_beyond_the_palette() {
        for theme in [Theme::dark(), Theme::light()] {
            let palette = theme.track_palette;
            let mut p = Project::new("t");
            let mut seen = HashSet::new();
            for n in 0..300 {
                let c = next_free_color(&p, &palette);
                assert!(seen.insert(c), "Farbe doppelt bei Spur {n}");
                add(&mut p, c);
            }
        }
    }

    #[test]
    fn an_empty_palette_still_yields_an_unused_colour() {
        let mut p = Project::new("t");
        let mut seen = HashSet::new();
        for _ in 0..20 {
            let c = next_free_color(&p, &[]);
            assert!(seen.insert(c));
            add(&mut p, c);
        }
    }

    #[test]
    fn derived_colours_differ_from_the_base_and_from_each_other() {
        let base = Theme::dark().track_palette[1];
        let mut seen = HashSet::from([rgb(base)]);
        for round in 1..=6 {
            let c = derived_color(base, round);
            assert!(seen.insert(rgb(c)), "Runde {round}");
        }
    }
}
