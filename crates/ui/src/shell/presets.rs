//! Presets der eingebauten Effekte in der Shell (ADR 0068): Liste öffnen, laden als Undo Schritt,
//! speichern und löschen. Dateien fasst nur der Hintergrund an (siehe [`EffectPresets`]).

use std::collections::VecDeque;

use gpui::WeakEntity;

use super::*;
use crate::fx_presets::{
    EffectPresets, LoadPresetEdit, MemoryPresets, Preset, PresetList, SaveError, factory,
    named_values, values_of,
};
use crate::fx_values::defaults;
use crate::history::InsertState;
use crate::popup::preset_panel::{Choice, DEFAULT_NAME, PresetPanel, PresetPanelEvent, Question};
use crate::tune_melody::keep_source;

/// Was die Shell zu den Presets hält.
pub(super) struct PresetHost {
    port: Arc<dyn EffectPresets>,
    /// Aufträge, die noch warten. Sie laufen einzeln nacheinander: so gilt beim Speichern der
    /// letzte Klick, und eine ältere Liste kann keine neuere überschreiben.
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

/// Eine Änderung an der Ablage.
enum Job {
    Save { preset: Preset, overwrite: bool },
    Delete(String),
}

impl Job {
    fn run(self, effect: &str, port: &dyn EffectPresets) -> Done {
        match self {
            Job::Save { preset, overwrite } => match port.save(effect, &preset, overwrite) {
                Ok(()) => Done::Ok(format!("\u{201e}{}\u{201c} gespeichert", preset.name)),
                Err(SaveError::Exists) => Done::Ask(Question::Overwrite(preset.name)),
                Err(SaveError::Failed(e)) => Done::Failed(format!("Nicht gespeichert: {e}")),
            },
            Job::Delete(name) => match port.delete(effect, &name) {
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
    Ask(Question),
}

/// Ein Auftrag für die Ablage: ein [`Job`] oder nur Lesen, danach die neue Liste an `panel`.
struct Order {
    effect: String,
    panel: WeakEntity<PresetPanel>,
    job: Option<Job>,
}

impl PresetHost {
    /// Der nächste Auftrag. Ohne einen ruht die Reihe bis zum nächsten [`Shell::preset_job`].
    fn next(&mut self) -> Option<(Order, Arc<dyn EffectPresets>)> {
        let order = self.queue.pop_front();
        self.busy = order.is_some();
        Some((order?, self.port.clone()))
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
        let short = effect.clone();
        let theme = self.theme;
        let panel = cx.new(|cx| PresetPanel::new(kind, theme, cx));
        let sub = cx.subscribe_in(
            &panel,
            window,
            move |shell, panel, event: &PresetPanelEvent, window, cx| {
                // Der Effekt kann inzwischen umgezogen sein, die Liste mit ihm.
                let Some((key, _)) = shell.effects.preset_target(cx) else {
                    return;
                };
                match event {
                    PresetPanelEvent::Load(choice) => {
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
                            preset,
                            overwrite: *overwrite,
                        };
                        shell.preset_job(&effect, panel.downgrade(), Some(job), cx);
                    }
                    PresetPanelEvent::Delete(name) => {
                        let job = Job::Delete(name.clone());
                        shell.preset_job(&effect, panel.downgrade(), Some(job), cx);
                    }
                    PresetPanelEvent::Close => shell.effects.close_presets(window, cx),
                }
            },
        );
        self.preset_job(&short, panel.downgrade(), None, cx);
        self.effects.open_presets(key, panel, sub, window, cx);
    }

    /// Kurzname und Art des eingebauten Effekts im Platz.
    pub(super) fn effect_at(&self, key: Key, cx: &App) -> Option<(String, FxKind)> {
        let info = effect_logic::info(self.song_page.read(cx).project(), key)?;
        let kind = FxKind::from_name(&info.effect)?;
        Some((info.effect, kind))
    }

    /// Reiht `job` ein. Der Hintergrund führt ihn aus und liest danach die Liste neu.
    fn preset_job(
        &mut self,
        effect: &str,
        panel: WeakEntity<PresetPanel>,
        job: Option<Job>,
        cx: &mut Context<Self>,
    ) {
        self.presets.queue.push_back(Order {
            effect: effect.to_owned(),
            panel,
            job,
        });
        if std::mem::replace(&mut self.presets.busy, true) {
            return;
        }
        cx.spawn(async move |shell, cx| {
            while let Ok(Some((order, port))) = shell.update(cx, |s, _| s.presets.next()) {
                let Order { effect, panel, job } = order;
                let work = async move { (job.map(|j| j.run(&effect, &*port)), port.list(&effect)) };
                let (done, list) = cx.background_spawn(work).await;
                let told = shell.update(cx, |s, cx| s.preset_done(&panel, done, list, cx));
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Zeigt das Ergebnis eines Auftrags in seiner Liste. Ist sie schon zu, steht wenigstens ein
    /// Fehler in der Statusleiste.
    fn preset_done(
        &mut self,
        panel: &WeakEntity<PresetPanel>,
        done: Option<Done>,
        list: Result<PresetList, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = panel.upgrade() {
            panel.update(cx, |panel, cx| {
                match done {
                    Some(Done::Ok(text)) => panel.set_message(text, false, cx),
                    Some(Done::Failed(text)) => panel.set_message(text, true, cx),
                    Some(Done::Ask(question)) => panel.ask(question, cx),
                    None => {}
                }
                panel.set_list(list, cx);
            });
            return;
        }
        let text = match done {
            Some(Done::Failed(text)) => text,
            Some(Done::Ask(Question::Overwrite(name) | Question::Delete(name))) => {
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
        let edit = LoadPresetEdit {
            key,
            kind,
            name: name.to_owned(),
            from,
            to: to.clone(),
        };
        self.apply_insert_state(
            Some(InsertState {
                key,
                kind,
                values: to,
            }),
            cx,
        );
        self.state.record(edit);
        cx.notify();
    }

    /// Setzt alle Regler eines Platzes, auch in der Engine und im offenen Fenster. Liegt dort
    /// inzwischen ein anderer Effekt, passiert nichts.
    pub(super) fn apply_insert_state(
        &mut self,
        state: Option<InsertState>,
        cx: &mut Context<Self>,
    ) {
        let Some(InsertState { key, kind, values }) = state else {
            return;
        };
        if self.effect_at(key, cx).map(|(_, k)| k) != Some(kind) {
            return;
        }
        for (index, value) in values.into_iter().enumerate() {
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
