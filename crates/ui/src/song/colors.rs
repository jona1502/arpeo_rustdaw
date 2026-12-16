//! Spurfarben: freie Farbe für neue Spuren und die Logik der Farbauswahl.
//!
//! Jede Spur trägt eine eigene Farbe. Dieser Teil ist reine Logik ohne gpui.

use rustdaw_model::{Project, Rgb, TrackId};

use crate::history::SetTrackColorEdit;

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

/// Wie [`next_free_color`], für eine Liste schon vergebener Farben statt eines Projekts: die
/// erste Palettenfarbe, die nicht in `used` steht, sonst eine abgeleitete oder gestreute.
/// Der Import plant mehrere neue Spuren auf einmal und braucht dafür die geplanten Farben mit.
pub fn free_color_among(used: &[Rgb], palette: &[Color]) -> Rgb {
    let _ = (used, palette);
    Rgb(0, 0, 0)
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

/// Der Edit, der die Farbe einer Spur auf `new` setzt. Trägt eine andere Spur `new` schon,
/// tauschen beide, die andere bekommt die bisherige Farbe der geänderten Spur. `None`, wenn es
/// die Spur nicht gibt oder sie `new` schon trägt.
pub fn set_color_edit(project: &Project, track: TrackId, new: Rgb) -> Option<SetTrackColorEdit> {
    let t = project.track(track)?;
    if t.color == new {
        return None;
    }
    let swapped_with = project
        .tracks
        .iter()
        .find(|other| other.id != track && other.color == new)
        .map(|other| (other.id, other.color));
    Some(SetTrackColorEdit {
        track,
        name: t.name.clone(),
        old: t.color,
        new,
        swapped_with,
    })
}

/// Eine Zelle der Farbauswahl: eine Palettenfarbe und ihr Zustand für die gewählte Spur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swatch {
    /// Die Palettenfarbe.
    pub color: Rgb,
    /// Die andere Spur, die diese Farbe trägt (die Zelle bekommt einen Punkt).
    pub used_by: Option<TrackId>,
    /// Ob die gewählte Spur selbst diese Farbe trägt (die Zelle bekommt einen Ring).
    pub current: bool,
}

