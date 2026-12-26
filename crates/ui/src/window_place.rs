//! Größe, Lage und Zustand des Hauptfensters über den Neustart hinweg.
//!
//! [`restore`] macht aus dem gemerkten Platz die Vorgabe für das neue Fenster, [`keep`] merkt ihn
//! bei jeder Änderung. Wayland verrät keinem Programm seine Lage, dort bleibt es bei Größe und
//! Zustand.

use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AppContext, Bounds, Context, Pixels, Size, Task, Window, WindowBounds, px, size};

use crate::prefs::Preferences;

/// Kleinste Größe des Hauptfensters.
pub const MIN_SIZE: Size<Pixels> = size(px(1240.0), px(600.0));
/// Größe, auf die ein nie verändertes Fenster beim Verkleinern zurückgeht.
const DEFAULT_SIZE: Size<Pixels> = size(px(1280.0), px(800.0));
/// So lange ändert sich nichts mehr, bis der Platz geschrieben wird.
const SETTLE: Duration = Duration::from_millis(400);
/// So lange hat der Fenstermanager Zeit, das neue Fenster zu maximieren.
const ZOOM_WAIT: Duration = Duration::from_millis(300);
/// So weit schiebt ein Fenstermanager ein neues Fenster höchstens um seinen Rahmen.
const FRAME_MAX: f32 = 64.0;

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

impl WindowPlace {
    fn new(bounds: Bounds<Pixels>, shape: WindowShape) -> Self {
        let whole = |p: Pixels| f32::from(p).round() as i32;
        Self {
            x: whole(bounds.origin.x),
            y: whole(bounds.origin.y),
            width: whole(bounds.size.width),
            height: whole(bounds.size.height),
            shape,
        }
    }

    fn bounds(self) -> Bounds<Pixels> {
        let p = |v: i32| px(v as f32);
        Bounds::new(
            gpui::point(p(self.x), p(self.y)),
            size(p(self.width), p(self.height)),
        )
    }
}

/// Der Platz des neuen Fensters. Ohne gemerkten Platz maximiert. `displays` sind die Flächen
/// der Bildschirme, der erste zuerst: ragt der Platz hinaus, rückt er hinein, und gibt es seinen
/// Bildschirm nicht mehr, liegt er in der Mitte des ersten.
pub fn restore(place: Option<WindowPlace>, displays: &[Bounds<Pixels>]) -> WindowBounds {
    let first = displays.first().copied();
    let centered = |size: Size<Pixels>| match first {
        Some(screen) => Bounds::centered_at(screen.center(), size.min(&screen.size)),
        None => Bounds::new(gpui::Point::default(), size),
    };
    let Some(place) = place else {
        return WindowBounds::Maximized(centered(DEFAULT_SIZE));
    };
    let wanted = place.bounds();
    let wanted = Bounds::new(wanted.origin, wanted.size.max(&MIN_SIZE));
    let shared = |screen: &Bounds<Pixels>| {
        let common = screen.intersect(&wanted).size;
        f32::from(common.width).max(0.0) * f32::from(common.height).max(0.0)
    };
    let screen = displays
        .iter()
        .filter(|screen| shared(screen) > 0.0)
        .max_by(|a, b| shared(a).total_cmp(&shared(b)));
    let bounds = match screen {
        Some(screen) => {
            let size = wanted.size.min(&screen.size);
            let last = screen.bottom_right() - gpui::point(size.width, size.height);
            Bounds::new(wanted.origin.min(&last).max(&screen.origin), size)
        }
        None if displays.is_empty() => wanted,
        None => centered(wanted.size),
    };
    match place.shape {
        WindowShape::Normal => WindowBounds::Windowed(bounds),
        WindowShape::Maximized => WindowBounds::Maximized(bounds),
        WindowShape::Fullscreen => WindowBounds::Fullscreen(bounds),
    }
}

/// Merkt den Platz des Hauptfensters, sobald es zur Ruhe kommt.
struct Keeper {
    prefs: Rc<dyn Preferences>,
    /// Lage und Größe des freien Fensters.
    normal: Bounds<Pixels>,
    /// Zustand, in dem das Fenster zuletzt ruhte.
    shape: WindowShape,
    /// Um so viel verschob der Fenstermanager das neue Fenster gegen den verlangten Platz.
    shift: Option<gpui::Point<Pixels>>,
    /// Stand der letzten Änderung, noch nicht geschrieben.
    unsaved: Option<WindowPlace>,
    settle: Task<()>,
}

