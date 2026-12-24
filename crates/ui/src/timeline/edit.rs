//! Clips in der Zeitleiste bearbeiten, ohne gpui: Ziehzustand, Zielberechnung, Rasten, Grenzen
//! und die Edits, die das Ergebnis ins Projekt schreiben.
//!
//! Die Ansicht übersetzt Mausereignisse in [`Pointer`] und füttert damit den [`DragState`]. Beim
//! Ziehen ändert sich das Projekt nicht, die Ansicht zeichnet nur die [`Preview`]. Beim
//! Loslassen liefert [`DragState::finish`] genau einen [`ReplaceClipEdit`].
//!
//! # Regeln (v1)
//!
//! * Verschieben rastet den Clip Beginn auf das Snap Raster, bei [`Snap::Off`] ist es frei. Der
//!   Spurwechsel gilt nur zwischen Spuren gleicher Art (Audio auf Audio, MIDI auf MIDI), Bus
//!   Spuren nehmen keine Clips. Liegt der Zeiger über einer unpassenden Spur, bleibt das Ziel
//!   auf der letzten passenden.
//! * Der linke Rand ändert Beginn und Länge und verschiebt `offset` mit, damit der Inhalt stehen
//!   bleibt. Der Clip reicht nie vor den Anfang seines Materials (`offset` bleibt 0 oder
//!   größer). Der rechte Rand ändert nur die Länge. Das Ende des Materials kennt das Modell
//!   nicht, nach rechts ist die Länge nicht begrenzt.
//! * Die Mindestlänge ist ein Snap Schritt, bei [`Snap::Off`] ein Tick.
//! * Überlappung auf derselben Spur ist erlaubt. Der bewegte (oder neu angelegte) Clip steht am
//!   Ende der Clip Liste und liegt damit oben, andere Clips werden nicht gekürzt.
//! * Eine Bewegung unter [`DRAG_THRESHOLD_PX`] zählt als Klick und ändert nichts.

use rustdaw_model::{Clip, ClipId, Project, Rgb, Tick, TimeSig, TrackId, TrackKind};

use super::geometry::{Rect, clip_rect, row_top};
use super::input::{Hit, hit_test_in};
use super::rows::RowHeights;
use super::transients::Magnets;
use super::viewport::{Snap, Viewport};
use crate::design::HEADER_H;
use crate::history::{Commands, Edit};

/// Breite der Greifzone am linken und rechten Clip Rand in Pixel.
pub const EDGE_GRAB_PX: f32 = 6.0;

/// Wie weit der Zeiger sich bewegen muss, bevor ein Zug beginnt, in Pixel.
pub const DRAG_THRESHOLD_PX: f32 = 3.0;

/// Wo am Clip gegriffen wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrabZone {
    /// Im Inneren: der Clip wird verschoben.
    Body,
    /// Am linken Rand: Beginn und Länge ändern sich.
    LeftEdge,
    /// Am rechten Rand: die Länge ändert sich.
    RightEdge,
}

/// Greifzone an der Stelle `x` (lokal wie `rect`). Die Ränder sind [`EDGE_GRAB_PX`] breit, bei
/// sehr schmalen Clips höchstens ein Drittel der Breite, damit die Mitte greifbar bleibt.
pub fn grab_zone(rect: Rect, x: f32) -> GrabZone {
    let edge = EDGE_GRAB_PX.min(rect.w / 3.0);
    if !x.is_finite() {
        GrabZone::Body
    } else if x < rect.x + edge {
        GrabZone::LeftEdge
    } else if x >= rect.right() - edge {
        GrabZone::RightEdge
    } else {
        GrabZone::Body
    }
}

/// Clip und Greifzone unter `(x, y)` (lokal zur Zeitleiste), `None` wenn dort kein Clip liegt.
pub fn clip_zone_at(
    project: &Project,
    viewport: &Viewport,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> Option<(TrackId, ClipId, GrabZone)> {
    clip_zone_in(project, viewport, HEADER_H, row_h, scroll_y, x, y)
}

/// Wie [`clip_zone_at`] für einen Kopfbereich der Höhe `header_h`.
pub fn clip_zone_in(
    project: &Project,
    viewport: &Viewport,
    header_h: f32,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> Option<(TrackId, ClipId, GrabZone)> {
    let Hit::Clip { track, clip } = hit_test_in(project, viewport, header_h, row_h, scroll_y, x, y)
    else {
        return None;
    };
    let index = project.tracks.iter().position(|t| t.id == track)?;
    let found = project
        .tracks
        .get(index)?
        .clips
        .iter()
        .find(|c| c.id == clip)?;
    let top = header_h + row_top(index, row_h, scroll_y);
    let rect = clip_rect(found, viewport, top, row_h.height(index));
    Some((track, clip, grab_zone(rect, x)))
}

/// Ob ein Clip von einer Spur dieser Art auf eine Spur der anderen Art wechseln darf: nur
/// gleiche Art, und Bus Spuren nehmen keine Clips.
pub fn compatible(from: TrackKind, to: TrackKind) -> bool {
    from == to && from != TrackKind::Bus
}

/// Kleinste Clip Länge bei diesem Raster: ein Schritt, bei [`Snap::Off`] ein Tick.
pub fn min_length(snap: Snap, meter: TimeSig) -> Tick {
    Tick(snap.step_ticks(meter).unwrap_or(1).max(1))
}

/// Taktart an `tick`.
pub(super) fn meter_at(project: &Project, tick: Tick) -> TimeSig {
    let map = &project.tempo_map;
    map.time_sig_at_bar(map.tick_to_barbeat(tick).bar)
}

/// Rastet `tick` auf das Raster, mit der Taktart an dieser Stelle.
pub(super) fn snap_at(project: &Project, snap: Snap, tick: Tick) -> Tick {
    snap.snap(tick, meter_at(project, tick))
}

/// `base` um `delta` Ticks verschoben, auf ganze Ticks gerundet und nie negativ.
fn shifted(base: Tick, delta: f64) -> Tick {
    // `as` sättigt und macht aus NaN eine 0.
    Tick((base.0 as f64 + delta).round().max(0.0) as u64)
}

/// Zeigerstand für den Zug.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Position auf der Zeitachse in Ticks, ungerundet und ungeklemmt.
    pub tick: f64,
    /// Spur unter dem Zeiger, `None` außerhalb der Spurzeilen.
    pub track: Option<TrackId>,
    /// Position in Pixel, nur für die Zugschwelle.
    pub px: (f32, f32),
    /// Die Kopier Taste ist gedrückt, nur für die Vorschau.
    pub copy: bool,
}

/// Was die Ansicht während des Ziehens statt des Clips zeichnet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preview {
    /// Der gezogene Clip.
    pub clip: ClipId,
    /// Zielspur.
    pub track: TrackId,
    /// Neuer Beginn.
    pub start: Tick,
    /// Neue Länge.
    pub length: Tick,
    /// Neuer Offset ins Material.
    pub offset: Tick,
    /// Kopieren: das Original bleibt stehen, die Vorschau ist die Kopie.
    pub copy: bool,
}

