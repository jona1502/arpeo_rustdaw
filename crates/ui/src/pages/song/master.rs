//! Master Zeile der Song Seite: Lautstärke und Insert Plätze des Masters.
//!
//! Die Seite hält nur Sitzungszustand ([`MasterState`]). Lautstärke und Plätze gehören der Shell
//! (wie im Mixer): die Seite meldet [`SongEvent`]s, die Shell wendet dieselben Edits an wie beim
//! Master Streifen des Mixers und gibt Projekt und Pegel an die Seite zurück.
//!
//! [`MasterState`]: crate::song::master_row_view::MasterState

use super::*;
use crate::mixer::InsertChoice;
use crate::song::master_row::{MenuItem, menu_items};

impl SongPage {
    /// Die Shell meldet die Master Lautstärke (dB), etwa nach einer Änderung im Mixer oder in
    /// der Titelleiste.
    pub fn set_master_db(&mut self, db: f32, cx: &mut Context<Self>) {
        if self.master.db != db {
            self.master.db = db;
            cx.notify();
        }
    }

    /// Setzt den Pegel und meldet ihn der Shell, die ihn der Engine gibt.
    fn set_master_volume(&mut self, db: f32, cx: &mut Context<Self>) {
        if self.master.db != db {
            self.master.db = db;
            cx.emit(SongEvent::MasterVolume(db));
            cx.notify();
        }
    }

    /// Maustaste auf dem Regler bei `x` im Fenster: Doppelklick setzt auf 0 dB, sonst beginnt
    /// ein Zug (mit `fine` folgt der Griff der Maus langsam).
    pub(crate) fn master_volume_down(
        &mut self,
        x: f32,
        clicks: usize,
        fine: bool,
        cx: &mut Context<Self>,
    ) {
        if clicks >= 2 {
            self.master.drag = None;
            self.set_master_volume(FADER_RESET_DB, cx);
            cx.notify();
            return;
        }
        let (left, width) = self.master.bounds.get();
        let mut state = SliderState::new(Scale::Level, self.master.db).with_default(FADER_RESET_DB);
        let changed = state.begin_drag(x - left, width, fine);
        self.master.drag = Some(state);
        if changed {
            self.set_master_volume(state.value(), cx);
        }
        cx.notify();
    }

    /// Die Maus bewegt sich während eines Zugs. Ist die Taste nicht mehr gedrückt, endet er.
    pub(crate) fn master_volume_move(
        &mut self,
        x: f32,
        fine: bool,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(mut state) = self.master.drag else {
            return;
        };
        if !pressed {
            self.master_volume_up(cx);
            return;
        }
        let (left, width) = self.master.bounds.get();
        let changed = state.drag_to(x - left, width, fine);
        self.master.drag = Some(state);
        if changed {
            self.set_master_volume(state.value(), cx);
        }
    }

    /// Beendet einen Zug am Regler.
    pub(crate) fn master_volume_up(&mut self, cx: &mut Context<Self>) {
        if self.master.drag.take().is_some() {
            cx.notify();
        }
    }

    /// Ein Schritt des Mausrads auf dem Regler.
    pub(crate) fn nudge_master_volume(&mut self, up: bool, cx: &mut Context<Self>) {
        self.set_master_volume(wheel_db(self.master.db, up), cx);
    }

    /// Bittet die Shell, das Effektfenster des belegten Master Platzes zu öffnen.
    pub(crate) fn open_master_effect(&mut self, slot: usize, cx: &mut Context<Self>) {
        self.close_master_menu(cx);
        cx.emit(SongEvent::OpenMasterEffect { slot });
    }

    /// Öffnet das Menü des Master Platzes an der Stelle `at`.
    pub(crate) fn open_master_menu(
        &mut self,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if menu_items(&self.project, slot).is_empty() {
            return;
        }
        self.menu = OpenMenu::None;
        self.master.menu = Some((slot, at));
        cx.notify();
    }

    /// Öffnet das Kontextmenü der Master Zeile ("Automation zeigen") an der Stelle `at`.
    pub(crate) fn open_master_auto_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = OpenMenu::None;
        self.master.menu = None;
        self.lane_menu = None;
        self.master.auto_menu = Some(at);
        cx.notify();
    }

    /// Schließt das Kontextmenü der Master Zeile.
    pub(crate) fn close_master_auto_menu(&mut self, cx: &mut Context<Self>) {
        if self.master.auto_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Wählt im Kontextmenü der Master Zeile: zeigt oder verbirgt die Automation Zeilen.
    pub(crate) fn pick_master_auto_menu(&mut self, cx: &mut Context<Self>) {
        if self.master.auto_menu.take().is_some() {
            self.toggle_master_lanes(cx);
        }
    }

    /// Schließt das Menü des Master Platzes.
    pub(crate) fn close_master_menu(&mut self, cx: &mut Context<Self>) {
        if self.master.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Führt den gewählten Menüeintrag am Platz des offenen Menüs aus (über die Shell).
    pub(crate) fn pick_master_item(&mut self, item: MenuItem, cx: &mut Context<Self>) {
        let Some((slot, _)) = self.master.menu.take() else {
            return;
        };
        cx.notify();
        if !menu_items(&self.project, slot).contains(&item) {
            return;
        }
        cx.emit(match item {
            MenuItem::Effect(i) => SongEvent::MasterInsert {
                slot,
                choice: InsertChoice::Effect(i),
            },
            MenuItem::Remove => SongEvent::MasterInsert {
                slot,
                choice: InsertChoice::Remove,
            },
            MenuItem::Bypass => SongEvent::MasterBypass { slot },
        });
    }

    /// Ein Effekt wurde auf einen Master Platz gezogen: die Shell macht daraus Edits.
    pub(crate) fn drop_master_fx(
        &mut self,
        slot: usize,
        drag: &crate::fxdrop::FxDrag,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SongEvent::FxDrop {
            target: crate::fxdrop::FxTarget::MasterSlot(slot),
            drag: drag.clone(),
            ctrl,
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::design::TRACK_NAME_W;
    use crate::layout_tests::{assert_apart, assert_inside, bounds};
    use crate::song::demo::demo_project;
    use crate::song::track_layout::MIN_TRACK_W;
    use crate::theme::Theme;

    /// "Master" steht ganz da, mit jedem Wert daneben und auch in der schmalsten Spalte.
    #[gpui::test]
    fn the_name_of_the_master_is_never_cut(cx: &mut TestAppContext) {
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        let mut show = |width: f32, db: f32| {
            page.update(cx, |page, cx| {
                page.cols.track = width;
                page.master.db = db;
                cx.notify();
            });
            cx.run_until_parked();
            let cell = bounds(cx, "master-name-cell");
            assert_inside(cx, "master-label", cell);
            assert_inside(cx, "master-value", cell);
            assert_apart(cx, &["master-label".into(), "master-value".into()]);
            bounds(cx, "master-label").size.width
        };
        let whole = show(600.0, 0.0);
        for width in [MIN_TRACK_W, TRACK_NAME_W] {
            for db in [0.0, -12.5, f32::NEG_INFINITY] {
                let got = show(width, db);
                assert!(
                    got >= whole,
                    "Spalte {width}, {db} dB: {got:?} von {whole:?}"
                );
            }
        }
    }
}
