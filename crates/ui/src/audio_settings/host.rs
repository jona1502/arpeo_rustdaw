//! Die Verbindung des Fensters zur Shell: öffnen, schließen, Antworten der app verteilen.
//!
//! Die Shell hält einen [`AudioHost`] und tut sonst fast nichts: sie fragt ihn bei jedem Takt
//! ([`AudioHost::poll`]), übernimmt, was er an Titelleiste und Statusleiste zu melden hat, und
//! zeichnet das Fenster, solange es offen ist.

use std::rc::Rc;

use gpui::{AppContext, Context, Entity, Focusable, Subscription, Window};

use super::devices::{AudioDevices, AudioEvent, NoDevices};
use super::view::{AudioSettings, AudioSettingsEvent};
use crate::chrome::AudioInfo;
use crate::shell::Shell;
use crate::theme::Theme;

/// Was die Shell nach einem Takt zu übernehmen hat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostUpdate {
    /// Neue Angaben für die Titelleiste (Host, Rate, Puffer), nach einem Anwenden.
    pub info: Option<AudioInfo>,
    /// Meldungen für die Statusleiste, älteste zuerst.
    pub notices: Vec<String>,
}

/// Besitzt die Verbindung zum Audio System und das Fenster, solange es offen ist.
pub struct AudioHost {
    devices: Rc<dyn AudioDevices>,
    window: Option<(Entity<AudioSettings>, Subscription)>,
    open_requested: bool,
}

impl Default for AudioHost {
    fn default() -> Self {
        Self::new(Rc::new(NoDevices::new()))
    }
}

impl AudioHost {
    /// Neuer Host über der Verbindung zum Audio System.
    pub fn new(devices: Rc<dyn AudioDevices>) -> Self {
        Self {
            devices,
            window: None,
            open_requested: false,
        }
    }

    /// Tauscht die Verbindung zum Audio System.
    pub fn set_devices(&mut self, devices: Rc<dyn AudioDevices>) {
        self.devices = devices;
    }

    /// Bittet darum, das Fenster zu öffnen. Geöffnet wird beim nächsten Zeichnen, dort gibt es
    /// das Fenster, das der Fokus braucht.
    pub fn request_open(&mut self) {
        self.open_requested = true;
    }

    /// Ob eine Bitte zum Öffnen aussteht. Liefert sie und löscht sie.
    pub fn take_open_request(&mut self) -> bool {
        std::mem::take(&mut self.open_requested)
    }

    /// Das offene Fenster, `None` wenn zu.
    pub fn view(&self) -> Option<Entity<AudioSettings>> {
        self.window.as_ref().map(|(view, _)| view.clone())
    }

    /// Öffnet das Fenster mit Fokus und fragt die Geräte ab. Ist es schon offen, passiert nichts.
    pub fn open(&mut self, theme: Theme, window: &mut Window, cx: &mut Context<Shell>) {
        if self.window.is_some() {
            return;
        }
        let current = self.devices.current();
        let dropouts = self.devices.dropouts();
        let timing = self.devices.timing();
        let view = cx.new(|cx| {
            let mut view = AudioSettings::new(current, dropouts, theme, cx);
            view.set_timing(timing, cx);
            view
        });
        let sub = cx.subscribe_in(
            &view,
            window,
            |shell, _view, event: &AudioSettingsEvent, window, cx| match event {
                AudioSettingsEvent::Close => {
                    if shell.audio_settings.close(cx) {
                        shell.restore_focus(window, cx);
                    }
                }
                AudioSettingsEvent::Apply(selection) => {
                    shell.audio_settings.devices.apply(selection)
                }
                AudioSettingsEvent::Refresh => shell.audio_settings.devices.request_devices(),
            },
        );
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.window = Some((view, sub));
        self.devices.request_devices();
        cx.notify();
    }

    /// Schließt das Fenster. `true`, wenn es offen war: dann gibt die Shell den Fokus zurück
    /// wie nach den anderen Fenstern.
    pub fn close(&mut self, cx: &mut Context<Shell>) -> bool {
        let was_open = self.window.take().is_some();
        if was_open {
            cx.notify();
        }
        was_open
    }

    /// Wechselt das Theme des offenen Fensters.
    pub fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        if let Some((view, _)) = &self.window {
            view.update(cx, |w, cx| w.set_theme(theme, cx));
        }
    }

    /// Fragt die app ab und verteilt die Antworten: ins offene Fenster, und was die Shell
    /// übernehmen muss, in den Rückgabewert. Frischt auch den Zähler der Aussetzer und die
    /// Messung des Streams auf.
    pub fn poll(&mut self, cx: &mut Context<Shell>) -> HostUpdate {
        let mut update = HostUpdate::default();
        let view = self.view();
        self.devices.poll(&mut |event| match event {
            AudioEvent::Devices(result) => {
                if let Some(view) = &view {
                    view.update(cx, |w, cx| w.set_devices(result, cx));
                }
            }
            AudioEvent::Applied { selection, info } => {
                update.info = Some(info);
                if let Some(view) = &view {
                    view.update(cx, |w, cx| w.applied(selection, cx));
                }
            }
            AudioEvent::Failed(text) => {
                if let Some(view) = &view {
                    view.update(cx, |w, cx| w.failed(text, cx));
                } else {
                    update.notices.push(text);
                }
            }
            AudioEvent::Notice(text) => update.notices.push(text),
        });
        if let Some(view) = &view {
            let dropouts = self.devices.dropouts();
            let timing = self.devices.timing();
            view.update(cx, |w, cx| {
                w.set_dropouts(dropouts, cx);
                w.set_timing(timing, cx);
            });
        }
        update
    }
}
