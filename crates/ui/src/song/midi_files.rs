//! MIDI Dateien auf der Song Seite (ADR 0069): aus gelesenen Dateien werden Clips auf
//! Instrumentenspuren, als ein einziger Undo Schritt.
//!
//! Reine Logik ohne gpui und ohne Dateizugriff. Das Format kennt nur die app hinter dem Trait
//! [`MidiFiles`], wie bei Audio Dateien (siehe [`crate::song::import`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rustdaw_model::{
    AssetId, Clip, ClipContent, DEFAULT_BPM, Note, Project, Rgb, TempoCurve, TempoMap, Tick,
    TimeSig, Track, TrackKind,
};

use crate::history::{Commands, Edit};
use crate::song::colors::free_color_among;
use crate::song::import::{DropTarget, ImportAudioEdit, ImportEntry, name_from_path};
use crate::theme::Theme;
use crate::timeline::tempolane::{TempoEdit, bpm_input_text};

/// Letzter Takt, ab dem eine Projektdatei einen Wechsel der Taktart annimmt.
const MAX_BAR: u64 = 1_000_000;
/// So viele Spurnamen nennt die Meldung.
const NAMES_SHOWN: usize = 3;

/// Eine Spur mit Noten aus einer Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiPart {
    /// Name für Spur und Clip.
    pub name: String,
    /// Noten ab Anfang der Datei.
    pub notes: Vec<Note>,
}

/// Wie viele Ereignisse einer Datei das Projekt nicht ausdrücken kann.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiDropped {
    /// Controller.
    pub controllers: usize,
    /// Pitchbend.
    pub pitch_bends: usize,
    /// Aftertouch.
    pub pressure: usize,
    /// Programmwechsel.
    pub programs: usize,
    /// SysEx Nachrichten.
    pub sysex: usize,
    /// Texte, Marker und Unbekanntes.
    pub other: usize,
    /// Taktarten, die nicht auf einem Taktanfang wechseln.
    pub time_sigs: usize,
}

impl MidiDropped {
    fn add(&mut self, more: &Self) {
        self.controllers += more.controllers;
        self.pitch_bends += more.pitch_bends;
        self.pressure += more.pressure;
        self.programs += more.programs;
        self.sysex += more.sysex;
        self.other += more.other;
        self.time_sigs += more.time_sigs;
    }

    /// Etwa "weggelassen: 12 Controller, 3 Pitchbend", `None` wenn nichts fehlt.
    fn message(&self) -> Option<String> {
        let parts: Vec<String> = [
            (self.controllers, "Controller"),
            (self.pitch_bends, "Pitchbend"),
            (self.pressure, "Aftertouch"),
            (self.programs, "Programmwechsel"),
            (self.sysex, "SysEx"),
            (self.time_sigs, "Taktwechsel mitten im Takt"),
            (self.other, "sonstige"),
        ]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        (!parts.is_empty()).then(|| format!("weggelassen: {}", parts.join(", ")))
    }
}

/// Der Inhalt einer MIDI Datei.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiSong {
    /// Die Spuren mit Noten.
    pub parts: Vec<MidiPart>,
    /// Tempo Wechsel in BPM, aufsteigend.
    pub tempos: Vec<(Tick, f64)>,
    /// Taktart Wechsel, aufsteigend.
    pub time_sigs: Vec<(Tick, TimeSig)>,
    /// Was beim Lesen wegfiel.
    pub dropped: MidiDropped,
}

/// Was der Export geschrieben hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiWritten {
    /// Instrumentenspuren in der Datei.
    pub tracks: usize,
    /// Noten in der Datei.
    pub notes: usize,
}

/// Liest und schreibt MIDI Dateien. Die app setzt das Trait um.
///
/// Die Aufrufe dürfen blockieren, die Oberfläche ruft sie nur aus einem Hintergrund Task.
pub trait MidiFiles: Send + Sync {
    /// Liest eine Datei, der Fehler ist ein Text für den Nutzer.
    fn read(&self, path: &Path) -> Result<MidiSong, String>;
    /// Schreibt die Instrumentenspuren des Projekts samt Tempo und Taktart.
    fn write(&self, path: &Path, project: &Project) -> Result<MidiWritten, String>;
}

/// Vorgabe ohne app: liest und schreibt nichts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoMidiFiles;

impl MidiFiles for NoMidiFiles {
    fn read(&self, _: &Path) -> Result<MidiSong, String> {
        Err("MIDI Dateien nicht verfügbar".to_owned())
    }

    fn write(&self, _: &Path, _: &Project) -> Result<MidiWritten, String> {
        Err("MIDI Dateien nicht verfügbar".to_owned())
    }
}

