//! Was die Statuszeile nach einer Aufnahme sagt (ADR 0027), ohne gpui: welche Clips entstanden,
//! wo kein Signal ankam, und wann "Als Mono" angeboten wird.

use rustdaw_model::{AssetId, ClipContent, InputChannels, Project, TrackId};

use crate::link::Heard;

/// Was auf einer Spur entstand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landed {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Aufnahme, etwa "Lead Vocal 03".
    pub name: String,
    /// Was am Eingang ankam.
    pub heard: Heard,
}

/// Eine Stereo Aufnahme mit nur einer belegten Seite, für das Angebot "Als Mono".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneSided {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Aufnahme.
    pub name: String,
    /// Ihre Datei.
    pub asset: AssetId,
    /// Die belegte Seite, 0 links, 1 rechts.
    pub side: u16,
    /// Der Eingang dieser Seite als Mono Wahl.
    pub input: InputChannels,
}

/// Aufzählung wie "a, b und c", bei vielen "a, b und 4 weitere".
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] if names.len() <= 3 => format!("{} und {last}", first.join(", ")),
        [a, b, rest @ ..] => format!("{a}, {b} und {} weitere", rest.len()),
    }
}

/// Die Meldung zu angelegten Aufnahmen. `extra` sagt mehr zum Ergebnis (Takes), `note` ist der
/// Hinweis zur Datei (verlorene Samples, Fehler des Eingangs). Stille steht vorn: wer nichts
/// hört, sucht zuerst danach.
#[must_use]
pub fn landed_status(landed: &[Landed], extra: Option<&str>, note: Option<&str>) -> String {
    let names = |silent: bool| -> Vec<&str> {
        let of = landed.iter();
        of.filter(|l| (l.heard == Heard::Silence) == silent)
            .map(|l| l.name.as_str())
            .collect()
    };
    let (silent, good) = (names(true), names(false));
    let mut parts = Vec::new();
    if !silent.is_empty() {
        parts.push(format!(
            "Kein Signal am Eingang bei {}: Mikrofon, Kabel und gewählten Eingang prüfen",
            list(&silent)
        ));
    }
    if !good.is_empty() {
        parts.push(format!("Aufgenommen: {}", list(&good)));
    }
    parts.extend(extra.map(str::to_owned));
    parts.extend(note.map(str::to_owned));
    parts.join(". ")
}

/// Die Aufnahmen mit nur einer belegten Seite, deren Clip es wirklich gibt.
#[must_use]
pub fn one_sided(
    project: &Project,
    landed: &[Landed],
    asset_of: impl Fn(&Landed) -> Option<AssetId>,
) -> Vec<OneSided> {
    landed
        .iter()
        .filter_map(|l| {
            let Heard::OneSide { side, input } = l.heard else {
                return None;
            };
            let asset = asset_of(l)?;
            uses(project, l.track, asset).then(|| OneSided {
                track: l.track,
                name: l.name.clone(),
                asset,
                side,
                input,
            })
        })
        .collect()
}

/// Ob ein Clip oder Take der Spur diese Datei spielt.
#[must_use]
pub fn uses(project: &Project, track: TrackId, asset: AssetId) -> bool {
    project.track(track).is_some_and(|t| {
        let clip = |c: &rustdaw_model::Clip| matches!(c.content, ClipContent::Audio { asset: a, .. } if a == asset);
        let mut takes = t.take_groups.iter().flat_map(|g| &g.takes);
        t.clips.iter().any(clip) || takes.any(|t| t.asset == asset)
    })
}

/// Die Frage zu Aufnahmen mit nur einer belegten Seite.
#[must_use]
pub fn one_sided_text(found: &[OneSided]) -> String {
    match found {
        [one] => {
            let (here, there) = if one.side == 0 {
                ("links", "rechts")
            } else {
                ("rechts", "links")
            };
            format!("{} liegt nur {here}, {there} kam kein Signal an.", one.name)
        }
        many => {
            let names: Vec<&str> = many.iter().map(|o| o.name.as_str()).collect();
            format!("Nur auf einer Seite liegen {}.", list(&names))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landed(name: &str, heard: Heard) -> Landed {
        Landed {
            track: TrackId(0),
            name: name.into(),
            heard,
        }
    }

    #[test]
    fn the_status_names_what_was_recorded() {
        let one = [landed("Lead Vocal 03", Heard::Signal)];
        assert_eq!(
            landed_status(&one, None, None),
            "Aufgenommen: Lead Vocal 03"
        );
        let mut many: Vec<Landed> = ["Voc 01", "Git 02", "Bass 01"]
            .map(|n| landed(n, Heard::Signal))
            .to_vec();
        assert_eq!(
            landed_status(&many, None, None),
            "Aufgenommen: Voc 01, Git 02 und Bass 01"
        );
        many.push(landed("Kick 01", Heard::Signal));
        assert_eq!(
            landed_status(&many, None, None),
            "Aufgenommen: Voc 01, Git 02 und 2 weitere"
        );
    }

    #[test]
    fn silence_comes_first_and_a_note_is_not_lost() {
        let found = [
            landed("Voc 01", Heard::Signal),
            landed("Git 02", Heard::Silence),
        ];
        let text = landed_status(&found, Some("3 Takes"), Some("12 Samples verloren"));
        assert!(
            text.starts_with("Kein Signal am Eingang bei Git 02"),
            "{text}"
        );
        assert!(text.contains("Aufgenommen: Voc 01. 3 Takes. 12 Samples verloren"));
        let all = landed_status(&found[1..], None, None);
        assert!(!all.contains("Aufgenommen"), "{all}");
    }

    #[test]
    fn the_question_names_the_side() {
        let one = |side| OneSided {
            track: TrackId(0),
            name: "Voc 01".into(),
            asset: AssetId(0),
            side,
            input: InputChannels::Mono(side),
        };
        assert_eq!(
            one_sided_text(&[one(0)]),
            "Voc 01 liegt nur links, rechts kam kein Signal an."
        );
        assert!(one_sided_text(&[one(1)]).contains("nur rechts"));
        let two = one_sided_text(&[one(0), one(1)]);
        assert_eq!(two, "Nur auf einer Seite liegen Voc 01 und Voc 01.");
    }
}