/// Ein laufender Zug an einem Clip.
#[derive(Clone, Debug)]
pub struct ClipDrag {
    zone: GrabZone,
    origin_track: TrackId,
    origin_index: usize,
    origin: Clip,
    grab_tick: f64,
    down_px: (f32, f32),
    active: bool,
    target: Preview,
    /// Zahl der Clips auf der Zielspur im Projekt, bestimmt den Platz oben.
    target_len: usize,
}

impl ClipDrag {
    /// Führt das Ziel zum Zeigerstand nach.
    fn update(&mut self, project: &Project, snap: Snap, magnets: Magnets, pointer: Pointer) {
        if !pointer.tick.is_finite() {
            return;
        }
        self.target.copy = pointer.copy && self.zone == GrabZone::Body;
        if !self.active {
            let (dx, dy) = (pointer.px.0 - self.down_px.0, pointer.px.1 - self.down_px.1);
            // NaN vergleicht falsch und bleibt unter der Schwelle.
            if dx.hypot(dy) >= DRAG_THRESHOLD_PX {
                self.active = true;
            } else {
                return;
            }
        }
        let delta = pointer.tick - self.grab_tick;
        let origin = &self.origin;
        match self.zone {
            GrabZone::Body => {
                let raw = shifted(origin.start, delta);
                // Ein Einsatz nahe am Beginn oder am Ende gewinnt gegen das Raster.
                let start = magnets
                    .nearest(raw)
                    .or_else(|| {
                        let end = Tick(raw.0.saturating_add(origin.length.0));
                        magnets
                            .nearest(end)
                            .map(|t| Tick(t.0.saturating_sub(origin.length.0)))
                    })
                    .unwrap_or_else(|| snap_at(project, snap, raw));
                let from_kind = project.track(self.origin_track).map(|t| t.kind);
                let hovered = pointer.track.and_then(|id| project.track(id));
                if let (Some(from), Some(to)) = (from_kind, hovered)
                    && compatible(from, to.kind)
                {
                    self.target.track = to.id;
                }
                self.target.start = start;
                self.target_len = project
                    .track(self.target.track)
                    .map_or(0, |t| t.clips.len());
            }
            GrabZone::LeftEdge => {
                let end = origin.end().0;
                let min = self.effective_min(project, snap);
                let lower = origin.start.0.saturating_sub(origin.offset.0);
                let upper = end.saturating_sub(min).max(origin.start.0);
                let raw = shifted(origin.start, delta);
                let start = magnets
                    .nearest(raw)
                    .unwrap_or_else(|| snap_at(project, snap, raw))
                    .0
                    .clamp(lower, upper);
                // Der Offset wächst um dieselbe Strecke, um die der Beginn nach rechts geht.
                let offset = if start >= origin.start.0 {
                    origin.offset.0.saturating_add(start - origin.start.0)
                } else {
                    origin.offset.0.saturating_sub(origin.start.0 - start)
                };
                self.target.start = Tick(start);
                self.target.length = Tick(end - start);
                self.target.offset = Tick(offset);
            }
            GrabZone::RightEdge => {
                let min = self.effective_min(project, snap);
                let raw = shifted(origin.end(), delta);
                let end = magnets
                    .nearest(raw)
                    .unwrap_or_else(|| snap_at(project, snap, raw))
                    .0
                    .max(origin.start.0.saturating_add(min));
                self.target.length = Tick(end - origin.start.0);
            }
        }
    }

    /// Mindestlänge für diesen Clip: ein Snap Schritt, aber nie mehr als der Clip schon lang
    /// ist (ein kürzerer Clip wird beim Ziehen nicht plötzlich länger).
    fn effective_min(&self, project: &Project, snap: Snap) -> u64 {
        min_length(snap, meter_at(project, self.origin.start))
            .0
            .min(self.origin.length.0)
            .max(1)
    }

    /// Ob Spur, Beginn, Länge oder Offset vom Original abweichen.
    fn changed(&self) -> bool {
        let (t, o) = (&self.target, &self.origin);
        t.track != self.origin_track
            || t.start != o.start
            || t.length != o.length
            || t.offset != o.offset
    }

    fn moved_clip(&self, id: ClipId) -> Clip {
        Clip {
            id,
            start: self.target.start,
            length: self.target.length,
            offset: self.target.offset,
            ..self.origin.clone()
        }
        .clamp_fades()
    }

    fn into_edit(self, copy: bool, new_id: impl FnOnce() -> ClipId) -> Option<ReplaceClipEdit> {
        if !self.active || !self.changed() {
            return None;
        }
        let before = ClipPlacement {
            track: self.origin_track,
            index: self.origin_index,
            clip: self.origin.clone(),
        };
        Some(match self.zone {
            GrabZone::Body if copy => ReplaceClipEdit {
                kind: ClipEditKind::Copy,
                before: None,
                after: Some(ClipPlacement {
                    track: self.target.track,
                    index: self.target_len,
                    clip: self.moved_clip(new_id()),
                }),
                also: None,
            },
            GrabZone::Body => {
                // Der Clip verlässt seinen Platz, auf der eigenen Spur zählt er nicht mit.
                let others = self.target_len
                    - usize::from(self.target.track == self.origin_track).min(self.target_len);
                ReplaceClipEdit {
                    kind: ClipEditKind::Move,
                    after: Some(ClipPlacement {
                        track: self.target.track,
                        index: others,
                        clip: self.moved_clip(self.origin.id),
                    }),
                    before: Some(before),
                    also: None,
                }
            }
            GrabZone::LeftEdge | GrabZone::RightEdge => ReplaceClipEdit {
                kind: ClipEditKind::Resize,
                after: Some(ClipPlacement {
                    track: self.origin_track,
                    index: self.origin_index,
                    clip: self.moved_clip(self.origin.id),
                }),
                before: Some(before),
                also: None,
            },
        })
    }
}

/// Zugzustand der Ansicht: kein Zug oder genau einer.
#[derive(Clone, Debug, Default)]
pub struct DragState {
    drag: Option<ClipDrag>,
}

impl DragState {
    /// Beginnt einen Zug am Clip `clip` auf `track`. `false`, wenn es den Clip dort nicht gibt.
    pub fn begin(
        &mut self,
        project: &Project,
        track: TrackId,
        clip: ClipId,
        zone: GrabZone,
        pointer: Pointer,
    ) -> bool {
        self.drag = None;
        let Some(found) = project.track(track) else {
            return false;
        };
        let Some(index) = found.clips.iter().position(|c| c.id == clip) else {
            return false;
        };
        let Some(origin) = found.clips.get(index).cloned() else {
            return false;
        };
        let target = Preview {
            clip,
            track,
            start: origin.start,
            length: origin.length,
            offset: origin.offset,
            copy: false,
        };
        self.drag = Some(ClipDrag {
            zone,
            origin_track: track,
            origin_index: index,
            origin,
            grab_tick: if pointer.tick.is_finite() {
                pointer.tick
            } else {
                0.0
            },
            down_px: pointer.px,
            active: false,
            target,
            target_len: found.clips.len(),
        });
        true
    }

    /// Führt den Zug zum Zeigerstand nach. Ohne Zug und unterhalb der Schwelle passiert nichts.
    pub fn update(&mut self, project: &Project, snap: Snap, pointer: Pointer) {
        self.update_snapped(project, snap, Magnets::NONE, pointer);
    }