/// Eine gelesene (oder abgelehnte) Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadMidi {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Inhalt, oder der Grund der Ablehnung.
    pub result: Result<MidiSong, String>,
}

/// Liest die Dateien nacheinander.
pub fn read_midi_files(files: &dyn MidiFiles, paths: Vec<PathBuf>) -> Vec<ReadMidi> {
    paths
        .into_iter()
        .map(|path| ReadMidi {
            result: files.read(&path),
            path,
        })
        .collect()
}

/// Legt die Clips (und neue Spuren) einer Ablage an und übernimmt je nach Projekt das Tempo, alles
/// ein Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportMidiEdit {
    /// Clips und Spuren, derselbe Edit wie bei Audio Dateien.
    pub clips: ImportAudioEdit,
    /// Tempo und Taktart der Datei, `None` wenn die des Projekts bleiben.
    pub tempo: Option<TempoEdit>,
    /// Name der ersten Datei, für den Verlauf.
    pub name: String,
}

impl Edit for ImportMidiEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + self.name.len()
            + self.clips.approx_bytes()
            + self.tempo.as_ref().map_or(0, Edit::approx_bytes)
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        self.clips.assets(out);
    }

    fn apply(&self, out: &mut Commands) {
        if let Some(tempo) = &self.tempo {
            tempo.apply(out);
        }
    }

    fn revert(&self, out: &mut Commands) {
        if let Some(tempo) = &self.tempo {
            tempo.revert(out);
        }
    }

    fn apply_project(&self, project: &mut Project) {
        self.clips.apply_project(project);
        if let Some(tempo) = &self.tempo {
            tempo.apply_project(project);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(tempo) = &self.tempo {
            tempo.revert_project(project);
        }
        self.clips.revert_project(project);
    }

    fn label(&self) -> String {
        format!("MIDI {} importieren", self.name)
    }
}

/// Ergebnis von [`plan_midi_import`].
#[derive(Clone, Debug, PartialEq)]
pub struct MidiImportPlan {
    /// Der Edit, `None` wenn nichts zu tun ist.
    pub edit: Option<ImportMidiEdit>,
    /// Meldung für die Titelleiste.
    pub message: String,
    /// Beginn der Clips: das Ziel, im Raster einer übernommenen Taktart auf demselben Takt.
    pub start: Tick,
}

/// Ob das Projekt noch keinen Inhalt hat, dessen Lage am Tempo hängt. Leere Spuren und ein anderes
/// Tempo am Anfang zählen nicht als Inhalt.
pub fn is_blank(project: &Project) -> bool {
    let lanes = project.tracks.iter().flat_map(|t| &t.lanes);
    project
        .tracks
        .iter()
        .all(|t| t.clips.is_empty() && t.take_groups.is_empty())
        && lanes
            .chain(&project.master_lanes)
            .all(|lane| lane.points.is_empty())
        && project.sections.is_empty()
        && project.chords.is_empty()
        && project.keys.is_empty()
        && project.markers.all().is_empty()
        && project.pads.is_empty()
        && project.tempo_map.tempo_points().len() <= 1
        && project.tempo_map.time_sigs().len() <= 1
}

/// Tempo und Taktart einer Datei in einem leeren Projekt, Ergebnis von [`adopt`].
struct Adopted {
    map: TempoMap,
    /// Hier beginnt die Datei im neuen Raster.
    start: Tick,
    /// Taktarten, die nicht auf einem Taktanfang liegen und deshalb fehlen.
    missed: usize,
}

/// Die Tempo Karte `map` eines leeren Projekts mit Tempo und Taktart der Datei, die auf `drop`
/// abgelegt wurde. Vor ihr gilt, was sie an ihrem Anfang hat.
fn adopt(map: &TempoMap, song: &MidiSong, drop: Tick) -> Adopted {
    let mut out = map.clone();
    let mut at = drop;
    let mut missed = 0;
    // Eine Datei ohne Angabe an ihrem Anfang meint laut Standard 120 BPM und 4/4.
    if let Some(&(first, sig)) = song.time_sigs.first() {
        let mut sig = if first == Tick::ZERO {
            sig
        } else {
            TimeSig::COMMON
        };
        at = same_bar(drop, map.time_sig_at_bar(1), sig);
        out.set_time_sig(1, sig);
        // Takt und Tick des letzten Wechsels, damit nicht jeder die Karte von vorn abläuft.
        let (mut bar, mut start) = (1u64, 0u64);
        for &(tick, next) in song.time_sigs.iter().filter(|(tick, _)| *tick > Tick::ZERO) {
            let past = at.saturating_add(tick).0.saturating_sub(start);
            let here = bar.saturating_add(past / sig.ticks_per_bar());
            match u32::try_from(here) {
                Ok(number) if past % sig.ticks_per_bar() == 0 && here <= MAX_BAR => {
                    out.set_time_sig(number, next);
                    (bar, start, sig) = (here, start.saturating_add(past), next);
                }
                _ => missed += 1,
            }
        }
    }
    if let Some(&(first, bpm)) = song.tempos.first() {
        let start = if first == Tick::ZERO {
            bpm
        } else {
            DEFAULT_BPM
        };
        out.set_curve(Tick::ZERO, TempoCurve::Step);
        out.set_tempo(Tick::ZERO, start);
        for &(tick, bpm) in song.tempos.iter().filter(|(tick, _)| *tick > Tick::ZERO) {
            out.set_tempo(at.saturating_add(tick), bpm);
        }
    }
    Adopted {
        map: out,
        start: at,
        missed,
    }
}

