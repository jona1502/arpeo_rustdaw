//! Effektketten in der Shell (ADR 0073): Liste öffnen, laden als ein Undo Schritt, speichern und
//! löschen. Die Aufträge an die Ablage laufen in derselben Reihe wie die der Presets.

use gpui::{Anchor, AnyElement, Pixels, Point, WeakEntity, anchored};

use super::presets::Job;
use super::*;
use crate::fx_chains::{self, Chain, LoadChainEdit, factory};
use crate::fx_presets::{MemoryStore, PresetStore};
use crate::popup::preset_panel::{Choice, PanelContent, PresetPanel, PresetPanelEvent, Question};

type ChainPanel = PresetPanel<Chain>;

/// Was die Shell zu den Ketten hält.
pub(super) struct ChainHost {
    store: Arc<dyn PresetStore<Chain>>,
    /// Vorgemerkt bis zum nächsten Zeichnen, dort gibt es das gpui Fenster.
    request: Option<(InsertOwner, Point<Pixels>)>,
    open: Option<OpenChains>,
}

struct OpenChains {
    owner: InsertOwner,
    at: Point<Pixels>,
    panel: Entity<ChainPanel>,
    _subscription: Subscription,
}

impl Default for ChainHost {
    fn default() -> Self {
        Self {
            store: Arc::new(MemoryStore::default()),
            request: None,
            open: None,
        }
    }
}

impl Shell {
    /// Setzt die Ablage der eigenen Ketten.
    pub fn set_chain_store(&mut self, store: Arc<dyn PresetStore<Chain>>) {
        self.chains.store = store;
    }

    /// Zeile "Ketten" im Menü eines Platzes: die Liste erscheint mit dem nächsten Zeichnen.
    pub(super) fn request_chains(
        &mut self,
        owner: InsertOwner,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.chains.request = Some((owner, at));
        cx.notify();
    }