    /// Wie [`DragState::update`], zusätzlich rasten Beginn und Ende des Clips an den `magnets`
    /// (Transienten) ein. Ein Magnet in Reichweite gewinnt gegen das Raster, auch bei
    /// [`Snap::Off`].
    pub fn update_snapped(
        &mut self,
        project: &Project,
        snap: Snap,
        magnets: Magnets,
        pointer: Pointer,
    ) {
        if let Some(drag) = self.drag.as_mut() {
            drag.update(project, snap, magnets, pointer);
        }
    }

    /// Ob ein Zug läuft (auch noch unterhalb der Schwelle).
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Die Vorschau, erst wenn die Schwelle überschritten ist.
    pub fn preview(&self) -> Option<Preview> {
        self.drag.as_ref().filter(|d| d.active).map(|d| d.target)
    }

    /// Welche Greifzone der laufende Zug hat.
    pub fn zone(&self) -> Option<GrabZone> {
        self.drag.as_ref().map(|d| d.zone)
    }

    /// Bricht den Zug ab (Escape). `true`, wenn einer lief.
    pub fn cancel(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Beendet den Zug. Liefert den Edit, wenn sich etwas geändert hat. Mit `copy` (Strg beim
    /// Loslassen) entsteht beim Verschieben eine Kopie mit der Kennung aus `new_id`, das
    /// Original bleibt. `new_id` wird nur aufgerufen, wenn wirklich eine Kopie entsteht.
    pub fn finish(
        &mut self,
        copy: bool,
        new_id: impl FnOnce() -> ClipId,
    ) -> Option<ReplaceClipEdit> {
        self.drag.take()?.into_edit(copy, new_id)
    }
}

/// Ein Clip an seinem Platz: Spur, Position in der Clip Liste (höher liegt weiter oben) und der
/// Clip selbst.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPlacement {
    /// Die Spur.
    pub track: TrackId,
    /// Index in der Clip Liste der Spur.
    pub index: usize,
    /// Der Clip.
    pub clip: Clip,
}

/// Länge der kurzen Blende an einer Schnittkante (Punch, Dehnen), in Sekunden.
pub const EDGE_FADE_SECONDS: f64 = 0.005;

/// [`EDGE_FADE_SECONDS`] in Ticks ab `at`, über die Tempo Karte, mindestens 1.
pub fn edge_fade_ticks(project: &Project, at: Tick) -> Tick {
    let map = &project.tempo_map;
    let end = map.seconds_to_tick(map.tick_to_seconds(at) + EDGE_FADE_SECONDS);
    Tick(end.0.saturating_sub(at.0).max(1))
}

/// Was ein [`ReplaceClipEdit`] tut, für das Label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEditKind {
    /// Verschoben, auch auf eine andere Spur.
    Move,
    /// Länge geändert (linker oder rechter Rand).
    Resize,
    /// Gelöscht.
    Delete,
    /// Direkt hinter dem Original dupliziert.
    Duplicate,
    /// Mit Strg gezogen: Kopie an anderer Stelle.
    Copy,
    /// Per Doppelklick neu angelegt (leerer MIDI Clip).
    Create,
    /// In zwei Clips geteilt (Taste S oder Kontextmenü).
    Split,
    /// Umbenannt (Kontextmenü).
    Rename,
    /// Eigene Farbe gesetzt oder entfernt (Kontextmenü).
    Recolor,
    /// Clip Gain geändert (Griff im Clip, Zurücksetzen im Kontextmenü).
    Gain,
    /// Rückt im Edit Modus Shuffle nach, weil ein früherer Clip der Spur sich geändert hat.
    Shift,
    /// Inhalt verschoben (Strg+Alt und Ziehen), nur `offset` ändert sich.
    Slip,
    /// Ein oder Ausblendung oder Kurvenform geändert.
    Fade,
    /// Überblendung mit dem überlappenden Nachbarn.
    Crossfade,
    /// Beginn auf die nächste Rasterlinie gerückt (Audio Quantisierung der Teile).
    Quantize,
    /// An das Projekt Tempo angepasst (gedehnte Datei).
    Stretch,
    /// Auf den Takt ausgerichtet: der erste Taktanfang der Datei liegt auf einer Taktlinie.
    Align,
    /// Aus der Zwischenablage eingefügt.
    Paste,
}

/// Ersetzt einen Clip durch einen anderen: `before` fliegt raus, `after` kommt hinein. Mit nur
/// `before` ist es ein Löschen, mit nur `after` ein Anlegen. Zurücknehmen tut das Umgekehrte
/// und stellt auch die Reihenfolge in der Clip Liste wieder her.
///
/// Der Edit ändert nur das Projekt, die Engine bekommt noch keine Clips (ADR 0010).
#[derive(Clone, Debug, PartialEq)]
pub struct ReplaceClipEdit {
    /// Art der Änderung, für das Label.
    pub kind: ClipEditKind,
    /// Der Clip vor der Änderung.
    pub before: Option<ClipPlacement>,
    /// Der Clip nach der Änderung.
    pub after: Option<ClipPlacement>,
    /// Ein zweiter Clip, der mit `after` zusammen eingesetzt wird. Nur beim Teilen: `after` ist
    /// der linke Teil, `also` der rechte.
    pub also: Option<ClipPlacement>,
}

/// Obergrenze für die Schleife in [`ReplaceClipEdit::reserve_ids`].
const MAX_RESERVE: usize = 1024;

impl ReplaceClipEdit {
    /// Kennung des neu angelegten Clips bei Duplizieren und Kopieren.
    pub fn new_clip_id(&self) -> Option<ClipId> {
        match self.kind {
            ClipEditKind::Duplicate
            | ClipEditKind::Copy
            | ClipEditKind::Create
            | ClipEditKind::Paste => self.after.as_ref().map(|a| a.clip.id),
            ClipEditKind::Split => self.also.as_ref().map(|a| a.clip.id),
            _ => None,
        }
    }

    /// Sorgt dafür, dass `project.next_clip_id()` nie die Kennung des angelegten Clips
    /// vergibt. Wer den Edit von außen bekommt (die Ansicht vergibt die Kennung aus ihrer
    /// Kopie des Projekts), ruft das einmal vor dem ersten `apply_project` auf.
    pub fn reserve_ids(&self, project: &mut Project) {
        let Some(id) = self.new_clip_id() else {
            return;
        };
        for _ in 0..MAX_RESERVE {
            if project.next_clip_id() >= id {
                break;
            }
        }
    }

    /// Nimmt `remove` heraus und setzt `put` der Reihe nach ein. Fehlt eine Zielspur, bleibt alles
    /// wie es ist, damit kein Clip verloren geht.
    fn replace(
        project: &mut Project,
        remove: &[Option<&ClipPlacement>],
        put: &[Option<&ClipPlacement>],
    ) {
        if put
            .iter()
            .flatten()
            .any(|p| project.track(p.track).is_none())
        {
            return;
        }
        for r in remove.iter().flatten() {
            if let Some(track) = project.track_mut(r.track) {
                track.clips.retain(|c| c.id != r.clip.id);
            }
        }
        for p in put.iter().flatten() {
            if let Some(track) = project.track_mut(p.track) {
                track.clips.retain(|c| c.id != p.clip.id);
                let index = p.index.min(track.clips.len());
                track.clips.insert(index, p.clip.clone());
            }
        }
    }
}

