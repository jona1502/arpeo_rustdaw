//! Zwischenablage der Zeitleiste: Strg+C, Strg+X, Strg+V, siehe
//! [`crate::timeline::clipboard`].

use std::collections::BTreeSet;

use gpui::Context;
use rustdaw_model::{AssetId, ClipId, TrackId};

use super::TimelineView;
use crate::timeline::clipboard::Clipboard;

impl TimelineView {
    /// Wählt genau die Clips `ids` und meldet den Hauptclip.
    pub fn select_clips(&mut self, ids: &[ClipId], cx: &mut Context<Self>) {
        self.selection.apply_hits(ids, false);
        self.emit_primary(cx);
        cx.notify();
    }

    /// Kopiert die gewählten Clips. Ohne Auswahl bleibt die Zwischenablage wie sie ist.
    pub fn copy_selection(&mut self) {
        let ids = self.selection.ids().to_vec();
        self.copy_to_clipboard(&ids);
    }

    pub(super) fn copy_to_clipboard(&mut self, ids: &[ClipId]) {
        if !ids.is_empty() {
            self.clipboard = Clipboard::copy(&self.project, ids);
        }
    }

    /// Schneidet die gewählten Clips aus: Kopieren und Löschen als ein Undo Schritt.
    pub fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        self.copy_selection();
        self.delete_selected_clips(cx);
    }

    /// Schneidet `ids` aus, für das Kontextmenü eines nicht gewählten Clips.
    pub(super) fn cut_clip(&mut self, id: ClipId, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        self.copy_to_clipboard(&[id]);
        self.delete_clip(id, cx);
    }

    /// Fügt die Zwischenablage am Abspielkopf ein, die oberste Quellspur auf `track`. Danach
    /// sind die neuen Clips gewählt. Gibt die Zahl der Clips zurück, die nicht gepasst haben.
    pub fn paste_clipboard(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) -> usize {
        if self.drag.is_dragging() {
            return 0;
        }
        // Die Kennungen kommen von einer Kopie des Zählers, `emit_group_edit` zieht ihn nach.
        let mut counter = (*self.project).clone();
        let paste = self
            .clipboard
            .paste(&self.project, self.playhead, self.snap, track, || {
                counter.next_clip_id()
            });
        if let Some(edit) = paste.edit {
            let ids = edit.new_clip_ids();
            self.emit_group_edit(edit, cx);
            self.select_clips(&ids, cx);
        }
        paste.skipped
    }

    /// Trägt die Dateien der Zwischenablage in `out` ein: sie dürfen beim Aufräumen nicht
    /// verschwinden, auch wenn kein Clip und kein Undo Schritt sie mehr nutzt.
    pub fn clipboard_assets(&self, out: &mut BTreeSet<AssetId>) {
        self.clipboard.assets(out);
    }
}
