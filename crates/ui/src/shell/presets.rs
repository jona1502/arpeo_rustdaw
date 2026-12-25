//! Presets der eingebauten Effekte in der Shell (ADR 0068): Liste öffnen, laden als Undo Schritt,
//! speichern und löschen. Dateien fasst nur der Hintergrund an (siehe [`EffectPresets`]).

use std::collections::VecDeque;

use gpui::WeakEntity;

use super::*;
use crate::fx_presets::{
    EffectPresets, LoadPresetEdit, MemoryPresets, OfEffect, Preset, PresetEntry, PresetList,
    PresetStore, SaveError, factory, named_values, resolve, values_of,
};
use crate::fx_values::defaults;
use crate::history::InsertState;
use crate::popup::preset_panel::{
    Choice, DEFAULT_NAME, PanelContent, PresetPanel, PresetPanelEvent, Question,
};
use crate::tune_melody::keep_source;

/// Was die Shell zu den Presets hält.
pub(super) struct PresetHost {
    port: Arc<dyn EffectPresets>,
    /// Aufträge, die noch warten, auch die der Ketten. Sie laufen einzeln nacheinander: so gilt
    /// beim Speichern der letzte Klick, und eine ältere Liste kann keine neuere überschreiben.
    queue: VecDeque<Order>,
    /// Ob gerade einer läuft.
    busy: bool,
}

impl Default for PresetHost {
    fn default() -> Self {
        Self {
            port: Arc::new(MemoryPresets::default()),
            queue: VecDeque::new(),
            busy: false,
        }
    }
}

/// Ein Auftrag für die Ablage. Er läuft im Hintergrund und liefert, was die Shell danach zeigt.
type Order = Box<dyn FnOnce() -> Show + Send>;
type Show = Box<dyn FnOnce(&mut Shell, &mut Context<Shell>) + Send>;

/// Eine Änderung an der Ablage.
pub(super) enum Job<T> {
    Save {
        entry: T,
        overwrite: bool,
        /// Zusatz zur Meldung, etwa was nicht mitkam.
        note: String,
    },
    Delete(String),
}

impl<T: PresetEntry> Job<T> {
    fn run(self, store: &dyn PresetStore<T>) -> Done {
        match self {
            Job::Save {
                entry,
                overwrite,
                note,
            } => {
                let name = entry.name().to_owned();
                match store.save(&entry, overwrite) {
                    Ok(()) => Done::Ok(format!("\u{201e}{name}\u{201c} gespeichert{note}")),
                    Err(SaveError::Exists) => Done::Exists(name),
                    Err(SaveError::Failed(e)) => Done::Failed(format!("Nicht gespeichert: {e}")),
                }
            }
            Job::Delete(name) => match store.delete(&name) {
                Ok(()) => Done::Ok(format!("\u{201e}{name}\u{201c} gelöscht")),
                Err(e) => Done::Failed(format!("Nicht gelöscht: {e}")),
            },
        }
    }
}

/// Wie ein [`Job`] ausging.
enum Done {
    Ok(String),
    Failed(String),
    /// Unter dem Namen liegt schon etwas.
    Exists(String),
}

impl PresetHost {
    /// Der nächste Auftrag. Ohne einen ruht die Reihe bis zum nächsten [`Shell::preset_job`].
    fn next(&mut self) -> Option<Order> {
        let order = self.queue.pop_front();
        self.busy = order.is_some();
        order
    }
}

impl Shell {
    /// Setzt die Ablage der eigenen Presets.
    pub fn set_effect_presets(&mut self, port: Arc<dyn EffectPresets>) {
        self.presets.port = port;
    }

    /// Schaltfläche "Presets": öffnet die Liste des Fensters `key` oder schließt sie.
    pub(crate) fn toggle_effect_presets(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.effects.preset_panel(key).is_some() {
            self.effects.close_presets(window, cx);
            return;
        }
        let Some((effect, kind)) = self.effect_at(key, cx) else {
            return;
        };
        let store: Arc<dyn PresetStore<Preset>> = Arc::new(OfEffect {
            effect,
            all: self.presets.port.clone(),
        });
        let orders = store.clone();
        let theme = self.theme;
        let content = PanelContent {
            title: None,
            with_default: true,
            factory: factory(kind).iter().map(|p| p.name).collect(),
        };
        let panel = cx.new(|cx| PresetPanel::new(content, theme, cx));
        let sub = cx.subscribe_in(
            &panel,
            window,
            move |shell, panel, event: &PresetPanelEvent, window, cx| {
                // Der Effekt kann inzwischen umgezogen sein, die Liste mit ihm.
                let Some((key, _)) = shell.effects.preset_target() else {
                    return;
                };
                match event {
                    // Ein Preset ersetzt nur Reglerwerte, das fragt nicht nach.
                    PresetPanelEvent::Load(choice) | PresetPanelEvent::Replace(choice) => {
                        shell.load_preset(key, kind, choice, cx);
                        // Zum Anhören: die Leertaste startet wieder die Wiedergabe, die Liste bleibt.
                        shell.effects.focus_window(key, window, cx);
                    }
                    PresetPanelEvent::Save { name, overwrite } => {
                        let values = shell.effects.values().values(key, kind);
                        let preset = Preset {
                            name: name.clone(),
                            values: named_values(kind, &values),
                        };
                        let job = Job::Save {
                            entry: preset,
                            overwrite: *overwrite,
                            note: String::new(),
                        };
                        shell.preset_job(orders.clone(), panel.downgrade(), Some(job), cx);
                    }
                    PresetPanelEvent::Delete(name) => {
                        let job = Job::Delete(name.clone());
                        shell.preset_job(orders.clone(), panel.downgrade(), Some(job), cx);
                    }
                    PresetPanelEvent::Close => shell.effects.close_presets(window, cx),
                }
            },
        );
        self.preset_job(store, panel.downgrade(), None, cx);
        self.effects
            .open_presets((key, kind), panel, sub, window, cx);
    }