/// Die Stelle `tick` aus dem Raster `old` im Raster `new`: derselbe Takt, und die Lage im Takt,
/// wenn der neue Takt so lang ist, sonst sein Anfang.
fn same_bar(tick: Tick, old: TimeSig, new: TimeSig) -> Tick {
    let (bars, rest) = (tick.0 / old.ticks_per_bar(), tick.0 % old.ticks_per_bar());
    let rest = if rest < new.ticks_per_bar() { rest } else { 0 };
    Tick(
        bars.saturating_mul(new.ticks_per_bar())
            .saturating_add(rest),
    )
}

/// Hinweis auf Tempo und Taktart der Datei, die vom Projekt ab `at` abweichen und nicht gelten.
fn tempo_hint(map: &TempoMap, song: &MidiSong, at: Tick) -> Option<String> {
    let mut parts = Vec::new();
    if let Some((_, bpm)) = song.tempos.first() {
        let (file, project) = (bpm_input_text(*bpm), bpm_input_text(map.tempo_at(at)));
        if song.tempos.len() > 1 {
            parts.push(format!("{file} BPM mit {} Wechseln", song.tempos.len() - 1));
        } else if file != project {
            parts.push(format!("{file} BPM"));
        }
    }
    if let Some((_, sig)) = song.time_sigs.first()
        && (song.time_sigs.len() > 1 || map.time_sig_at_bar(map.tick_to_barbeat(at).bar) != *sig)
    {
        parts.push(format!("{}/{}", sig.num(), sig.den()));
    }
    (!parts.is_empty()).then(|| {
        format!(
            "Datei hat {}, das Projekt behält sein Tempo",
            parts.join(" und ")
        )
    })
}

/// Das Ende des Clips ab `start` mit diesen Noten: der nächste Taktanfang hinter der letzten.
fn clip_end(map: &TempoMap, start: Tick, notes: &[Note]) -> Tick {
    let last = notes
        .iter()
        .map(|n| n.start.saturating_add(n.length))
        .max()
        .unwrap_or_default();
    let end = start.saturating_add(last);
    let bar = map.tick_to_barbeat(end).bar;
    if map.bar_start_tick(bar) == end {
        end
    } else {
        map.bar_start_tick(bar.saturating_add(1))
    }
}

