//! Projektdaten, Parameter und IDs: das gemeinsame Gedächtnis von Oberfläche und Engine.
//!
//! Dieses Crate hängt von nichts anderem im Workspace ab, von außen nur von `serde`. `rustdaw-protocol`, die Engine
//! und die Oberfläche bauen darauf auf. Änderungen brauchen die Zustimmung beider Personen.
//!
//! * [`TrackId`] und [`ParamId`] sind kleine, kopierbare Kennungen.
//! * [`ParamDescriptor`] beschreibt einen Parameter (Bereich, Einheit, Kurve, Standardwert).
//!   Er besitzt Strings und gehört deshalb nie in den Audio Thread.
//! * [`Tick`], [`TimeSig`] und [`TempoMap`] bilden die Zeitbasis des Songs (960 Ticks pro
//!   Viertelnote) und rechnen in Sekunden und Takt und Zählzeit um.
//! * [`Project`] sammelt Tempo Karte, [`Track`]s mit [`Clip`]s, Abschnitte und Akkorde, so wie
//!   die Song Seite sie zeigt. Reine Daten, nur zur Anzeige und Bearbeitung in der Oberfläche.
//! * [`ProjectDocument`] ist der Inhalt einer Projektdatei (ADR 0056).
//! * Unterspuren ([`Track::parent`]) laufen durch die Kette ihrer Hauptspur (ADR 0096).
//! * [`Project::track_rows`] sagt, welche Spur in welcher nummerierten Zeile steht.

#![deny(missing_docs)]

mod arrange;
mod automation;
mod base64;
mod cable;
mod check;
mod chord;
mod clip;
mod clip_edit;
mod document;
mod frozen;
mod id;
mod input;
mod instrument;
mod layer;
mod marker;
mod pad;
mod param;
mod project;
mod route;
mod row;
mod serde_util;
mod take;
mod time;
mod track;
mod warp;

pub use arrange::{MoveMode, SectionMove, Timeline, TrackTimeline};
pub use automation::{AutoLane, AutoMode, AutoPoint, AutoTarget, LaneId, PointCurve};
pub use cable::{PLUGIN_OUTPUTS, PluginCables};
pub use check::{MAX_ID, MAX_TICK, ProjectError, Repair};
pub use chord::{ChordEvent, ChordSym, KeyChange, KeyMode};
pub use clip::{Clip, ClipContent, FadeCurve, Fades, MAX_TRANSPOSE_CENTS, Note};
pub use document::{AssetEntry, BeatRow, InsertValues, PluginState, ProjectDocument, StateBlob};
pub use frozen::FrozenTrack;
pub use id::{
    AssetId, ChordId, ClipId, MarkerId, PadId, ParamId, SectionId, TakeGroupId, TakeId, TrackId,
};
pub use input::InputChannels;
pub use instrument::{Instrument, InstrumentKind};
pub use layer::ParentError;
pub use marker::{Marker, Markers, next_marker_name};
pub use pad::{PadItem, ScratchPad};
pub use param::{Curve, ParamDescriptor, ParamError, Unit};
pub use project::{Project, Section};
pub use route::RouteError;
pub use row::{MAX_ROW, RowChange};
pub use take::{CompSegment, Take, TakeGroup};
pub use time::{
    BarBeat, DEFAULT_BPM, MAX_BPM, MIN_BPM, PPQ, TempoCurve, TempoMap, TempoPoint, Tick, TimeSig,
    TimeSigChange, TimeSigError,
};
pub use track::{INSERT_SLOTS, PluginRef, Rgb, SEND_SLOTS, Send, Slot, Track, TrackKind};
pub use warp::{Warp, WarpMarker, WarpQuality, source_at};