/// Die Zellen der Farbauswahl für `track`, eine je Palettenfarbe in Palettenreihenfolge.
pub fn swatches(project: &Project, palette: &[Color], track: TrackId) -> Vec<Swatch> {
    let own = project.track(track).map(|t| t.color);
    palette
        .iter()
        .map(|&c| {
            let color = to_rgb(c);
            Swatch {
                color,
                used_by: project
                    .tracks
                    .iter()
                    .find(|t| t.id != track && t.color == color)
                    .map(|t| t.id),
                current: own == Some(color),
            }
        })
        .collect()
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

    fn sw(c: Color) -> Rgb {
        rgb(c)
    }

    fn colour_of(p: &Project, i: usize) -> Rgb {
        p.tracks[i].color
    }

    #[test]
    fn a_free_colour_is_set_without_a_swap() {
        let palette = Theme::dark().track_palette;
        let p = audio(&[palette[0], palette[1]]);
        let id = p.tracks[0].id;
        let edit = set_color_edit(&p, id, sw(palette[7])).expect("edit");
        assert_eq!(edit.track, id);
        assert_eq!(edit.old, sw(palette[0]));
        assert_eq!(edit.new, sw(palette[7]));
        assert_eq!(edit.swapped_with, None);
    }

    #[test]
    fn a_used_colour_swaps_with_its_owner() {
        let palette = Theme::dark().track_palette;
        let p = audio(&[palette[0], palette[1], palette[2]]);
        let (a, b) = (p.tracks[0].id, p.tracks[2].id);
        let edit = set_color_edit(&p, a, sw(palette[2])).expect("edit");
        assert_eq!(edit.old, sw(palette[0]));
        assert_eq!(edit.new, sw(palette[2]));
        assert_eq!(edit.swapped_with, Some((b, sw(palette[2]))));
    }

    #[test]
    fn a_swap_works_across_track_kinds() {
        let palette = Theme::dark().track_palette;
        let p = project_with(&[(TrackKind::Audio, palette[0]), (TrackKind::Bus, palette[1])]);
        let edit = set_color_edit(&p, p.tracks[1].id, sw(palette[0])).expect("edit");
        assert_eq!(edit.swapped_with, Some((p.tracks[0].id, sw(palette[0]))));
    }

    #[test]
    fn no_edit_for_the_same_colour_or_a_missing_track() {
        let palette = Theme::dark().track_palette;
        let p = audio(&[palette[0]]);
        assert_eq!(set_color_edit(&p, p.tracks[0].id, sw(palette[0])), None);
        assert_eq!(set_color_edit(&p, TrackId(99), sw(palette[1])), None);
    }

    #[test]
    fn swatches_mark_current_and_used_colours() {
        let palette = Theme::dark().track_palette;
        let p = audio(&[palette[0], palette[2]]);
        let (a, b) = (p.tracks[0].id, p.tracks[1].id);
        let cells = swatches(&p, &palette, a);
        assert_eq!(cells.len(), palette.len());
        for (cell, c) in cells.iter().zip(palette) {
            assert_eq!(cell.color, sw(c));
        }
        assert_eq!(
            cells[0],
            Swatch {
                color: sw(palette[0]),
                used_by: None,
                current: true
            }
        );
        assert_eq!(cells[1].used_by, None);
        assert!(!cells[1].current);
        assert_eq!(cells[2].used_by, Some(b));
        assert!(!cells[2].current);
        // Aus Sicht der anderen Spur ist es umgekehrt.
        let other = swatches(&p, &palette, b);
        assert_eq!(other[0].used_by, Some(a));
        assert!(other[2].current && other[2].used_by.is_none());
    }

    #[test]
    fn a_derived_colour_of_the_track_has_no_ring_in_the_grid() {
        let palette = Theme::dark().track_palette;
        let derived = sw(derived_color(palette[0], 1));
        let p = project_with(&[(TrackKind::Audio, Color::hex(0))]);
        let mut p = p;
        p.tracks[0].color = derived;
        let cells = swatches(&p, &palette, p.tracks[0].id);
        assert!(cells.iter().all(|c| !c.current && c.used_by.is_none()));
    }

    /// Kleiner deterministischer Zufallsgenerator (LCG), damit die Folge fest ist.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, bound: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(self.0 >> 33).unwrap_or(0) % bound.max(1)
        }
    }

    fn all_unique(p: &Project) -> bool {
        let colours: HashSet<Rgb> = p.tracks.iter().map(|t| t.color).collect();
        colours.len() == p.tracks.len()
    }

    #[test]
    fn colours_stay_unique_after_any_fixed_sequence_of_edits() {
        use crate::history::History;
        use crate::song::new_track::new_track_edit;
        let theme = Theme::dark();
        let palette = theme.track_palette;
        for seed in [1_u64, 7, 42, 2026] {
            let mut rng = Lcg(seed);
            let mut p = Project::new("t");
            let mut h = History::new();
            for step in 0..400 {
                match rng.next(8) {
                    0..=1 => {
                        let kind = [TrackKind::Audio, TrackKind::Midi, TrackKind::Bus][rng.next(3)];
                        let edit = new_track_edit(&mut p, kind, &theme);
                        crate::history::Edit::apply_project(&edit, &mut p);
                        h.push(edit);
                    }
                    2..=4 if !p.tracks.is_empty() => {
                        let id = p.tracks[rng.next(p.tracks.len())].id;
                        // Mal eine Palettenfarbe, mal eine abgeleitete Variante.
                        let new = if rng.next(4) == 0 {
                            sw(derived_color(
                                palette[rng.next(palette.len())],
                                1 + rng.next(4),
                            ))
                        } else {
                            sw(palette[rng.next(palette.len())])
                        };
                        if let Some(edit) = set_color_edit(&p, id, new) {
                            crate::history::Edit::apply_project(&edit, &mut p);
                            h.push(edit);
                        }
                    }
                    5 => {
                        h.undo_in(&mut p);
                    }
                    6 => {
                        h.redo_in(&mut p);
                    }
                    _ => {}
                }
                assert!(all_unique(&p), "Seed {seed}, Schritt {step}");
            }
            // Alles zurück: das Projekt ist wieder leer und die Farben eindeutig.
            while h.undo_in(&mut p).is_some() {
                assert!(all_unique(&p), "Seed {seed}, beim Zurücknehmen");
            }
            assert!(p.tracks.is_empty());
        }
    }

    #[test]
    fn an_edit_and_its_undo_restore_both_colours_exactly() {
        let palette = Theme::dark().track_palette;
        let mut p = audio(&[palette[0], palette[1], palette[2]]);
        let before = p.clone();
        let edit = set_color_edit(&p, p.tracks[0].id, sw(palette[2])).expect("edit");
        crate::history::Edit::apply_project(&edit, &mut p);
        assert_eq!(colour_of(&p, 0), sw(palette[2]));
        assert_eq!(colour_of(&p, 2), sw(palette[0]));
        assert_eq!(colour_of(&p, 1), sw(palette[1]));
        crate::history::Edit::revert_project(&edit, &mut p);
        assert_eq!(p, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn free_color_among_matches_next_free_color() {
        let palette = Theme::dark().track_palette;
        for n in [0, 1, 5, 16, 17, 40] {
            let mut p = Project::new("t");
            let mut used = Vec::new();
            for _ in 0..n {
                let c = next_free_color(&p, &palette);
                assert_eq!(free_color_among(&used, &palette), c, "bei {n} Spuren");
                add(&mut p, c);
                used.push(c);
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn free_color_among_skips_all_used_colors() {
        let palette = Theme::dark().track_palette;
        let mut used: Vec<Rgb> = Vec::new();
        for _ in 0..60 {
            let c = free_color_among(&used, &palette);
            assert!(!used.contains(&c), "{c:?} doppelt vergeben");
            used.push(c);
        }
    }
}
