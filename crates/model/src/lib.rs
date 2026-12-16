//! Projektdaten, Parameter und IDs: das gemeinsame Gedächtnis von Oberfläche und Engine.
//!
//! Dieses Crate hängt von nichts anderem im Workspace ab. `rustdaw-protocol`, die Engine
//! und die Oberfläche bauen darauf auf. Änderungen brauchen die Zustimmung beider Personen.
//!
//! * [`TrackId`] und [`ParamId`] sind kleine, kopierbare Kennungen.
//! * [`ParamDescriptor`] beschreibt einen Parameter (Bereich, Einheit, Kurve, Standardwert).
//!   Er besitzt Strings und gehört deshalb nie in den Audio Thread.

#![deny(missing_docs)]

mod id;
mod param;

pub use id::{ParamId, TrackId};
pub use param::{Curve, ParamDescriptor, ParamError, Unit};