/// Merkt ab jetzt den Platz von `window`, das mit `opened` geöffnet wurde.
pub fn keep(opened: WindowBounds, prefs: Rc<dyn Preferences>, window: &mut Window, cx: &mut App) {
    let keeper = cx.new(|cx| {
        cx.observe_window_bounds(window, Keeper::changed).detach();
        Keeper {
            prefs,
            normal: opened.get_bounds(),
            shape: match opened {
                WindowBounds::Windowed(_) => WindowShape::Normal,
                WindowBounds::Maximized(_) => WindowShape::Maximized,
                WindowBounds::Fullscreen(_) => WindowShape::Fullscreen,
            },
            shift: None,
            unsaved: None,
            settle: Task::ready(()),
        }
    });
    // Unter X11 kommt der Wunsch zu früh, wenn der Fenstermanager das Fenster noch nicht kennt.
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(ZOOM_WAIT).await;
            cx.update(|window, _| match opened {
                WindowBounds::Maximized(_) if !window.is_maximized() => window.zoom_window(),
                WindowBounds::Fullscreen(_) if !window.is_fullscreen() => {
                    window.toggle_fullscreen();
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    // Hält den Merker bis zum Ende des Programms.
    cx.on_app_quit(move |cx| {
        keeper.update(cx, |keeper, _| keeper.save());
        async {}
    })
    .detach();
}

impl Keeper {
    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Bevor das neue Fenster einmal zur Ruhe kam, ist sein Versatz noch nicht bekannt.
        if self.shift.is_some() {
            self.unsaved = Some(self.place(window).1);
        }
        self.settle = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update_in(cx, |keeper, window, _| {
                // Erst jetzt stimmen Größe und Zustand sicher zusammen: X11 meldet sie einzeln.
                keeper.settled(window);
                keeper.save();
            })
            .ok();
        });
    }

    fn settled(&mut self, window: &Window) {
        let before = std::mem::replace(&mut self.shape, shape(window));
        if self.shape == WindowShape::Normal {
            let got = window.window_bounds().get_bounds();
            if before != WindowShape::Normal {
                // Der Fenstermanager legt das Fenster an seinen alten Platz zurück. X11 meldet dabei
                // nur die Größe, als Lage stünde hier noch die des maximierten Fensters.
                self.normal.size = got.size;
                self.shift = None;
                self.unsaved = Some(WindowPlace::new(self.normal, self.shape));
                return;
            }
            self.shift
                .get_or_insert_with(|| frame_shift(self.normal.origin, got.origin));
        }
        let (normal, place) = self.place(window);
        self.normal = normal;
        self.unsaved = Some(place);
    }

    /// Der freie Platz und der ganze Stand des Fensters.
    fn place(&self, window: &Window) -> (Bounds<Pixels>, WindowPlace) {
        let shape = shape(window);
        let mut normal = self.normal;
        if shape == WindowShape::Normal {
            normal = window.window_bounds().get_bounds();
            normal.origin -= self.shift.unwrap_or_default();
        }
        (normal, WindowPlace::new(normal, shape))
    }

    fn save(&mut self) {
        if let Some(place) = self.unsaved.take()
            && self.prefs.window_place() != Some(place)
        {
            self.prefs.set_window_place(place);
        }
    }
}

fn shape(window: &Window) -> WindowShape {
    if window.is_fullscreen() {
        WindowShape::Fullscreen
    } else if window.is_maximized() {
        WindowShape::Maximized
    } else {
        WindowShape::Normal
    }
}

/// Der Versatz durch den Rahmen des Fenstermanagers. Ohne ihn abzuziehen, wanderte das Fenster mit
/// jedem Start. Eine ganz andere Lage hat er selbst gewählt, dann gilt sie.
fn frame_shift(asked: gpui::Point<Pixels>, got: gpui::Point<Pixels>) -> gpui::Point<Pixels> {
    let shift = got - asked;
    let small = |v: Pixels| f32::from(v).abs() <= FRAME_MAX;
    if small(shift.x) && small(shift.y) {
        shift
    } else {
        gpui::Point::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::MemoryPreferences;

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

    #[test]
    fn the_frame_of_the_window_manager_does_not_add_up() {
        let at = |x: f32, y: f32| gpui::point(px(x), px(y));
        assert_eq!(frame_shift(at(10.0, 10.0), at(12.0, 34.0)), at(2.0, 24.0));
        assert_eq!(frame_shift(at(10.0, 10.0), at(500.0, 34.0)), at(0.0, 0.0));
    }

    struct Empty;

    impl gpui::Render for Empty {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::Empty
        }
    }

    #[gpui::test]
    fn a_new_size_is_remembered_once_the_window_rests(cx: &mut gpui::TestAppContext) {
        let prefs = Rc::new(MemoryPreferences::default());
        let (_view, cx) = cx.add_window_view(|_, _| Empty);
        cx.update(|window, cx| keep(window.window_bounds(), prefs.clone(), window, cx));
        cx.simulate_resize(size(px(1500.0), px(900.0)));
        assert_eq!(prefs.window_place(), None, "noch in Bewegung");
        cx.executor().advance_clock(SETTLE);
        cx.run_until_parked();
        let place = prefs.window_place().expect("gemerkt");
        assert_eq!((place.width, place.height), (1500, 900));
    }
}
