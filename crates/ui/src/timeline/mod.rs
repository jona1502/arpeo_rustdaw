//! Zeitleiste der Song Seite.
//!
//! Bausteine für die Song Seite:
//!
//! * [`view::TimelineView`] ist die Zeitleiste rechts (Lineal, Sektionen, Spurzeilen),
//!   sie meldet [`view::TimelineEvent`]s.
//! * [`toolstrip::Toolstrip`] ist die Werkzeugleiste, sie meldet [`toolstrip::ToolstripEvent`]s,
//!   die die Seite mit [`view::TimelineView::handle_toolstrip`] weitergibt.
//! * Der Rest ist Logik ohne gpui: [`viewport`], [`geometry`], [`input`], [`peaks`], [`edit`]
//!   (Clips ziehen, kürzen, löschen, duplizieren), [`editmode`] mit [`shuffle`], [`spot`] und
//!   [`slip`] (Edit Modi und Inhalt verschieben).

pub mod actions;
pub mod arrange;
pub mod autolane;
pub mod autolane_edit;
pub mod autorec;
pub mod canvas;
pub mod chordlane;
pub mod chordtrack;
pub mod clipboard;
pub mod edit;
pub mod editmode;
pub mod eraser;
pub mod fade;
pub mod fit;
pub mod fixture;
pub mod follow;
pub mod gain;
pub mod geometry;
pub mod group;
pub mod input;
pub mod lane_target;
pub mod livetake;
pub mod loading;
pub mod looprange;
pub mod lru;
pub mod markers;
pub mod new_clip;
pub mod overview;
pub mod overview_strip;
pub mod peaks;
pub mod plugin_params;
pub mod rows;
pub mod scissors;
pub mod sectionedit;
pub mod selection;
pub mod shuffle;
pub mod slip;
pub mod split;
pub mod spot;
pub mod stretch;
pub mod takelane;
pub mod tempolane;
pub mod toolstrip;
pub mod transients;
pub mod view;
pub mod viewport;
pub mod wave_cache;
