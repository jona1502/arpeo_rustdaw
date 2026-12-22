//! Kopieren, Ausschneiden und Einfügen von Clips auf der Song Seite. Die Zwischenablage liegt in
//! der Zeitleiste, die Seite kennt die gewählte Spur und die Statuszeile.

use std::collections::BTreeSet;

use gpui::{App, Context, Div, InteractiveElement};
use rustdaw_model::AssetId;

use super::{SongEvent, SongPage};
use crate::timeline::actions::{CopyClips, CutClips, PasteClips};
use crate::timeline::clipboard::skipped_status;

impl SongPage {
    /// Kopiert die gewählten Clips.
    pub fn copy_clips(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, _| timeline.copy_selection());
    }

    /// Schneidet die gewählten Clips aus (ein Undo Schritt).
    pub fn cut_clips(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.cut_selection(cx));
    }

    /// Fügt die kopierten Clips am Abspielkopf ein, bei gewählter Spur ab dieser. Was nicht
    /// passt, meldet die Statuszeile.
    pub fn paste_clips(&mut self, cx: &mut Context<Self>) {
        let track = self.selected_track();
        let skipped = self
            .timeline
            .update(cx, |timeline, cx| timeline.paste_clipboard(track, cx));
        if let Some(text) = skipped_status(skipped) {
            cx.emit(SongEvent::Status(text));
        }
    }

    /// Die Dateien der Zwischenablage, für das Aufräumen der Asset Tabelle.
    pub fn clipboard_assets(&self, out: &mut BTreeSet<AssetId>, cx: &App) {
        self.timeline.read(cx).clipboard_assets(out);
    }

    /// Hängt die Aktionen der Zwischenablage an das Element der Seite.
    pub(super) fn clipboard_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|page, _: &CopyClips, _, cx| page.copy_clips(cx)))
            .on_action(cx.listener(|page, _: &CutClips, _, cx| page.cut_clips(cx)))
            .on_action(cx.listener(|page, _: &PasteClips, _, cx| page.paste_clips(cx)))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{Entity, TestAppContext, VisualTestContext};
    use rustdaw_model::{Project, TrackKind};

    use super::super::SongEvent;
    use super::*;
    use crate::song::demo::demo_project;
    use crate::theme::Theme;

    type Events = Rc<RefCell<Vec<SongEvent>>>;

    fn page(cx: &mut TestAppContext) -> (Entity<SongPage>, &mut VisualTestContext, Events) {
        cx.update(|cx| {
            crate::timeline::actions::bind_keys(cx);
            crate::song::track_actions::bind_keys(cx);
        });
        let events = Events::default();
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &SongEvent, _| {
                sink.borrow_mut().push(event.clone())
            })
            .detach();
        });
        (page, cx, events)
    }

    fn clip_count(project: &Project) -> usize {
        project.tracks.iter().map(|t| t.clips.len()).sum()
    }

    fn count(page: &Entity<SongPage>, cx: &mut VisualTestContext) -> usize {
        page.read_with(cx, |p, _| clip_count(p.project()))
    }

    /// Gibt der Spurliste den Fokus und wählt den ersten Clip der ersten belegten Spur.
    fn select_first_clip(page: &Entity<SongPage>, cx: &mut VisualTestContext) {
        page.update_in(cx, |p, window, cx| {
            let id = p
                .project()
                .tracks
                .iter()
                .find_map(|t| t.clips.first())
                .map(|c| c.id)
                .expect("Clip");
            p.timeline
                .update(cx, |timeline, cx| timeline.select_clips(&[id], cx));
            p.focus_list(window, cx);
        });
        cx.run_until_parked();
    }

    fn edits(events: &Events) -> usize {
        events
            .borrow()
            .iter()
            .filter(|e| matches!(e, SongEvent::ClipEdit(_) | SongEvent::ClipGroupEdit(_)))
            .count()
    }

    #[gpui::test]
    fn copy_and_paste_keys_add_one_clip_in_one_step(cx: &mut TestAppContext) {
        let (page, cx, events) = page(cx);
        let before = count(&page, cx);
        select_first_clip(&page, cx);
        cx.simulate_keystrokes("ctrl-c ctrl-v");
        assert_eq!(count(&page, cx), before + 1);
        assert_eq!(edits(&events), 1);
    }

    #[gpui::test]
    fn cut_removes_in_one_step_and_paste_brings_the_clip_back(cx: &mut TestAppContext) {
        let (page, cx, events) = page(cx);
        let before = count(&page, cx);
        select_first_clip(&page, cx);
        cx.simulate_keystrokes("ctrl-x");
        assert_eq!(count(&page, cx), before - 1);
        assert_eq!(edits(&events), 1);
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(count(&page, cx), before);
    }

    #[gpui::test]
    fn paste_with_an_empty_clipboard_does_nothing(cx: &mut TestAppContext) {
        let (page, cx, events) = page(cx);
        let before = count(&page, cx);
        select_first_clip(&page, cx);
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(count(&page, cx), before);
        assert!(events.borrow().is_empty());
    }

    #[gpui::test]
    fn paste_on_a_track_of_the_other_kind_reports_it(cx: &mut TestAppContext) {
        let (page, cx, events) = page(cx);
        select_first_clip(&page, cx);
        cx.simulate_keystrokes("ctrl-c");
        let before = count(&page, cx);
        page.update(cx, |p, cx| {
            let tracks = &p.project().tracks;
            let kind = tracks
                .iter()
                .find(|t| !t.clips.is_empty())
                .map(|t| t.kind)
                .expect("Spur");
            let other = if kind == TrackKind::Audio {
                TrackKind::Midi
            } else {
                TrackKind::Audio
            };
            let target = tracks.iter().find(|t| t.kind == other).map(|t| t.id);
            p.select_track(target, cx);
        });
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(count(&page, cx), before);
        assert!(
            events
                .borrow()
                .iter()
                .any(|e| matches!(e, SongEvent::Status(_)))
        );
    }

    #[gpui::test]
    fn the_keys_stay_text_keys_while_renaming_a_track(cx: &mut TestAppContext) {
        let (page, cx, events) = page(cx);
        let before = count(&page, cx);
        select_first_clip(&page, cx);
        let track = page.read_with(cx, |p, _| p.project().tracks[0].id);
        page.update(cx, |p, cx| p.begin_rename(track, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-x");
        assert_eq!(count(&page, cx), before);
        assert_eq!(edits(&events), 0);
    }
}
