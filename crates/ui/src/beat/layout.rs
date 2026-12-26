//! Maße der Beat Seite: Zeitleiste oben, Seitenleiste und Editor unten.

/// Breite der Seitenleiste mit Samples und Pattern Pool.
pub const SIDEBAR_W: f32 = 212.0;
/// Höhe der Zeitleiste im kleinsten Fenster: Werkzeugleiste, Kopf, Übersicht und eine Spurzeile.
/// Mehr Platz teilt sie sich zur Hälfte mit dem Editor, bei weniger schrumpfen beide.
pub const TIMELINE_H: f32 = 280.0;
/// Höhe des Editors im kleinsten Fenster, siehe [`TIMELINE_H`].
pub const EDITOR_H: f32 = 190.0;
/// Höhe der Reiterleiste des Editors (Steps, Piano Roll, Clips, Devices).
pub const EDITOR_TABS_H: f32 = 44.0;