    /// Kurzname und Art des eingebauten Effekts im Platz.
    pub(super) fn effect_at(&self, key: Key, cx: &App) -> Option<(String, FxKind)> {
        let info = effect_logic::info(self.song_page.read(cx).project(), key)?;
        Some((info.effect, info.kind?))
    }

    /// Reiht `job` ein. Der Hintergrund führt ihn aus und liest danach die Liste neu.
    pub(super) fn preset_job<T: PresetEntry + Send>(
        &mut self,
        store: Arc<dyn PresetStore<T>>,
        panel: WeakEntity<PresetPanel<T>>,
        job: Option<Job<T>>,
        cx: &mut Context<Self>,
    ) {
        self.presets.queue.push_back(Box::new(move || {
            let done = job.map(|j| j.run(&*store));
            let list = store.list();
            Box::new(move |shell, cx| shell.preset_done(&panel, done, list, cx))
        }));
        if std::mem::replace(&mut self.presets.busy, true) {
            return;
        }
        cx.spawn(async move |shell, cx| {
            while let Ok(Some(order)) = shell.update(cx, |s, _| s.presets.next()) {
                let show = cx.background_spawn(async move { order() }).await;
                if shell.update(cx, |s, cx| show(s, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Zeigt das Ergebnis eines Auftrags in seiner Liste. Ist sie schon zu, steht wenigstens ein
    /// Fehler in der Statusleiste.
    fn preset_done<T: PresetEntry>(
        &mut self,
        panel: &WeakEntity<PresetPanel<T>>,
        done: Option<Done>,
        list: Result<PresetList<T>, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = panel.upgrade() {
            panel.update(cx, |panel, cx| {
                match done {
                    Some(Done::Ok(text)) => panel.set_message(text, false, cx),
                    Some(Done::Failed(text)) => panel.set_message(text, true, cx),
                    Some(Done::Exists(name)) => panel.ask(Question::Overwrite(name), cx),
                    None => {}
                }
                panel.set_list(list, cx);
            });
            return;
        }
        let text = match done {
            Some(Done::Failed(text)) => text,
            Some(Done::Exists(name)) => {
                format!("Nicht gespeichert: \u{201e}{name}\u{201c} gibt es schon")
            }
            Some(Done::Ok(_)) | None => return,
        };
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Lädt ein Preset in den Platz, ein Undo Schritt. Ohne Änderung entsteht keiner.
    fn load_preset(&mut self, key: Key, kind: FxKind, choice: &Choice, cx: &mut Context<Self>) {
        if self.effect_at(key, cx).map(|(_, k)| k) != Some(kind) {
            return;
        }
        let from = self.effects.values().values(key, kind);
        let (name, mut to) = match choice {
            // Beim Sampler bleibt stehen, was zur Datei gehört.
            Choice::Default if kind == FxKind::Sampler => {
                (DEFAULT_NAME, resolve(kind, &[], Some(&from)))
            }
            Choice::Own(preset) if kind == FxKind::Sampler => (
                preset.name.as_str(),
                resolve(kind, &preset.values, Some(&from)),
            ),
            Choice::Default => (DEFAULT_NAME, defaults(kind)),
            Choice::Factory(i) => {
                let Some(preset) = factory(kind).get(*i) else {
                    return;
                };
                (preset.name, preset.resolve(kind, &from))
            }
            Choice::Own(preset) => (preset.name.as_str(), values_of(kind, &preset.values)),
        };
        keep_source(kind, &from, &mut to);
        if from == to {
            return;
        }
        if is_instrument(key) {
            self.set_instrument(key, SoundChange::Preset(name.to_owned()), &to, cx);
            return;
        }
        let edit = LoadPresetEdit {
            key,
            kind,
            name: name.to_owned(),
            from,
            to: to.clone(),
        };
        self.apply_insert_state(
            InsertState {
                key,
                kind,
                values: to,
            },
            cx,
        );
        self.state.record(edit);
        cx.notify();
    }

    /// Setzt alle Regler eines Platzes, auch in der Engine und im offenen Fenster. NaN lässt den
    /// Regler, wie er ist. Liegt dort inzwischen ein anderer Effekt, passiert nichts.
    pub(super) fn apply_insert_state(
        &mut self,
        InsertState { key, kind, values }: InsertState,
        cx: &mut Context<Self>,
    ) {
        // Den Klang des Instruments hält das Projekt, dort hat ihn der Schritt schon gesetzt.
        if is_instrument(key) || self.effect_at(key, cx).map(|(_, k)| k) != Some(kind) {
            return;
        }
        for (index, value) in values.into_iter().enumerate().filter(|(_, v)| !v.is_nan()) {
            let changed = self
                .effects
                .set_param_from_inspector(key, kind, index, value, cx);
            if let Some(value) = changed {
                self.state.set_insert_param(key, kind, index, value);
            }
        }
    }
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