/// Plant den Import: vergibt Kennungen aus `project` und baut den Edit, der noch nicht angewendet
/// ist.
///
/// Alle Clips beginnen bei `target.tick`, die Pausen am Anfang der Datei bleiben also. Gilt danach
/// die Taktart der Datei, beginnen sie im neuen Raster auf demselben Takt. Liegt eine
/// Instrumentenspur unter der Maus, bekommt sie den ersten Clip. Jeder weitere (und ohne
/// Instrumentenspur jeder) bekommt eine neue Instrumentenspur, untereinander direkt unter der Spur
/// unter der Maus, sonst hinter den normalen Spuren.
///
/// Tempo und Taktart kommen aus der ersten Datei mit Noten, wenn das Projekt leer ist
/// ([`is_blank`]). Sonst nennt die Meldung sie nur.
pub fn plan_midi_import(
    project: &mut Project,
    theme: &Theme,
    files: Vec<ReadMidi>,
    target: DropTarget,
) -> MidiImportPlan {
    let blank = is_blank(project);
    let hovered = target.track.and_then(|id| project.track(id));
    let mut anchor = hovered.filter(|t| t.kind != TrackKind::Bus).map(|t| t.id);
    let mut existing = hovered
        .filter(|t| t.kind == TrackKind::Midi)
        .map(|t| (t.id, t.name.clone()));
    let mut used: Vec<Rgb> = project.tracks.iter().map(|t| t.color).collect();
    let mut entries = Vec::new();
    let mut map = project.tempo_map.clone();
    let mut tempo = None;
    let mut start = target.tick;
    let mut dropped = MidiDropped::default();
    let (mut errors, mut created, mut hints) = (Vec::new(), Vec::new(), Vec::new());
    let mut on_existing = None;
    let mut first_name = None;
    for file in files {
        let shown = file.path.file_name().map_or_else(
            || file.path.display().to_string(),
            |f| f.to_string_lossy().into_owned(),
        );
        let song = match file.result {
            Ok(song) if song.parts.is_empty() => {
                errors.push(format!("{shown}: keine Noten"));
                continue;
            }
            Ok(song) => song,
            Err(reason) => {
                errors.push(format!("{shown}: {reason}"));
                continue;
            }
        };
        dropped.add(&song.dropped);
        if blank && entries.is_empty() {
            let adopted = adopt(&map, &song, target.tick);
            (start, dropped.time_sigs) = (adopted.start, dropped.time_sigs + adopted.missed);
            let after = adopted.map;
            if after != map {
                let sig = after.time_sig_at_bar(1);
                hints.push(format!(
                    "Tempo {} BPM und {}/{} übernommen",
                    bpm_input_text(after.tempo_at(Tick::ZERO)),
                    sig.num(),
                    sig.den()
                ));
                tempo = Some(TempoEdit {
                    before: std::mem::replace(&mut map, after.clone()),
                    after,
                });
            }
        } else {
            hints.extend(tempo_hint(&map, &song, start));
        }
        first_name.get_or_insert_with(|| name_from_path(&file.path));
        for part in song.parts {
            let mut insert_after = None;
            let (track, new_track) = if let Some((id, name)) = existing.take() {
                on_existing = Some(name);
                (id, None)
            } else {
                let color = free_color_among(&used, &theme.track_palette);
                used.push(color);
                let id = project.next_track_id();
                insert_after = anchor;
                anchor = Some(id);
                created.push(part.name.clone());
                let track = Track::new(id, part.name.clone(), color, TrackKind::Midi);
                (id, Some(track))
            };
            entries.push(ImportEntry {
                new_track,
                insert_after,
                rename: None,
                track,
                clip: Clip {
                    comp_of: None,
                    id: project.next_clip_id(),
                    start,
                    length: clip_end(&map, start, &part.notes).saturating_sub(start),
                    offset: Tick::ZERO,
                    name: part.name,
                    color: None,
                    content: ClipContent::Midi { notes: part.notes },
                },
            });
        }
    }
    let mut parts = errors;
    if let Some(name) = on_existing {
        parts.push(format!("MIDI Clip auf {name} angelegt"));
    }
    if !created.is_empty() {
        parts.push(created_message(&created));
    }
    parts.extend(hints);
    parts.extend(dropped.message());
    let edit = first_name.map(|name| ImportMidiEdit {
        clips: ImportAudioEdit { entries },
        tempo,
        name,
    });
    MidiImportPlan {
        edit,
        message: parts.join(", "),
        start,
    }
}

/// Etwa "5 Instrumentenspuren angelegt: Bass, Klavier, Flöte und 2 weitere".
fn created_message(names: &[String]) -> String {
    let noun = if names.len() == 1 {
        "Instrumentenspur"
    } else {
        "Instrumentenspuren"
    };
    let shown = &names[..names.len().min(NAMES_SHOWN)];
    let rest = match names.len() - shown.len() {
        0 => String::new(),
        n => format!(" und {n} weitere"),
    };
    format!(
        "{} {noun} angelegt: {}{rest}",
        names.len(),
        shown.join(", ")
    )
}

/// Meldung nach dem Export.
pub fn written_message(path: &Path, written: MidiWritten) -> String {
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    format!(
        "MIDI exportiert: {} ({}, {})",
        path.display(),
        count(written.tracks, "Spur", "Spuren"),
        count(written.notes, "Note", "Noten")
    )
}

/// Der Pfad für die gewählte Datei und ob dabei eine Endung dazukam. Dann hat der Dialog des
/// Systems nicht gefragt, ob eine vorhandene Datei ersetzt werden soll.
pub fn export_path(chosen: PathBuf) -> (PathBuf, bool) {
    if crate::dnd::is_midi_path(&chosen) {
        return (chosen, false);
    }
    let mut path = chosen.into_os_string();
    path.push(".mid");
    (path.into(), true)
}

#[cfg(test)]
#[path = "midi_files_tests.rs"]
mod tests;