    /// Öffnet eine vorgemerkte Liste, schließt die einer verschwundenen Spur und liefert, was zu
    /// zeichnen ist.
    pub(super) fn chains_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some((owner, at)) = self.chains.request.take() {
            self.open_chains(owner, at, window, cx);
        }
        let owner = self.chains.open.as_ref()?.owner;
        if fx_chains::owner_name(self.song_page.read(cx).project(), owner).is_none() {
            self.close_chains(window, cx);
        }
        let open = self.chains.open.as_ref()?;
        let theme = self.theme;
        open.panel.update(cx, |p, cx| p.set_theme(&theme, cx));
        let list = div()
            .on_mouse_down_out(cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                shell.close_chains(window, cx);
            }))
            .child(open.panel.clone());
        Some(
            deferred(
                anchored()
                    .position(open.at)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(list),
            )
            .with_priority(5)
            .into_any_element(),
        )
    }

    fn open_chains(
        &mut self,
        owner: InsertOwner,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chains(window, cx);
        let project = self.song_page.read(cx).project();
        let Some(name) = fx_chains::owner_name(project, owner) else {
            return;
        };
        let content = PanelContent {
            title: Some(format!("Ketten für {name}")),
            with_default: false,
            factory: factory().iter().map(|c| c.name).collect(),
        };
        let theme = self.theme;
        let panel = cx.new(|cx| ChainPanel::new(content, theme, cx));
        let _subscription = cx.subscribe_in(
            &panel,
            window,
            move |shell, panel, event: &PresetPanelEvent<Chain>, window, cx| match event {
                PresetPanelEvent::Load(choice) => {
                    shell.load_chain(owner, choice, false, panel, window, cx)
                }
                PresetPanelEvent::Replace(choice) => {
                    shell.load_chain(owner, choice, true, panel, window, cx)
                }
                PresetPanelEvent::Save { name, overwrite } => {
                    shell.save_chain(owner, name, *overwrite, panel, cx)
                }
                PresetPanelEvent::Delete(name) => {
                    let job = Job::Delete(name.clone());
                    shell.chain_job(panel.downgrade(), Some(job), cx);
                }
                PresetPanelEvent::Close => shell.close_chains(window, cx),
            },
        );
        self.remember_focus(window, cx);
        window.focus(&panel.read(cx).focus_handle(cx), cx);
        self.chain_job(panel.downgrade(), None, cx);
        self.chains.open = Some(OpenChains {
            owner,
            at,
            panel,
            _subscription,
        });
        cx.notify();
    }

    /// Schließt die Liste. Der Fokus geht zurück, wenn er noch in ihr liegt.
    pub(super) fn close_chains(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chains.request = None;
        let Some(open) = self.chains.open.take() else {
            return;
        };
        let focus = open.panel.read(cx).focus_handle(cx);
        if focus.is_focused(window) {
            self.restore_focus(window, cx);
        } else if self.prev_focus.as_ref().is_some_and(|(f, _)| *f == focus) {
            // Ein Fenster kam darüber, danach gibt es die Liste nicht mehr.
            self.prev_focus = None;
        }
        cx.notify();
    }

    fn chain_job(
        &mut self,
        panel: WeakEntity<ChainPanel>,
        job: Option<Job<Chain>>,
        cx: &mut Context<Self>,
    ) {
        self.preset_job(self.chains.store.clone(), panel, job, cx);
    }

    /// Belegt die Plätze mit der Kette, ein Undo Schritt mit allen Reglerwerten. Ist etwas zu
    /// ersetzen, fragt die Liste erst, `confirmed` ist die Antwort Ja.
    fn load_chain(
        &mut self,
        owner: InsertOwner,
        choice: &Choice<Chain>,
        confirmed: bool,
        panel: &Entity<ChainPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chain = match choice {
            Choice::Own(chain) => chain.clone(),
            Choice::Factory(i) => match factory().get(*i) {
                Some(chain) => chain.chain(),
                None => return,
            },
            Choice::Default => return,
        };
        let project = self.song_page.read(cx).project();
        let edit = match LoadChainEdit::plan(project, self.effects.values(), owner, &chain) {
            Ok(edit) => edit,
            Err(why) => {
                panel.update(cx, |p, cx| {
                    p.clear_loaded(cx);
                    p.set_message(why, true, cx);
                });
                return;
            }
        };
        if !confirmed && let Some(text) = edit.question() {
            let choice = choice.clone();
            panel.update(cx, |p, cx| p.ask(Question::Replace { choice, text }, cx));
            return;
        }
        let text = format!(
            "Kette \u{201e}{}\u{201c} in {} geladen",
            edit.name, edit.track
        );
        self.apply_chain(edit, cx);
        self.status = Some((text.into(), Instant::now()));
        self.close_chains(window, cx);
    }

    fn apply_chain(&mut self, edit: LoadChainEdit, cx: &mut Context<Self>) {
        // Was seit dem letzten Zeichnen verschwand, gehört noch dem letzten Schritt.
        let lost = self.prune_effects(cx);
        self.state.history.keep_for_undo(lost);
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| edit.apply_project(p))
        });
        // Die Werte der ersetzten Effekte stehen im Edit.
        self.prune_effects(cx);
        for state in edit.states() {
            self.apply_insert_state(state.clone(), cx);
            // Auch die Vorgaben: im Platz lag eben noch ein anderer Effekt.
            self.send_params(state.key, state.kind);
        }
        self.resend_params();
        self.state.record(edit);
        cx.notify();
    }

    fn save_chain(
        &mut self,
        owner: InsertOwner,
        name: &str,
        overwrite: bool,
        panel: &Entity<ChainPanel>,
        cx: &mut Context<Self>,
    ) {
        let project = self.song_page.read(cx).project();
        match fx_chains::capture(project, self.effects.values(), owner, name) {
            Ok((entry, missing)) => {
                let note = match missing.as_slice() {
                    [] => String::new(),
                    names => format!(", ohne {}", fx_chains::listed(names)),
                };
                let job = Job::Save {
                    entry,
                    overwrite,
                    note,
                };
                self.chain_job(panel.downgrade(), Some(job), cx);
            }
            Err(why) => panel.update(cx, |p, cx| p.set_message(why, true, cx)),
        }
    }
}

#[cfg(test)]
#[path = "chains_tests.rs"]
mod tests;
