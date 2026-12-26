//! Eingang je Spur ohne gpui (ADR 0027, Nachtrag "Eingang je Spur"): was zur Wahl steht, wie es
//! heißt, der Edit dazu, und was die Engine über scharfe und mitgehörte Spuren wissen muss.
//!
//! Die Wahl steht im Modell (`Track::input`, `None` nimmt die globale Wahl der Audio
//! Einstellungen). Hat das Gerät den gewählten Eingang nicht, gilt die globale Wahl, die der
//! Spur bleibt stehen und heißt dann "fehlt": mit dem alten Gerät gilt sie wieder.

use std::collections::HashSet;

use rustdaw_model::{InputChannels, Project, TrackId, TrackKind};

use crate::history::{Commands, Edit};
use crate::link::{InputPorts, InputRoute, RecordTrack};
use crate::song::import::armed_audio_tracks;

/// Ein Eintrag der Auswahl.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputOption {
    /// Die Wahl, `None` ist "Wie global".
    pub input: Option<InputChannels>,
    /// Beschriftung.
    pub label: String,
    /// Das Gerät hat diesen Eingang nicht, es gilt die globale Wahl.
    pub missing: bool,
    /// Ob es die aktuelle Wahl ist.
    pub current: bool,
}

/// Name der Wahl mit den Namen des Geräts, soweit es welche nennt: "Mono Eingang 2 (Mic R)".
fn channel_label(input: InputChannels, names: &[String]) -> String {
    let (first, width) = match input {
        InputChannels::Mono(c) => (usize::from(c), 1),
        InputChannels::Stereo(c) => (usize::from(c), 2),
    };
    let named: Vec<&str> = (first..first + width)
        .filter_map(|c| names.get(c))
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .collect();
    if named.len() == width {
        format!("{} ({})", input.label(), named.join(", "))
    } else {
        input.label()
    }
}

/// Ob das Gerät die Wahl nicht hat. Unbekannte Eingänge fehlen nicht.
fn is_missing(input: InputChannels, ports: Option<&InputPorts>) -> bool {
    ports.is_some_and(|p| input.needed() > p.count)
}

/// Ob die Wahl einer Spur am Gerät fehlt, dann gilt die globale.
#[must_use]
pub fn input_missing(input: Option<InputChannels>, ports: Option<&InputPorts>) -> bool {
    input.is_some_and(|i| is_missing(i, ports))
}

/// Beschriftung der Wahl einer Spur, `None` ist "Wie global" samt dem, was das gerade heißt.
#[must_use]
pub fn input_label(input: Option<InputChannels>, ports: Option<&InputPorts>) -> String {
    let global = ports.map(|p| channel_label(p.global, &p.names));
    match (input, global) {
        (None, None) => "Wie global".to_owned(),
        (None, Some(global)) => format!("Wie global: {global}"),
        (Some(input), Some(global)) if is_missing(input, ports) => {
            format!("{} fehlt, nimmt {global}", input.label())
        }
        (Some(input), _) => channel_label(input, ports.map_or(&[], |p| &p.names)),
    }
}

/// Die Einträge der Auswahl: "Wie global", jeder Eingang einzeln, die Stereo Paare und eine
/// Wahl, die das Gerät nicht hat (sonst sähe man nicht, was gewählt ist).
#[must_use]
pub fn input_options(
    current: Option<InputChannels>,
    ports: Option<&InputPorts>,
) -> Vec<InputOption> {
    let known = InputChannels::options(ports.map_or(0, |p| p.count));
    let lost = current.filter(|c| !known.contains(c));
    std::iter::once(None)
        .chain(known.into_iter().map(Some))
        .chain(lost.map(Some))
        .map(|input| InputOption {
            input,
            label: input_label(input, ports),
            missing: input_missing(input, ports),
            current: input == current,
        })
        .collect()
}

/// Kurzer Hinweis am Knopf "I": was die Spur hört.
#[must_use]
pub fn monitor_tip(input: Option<InputChannels>, ports: Option<&InputPorts>) -> String {
    format!(
        "{}: {} (Rechtsklick wählt den Eingang)",
        crate::monitor::MONITOR_TIP,
        input_label(input, ports)
    )
}

/// Setzt den Eingang einer Spur von `from` auf `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetInputEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur, nur für das Label.
    pub name: String,
    /// Eingang vorher.
    pub from: Option<InputChannels>,
    /// Eingang nachher.
    pub to: Option<InputChannels>,
}

impl SetInputEdit {
    fn set(&self, project: &mut Project, input: Option<InputChannels>) {
        if let Some(track) = project.track_mut(self.track) {
            track.input = input;
        }
    }
}

impl Edit for SetInputEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, self.to);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, self.from);
    }

    fn label(&self) -> String {
        format!(
            "Eingang von {} auf {}",
            self.name,
            input_label(self.to, None)
        )
    }
}

/// Der Edit, der den Eingang der Spur setzt. `None` ohne Änderung und bei einer Spur, die keinen
/// Eingang hat (nur Audio Spuren nehmen auf).
#[must_use]
pub fn input_edit(
    project: &Project,
    track: TrackId,
    to: Option<InputChannels>,
) -> Option<SetInputEdit> {
    let t = project.track(track)?;
    (t.kind == TrackKind::Audio && t.input != to).then(|| SetInputEdit {
        track,
        name: t.name.clone(),
        from: t.input,
        to,
    })
}

/// Die Spuren, deren Eingang gebraucht wird: scharfe und mitgehörte Audio Spuren. Ohne sie
/// bleibt das Eingabegerät zu.
#[must_use]
pub fn input_routes(project: &Project, monitored: &HashSet<TrackId>) -> Vec<InputRoute> {
    let armed = armed_audio_tracks(project);
    let heard = |id| armed.contains(&id) || monitored.contains(&id);
    project
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == TrackKind::Audio && heard(t.id))
        .map(|(index, t)| InputRoute {
            index,
            track: t.id,
            input: t.input,
        })
        .collect()
}

/// Die Aufträge für eine Aufnahme: jede scharfe Audio Spur mit ihrem Eingang und der nächsten
/// freien Nummer ihres Namens.
#[must_use]
pub fn record_tracks(project: &Project) -> Vec<RecordTrack> {
    armed_audio_tracks(project)
        .into_iter()
        .filter_map(|id| project.track(id))
        .map(|t| RecordTrack {
            track: t.id,
            name: t.name.clone(),
            input: t.input,
            number: next_number(project, &t.name),
        })
        .collect()
}

/// Die kleinste Nummer über allen Aufnahmen, die im Projekt "`name` 03" heißen, Clips und Takes.
fn next_number(project: &Project, name: &str) -> u32 {
    let tracks = &project.tracks;
    let clips = tracks.iter().flat_map(|t| &t.clips).map(|c| &c.name);
    let takes = tracks.iter().flat_map(|t| &t.take_groups);
    let takes = takes.flat_map(|g| &g.takes).map(|t| &t.name);
    let highest = clips.chain(takes).filter_map(|n| number_of(n, name)).max();
    highest.unwrap_or(0).saturating_add(1)
}

/// Die Nummer in "`name` 03", auch wenn dahinter noch " Take 2" oder " mono" steht.
fn number_of(text: &str, name: &str) -> Option<u32> {
    let rest = text.strip_prefix(name.trim())?.strip_prefix(' ')?;
    let digits = rest.split(' ').next()?;
    let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
#[path = "track_input_tests.rs"]
mod tests;
