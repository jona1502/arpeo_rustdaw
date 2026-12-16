//! Projektdaten, Parameter und IDs: das gemeinsame Gedächtnis von Oberfläche und Engine.
//!
//! Dieses Crate hängt von nichts anderem im Workspace ab. `rustdaw-protocol`, die Engine
//! und die Oberfläche bauen darauf auf. Änderungen brauchen die Zustimmung beider Personen.
//!
//! * [`TrackId`] und [`ParamId`] sind kleine, kopierbare Kennungen.
//! * [`ParamDescriptor`] beschreibt einen Parameter (Bereich, Einheit, Kurve, Standardwert).
//!   Er besitzt Strings und gehört deshalb nie in den Audio Thread.
//! * [`Tick`], [`TimeSig`] und [`TempoMap`] bilden die Zeitbasis des Songs (960 Ticks pro
//!   Viertelnote) und rechnen in Sekunden und Takt und Zählzeit um.

#![deny(missing_docs)]

mod id;
mod param;
mod time;

pub use id::{ParamId, TrackId};
pub use param::{Curve, ParamDescriptor, ParamError, Unit};
pub use time::{
    BarBeat, DEFAULT_BPM, MAX_BPM, MIN_BPM, PPQ, TempoMap, TempoPoint, Tick, TimeSig,
    TimeSigChange, TimeSigError,
};
