//! Größe, Lage und Zustand des Hauptfensters über den Neustart hinweg.
//!
//! [`restore`] macht aus dem gemerkten Platz die Vorgabe für das neue Fenster, noch immer maximiert.
//! Wayland verrät keinem Programm seine Lage, dort bleibt es bei Größe und
//! Zustand.

use gpui::{Bounds, Pixels, Size, WindowBounds, px, size};

/// Kleinste Größe des Hauptfensters.
pub const MIN_SIZE: Size<Pixels> = size(px(1240.0), px(600.0));
/// Größe, auf die ein nie verändertes Fenster beim Verkleinern zurückgeht.
const DEFAULT_SIZE: Size<Pixels> = size(px(1280.0), px(800.0));
/// Zustand des Hauptfensters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowShape {
    /// Frei auf dem Bildschirm.
    Normal,
    /// Maximiert, die Vorgabe.
    #[default]
    Maximized,
    /// Vollbild.
    Fullscreen,
}

/// Der gemerkte Platz: Lage und Größe des freien Fensters in ganzen Pixeln, auch wenn es gerade
/// maximiert ist oder den Bildschirm füllt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    /// Linke Kante.
    pub x: i32,
    /// Obere Kante.
    pub y: i32,
    /// Breite.
    pub width: i32,
    /// Höhe.
    pub height: i32,
    /// Zustand.
    pub shape: WindowShape,
}

/// Der Platz des neuen Fensters. Ohne gemerkten Platz maximiert. `displays` sind die Flächen
/// der Bildschirme, der erste zuerst.
pub fn restore(_place: Option<WindowPlace>, displays: &[Bounds<Pixels>]) -> WindowBounds {
    let center = displays.first().map(|d| d.center()).unwrap_or_default();
    WindowBounds::Maximized(Bounds::centered_at(center, DEFAULT_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(gpui::point(px(x), px(y)), size(px(w), px(h)))
    }

    fn place(x: i32, y: i32, width: i32, height: i32) -> WindowPlace {
        WindowPlace {
            x,
            y,
            width,
            height,
            shape: WindowShape::Normal,
        }
    }

    #[test]
    fn a_first_start_is_maximized_over_the_default_size() {
        let hd = screen(0.0, 0.0, 1920.0, 1080.0);
        let want = screen(320.0, 140.0, 1280.0, 800.0);
        assert_eq!(restore(None, &[hd]), WindowBounds::Maximized(want));
    }

    #[test]
    fn size_position_and_shape_come_back() {
        let two = [
            screen(0.0, 0.0, 1920.0, 1080.0),
            screen(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let place = place(2000, 100, 1600, 900);
        let bounds = screen(2000.0, 100.0, 1600.0, 900.0);
        for (shape, want) in [
            (WindowShape::Normal, WindowBounds::Windowed(bounds)),
            (WindowShape::Maximized, WindowBounds::Maximized(bounds)),
            (WindowShape::Fullscreen, WindowBounds::Fullscreen(bounds)),
        ] {
            assert_eq!(restore(Some(WindowPlace { shape, ..place }), &two), want);
        }
        // Wayland nennt beim Start noch keine Bildschirme.
        assert_eq!(restore(Some(place), &[]), WindowBounds::Windowed(bounds));
    }

    #[test]
    fn a_missing_screen_brings_the_window_to_the_first_one() {
        let hd = screen(0.0, 0.0, 1920.0, 1080.0);
        let got = restore(Some(place(2000, 100, 1600, 900)), &[hd]);
        let want = screen(160.0, 90.0, 1600.0, 900.0);
        assert_eq!(got, WindowBounds::Windowed(want));
    }

    #[test]
    fn a_window_never_opens_partly_outside_or_too_small() {
        let hd = screen(0.0, 0.0, 1920.0, 1080.0);
        for (saved, want) in [
            (
                place(1500, 900, 1300, 700),
                screen(620.0, 380.0, 1300.0, 700.0),
            ),
            (place(-200, -50, 1300, 700), screen(0.0, 0.0, 1300.0, 700.0)),
            (place(10, 10, 3000, 2000), screen(0.0, 0.0, 1920.0, 1080.0)),
            (place(10, 20, 0, -5), screen(10.0, 20.0, 1240.0, 600.0)),
        ] {
            let got = restore(Some(saved), &[hd]);
            assert_eq!(got, WindowBounds::Windowed(want), "{saved:?}");
        }
    }
}
