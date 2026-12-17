//! Master Zeile der Song Seite: Schalter, Lautstärke und Insert Plätze des Masters.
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
    /// Ob die Master Zeile gezeigt wird.
    pub fn master_track_on(&self) -> bool {
        self.master.on
    }

    /// Befehl "Master Spur anzeigen": schaltet die Zeile um.
    pub fn toggle_master_track(&mut self, cx: &mut Context<Self>) {
        self.set_master_track(!self.master.on, cx);
    }

    /// Zeigt die Master Zeile oder verbirgt sie. Die Zeitleiste reserviert oder gibt die leere
    /// Spur gleicher Höhe frei, die Scroll Position wird neu geklemmt.
    pub fn set_master_track(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.master.on == on {
            return;
        }
        self.master.on = on;
        self.master.menu = None;
        self.master.drag = None;
        self.timeline
            .update(cx, |timeline, cx| timeline.set_master_lane(on, cx));
        let y = self.timeline.read(cx).scroll_y();
        self.scroll.from_timeline(y);
        cx.notify();
    }

    /// Die Shell meldet die Master Lautstärke (dB), etwa nach einer Änderung im Mixer oder in
    /// der Titelleiste.
    pub fn set_master_db(&mut self, db: f32, cx: &mut Context<Self>) {
        if self.master.db != db {
            self.master.db = db;
            if self.master.on {
                cx.notify();
            }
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