impl Edit for ReplaceClipEdit {
    fn approx_bytes(&self) -> usize {
        let placements = [&self.before, &self.after, &self.also]
            .into_iter()
            .flatten();
        std::mem::size_of_val(self)
            + placements
                .map(|p| crate::history_size::clip_heap(&p.clip))
                .sum::<usize>()
    }

    fn assets(&self, out: &mut std::collections::BTreeSet<rustdaw_model::AssetId>) {
        for placement in [&self.before, &self.after, &self.also]
            .into_iter()
            .flatten()
        {
            crate::song::import::clip_assets(&placement.clip, out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        Self::replace(
            project,
            &[self.before.as_ref()],
            &[self.after.as_ref(), self.also.as_ref()],
        );
    }

    fn revert_project(&self, project: &mut Project) {
        Self::replace(
            project,
            &[self.after.as_ref(), self.also.as_ref()],
            &[self.before.as_ref()],
        );
    }

    fn label(&self) -> String {
        if self.kind == ClipEditKind::Split {
            return "Clip teilen".to_owned();
        }
        // Beim Umbenennen nennt das Label den alten Namen.
        let named = if self.kind == ClipEditKind::Rename {
            self.before.as_ref().or(self.after.as_ref())
        } else {
            self.after.as_ref().or(self.before.as_ref())
        };
        let name = named.map_or("", |p| p.clip.name.as_str());
        let what = match self.kind {
            ClipEditKind::Move => "verschieben",
            ClipEditKind::Resize => "in der Länge ändern",
            ClipEditKind::Delete => "löschen",
            ClipEditKind::Duplicate => "duplizieren",
            ClipEditKind::Copy => "kopieren",
            ClipEditKind::Create => "anlegen",
            ClipEditKind::Split => "teilen",
            ClipEditKind::Rename => "umbenennen",
            ClipEditKind::Recolor => "umfärben",
            ClipEditKind::Gain => "Gain ändern",
            ClipEditKind::Shift => "nachrücken",
            ClipEditKind::Slip => "Inhalt verschieben",
            ClipEditKind::Fade => "Blende ändern",
            ClipEditKind::Crossfade => "überblenden",
            ClipEditKind::Quantize => "quantisieren",
            ClipEditKind::Stretch => "an Projekt Tempo anpassen",
            ClipEditKind::Align => "auf Takt ausrichten",
            ClipEditKind::Paste => "einfügen",
        };
        if name.is_empty() {
            format!("Clip {what}")
        } else {
            format!("Clip {name} {what}")
        }
    }
}

/// Der Clip `clip` mit Spur und Platz in der Clip Liste.
pub(super) fn placement_of(project: &Project, clip: ClipId) -> Option<ClipPlacement> {
    project.tracks.iter().find_map(|t| {
        let index = t.clips.iter().position(|c| c.id == clip)?;
        Some(ClipPlacement {
            track: t.id,
            index,
            clip: t.clips.get(index)?.clone(),
        })
    })
}

/// Edit zum Ändern der Länge von `clip` auf `length`, wie ihn der rechte Rand in der Zeitleiste
/// erzeugt: Beginn, Offset und Inhalt (auch die Noten eines MIDI Clips) bleiben, nur die Länge
/// ändert sich. `None` wenn es den Clip nicht gibt, `length` 0 ist oder sich nichts ändert.
pub fn resize_edit(project: &Project, clip: ClipId, length: Tick) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    if length.0 == 0 || length == before.clip.length {
        return None;
    }
    let after = ClipPlacement {
        clip: Clip {
            length,
            ..before.clip.clone()
        }
        .clamp_fades(),
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Resize,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

/// Edit zum Löschen von `clip`, `None` wenn es den Clip nicht gibt.
pub fn delete_edit(project: &Project, clip: ClipId) -> Option<ReplaceClipEdit> {
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Delete,
        before: Some(placement_of(project, clip)?),
        after: None,
        also: None,
    })
}

/// Edit zum Duplizieren von `clip` direkt hinter dem Original (Beginn = Ende des Originals,
/// gleiche Spur) mit der Kennung `new_id`. `None` wenn es den Clip nicht gibt.
pub fn duplicate_edit(project: &Project, clip: ClipId, new_id: ClipId) -> Option<ReplaceClipEdit> {
    let origin = placement_of(project, clip)?;
    let len = project.track(origin.track)?.clips.len();
    let copy = Clip {
        id: new_id,
        start: origin.clip.end(),
        ..origin.clip
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Duplicate,
        before: None,
        after: Some(ClipPlacement {
            track: origin.track,
            index: len,
            clip: copy,
        }),
        also: None,
    })
}

