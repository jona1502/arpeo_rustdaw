//! Der Name einer Spur in wenig Platz: gekürzt wird der Teil, den er mit anderen Spuren teilt.
//!
//! Sechs Stems heißen gern "Nachtfahrt Drums", "Nachtfahrt Bass" und so weiter. Am Ende gekürzt
//! sähen sie alle gleich aus, also gibt zuerst der gemeinsame Anfang nach.

use gpui::{Div, InteractiveElement, ParentElement, SharedString, Styled, div, px};
use rustdaw_model::{Project, Track};

/// So viele Zeichen muss ein gemeinsamer Anfang haben, damit er zuerst gekürzt wird.
const MIN_SHARED: usize = 4;
/// So lang darf ein gemeinsamer Anfang mitten im Wort sein, bis auch er zählt.
const MIN_SHARED_IN_WORD: usize = 6;
/// So breit bleibt der gekürzte Anfang mindestens, in Schrifthöhen: zwei Zeichen und Punkte.
const HEAD_MIN: f32 = 2.0;

/// Wo in `name` der Teil beginnt, der ihn von den Namen `others` unterscheidet, als Byte Index.
/// 0 heißt: der Anfang ist schon anders.
pub fn distinct_start<'a>(name: &str, others: impl Iterator<Item = &'a str>) -> usize {
    let shared = |other: &str| -> usize {
        let same = name.chars().zip(other.chars()).take_while(|(a, b)| a == b);
        same.map(|(c, _)| c.len_utf8()).sum()
    };
    // Gleiche Namen unterscheidet kein Teil.
    let longest = others.filter(|o| *o != name).map(shared).max().unwrap_or(0);
    // Endet der gemeinsame Anfang mit einem Wort, gehört der Abstand danach noch dazu.
    let rest = &name[longest..];
    let gap = rest.len()
        - rest
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .len();
    let longest = longest + gap;
    let head = &name[..longest];
    let word = head
        .char_indices()
        .rev()
        .find(|(_, c)| !c.is_alphanumeric())
        .map_or(0, |(at, c)| at + c.len_utf8());
    let long = |at: usize, min: usize| at < name.len() && name[..at].chars().count() >= min;
    if long(word, MIN_SHARED) {
        word
    } else if word == 0 && long(longest, MIN_SHARED_IN_WORD) {
        longest
    } else {
        0
    }
}

/// [`distinct_start`] für eine Spur unter allen Spuren des Projekts.
pub fn start_in(project: &Project, track: &Track) -> usize {
    let others = project.tracks.iter().filter(|t| t.id != track.id);
    distinct_start(&track.name, others.map(|t| t.name.as_str()))
}

/// Der Name in einer Zeile. Reicht der Platz nicht, schrumpft erst der Teil vor `start`, dann
/// der Rest, beide mit Punkten am Ende. `size` ist die Schriftgröße.
pub fn label(name: &str, start: usize, size: f32) -> Div {
    let (head, tail) = name.split_at_checked(start).unwrap_or(("", name));
    let part = |text: &str| div().truncate().child(SharedString::from(text.to_owned()));
    let row = div()
        .flex()
        .min_w_0()
        .w_full()
        .overflow_hidden()
        .text_size(px(size));
    if head.is_empty() {
        return row.child(part(tail).min_w_0());
    }
    // Der fehlende Platz verteilt sich nach diesem Gewicht, bis der Anfang nicht mehr kann.
    let first = part(head).min_w(px(HEAD_MIN * size)).flex_shrink(1000.0);
    row.child(first).child(
        part(tail)
            .min_w_0()
            .debug_selector(|| format!("track-label-{tail}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Teil von `names[0]`, der sichtbar bleiben soll.
    fn kept<'a>(names: &[&'a str]) -> &'a str {
        let start = distinct_start(names[0], names[1..].iter().copied());
        &names[0][start..]
    }

    #[test]
    fn stems_of_one_song_keep_their_own_part() {
        assert_eq!(kept(&["Nachtfahrt Drums", "Nachtfahrt Bass"]), "Drums");
        assert_eq!(kept(&["Song_Vox_L", "Song_Vox_R", "Song_Kick"]), "L");
        // Der gemeinsame Anfang endet am Wort: "B" gehört zum Namen.
        assert_eq!(kept(&["Nachtfahrt Bass", "Nachtfahrt Brass"]), "Bass");
        assert_eq!(kept(&["Übung für Gitarre", "Übung für Geige"]), "Gitarre");
    }

    #[test]
    fn names_that_differ_early_stay_whole() {
        for names in [
            &["Bass"][..],
            &["Drums", "Bass"],
            &["A 1", "A 2"],
            &["Nachtlied", "Nachtfahrt"],
            &["Gesang", "Gesang"],
            &["", "Bass"],
        ] {
            assert_eq!(kept(names), names[0], "{names:?}");
        }
    }

    #[test]
    fn a_name_inside_another_keeps_its_last_word() {
        assert_eq!(kept(&["Lead Vocal", "Lead Vocal Doppel"]), "Vocal");
        assert_eq!(kept(&["Lead Vocal Doppel", "Lead Vocal"]), "Doppel");
    }

    #[test]
    fn a_long_shared_start_without_words_counts_too() {
        assert_eq!(kept(&["GesangStropheEins", "GesangStropheZwei"]), "Eins");
    }

    struct Line(f32);

    impl gpui::Render for Line {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
                .w(px(self.0))
                .child(label("Nachtfahrt Drums", 11, 16.0).debug_selector(|| "line".into()))
        }
    }

    #[gpui::test]
    fn the_shared_start_gives_way_first(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| Line(1000.0));
        cx.run_until_parked();
        let own = |cx: &mut gpui::VisualTestContext| cx.debug_bounds("track-label-Drums");
        let whole = own(cx).expect("eigener Teil");
        assert!(whole.left() > px(HEAD_MIN * 16.0), "davor steht der Anfang");
        let tight = f32::from(whole.size.width) + 50.0;
        view.update(cx, |line, cx| {
            line.0 = tight;
            cx.notify();
        });
        cx.run_until_parked();
        let short = own(cx).expect("eigener Teil");
        assert_eq!(short.size.width, whole.size.width, "ungekürzt");
        assert!(short.right() <= px(tight));
    }
}
