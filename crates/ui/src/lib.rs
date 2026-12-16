//! Zeichnet die Oberfläche und kennt nur protocol und model.
#![deny(missing_docs)]

pub mod layout;
pub mod link;
pub mod meter;
pub mod shell;
pub mod theme;
pub mod transport;

use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_platform::application;

/// Öffnet das Hauptfenster und läuft, bis es geschlossen wird.
///
/// Die Wahl zwischen Wayland und X11 trifft gpui über die Umgebung: ist
/// `WAYLAND_DISPLAY` gesetzt, gilt Wayland, sonst X11 über `DISPLAY`.
///
/// Beenden: `QuitMode::LastWindowClosed` beendet das Programm, sobald das
/// einzige Fenster schließt. Das ist auf Linux der Standard, wird aber
/// ausdrücklich gesetzt, damit das Verhalten nicht an einer Voreinstellung
/// hängt. Ein Fehler beim Öffnen des Fensters wird nur geloggt.
pub fn run() {
    application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("rustdaw".into()),
                        ..Default::default()
                    }),
                    is_resizable: true,
                    window_min_size: Some(size(px(960.0), px(600.0))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| shell::Shell::new()),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