/// Edit zum Umbenennen von `clip`. Der Name wird getrimmt. `None` bei leerem oder unverändertem
/// Namen und wenn es den Clip nicht gibt.
pub fn rename_edit(project: &Project, clip: ClipId, name: &str) -> Option<ReplaceClipEdit> {
    let name = name.trim();
    let before = placement_of(project, clip)?;
    if name.is_empty() || name == before.clip.name {
        return None;
    }
    let after = ClipPlacement {
        clip: Clip {
            name: name.to_owned(),
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Rename,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

/// Edit zum Setzen der eigenen Farbe von `clip` (`None` = wieder die Spurfarbe). `None` wenn es
/// den Clip nicht gibt oder sich die Farbe nicht ändert.
pub fn recolor_edit(
    project: &Project,
    clip: ClipId,
    color: Option<Rgb>,
) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    if color == before.clip.color {
        return None;
    }
    let after = ClipPlacement {
        clip: Clip {
            color,
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Recolor,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{HEADER_H, TRACK_ROW_H};
    use crate::timeline::geometry::{clip_rect, row_top};
    use crate::timeline::viewport::drag_snap;
    use rustdaw_model::{ClipContent, Rgb, Track};

    const ROW_H: f32 = TRACK_ROW_H;
    const M44: TimeSig = TimeSig::COMMON;

    fn audio_clip(id: u32, start: u64, length: u64, offset: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: format!("Take {id}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: rustdaw_model::AssetId(1),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        }
    }

    fn midi_clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            content: ClipContent::Midi { notes: Vec::new() },
            ..audio_clip(id, start, length, 0)
        }
    }

    /// Spur 1 Audio mit Clips 10 (3840..11520), 11 (15360..19200) und 12 (30720..38400, Offset
    /// 1920), Spur 2 Audio mit 20, Spur 3 MIDI mit 30, Spur 4 Bus.
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![
            audio_clip(10, 3840, 7680, 0),
            audio_clip(11, 15_360, 3840, 0),
            audio_clip(12, 30_720, 7680, 1920),
        ];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![audio_clip(20, 0, 3840, 0)];
        let mut c = Track::new(TrackId(3), "C", Rgb(1, 2, 3), TrackKind::Midi);
        c.clips = vec![midi_clip(30, 0, 3840)];
        let d = Track::new(TrackId(4), "D", Rgb(1, 2, 3), TrackKind::Bus);
        p.tracks = vec![a, b, c, d];
        p
    }

    fn ptr(tick: f64, track: Option<u32>) -> Pointer {
        Pointer {
            tick,
            track: track.map(TrackId),
            px: (tick as f32, 0.0),
            copy: false,
        }
    }

    /// Zug am Clip `clip` auf Spur `track`, gegriffen bei `grab` Ticks.
    fn start_drag(p: &Project, track: u32, clip: u32, zone: GrabZone, grab: f64) -> DragState {
        let mut d = DragState::default();
        assert!(d.begin(
            p,
            TrackId(track),
            ClipId(clip),
            zone,
            ptr(grab, Some(track))
        ));
        d
    }

    fn ids(p: &Project, track: u32) -> Vec<u32> {
        p.track(TrackId(track))
            .map(|t| t.clips.iter().map(|c| c.id.0).collect())
            .unwrap_or_default()
    }

    fn find(p: &Project, id: u32) -> Option<&Clip> {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == ClipId(id))
    }

    // --- Greifzonen -----------------------------------------------------------------------

    #[test]
    fn grab_zones_are_six_pixels_at_the_edges() {
        let r = Rect::new(100.0, 0.0, 200.0, 40.0);
        assert_eq!(grab_zone(r, 100.0), GrabZone::LeftEdge);
        assert_eq!(grab_zone(r, 105.9), GrabZone::LeftEdge);
        assert_eq!(grab_zone(r, 106.0), GrabZone::Body);
        assert_eq!(grab_zone(r, 200.0), GrabZone::Body);
        assert_eq!(grab_zone(r, 293.9), GrabZone::Body);
        assert_eq!(grab_zone(r, 294.0), GrabZone::RightEdge);
        assert_eq!(grab_zone(r, 299.9), GrabZone::RightEdge);
        const { assert!(EDGE_GRAB_PX == 6.0) };
    }

    #[test]
    fn narrow_clips_keep_a_body_to_grab() {
        let r = Rect::new(0.0, 0.0, 12.0, 40.0);
        assert_eq!(grab_zone(r, 1.0), GrabZone::LeftEdge);
        assert_eq!(grab_zone(r, 6.0), GrabZone::Body);
        assert_eq!(grab_zone(r, 11.0), GrabZone::RightEdge);
        // Winzig und entartet: kein Panic.
        let _ = grab_zone(Rect::new(0.0, 0.0, 0.0, 0.0), 0.0);
        let _ = grab_zone(Rect::new(0.0, 0.0, 3.0, 40.0), f32::NAN);
    }

    #[test]
    fn clip_zone_at_finds_clip_track_and_zone() {
        let p = project();
        let vp = Viewport::new(960.0, 0.025);
        let top = HEADER_H + row_top(0, ROW_H, 0.0);
        let rect = clip_rect(&p.tracks[0].clips[0], &vp, top, ROW_H);
        let y = rect.y + rect.h / 2.0;
        assert_eq!(
            clip_zone_at(&p, &vp, ROW_H, 0.0, rect.x + 1.0, y),
            Some((TrackId(1), ClipId(10), GrabZone::LeftEdge))
        );
        assert_eq!(
            clip_zone_at(&p, &vp, ROW_H, 0.0, rect.x + rect.w / 2.0, y),
            Some((TrackId(1), ClipId(10), GrabZone::Body))
        );
        assert_eq!(
            clip_zone_at(&p, &vp, ROW_H, 0.0, rect.right() - 1.0, y),
            Some((TrackId(1), ClipId(10), GrabZone::RightEdge))
        );
        assert_eq!(clip_zone_at(&p, &vp, ROW_H, 0.0, rect.x - 20.0, y), None);
        assert_eq!(clip_zone_at(&p, &vp, ROW_H, 0.0, 100.0, 3.0), None);
    }

    #[test]
    fn clip_zone_in_follows_the_given_header() {
        let p = project();
        let vp = Viewport::new(960.0, 0.025);
        let collapsed = HEADER_H - 10.0;
        let normal = HEADER_H;
        assert!(collapsed < normal);
        // Die Mitte der ersten Zeile liegt bei kleinerem Kopf höher.
        let rect = clip_rect(&p.tracks[0].clips[0], &vp, collapsed, ROW_H);
        let y = rect.y + rect.h / 2.0;
        let x = rect.x + rect.w / 2.0;
        assert_eq!(
            clip_zone_in(&p, &vp, collapsed, ROW_H, 0.0, x, y),
            Some((p.tracks[0].id, p.tracks[0].clips[0].id, GrabZone::Body))
        );
        assert_eq!(clip_zone_in(&p, &vp, normal, ROW_H, 0.0, x, y - 20.0), None);
    }

    // --- Regeln ---------------------------------------------------------------------------

    #[test]
    fn only_equal_kinds_are_compatible_and_bus_takes_nothing() {
        use TrackKind::{Audio, Bus, Midi};
        assert!(compatible(Audio, Audio));
        assert!(compatible(Midi, Midi));
        assert!(!compatible(Audio, Midi));
        assert!(!compatible(Midi, Audio));
        assert!(!compatible(Audio, Bus));
        assert!(!compatible(Bus, Bus));
    }

    #[test]
    fn min_length_is_one_snap_step_or_one_tick() {
        assert_eq!(min_length(Snap::Off, M44), Tick(1));
        assert_eq!(min_length(Snap::Bar, M44), Tick(3840));
        assert_eq!(min_length(Snap::Beat, M44), Tick(960));
        assert_eq!(min_length(Snap::Div(16), M44), Tick(240));
        assert_eq!(min_length(Snap::Triplet(8), M44), Tick(320));
        assert_eq!(min_length(Snap::Div(7), M44), Tick(1));
    }

    // --- Verschieben ----------------------------------------------------------------------

    #[test]
    fn move_snaps_the_start_with_every_snap() {
        let p = project();
        for snap in Snap::ALL {
            let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
            d.update(&p, snap, ptr(4000.0 + 1234.0, Some(1)));
            let pv = d
                .preview()
                .unwrap_or_else(|| panic!("keine Vorschau bei {snap:?}"));
            // Roher Beginn 3840 + 1234 = 5074.
            assert_eq!(pv.start, snap.snap(Tick(5074), M44), "{snap:?}");
            if let Some(step) = snap.step_ticks(M44) {
                assert_eq!(pv.start.0 % step, 0, "{snap:?}");
            } else {
                assert_eq!(pv.start, Tick(5074));
            }
            assert_eq!(pv.length, Tick(7680), "{snap:?}");
            assert_eq!(pv.offset, Tick::ZERO);
        }
    }

    #[test]
    fn move_never_goes_before_tick_zero() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(-50_000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick::ZERO));
        d.update(&p, Snap::Off, ptr(f64::NAN, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick::ZERO));
    }

    #[test]
    fn track_change_only_to_the_same_kind() {
        let p = project();
        // Audio Clip auf Spur 1: Spur 2 (Audio) ja, Spur 3 (MIDI) und 4 (Bus) nein.
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(9000.0, Some(2)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(2)));
        d.update(&p, Snap::Off, ptr(9000.0, Some(3)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(2)), "bleibt");
        d.update(&p, Snap::Off, ptr(9000.0, Some(4)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(2)));
        d.update(&p, Snap::Off, ptr(9000.0, None));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(2)));
        d.update(&p, Snap::Off, ptr(9000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(1)));
    }

    #[test]
    fn midi_clips_stay_on_midi_tracks() {
        let p = project();
        let mut d = start_drag(&p, 3, 30, GrabZone::Body, 100.0);
        d.update(&p, Snap::Off, ptr(5000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(3)));
        d.update(&p, Snap::Off, ptr(5000.0, Some(4)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(3)));
    }

    #[test]
    fn a_click_below_the_threshold_changes_nothing() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        assert!(d.is_dragging());
        let mut near = ptr(4005.0, Some(1));
        near.px = (4000.0 + DRAG_THRESHOLD_PX - 1.0, 0.0);
        d.update(&p, Snap::Off, near);
        assert_eq!(d.preview(), None);
        assert_eq!(d.finish(false, || ClipId(99)), None);
        assert!(!d.is_dragging());
    }

    #[test]
    fn the_drag_starts_after_the_threshold_and_stays_active() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(4000.0 + 50.0, Some(1)));
        assert!(d.preview().is_some());
        // Zurück an den Start: weiter aktiv, aber ohne Änderung kein Edit.
        d.update(&p, Snap::Off, ptr(4000.0, Some(1)));
        assert!(d.preview().is_some());
        assert_eq!(d.finish(false, || ClipId(99)), None);
    }

    #[test]
    fn escape_cancels_without_an_edit() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(9000.0, Some(2)));
        assert!(d.cancel());
        assert_eq!(d.preview(), None);
        assert!(!d.is_dragging());
        assert_eq!(d.finish(false, || ClipId(99)), None);
        assert!(!d.cancel(), "nichts mehr zu brechen");
        // Das Projekt wurde nie angefasst.
        assert_eq!(p, project());
    }

    #[test]
    fn begin_fails_for_a_missing_clip() {
        let p = project();
        let mut d = DragState::default();
        assert!(!d.begin(
            &p,
            TrackId(1),
            ClipId(999),
            GrabZone::Body,
            ptr(0.0, Some(1))
        ));
        // Falsche Spur zum Clip.
        assert!(!d.begin(
            &p,
            TrackId(2),
            ClipId(10),
            GrabZone::Body,
            ptr(0.0, Some(2))
        ));
        assert!(!d.is_dragging());
    }

    #[test]
    fn move_edit_goes_to_the_top_of_the_target_track() {
        let mut p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        // Auf Spur 2, dort liegt Clip 20 (0..3840): 10 überlappt ihn nach dem Verschieben.
        d.update(&p, Snap::Div(4), ptr(4000.0 - 3840.0 + 100.0, Some(2)));
        let edit = d.finish(false, || ClipId(99)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Move);
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![11, 12]);
        assert_eq!(ids(&p, 2), vec![20, 10], "der bewegte Clip liegt oben");
        assert_eq!(find(&p, 10).map(|c| c.start), Some(Tick::ZERO));
        edit.revert_project(&mut p);
        assert_eq!(p, project());
    }

    #[test]
    fn move_within_a_track_goes_on_top_and_undo_restores_the_order() {
        let mut p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Beat, ptr(4000.0 + 960.0, Some(1)));
        let edit = d.finish(false, || ClipId(99)).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![11, 12, 10]);
        assert_eq!(find(&p, 10).map(|c| c.start), Some(Tick(4800)));
        // Ein zweites Mal anwenden ändert nichts.
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![11, 12, 10]);
        edit.revert_project(&mut p);
        assert_eq!(p, project());
    }

    #[test]
    fn copy_keeps_the_original_and_takes_the_id_from_the_caller() {
        let mut p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Beat, ptr(4000.0 + 3840.0, Some(2)));
        let mut calls = 0;
        let edit = d
            .finish(true, || {
                calls += 1;
                ClipId(77)
            })
            .expect("Edit");
        assert_eq!(calls, 1);
        assert_eq!(edit.kind, ClipEditKind::Copy);
        assert_eq!(edit.new_clip_id(), Some(ClipId(77)));
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![10, 11, 12], "Original bleibt");
        assert_eq!(ids(&p, 2), vec![20, 77]);
        assert_eq!(find(&p, 77).map(|c| c.start), Some(Tick(7680)));
        assert_eq!(find(&p, 77).map(|c| c.length), Some(Tick(7680)));
        edit.revert_project(&mut p);
        assert_eq!(p, project());
    }

    #[test]
    fn copy_without_a_change_makes_no_id_and_no_edit() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(4000.0 + 50.0, Some(1)));
        d.update(&p, Snap::Off, ptr(4000.0, Some(1)));
        let mut called = false;
        let edit = d.finish(true, || {
            called = true;
            ClipId(77)
        });
        assert_eq!(edit, None);
        assert!(!called);
    }

    #[test]
    fn the_preview_marks_a_copy_while_copy_is_held() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        let mut moved = ptr(9000.0, Some(1));
        moved.copy = true;
        d.update(&p, Snap::Off, moved);
        assert_eq!(d.preview().map(|v| v.copy), Some(true));
        d.update(&p, Snap::Off, ptr(9000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.copy), Some(false));
    }

    // --- Ränder ---------------------------------------------------------------------------

    #[test]
    fn left_resize_moves_the_start_and_the_offset_so_the_content_stays() {
        let p = project();
        // Clip 12: 30720..38400, Offset 1920.
        let mut d = start_drag(&p, 1, 12, GrabZone::LeftEdge, 30_720.0);
        d.update(&p, Snap::Div(4), ptr(30_720.0 + 960.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        assert_eq!(pv.start, Tick(31_680));
        assert_eq!(pv.length, Tick(6720));
        assert_eq!(pv.offset, Tick(2880));
        // Ende und Inhalt stehen: start - offset und end bleiben.
        assert_eq!(pv.start.0 + pv.length.0, 38_400);
        assert_eq!(pv.start.0 - pv.offset.0, 30_720 - 1920);
        // Nach links verlängern holt Material zurück.
        d.update(&p, Snap::Div(4), ptr(30_720.0 - 960.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        assert_eq!(
            (pv.start, pv.length, pv.offset),
            (Tick(29_760), Tick(8640), Tick(960))
        );
    }

    #[test]
    fn left_resize_cannot_reach_before_the_start_of_the_material() {
        let p = project();
        let mut d = start_drag(&p, 1, 12, GrabZone::LeftEdge, 30_720.0);
        d.update(&p, Snap::Off, ptr(-9999.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        assert_eq!(pv.offset, Tick::ZERO);
        assert_eq!(pv.start, Tick(30_720 - 1920));
        assert_eq!(pv.start.0 + pv.length.0, 38_400);
        // Clip ohne Offset: der Beginn kann nicht nach links.
        let mut d = start_drag(&p, 1, 10, GrabZone::LeftEdge, 3840.0);
        d.update(&p, Snap::Off, ptr(1000.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        assert_eq!((pv.start, pv.offset), (Tick(3840), Tick::ZERO));
    }

    #[test]
    fn left_resize_keeps_the_minimum_length() {
        let p = project();
        for snap in Snap::ALL {
            let min = min_length(snap, M44);
            let mut d = start_drag(&p, 1, 12, GrabZone::LeftEdge, 30_720.0);
            d.update(&p, snap, ptr(1_000_000.0, Some(1)));
            let pv = d.preview().expect("Vorschau");
            assert_eq!(pv.length, min, "{snap:?}");
            assert_eq!(pv.start.0 + pv.length.0, 38_400, "{snap:?}");
        }
    }

    #[test]
    fn right_resize_changes_only_the_length_and_snaps_the_end() {
        let p = project();
        // Clip 10: 3840..11520.
        let mut d = start_drag(&p, 1, 10, GrabZone::RightEdge, 11_520.0);
        d.update(&p, Snap::Div(4), ptr(11_520.0 + 1000.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        // Rohes Ende 12520, eingerastet 12480.
        assert_eq!(
            (pv.start, pv.length, pv.offset),
            (Tick(3840), Tick(8640), Tick::ZERO)
        );
        // Der Spurwechsel gilt nur beim Verschieben.
        d.update(&p, Snap::Div(4), ptr(11_520.0 + 1000.0, Some(2)));
        assert_eq!(d.preview().map(|v| v.track), Some(TrackId(1)));
    }

    #[test]
    fn right_resize_keeps_the_minimum_length_with_every_snap() {
        let p = project();
        for snap in Snap::ALL {
            let min = min_length(snap, M44);
            let mut d = start_drag(&p, 1, 10, GrabZone::RightEdge, 11_520.0);
            d.update(&p, snap, ptr(-5000.0, Some(1)));
            let pv = d.preview().expect("Vorschau");
            assert_eq!(pv.length, min, "{snap:?}");
            assert_eq!(pv.start, Tick(3840));
        }
    }

    #[test]
    fn resize_edit_replaces_in_place_and_undo_restores() {
        let mut p = project();
        let mut d = start_drag(&p, 1, 11, GrabZone::RightEdge, 19_200.0);
        d.update(&p, Snap::Beat, ptr(19_200.0 + 1920.0, Some(1)));
        let edit = d.finish(false, || ClipId(99)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Resize);
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![10, 11, 12], "bleibt an seinem Platz");
        assert_eq!(find(&p, 11).map(|c| c.length), Some(Tick(5760)));
        edit.revert_project(&mut p);
        assert_eq!(p, project());
    }

    // --- Löschen und Duplizieren ----------------------------------------------------------

    #[test]
    fn delete_removes_the_clip_and_undo_puts_it_back_in_place() {
        let mut p = project();
        let edit = delete_edit(&p, ClipId(11)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Delete);
        edit.apply_project(&mut p);
        assert_eq!(ids(&p, 1), vec![10, 12]);
        edit.revert_project(&mut p);
        assert_eq!(p, project());
        assert_eq!(delete_edit(&p, ClipId(999)), None);
    }

    #[test]
    fn duplicate_lands_directly_behind_the_original_with_a_new_id() {
        let mut p = project();
        let new_id = p.next_clip_id();
        let edit = duplicate_edit(&p, ClipId(10), new_id).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Duplicate);
        assert_eq!(edit.new_clip_id(), Some(new_id));
        edit.apply_project(&mut p);
        let copy = find(&p, new_id.0).expect("Kopie");
        assert_eq!(copy.start, Tick(11_520), "direkt hinter dem Original");
        assert_eq!((copy.length, copy.offset), (Tick(7680), Tick::ZERO));
        assert_eq!(ids(&p, 1).last(), Some(&new_id.0), "oben");
        assert_eq!(find(&p, 10).map(|c| c.start), Some(Tick(3840)));
        assert_ne!(new_id, ClipId(10));
        edit.revert_project(&mut p);
        assert_eq!(ids(&p, 1), vec![10, 11, 12]);
        assert_eq!(duplicate_edit(&p, ClipId(999), ClipId(5)), None);
    }

    #[test]
    fn reserve_ids_keeps_the_counter_ahead_of_a_foreign_id() {
        let mut p = project();
        // Die Ansicht hat aus ihrer Kopie ClipId(0) vergeben, das Projekt der Seite zählt noch
        // bei 0.
        let edit = duplicate_edit(&p, ClipId(10), ClipId(0)).expect("Edit");
        edit.reserve_ids(&mut p);
        assert!(p.next_clip_id() > ClipId(0));
        // Ohne neue Kennung (Verschieben) passiert nichts.
        let mv = delete_edit(&p, ClipId(10)).expect("Edit");
        let mut q = project();
        mv.reserve_ids(&mut q);
        assert_eq!(q.next_clip_id(), ClipId(0));
    }

    #[test]
    fn edits_leave_the_project_alone_when_the_target_track_is_gone() {
        let mut p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(9000.0, Some(2)));
        let edit = d.finish(false, || ClipId(99)).expect("Edit");
        p.tracks.retain(|t| t.id != TrackId(2));
        let before = p.clone();
        edit.apply_project(&mut p);
        assert_eq!(p, before, "der Clip geht nicht verloren");
    }

    #[test]
    fn labels_are_german_and_name_the_clip() {
        let p = project();
        assert_eq!(
            delete_edit(&p, ClipId(10)).map(|e| e.label()),
            Some("Clip Take 10 löschen".to_owned())
        );
        assert_eq!(
            duplicate_edit(&p, ClipId(10), ClipId(5)).map(|e| e.label()),
            Some("Clip Take 10 duplizieren".to_owned())
        );
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(9000.0, Some(1)));
        assert_eq!(
            d.finish(false, || ClipId(9)).map(|e| e.label()),
            Some("Clip Take 10 verschieben".to_owned())
        );
        let mut d = start_drag(&p, 1, 10, GrabZone::RightEdge, 11_520.0);
        d.update(&p, Snap::Off, ptr(12_000.0, Some(1)));
        assert_eq!(
            d.finish(false, || ClipId(9)).map(|e| e.label()),
            Some("Clip Take 10 in der Länge ändern".to_owned())
        );
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, Snap::Off, ptr(9000.0, Some(1)));
        assert_eq!(
            d.finish(true, || ClipId(9)).map(|e| e.label()),
            Some("Clip Take 10 kopieren".to_owned())
        );
        // Ohne Namen: nur "Clip".
        let mut q = project();
        if let Some(c) = q.tracks[0].clips.first_mut() {
            c.name.clear();
        }
        assert_eq!(
            delete_edit(&q, ClipId(10)).map(|e| e.label()),
            Some("Clip löschen".to_owned())
        );
    }

    #[test]
    fn resize_edit_changes_only_the_length_and_keeps_the_notes() {
        let mut p = project();
        let note = rustdaw_model::Note {
            start: Tick(3000),
            length: Tick(500),
            pitch: 60,
            velocity: 90,
        };
        if let Some(c) = p.track_mut(TrackId(3)).and_then(|t| t.clips.first_mut()) {
            c.content = ClipContent::Midi { notes: vec![note] };
        }
        let edit = resize_edit(&p, ClipId(30), Tick(1920)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Resize);
        let before = p.clone();
        edit.apply_project(&mut p);
        let clip = p
            .track(TrackId(3))
            .and_then(|t| t.clips.first())
            .expect("Clip");
        assert_eq!(clip.length, Tick(1920));
        assert_eq!(clip.start, Tick(0));
        assert_eq!(
            clip.content,
            ClipContent::Midi { notes: vec![note] },
            "Noten bleiben"
        );
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        assert_eq!(edit.label(), "Clip Take 30 in der Länge ändern");
    }

    #[test]
    fn resize_edit_refuses_noops() {
        let p = project();
        assert!(
            resize_edit(&p, ClipId(30), Tick(3840)).is_none(),
            "gleiche Länge"
        );
        assert!(resize_edit(&p, ClipId(30), Tick(0)).is_none());
        assert!(resize_edit(&p, ClipId(999), Tick(100)).is_none());
    }

    // --- Alt: freier Zug --------------------------------------------------------------------

    #[test]
    fn alt_moves_the_start_by_single_ticks_with_every_snap() {
        let p = project();
        for snap in Snap::ALL {
            let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
            d.update(&p, drag_snap(snap, true), ptr(4000.0 + 1234.0, Some(1)));
            let pv = d.preview().expect("Vorschau");
            assert_eq!(pv.start, Tick(5074), "{snap:?}");
            assert_eq!(pv.length, Tick(7680), "{snap:?}");
            // Ohne Alt rastet derselbe Zug wie bisher.
            let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
            d.update(&p, drag_snap(snap, false), ptr(4000.0 + 1234.0, Some(1)));
            assert_eq!(
                d.preview().map(|v| v.start),
                Some(snap.snap(Tick(5074), M44)),
                "{snap:?}"
            );
        }
    }

    // --- Einrasten an Transienten ----------------------------------------------------------

    fn magnets_at(ticks: &[u64]) -> super::super::transients::TransientMap {
        super::super::transients::TransientMap::from_clips(std::collections::HashMap::from([(
            ClipId(99),
            ticks.iter().map(|t| Tick(*t)).collect(),
        )]))
    }

    #[test]
    fn a_moved_clip_start_snaps_to_a_transient_instead_of_the_grid() {
        let p = project();
        let map = magnets_at(&[5000]);
        // Clip 10 beginnt bei 3840, roher Beginn 4990, das Raster (Viertel) wäre 4800.
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update_snapped(&p, Snap::Div(4), map.magnets(20), ptr(5150.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick(5000)));
        // Auch ohne Raster.
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update_snapped(&p, Snap::Off, map.magnets(20), ptr(5150.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick(5000)));
    }

    #[test]
    fn a_moved_clip_end_snaps_to_a_transient_too() {
        let p = project();
        let map = magnets_at(&[12_000]);
        // Länge 7680: roher Beginn 4330 gibt das Ende 12010.
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update_snapped(&p, Snap::Off, map.magnets(20), ptr(4490.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick(4320)));
    }

    #[test]
    fn out_of_reach_transients_leave_the_grid_snap_alone() {
        let p = project();
        let map = magnets_at(&[5000]);
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update_snapped(&p, Snap::Div(4), map.magnets(5), ptr(5150.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick(4800)));
        let mut plain = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        plain.update(&p, Snap::Div(4), ptr(5150.0, Some(1)));
        assert_eq!(plain.preview(), d.preview());
    }

    #[test]
    fn resized_edges_snap_to_transients() {
        let p = project();
        let map = magnets_at(&[5000, 12_000]);
        let mut d = start_drag(&p, 1, 10, GrabZone::LeftEdge, 3840.0);
        d.update_snapped(
            &p,
            Snap::Off,
            map.magnets(20),
            ptr(3840.0 + 1170.0, Some(1)),
        );
        let pv = d.preview().expect("Vorschau");
        assert_eq!(
            (pv.start, pv.length, pv.offset),
            (Tick(5000), Tick(6520), Tick(1160))
        );
        let mut d = start_drag(&p, 1, 10, GrabZone::RightEdge, 11_520.0);
        d.update_snapped(
            &p,
            Snap::Off,
            map.magnets(20),
            ptr(11_520.0 + 470.0, Some(1)),
        );
        assert_eq!(d.preview().map(|v| v.length), Some(Tick(8160)));
    }

    #[test]
    fn alt_move_never_goes_before_tick_zero() {
        let p = project();
        let mut d = start_drag(&p, 1, 10, GrabZone::Body, 4000.0);
        d.update(&p, drag_snap(Snap::Bar, true), ptr(-50_000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.start), Some(Tick::ZERO));
    }

    #[test]
    fn alt_right_resize_ends_on_the_exact_tick() {
        let p = project();
        let free = drag_snap(Snap::Div(4), true);
        let mut d = start_drag(&p, 1, 10, GrabZone::RightEdge, 11_520.0);
        d.update(&p, free, ptr(11_520.0 + 1000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.length), Some(Tick(8680)));
        // Mindestlänge ist ein Tick.
        d.update(&p, free, ptr(-5000.0, Some(1)));
        assert_eq!(d.preview().map(|v| v.length), Some(Tick(1)));
    }

    #[test]
    fn alt_left_resize_starts_on_the_exact_tick_and_keeps_the_content() {
        let p = project();
        // Clip 12: 30720..38400, Offset 1920.
        let free = drag_snap(Snap::Div(4), true);
        let mut d = start_drag(&p, 1, 12, GrabZone::LeftEdge, 30_720.0);
        d.update(&p, free, ptr(30_720.0 + 1001.0, Some(1)));
        let pv = d.preview().expect("Vorschau");
        assert_eq!(
            (pv.start, pv.length, pv.offset),
            (Tick(31_721), Tick(6679), Tick(2921))
        );
    }

    #[test]
    fn rename_trims_and_undo_restores_the_name() {
        let mut p = project();
        let before = p.clone();
        let edit = rename_edit(&p, ClipId(10), "  Intro ").expect("Edit");
        assert_eq!(edit.label(), "Clip Take 10 umbenennen");
        edit.apply_project(&mut p);
        assert_eq!(find(&p, 10).map(|c| c.name.as_str()), Some("Intro"));
        edit.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn rename_refuses_noops() {
        let p = project();
        assert_eq!(rename_edit(&p, ClipId(10), "Take 10"), None);
        assert_eq!(rename_edit(&p, ClipId(10), "   "), None);
        assert_eq!(rename_edit(&p, ClipId(99), "X"), None);
    }

    #[test]
    fn recolor_sets_and_clears_the_own_colour() {
        let mut p = project();
        let before = p.clone();
        let edit = recolor_edit(&p, ClipId(10), Some(Rgb(9, 8, 7))).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(find(&p, 10).and_then(|c| c.color), Some(Rgb(9, 8, 7)));
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        assert_eq!(recolor_edit(&p, ClipId(10), None), None);
        assert_eq!(recolor_edit(&p, ClipId(99), Some(Rgb(1, 1, 1))), None);
        let back = recolor_edit(&p, ClipId(10), Some(Rgb(9, 8, 7))).expect("Edit");
        back.apply_project(&mut p);
        let clear = recolor_edit(&p, ClipId(10), None).expect("Edit");
        clear.apply_project(&mut p);
        assert_eq!(find(&p, 10).and_then(|c| c.color), None);
    }
}
