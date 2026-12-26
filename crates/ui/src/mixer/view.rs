//! Mixer Ansicht: ein Kanalzug je Spur und rechts der Master.
//!
//! Die Ansicht kennt keine Historie. Jede Änderung wird sofort lokal angewendet, damit der
//! Fader flüssig folgt, und als [`MixerEvent`] gemeldet. Wer die Ansicht besitzt, zeichnet die
//! Edits auf und gibt mit [`MixerView::set_project`] den maßgeblichen Stand zurück.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Bounds, Context, DispatchPhase, Entity, EventEmitter, FocusHandle,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, px,
};
use rustdaw_model::{InputChannels, Project, Slot, Track, TrackId};
use rustdaw_protocol::{Event, MeterTarget};

use crate::chrome::state::{LevelZone, level_zone};
use crate::design::{
    CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_SMALL, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X,
    INSERT_MENU_W, MENU_MAX_H, MINI_METER_BAR_W, MINI_METER_GAP, TRACK_BUTTON,
};
use crate::fx_chains::CHAINS_ENTRY;
use crate::fxdrop::{self, FxDrag, FxOwner, FxSource, FxTarget};
use crate::history::TrackFlag;
use crate::midi_learn::ControlTarget;
use crate::mixer::layout::{
    FADER_H, SLOT_H, STRIP_W, fader_pixel, slot_rows_of, strip_opacity, thumb_top,
};
use crate::mixer::menu::{
    StripAction, StripKind, action_event, action_label, color_event, strip_menu, strip_title,
};
use crate::mixer::meter_view::MeterBars;
use crate::mixer::meters::{MixerMeters, StripMeter, format_tick_label, scale_ticks};
use crate::mixer::strip::{is_audible, strip_order};
use crate::mixer::{FADER_RESET_DB, clamp_db, clamp_pan, format_db, format_pan};
use crate::mixer::{InsertChoice, SlotMenu, choice_label, slot_menu, slot_menu_of};
use crate::palette::OpenCommandPalette;
use crate::popup::effect_logic::InsertOwner;
use crate::shell::midi_learn::midi_click;
use crate::shell::{Redo, ShowMixer, ToggleMixerFull, TogglePage, Undo};
use crate::song::colors::swatches;
use crate::song::effect_menu::EffectMenu;
use crate::song::track_list::{SlotWindow, rgb_hsla};
use crate::song::track_manage_view::RenameTrack;
use crate::song::track_ops::NameInput;
use crate::theme::Theme;
use crate::transport::TogglePlay;
use crate::widgets::caret::typed;
use crate::widgets::floating::Floating;
use crate::widgets::input_meter::InputShow;
use crate::widgets::slider::{Scale, Slider, SliderEvent, SliderState};

/// Breite der Zeile mit Clip Anzeige und Zahl, so breit wie Fader und Meter zusammen.
const READOUT_W: f32 = FADER_THUMB_W + 8.0 + 2.0 * MINI_METER_BAR_W + MINI_METER_GAP;
/// Größe der Clip Anzeige.
const CLIP_LED_W: f32 = 12.0;
const CLIP_LED_H: f32 = 6.0;
/// Schriftgröße und Breite der dB Skala.
const TICK_FONT: f32 = 9.0;
const SCALE_W: f32 = 26.0;
/// Breite der Fader Bahn.
const FADER_TRACK_W: f32 = 6.0;
/// Breite und Höhe des Fader Griffs.
const FADER_THUMB_W: f32 = 26.0;
const FADER_THUMB_H: f32 = 12.0;
/// Breite des Pan Reglers, passend zum Kanalzug.
const PAN_W: f32 = STRIP_W - 24.0;
/// Höhe des Farbbalkens am oberen Rand eines Kanalzugs.
const COLOR_BAR_H: f32 = 5.0;
/// Breite des Strip Menüs und Kantenlänge einer Farbzelle samt Abstand.
const STRIP_MENU_W: f32 = 160.0;
const SWATCH_SIZE: f32 = 16.0;
const SWATCH_GAP: f32 = 4.0;
/// Farbzellen je Zeile in der Farbauswahl.
const SWATCH_COLUMNS: usize = 8;

/// Text des Tooltips mit dem vollen Namen, in den Farben des Themes.
pub(crate) struct NameTip(pub(crate) SharedString, pub(crate) Theme);

impl Render for NameTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.1;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.0.clone())
    }
}

/// Änderung, die der Nutzer im Mixer gemacht hat. Die Ansicht hat sie schon angewendet.
#[derive(Clone, Debug, PartialEq)]
pub enum MixerEvent {
    /// Zeile "Ketten" im Menü eines Platzes: die Shell zeigt die Liste der Effektketten (ADR 0073).
    OpenChains {
        /// Wessen Plätze eine Kette belegt.
        owner: InsertOwner,
        /// Wo das Menü stand.
        at: Point<Pixels>,
    },
    /// Rechtsklick auf Fader oder Pan: das Menü "MIDI zuweisen" (ADR 0071).
    MidiMenu {
        /// Der Regler.
        target: ControlTarget,
        /// Die Stelle des Klicks im Fenster.
        at: Point<Pixels>,
    },
    /// "I" einer Spur wurde geklickt. Die Shell schaltet den Zustand um.
    ToggleMonitor {
        /// Die Spur.
        track: TrackId,
    },
    /// Die Wahl des Eingangs einer Spur wurde verlangt, die Shell zeigt die Liste.
    InputMenu {
        /// Die Spur.
        track: TrackId,
        /// Die Stelle im Fenster.
        at: Point<Pixels>,
    },
    /// Den Eingang einer Spur setzen, `None` nimmt die globale Wahl.
    Input {
        /// Die Spur.
        track: TrackId,
        /// Der Eingang.
        input: Option<InputChannels>,
    },
    /// Lautstärke einer Spur in dB, `from` ist der Wert vor diesem Schritt.
    Volume {
        /// Die Spur.
        track: TrackId,
        /// Pegel vor dem Schritt.
        from: f32,
        /// Pegel nach dem Schritt.
        to: f32,
    },
    /// Panorama einer Spur, `from` ist der Wert vor diesem Schritt.
    Pan {
        /// Die Spur.
        track: TrackId,
        /// Panorama vor dem Schritt.
        from: f32,
        /// Panorama nach dem Schritt.
        to: f32,
    },
    /// Mute oder Solo einer Spur wurde umgelegt.
    Flag {
        /// Die Spur.
        track: TrackId,
        /// Welcher Schalter.
        flag: TrackFlag,
        /// Neuer Wert.
        value: bool,
    },
    /// Im Menü eines Insert Platzes wurde etwas gewählt.
    Insert {
        /// Die Spur.
        track: TrackId,
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
        /// Die Wahl.
        choice: InsertChoice,
    },
    /// Ein Effekt wurde auf eine Spur, einen Platz oder den Master gezogen. Die Shell macht
    /// daraus Insert Ereignisse (siehe [`crate::fxdrop::plan_drop`]).
    FxDrop {
        /// Wohin er fiel.
        target: crate::fxdrop::FxTarget,
        /// Was gezogen wurde.
        drag: crate::fxdrop::FxDrag,
        /// Strg beim Loslassen: Platz verschieben statt kopieren.
        ctrl: bool,
    },
    /// Ein Effekt wandert zu einem anderen Besitzer, samt Automation.
    MoveEffect {
        /// Besitzer und Platz vorher.
        from: (crate::fxdrop::FxOwner, usize),
        /// Besitzer und freier Platz danach.
        to: (crate::fxdrop::FxOwner, usize),
    },
    /// Linksklick auf einen belegten Insert Platz: die Shell zeigt das Effektfenster. Kein Edit.
    OpenEffect {
        /// Die Spur.
        track: TrackId,
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
    },
    /// Linksklick auf einen belegten Master Insert Platz: die Shell zeigt das Effektfenster.
    OpenMasterEffect {
        /// Platz im Master, 0 bis 9.
        slot: usize,
    },
    /// Der Name wurde am Kanalzug eingegeben, `name` ist der rohe Text.
    Rename {
        /// Die Spur.
        track: TrackId,
        /// Eingegebener Text, vor dem Kürzen.
        name: String,
    },
    /// Eine Palettenfarbe wurde für die Spur gewählt.
    Color {
        /// Die Spur.
        track: TrackId,
        /// Neue Farbe.
        color: rustdaw_model::Rgb,
    },
    /// Die Spur duplizieren, die Shell nutzt den Befehl der Song Seite.
    Duplicate {
        /// Die Spur.
        track: TrackId,
    },
    /// Die Spur löschen, die Shell nutzt den Befehl der Song Seite.
    Delete {
        /// Die Spur.
        track: TrackId,
    },
    /// Klick auf einen Kanalzug: die Song Seite wählt diese Spur. Kein Edit.
    Select {
        /// Die Spur.
        track: TrackId,
    },
    /// Der Ring eines belegten Insert Platzes wurde geklickt: Bypass umlegen.
    Bypass {
        /// Die Spur.
        track: TrackId,
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
    },
    /// "+" der Send Liste: einen Send auf `target` im ersten freien Platz anlegen.
    AddSend {
        /// Die Spur.
        track: TrackId,
        /// Die Send Spur (Bus).
        target: TrackId,
    },
    /// Pegel eines Sends in dB (Mausrad), `to` ist der neue Wert.
    SendLevel {
        /// Die Spur.
        track: TrackId,
        /// Platz des Sends, 0 bis 9.
        slot: usize,
        /// Neuer Pegel.
        to: f32,
    },
    /// Einen Send entfernen.
    RemoveSend {
        /// Die Spur.
        track: TrackId,
        /// Platz des Sends, 0 bis 9.
        slot: usize,
    },
    /// Ein Insert wurde in seiner Kette von `from` nach `to` gezogen, die Plätze
    /// dazwischen rücken nach.
    MoveInsert {
        /// Die Spur oder der Master.
        owner: FxOwner,
        /// Platz vor dem Ziehen, 0 bis 9.
        from: usize,
        /// Zielplatz, 0 bis 9.
        to: usize,
    },
    /// Abgriff eines Sends: vor (`pre`) oder hinter dem Spur Regler.
    SendPrePost {
        /// Die Spur.
        track: TrackId,
        /// Platz des Sends, 0 bis 9.
        slot: usize,
        /// `true` für Pre, `false` für Post.
        pre: bool,
    },
    /// Panorama eines Sends, `to` ist der neue Wert.
    SendPan {
        /// Die Spur.
        track: TrackId,
        /// Platz des Sends, 0 bis 9.
        slot: usize,
        /// Neues Panorama, -1 links bis 1 rechts.
        to: f32,
    },
    /// Einen Send stumm schalten oder wieder freigeben.
    SendMute {
        /// Die Spur.
        track: TrackId,
        /// Platz des Sends, 0 bis 9.
        slot: usize,
        /// Neuer Wert.
        mute: bool,
    },
    /// Im Menü eines Master Platzes wurde etwas gewählt.
    MasterInsert {
        /// Platz im Master, 0 bis 9.
        slot: usize,
        /// Die Wahl.
        choice: InsertChoice,
    },
    /// Der Ring eines belegten Master Platzes wurde geklickt: Bypass umlegen.
    MasterBypass {
        /// Platz im Master, 0 bis 9.
        slot: usize,
    },
    /// Im Menü des Ausgangs wurde ein Ziel gewählt.
    Output {
        /// Die Spur.
        track: TrackId,
        /// Neues Ziel, `None` für den Master.
        output: Option<TrackId>,
    },
}

/// Das offene Menü an einem Insert Platz.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OpenSlotMenu {
    /// Die Spur, `None` für den Master.
    track: Option<TrackId>,
    slot: usize,
    at: Point<Pixels>,
}

/// Das offene Kontextmenü eines Kanalzugs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OpenStripMenu {
    track: TrackId,
    at: Point<Pixels>,
    /// Ob statt der Einträge die Farbauswahl gezeigt wird.
    colors: bool,
}

/// Der Mixer als gpui Ansicht.
pub struct MixerView {
    project: Arc<Project>,
    /// Die Spuren mit "I", von der Shell gesetzt.
    monitored: HashSet<TrackId>,
    /// Eingänge des Geräts und Eingangspegel, von der Shell gesetzt.
    inputs: InputShow,
    theme: Theme,
    /// Pegel, Peak Hold und Clip Anzeigen aller Kanalzüge und des Masters.
    meters: MixerMeters,
    /// Balken je Kanalzug (`None` ist der Master), jede zeichnet sich allein neu.
    meter_views: HashMap<Option<TrackId>, Entity<MeterBars>>,
    faders: HashMap<TrackId, SliderState>,
    fader_bounds: HashMap<TrackId, Rc<Cell<Bounds<Pixels>>>>,
    pans: HashMap<TrackId, Entity<Slider>>,
    /// Fenster der Insert Spalte, gilt für alle Kanalzüge.
    slot_window: SlotWindow,
    /// Das offene Insert Menü, höchstens eines.
    menu: Option<OpenSlotMenu>,
    /// Das offene Kontextmenü eines Kanalzugs, höchstens eines und nie zusammen mit `menu`.
    strip_menu: Option<OpenStripMenu>,
    /// Die Spur, deren Name gerade geändert wird, mit dem Text im Eingabefeld.
    rename: Option<(TrackId, NameInput)>,
    rename_focus: Option<FocusHandle>,
    /// Das Feld nimmt beim nächsten Zeichnen den Fokus.
    focus_pending: bool,
    /// Der Fokus vor der Eingabe, dorthin geht er nach Enter und Escape zurück.
    restore_focus: Option<FocusHandle>,
    release_focus: bool,
}

impl EventEmitter<MixerEvent> for MixerView {}

/// Meldet einen Rechtsklick auf Fader oder Pan, die Shell zeigt das Menü.
fn midi_menu(
    _: &mut MixerView,
    target: ControlTarget,
    at: Point<Pixels>,
    cx: &mut Context<MixerView>,
) {
    cx.emit(MixerEvent::MidiMenu { target, at });
}

impl MixerView {
    /// Leerer Mixer ohne Projekt.
    pub fn new(theme: Theme) -> Self {
        Self {
            project: Arc::new(Project::new("")),
            theme,
            meters: MixerMeters::new(),
            meter_views: HashMap::new(),
            monitored: HashSet::new(),
            inputs: InputShow::default(),
            faders: HashMap::new(),
            fader_bounds: HashMap::new(),
            pans: HashMap::new(),
            slot_window: SlotWindow::default(),
            menu: None,
            strip_menu: None,
            rename: None,
            rename_focus: None,
            focus_pending: false,
            restore_focus: None,
            release_focus: false,
        }
    }

    /// Übernimmt den maßgeblichen Projektstand und überschreibt lokale Änderungen. Ein Fader
    /// oder Pan Regler, der gerade gezogen wird, behält seinen Wert bis zum Loslassen.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.project = project;
        let ids = strip_order(&self.project);
        self.faders.retain(|id, _| ids.contains(id));
        self.fader_bounds.retain(|id, _| ids.contains(id));
        self.pans.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some((volume, pan)) = self.project.track(id).map(|t| (t.volume_db, t.pan)) else {
                continue;
            };
            self.faders
                .entry(id)
                .or_insert_with(|| {
                    SliderState::new(Scale::Level, volume).with_default(FADER_RESET_DB)
                })
                .set_value(volume);
            self.fader_bounds.entry(id).or_default();
            if let Some(slider) = self.pans.get(&id) {
                slider.update(cx, |s, cx| s.set_value(pan, cx));
            } else {
                let theme = self.theme;
                let slider = cx.new(|_| Slider::new(Scale::Pan, pan, theme).with_width(PAN_W));
                cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let SliderEvent::Changed(pan) = *event;
                    this.set_pan(id, pan, cx);
                })
                .detach();
                self.pans.insert(id, slider);
            }
        }
        cx.notify();
    }

    /// Übernimmt Eingänge und Eingangspegel von der Shell.
    pub(crate) fn set_inputs(&mut self, inputs: InputShow, cx: &mut Context<Self>) {
        self.inputs = inputs;
        cx.notify();
    }

    /// Übernimmt die Spuren mit "I" von der Shell. Zeichnet nur bei Änderung neu.
    pub fn set_monitored(&mut self, monitored: &HashSet<TrackId>, cx: &mut Context<Self>) {
        if self.monitored != *monitored {
            self.monitored.clone_from(monitored);
            cx.notify();
        }
    }

    /// Wechselt das Farbschema.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for slider in self.pans.values() {
            slider.update(cx, |s, cx| s.set_theme(theme, cx));
        }
        cx.notify();
    }

    /// Übernimmt die Pegel aus [`Event::Level`], andere Ereignisse werden übergangen. Spuren
    /// ohne Pegel zeigen einen leeren Meter.
    pub fn apply_levels(&mut self, events: &[Event], cx: &mut Context<Self>) {
        let mut any = false;
        for event in events.iter().filter(|e| matches!(e, Event::Level { .. })) {
            self.meters.apply(event);
            any = true;
        }
        if any {
            self.push_meters(cx);
            cx.notify();
        }
    }

    /// Liegt der Fokus im Mixer, also in der Namenseingabe eines Kanalzugs.
    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.rename_focus
            .as_ref()
            .is_some_and(|focus| focus.contains_focused(window, cx))
    }

    /// Übernimmt eine offene Namenseingabe, weil der Mixer verschwindet, wie ein Klick daneben.
    /// Verborgen zeichnet der Mixer nicht und kann den Fokus nicht selbst zurückgeben, die Shell
    /// holt ihn deshalb zu sich. Ohne Eingabe passiert nichts.
    pub fn finish_rename(&mut self, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        self.focus_pending = false;
        self.release_focus = false;
        self.restore_focus = None;
    }

    /// Lässt Balken und Peak Linien um `dt` Sekunden altern und gibt sie an die Meter, nur wenn
    /// sich etwas geändert hat. Zahlenanzeige und Clip Lampe ändert ein Takt nie, sie kommen
    /// mit dem Pegel Ereignis der Engine und beim Zurücksetzen, deshalb braucht der Mixer selbst keinen
    /// Neuzeichnen Aufruf und der Takt baut keine Zustandskopie.
    pub fn tick_meters(&mut self, dt: f32, cx: &mut Context<Self>) {
        if self.meters.tick(dt) {
            self.push_meters(cx);
        }
    }

    /// Löscht alle Clip Anzeigen, auch die des Masters.
    pub fn reset_all_clips(&mut self, cx: &mut Context<Self>) {
        self.meters.reset_all_clips();
        self.push_meters(cx);
        cx.notify();
    }

    /// Ändert den Projektstand lokal und gibt `None` zurück, wenn die Spur fehlt.
    fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        Arc::make_mut(&mut self.project).track_mut(id)
    }

    fn set_volume(&mut self, id: TrackId, to: f32, cx: &mut Context<Self>) {
        let to = clamp_db(to);
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let from = track.volume_db;
        if from == to {
            return;
        }
        track.volume_db = to;
        cx.emit(MixerEvent::Volume {
            track: id,
            from,
            to,
        });
        cx.notify();
    }

    fn set_pan(&mut self, id: TrackId, to: f32, cx: &mut Context<Self>) {
        let to = clamp_pan(to);
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let from = track.pan;
        if from == to {
            return;
        }
        track.pan = to;
        cx.emit(MixerEvent::Pan {
            track: id,
            from,
            to,
        });
        cx.notify();
    }

    fn toggle_flag(&mut self, id: TrackId, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let slot = match flag {
            TrackFlag::Mute => &mut track.mute,
            TrackFlag::Solo => &mut track.solo,
            TrackFlag::RecArm => return,
        };
        *slot = !*slot;
        let value = *slot;
        cx.emit(MixerEvent::Flag {
            track: id,
            flag,
            value,
        });
        cx.notify();
    }

    /// Öffnet das Menü am Insert Platz `slot` der Spur an der Stelle `at`.
    pub(crate) fn open_slot_menu(
        &mut self,
        track: Option<TrackId>,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.strip_menu = None;
        self.menu = Some(OpenSlotMenu { track, slot, at });
        cx.notify();
    }

    fn close_slot_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Meldet die Wahl im Menü. Die Shell macht daraus den Edit der Song Seite und gibt den
    /// neuen Stand über [`MixerView::set_project`] zurück, deshalb ändert die Ansicht nichts selbst.
    fn pick_slot(&mut self, choice: InsertChoice, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        cx.emit(match menu.track {
            Some(track) => MixerEvent::Insert {
                track,
                slot: menu.slot,
                choice,
            },
            None => MixerEvent::MasterInsert {
                slot: menu.slot,
                choice,
            },
        });
        cx.notify();
    }

    /// Schaltet die Insert Spalte aller Kanalzüge zwischen A bis E und F bis J um.
    fn toggle_slot_window(&mut self, cx: &mut Context<Self>) {
        self.slot_window = match self.slot_window {
            SlotWindow::AE => SlotWindow::FJ,
            SlotWindow::FJ => SlotWindow::AE,
        };
        self.menu = None;
        cx.notify();
    }

    /// Das Insert Menü, `None` wenn keins offen ist oder Spur und Platz nicht mehr passen
    /// (etwa nach einem Undo).
    fn slot_menu_element(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = self.theme;
        let menu = self.menu?;
        let kind = match menu.track {
            Some(track) => slot_menu(self.project.track(track)?, menu.slot),
            None => slot_menu_of(&self.project.master_inserts, menu.slot),
        }?;
        let owner = menu.track.map_or(InsertOwner::Master, InsertOwner::Track);
        let at = menu.at;
        let panel = match kind {
            SlotMenu::Free { instruments } => EffectMenu::new(
                format!("mixer-insert-menu-{:?}-{}", menu.track, menu.slot),
                instruments,
                &t,
                cx.listener(|this, index: &usize, _, cx| {
                    this.pick_slot(InsertChoice::Effect(*index), cx);
                }),
                cx.listener(|this, _: &(), _, cx| this.close_slot_menu(cx)),
            )
            .with_chains(cx.listener(move |this, _: &(), _, cx| {
                this.close_slot_menu(cx);
                cx.emit(MixerEvent::OpenChains { owner, at });
            }))
            .into_any_element(),
            SlotMenu::Taken => self.taken_menu(owner, at, cx),
        };
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    /// Das Menü eines belegten Platzes.
    fn taken_menu(
        &self,
        owner: InsertOwner,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = self.theme;
        let mut panel = div()
            .id("mixer-insert-menu")
            .flex()
            .flex_col()
            .w(px(INSERT_MENU_W))
            .max_h(px(MENU_MAX_H))
            .overflow_y_scroll()
            .py_1()
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.close_slot_menu(cx);
            }));
        panel = panel.child(
            div()
                .id("mixer-insert-menu-chains")
                .debug_selector(|| "mixer-insert-menu-chains".into())
                .flex()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text))
                .cursor_pointer()
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(CHAINS_ENTRY)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_slot_menu(cx);
                    cx.emit(MixerEvent::OpenChains { owner, at });
                })),
        );
        let remove = InsertChoice::Remove;
        panel
            .child(
                div()
                    .id("mixer-insert-menu-remove")
                    .flex()
                    .items_center()
                    .h(px(INSERT_MENU_ITEM_H))
                    .px(px(INSERT_MENU_PAD_X))
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text))
                    .cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .child(choice_label(remove))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_slot(remove, cx))),
            )
            .into_any_element()
    }

    /// Öffnet das Kontextmenü eines Kanalzugs an der Stelle `at`.
    fn open_strip_menu(&mut self, track: TrackId, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = None;
        self.strip_menu = Some(OpenStripMenu {
            track,
            at,
            colors: false,
        });
        cx.notify();
    }

    fn close_strip_menu(&mut self, cx: &mut Context<Self>) {
        if self.strip_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Führt einen Eintrag des Strip Menüs aus. Umbenennen und Farbe öffnen Oberfläche, alles
    /// andere wird zum Ereignis, das die Shell zum Edit macht.
    fn pick_strip_action(&mut self, action: StripAction, cx: &mut Context<Self>) {
        let Some(menu) = self.strip_menu else { return };
        match action {
            StripAction::Colors => {
                self.strip_menu = Some(OpenStripMenu {
                    colors: true,
                    ..menu
                });
                cx.notify();
                return;
            }
            StripAction::Rename => self.begin_rename(menu.track, cx),
            _ => {
                let event = self
                    .project
                    .track(menu.track)
                    .and_then(|t| action_event(t, action));
                match event {
                    Some(MixerEvent::Volume { track, to, .. }) => self.set_volume(track, to, cx),
                    Some(MixerEvent::Pan { track, to, .. }) => self.set_pan(track, to, cx),
                    Some(MixerEvent::Flag { track, flag, .. }) => {
                        self.toggle_flag(track, flag, cx);
                    }
                    _ => {}
                }
            }
        }
        self.strip_menu = None;
        cx.notify();
    }

    /// Meldet die gewählte Farbe. Die Shell macht den Edit der Song Seite daraus.
    fn pick_color(&mut self, color: rustdaw_model::Rgb, cx: &mut Context<Self>) {
        let Some(menu) = self.strip_menu.take() else {
            return;
        };
        if let Some(event) = color_event(&self.project, menu.track, color) {
            cx.emit(event);
        }
        cx.notify();
    }

    /// Beginnt die Namenseingabe am Kanalzug. Das Feld nimmt beim nächsten Zeichnen den Fokus.
    fn begin_rename(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(t) = self.project.track(track) else {
            return;
        };
        self.rename = Some((track, NameInput::new(&t.name)));
        self.menu = None;
        self.strip_menu = None;
        if self.rename_focus.is_none() {
            self.rename_focus = Some(cx.focus_handle());
        }
        self.focus_pending = true;
        cx.notify();
    }

    /// Meldet den eingegebenen Namen. Leer oder unverändert ergibt in der Shell keinen Edit.
    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some((track, input)) = self.rename.take() else {
            return;
        };
        self.release_focus = true;
        cx.emit(MixerEvent::Rename {
            track,
            name: input.text().to_string(),
        });
        cx.notify();
    }

    /// Bricht die Namenseingabe ab, der Name bleibt.
    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            self.release_focus = true;
            cx.notify();
        }
    }

    fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some((_, input)) = &mut self.rename {
            input.push_text(text);
            cx.notify();
        }
    }

    /// Eine Taste im Eingabefeld: Enter übernimmt, Escape bricht ab, sonst wird getippt.
    fn on_rename_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "enter" => self.commit_rename(cx),
            "escape" => self.cancel_rename(cx),
            "backspace" => {
                if let Some((_, input)) = &mut self.rename {
                    input.backspace();
                }
                cx.notify();
            }
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    self.type_text(text, cx);
                }
            }
        }
    }

    /// Name des Kanalzugs: Text (Doppelklick ändert ihn, zu langer Name endet mit Ellipse und
    /// steht im Tooltip voll) oder das Eingabefeld.
    fn strip_name(&self, track: &Track, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let id = track.id;
        let base = div()
            .w(px(STRIP_W - 12.0))
            .px(px(4.0))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text));
        match (&self.rename, &self.rename_focus) {
            (Some((rename_id, input)), Some(focus)) if *rename_id == id => base
                .id(format!("mixer-name-input-{}", id.0))
                .key_context("MixerRename")
                .track_focus(focus)
                .flex()
                .justify_end()
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded(px(CHIP_RADIUS))
                .bg(Hsla::from(t.control))
                .child(typed(input.text().to_owned()))
                .on_key_down(cx.listener(|this, event, _, cx| this.on_rename_key(event, cx)))
                // Der Eingabe gehören Leertaste, Tab, Strg+Tab, F9, Undo und die Palette, solange
                // sie läuft: sonst startet beim Tippen die Wiedergabe, der Mixer schließt sich
                // oder die Seite wechselt.
                .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.type_text(" ", cx)))
                .on_action(cx.listener(|_, _: &TogglePage, _, _| {}))
                .on_action(cx.listener(|_, _: &ShowMixer, _, _| {}))
                .on_action(cx.listener(|_, _: &ToggleMixerFull, _, _| {}))
                .on_action(cx.listener(|_, _: &Undo, _, _| {}))
                .on_action(cx.listener(|_, _: &Redo, _, _| {}))
                .on_action(cx.listener(|_, _: &OpenCommandPalette, _, _| {}))
                .on_action(cx.listener(|_, _: &RenameTrack, _, _| {}))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.commit_rename(cx)))
                .into_any_element(),
            _ => {
                let full = SharedString::from(strip_title(StripKind::Track, Some(track)));
                let theme = self.theme;
                base.id(format!("mixer-name-{}", id.0))
                    .truncate()
                    .child(full.clone())
                    .hint(move || NameTip(full.clone(), theme))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.begin_rename(id, cx);
                            }
                        }),
                    )
                    .into_any_element()
            }
        }
    }

    /// Das Kontextmenü eines Kanalzugs, `None` wenn keins offen ist oder die Spur fehlt.
    fn strip_menu_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let menu = self.strip_menu?;
        let track = self.project.track(menu.track)?;
        let mut panel = div()
            .flex()
            .flex_col()
            .w(px(STRIP_MENU_W))
            .py_1()
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.close_strip_menu(cx);
            }));
        if menu.colors {
            let cells = swatches(&self.project, &t.track_palette, menu.track);
            let mut grid = div()
                .flex()
                .flex_wrap()
                .gap(px(SWATCH_GAP))
                .p(px(INSERT_MENU_PAD_X))
                .w(px(
                    SWATCH_COLUMNS as f32 * (SWATCH_SIZE + SWATCH_GAP) + 2.0 * INSERT_MENU_PAD_X
                ));
            for (i, cell) in cells.into_iter().enumerate() {
                let color = cell.color;
                let mut el = div()
                    .id(format!("mixer-color-{i}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(SWATCH_SIZE))
                    .rounded(px(CHIP_RADIUS))
                    .border_2()
                    .border_color(if cell.current {
                        Hsla::from(t.text)
                    } else {
                        rgb_hsla(color)
                    })
                    .bg(rgb_hsla(color))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_color(color, cx)));
                if cell.used_by.is_some() {
                    // Der Punkt zeigt: die Farbe trägt schon eine andere Spur, beide tauschen.
                    el = el.child(
                        div()
                            .size(px(4.0))
                            .rounded_full()
                            .bg(Hsla::from(t.background)),
                    );
                }
                grid = grid.child(el);
            }
            panel = panel.child(grid);
        } else {
            for (i, action) in strip_menu(StripKind::Track).iter().copied().enumerate() {
                panel = panel.child(
                    div()
                        .id(format!("mixer-strip-menu-{i}"))
                        .flex()
                        .items_center()
                        .h(px(INSERT_MENU_ITEM_H))
                        .px(px(INSERT_MENU_PAD_X))
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text))
                        .cursor_pointer()
                        .hover(|s| s.bg(Hsla::from(t.control)))
                        .child(action_label(action, track))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pick_strip_action(action, cx);
                        })),
                );
            }
        }
        Some(
            deferred(
                anchored()
                    .position(menu.at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    /// Mausposition als Pixel entlang der Fader Bahn.
    fn fader_x(&self, id: TrackId, y: Pixels) -> f32 {
        let origin = self.fader_bounds.get(&id).map_or(0.0, |b| {
            let b = b.get();
            f32::from(b.origin.y)
        });
        fader_pixel(f32::from(y) - origin, FADER_H)
    }

    fn fader_down(&mut self, id: TrackId, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = self.fader_x(id, event.position.y);
        let Some(state) = self.faders.get_mut(&id) else {
            return;
        };
        let changed = if event.click_count >= 2 {
            state.end_drag();
            state.reset()
        } else {
            state.begin_drag(x, FADER_H, event.modifiers.shift)
        };
        let value = state.value();
        if changed {
            self.set_volume(id, value, cx);
        }
        cx.notify();
    }

    fn fader_move(&mut self, id: TrackId, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let x = self.fader_x(id, event.position.y);
        let Some(state) = self.faders.get_mut(&id) else {
            return;
        };
        if !state.is_dragging() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb des Fensters losgelassen.
            state.end_drag();
            cx.notify();
            return;
        }
        let changed = state.drag_to(x, FADER_H, event.modifiers.shift);
        let value = state.value();
        if changed {
            self.set_volume(id, value, cx);
        }
    }

    fn fader_up(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if let Some(state) = self.faders.get_mut(&id) {
            state.end_drag();
            cx.notify();
        }
    }

    /// Ein senkrechter Fader mit Wert, siehe [`MixerView`].
    fn fader(&self, track: &Track, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let state = self.faders.get(&id);
        let frac = state.map_or(0.0, SliderState::frac);
        let dragging = state.is_some_and(SliderState::is_dragging);
        let bounds = self.fader_bounds.get(&id).cloned().unwrap_or_default();
        let entity = cx.entity();
        let top = thumb_top(frac, FADER_H, FADER_THUMB_H);
        let bar_x = (FADER_THUMB_W - FADER_TRACK_W) / 2.0;
        let rail = |h: f32, color| {
            div()
                .absolute()
                .left(px(bar_x))
                .bottom_0()
                .w(px(FADER_TRACK_W))
                .h(px(h))
                .rounded_full()
                .bg(Hsla::from(color))
        };
        let fader = div()
            .relative()
            .flex_none()
            .w(px(FADER_THUMB_W))
            .h(px(FADER_H))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.fader_down(id, event, cx);
                }),
            )
            .child(rail(FADER_H, t.meter_bg))
            .child(rail(frac * FADER_H, t.accent))
            .child(
                div()
                    .absolute()
                    .top(px(top))
                    .left_0()
                    .w(px(FADER_THUMB_W))
                    .h(px(FADER_THUMB_H))
                    .rounded(px(CHIP_RADIUS))
                    .border(px(2.0))
                    .border_color(Hsla::from(t.text))
                    .bg(Hsla::from(t.panel)),
            )
            .child(
                // Misst die Bahn und hört, solange gezogen wird, im ganzen Fenster ab.
                canvas(
                    move |b, _, _| bounds.set(b),
                    move |_, (), window, _| {
                        if !dragging {
                            return;
                        }
                        let moved = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                moved.update(cx, |this, cx| this.fader_move(id, event, cx));
                            }
                        });
                        let released = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                released.update(cx, |this, cx| this.fader_up(id, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        midi_click(fader, ControlTarget::TrackVolume(id), cx, midi_menu)
    }

    fn flag_button(
        &self,
        track: &Track,
        flag: TrackFlag,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let (letter, tag, on, active) = match flag {
            TrackFlag::Solo => ("S", "solo", track.solo, t.solo),
            _ => ("M", "mute", track.mute, t.mute),
        };
        let button = div()
            .id(format!("mixer-{tag}-{}", id.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TRACK_BUTTON))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .child(letter);
        let button = if on {
            button
                .bg(Hsla::from(active))
                .border_color(Hsla::from(active))
                .text_color(Hsla::from(t.background))
        } else {
            button
                .bg(Hsla::from(t.control))
                .border_color(Hsla::from(t.border))
                .text_color(Hsla::from(t.text))
        };
        button
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_flag(id, flag, cx)))
    }

    /// "I" neben M und S: den Eingang der Audio Spur mithören (ADR 0027).
    fn monitor_button(&self, track: &Track, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let tip = SharedString::from(self.inputs.tip(track));
        let button = div()
            .id(format!("mixer-monitor-{}", id.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TRACK_BUTTON))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .child("I");
        let button = if self.monitored.contains(&id) {
            button
                .bg(Hsla::from(t.status_ok))
                .border_color(Hsla::from(t.status_ok))
                .text_color(Hsla::from(t.background))
        } else {
            button
                .bg(Hsla::from(t.control))
                .border_color(Hsla::from(t.border))
                .text_color(Hsla::from(t.text))
        };
        button
            .when(self.inputs.missing(track), |b| {
                b.border_color(Hsla::from(t.meter_warn))
            })
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .hint(move || NameTip(tip.clone(), t))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(MixerEvent::InputMenu {
                        track: id,
                        at: e.position,
                    });
                }),
            )
            .on_click(
                cx.listener(move |_, _, _, cx| cx.emit(MixerEvent::ToggleMonitor { track: id })),
            )
    }

    /// Die Balken Ansicht des Kanalzugs, `None` ist der Master.
    fn meter(&self, key: Option<TrackId>) -> Option<Entity<MeterBars>> {
        self.meter_views.get(&key).cloned()
    }

    /// Legt für jede Spur und den Master die Balken Ansicht an und gibt allen das Farbschema.
    fn sync_meter_views(&mut self, order: &[TrackId], cx: &mut Context<Self>) {
        let theme = self.theme;
        for key in order.iter().map(|id| Some(*id)).chain([None]) {
            let strip = self.strip_of(key);
            let view = self.meter_views.entry(key).or_insert_with(|| {
                cx.new(|_| {
                    let mut bars = MeterBars::new(theme, FADER_H);
                    bars.set_strip(strip);
                    bars
                })
            });
            view.update(cx, |bars, cx| {
                if bars.set_look(theme, FADER_H) {
                    cx.notify();
                }
            });
        }
    }

    fn strip_of(&self, key: Option<TrackId>) -> Option<StripMeter> {
        match key {
            Some(id) => self.meters.track(id).copied(),
            None => Some(*self.meters.master()),
        }
    }

    /// Gibt den Pegelstand an die Balken, jede Ansicht benachrichtigt sich nur bei Änderung.
    fn push_meters(&self, cx: &mut Context<Self>) {
        for (key, view) in &self.meter_views {
            let strip = self.strip_of(*key);
            view.update(cx, |bars, cx| {
                if bars.set_strip(strip) {
                    cx.notify();
                }
            });
        }
    }

    /// Zeile über dem Meter: Clip Anzeige links und Zahlenanzeige des größten Pegels rechts.
    /// Ein Klick auf die Anzeige löscht den Clip, ein Klick auf die Zahl den Peak.
    fn meter_readout(
        &self,
        target: MeterTarget,
        strip: Option<&StripMeter>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let key = match target {
            MeterTarget::Master => "master".to_string(),
            MeterTarget::Track(id) => id.0.to_string(),
        };
        let clipped = strip.is_some_and(StripMeter::clipped);
        let hot = strip.is_some_and(|s| level_zone(s.max_db()) == LevelZone::Clip);
        let text = strip.map_or_else(|| StripMeter::new().readout(), StripMeter::readout);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .w(px(READOUT_W))
            .child(
                div()
                    .id(format!("mixer-clip-{key}"))
                    .flex_none()
                    .w(px(CLIP_LED_W))
                    .h(px(CLIP_LED_H))
                    .rounded(px(CHIP_RADIUS))
                    .cursor_pointer()
                    .bg(Hsla::from(if clipped { t.meter_clip } else { t.meter_bg }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.meters.reset_clip(target);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id(format!("mixer-peak-{key}"))
                    .text_size(px(FONT_SMALL))
                    .cursor_pointer()
                    .text_color(Hsla::from(if hot { t.meter_clip } else { t.text_muted }))
                    .hover(|s| s.text_color(Hsla::from(t.text)))
                    .child(text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.meters.reset_peak(target);
                        cx.notify();
                    })),
            )
    }

    /// Die dB Skala neben dem Meter: kurze Striche und Zahlen auf der Kennlinie des Faders.
    fn meter_scale(&self) -> impl IntoElement {
        let t = self.theme;
        let marks = scale_ticks(FADER_H).into_iter().map(|(db, y)| {
            div()
                .absolute()
                .left_0()
                .top(px(y - TICK_FONT / 2.0 - 1.0))
                .flex()
                .items_center()
                .gap(px(2.0))
                .text_size(px(TICK_FONT))
                .text_color(Hsla::from(t.text_dim))
                .child(div().w(px(3.0)).h(px(1.0)).bg(Hsla::from(t.text_dim)))
                .child(format_tick_label(db))
        });
        div()
            .relative()
            .flex_none()
            .w(px(SCALE_W))
            .h(px(FADER_H))
            .children(marks)
    }

    fn strip_frame(&self, opacity: f32) -> gpui::Div {
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .w(px(STRIP_W))
            .h_full()
            .py(px(8.0))
            .border_r_1()
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text))
            .opacity(opacity)
    }

    /// Macht ein Element zum Ziel für gezogene Effekte, sie gehen als `MixerEvent::FxDrop` an die
    /// Shell.
    fn fx_zone<E: InteractiveElement>(&self, el: E, target: FxTarget, cx: &mut Context<Self>) -> E {
        let this = cx.entity().downgrade();
        fxdrop::drop_zone(el, &self.theme, move |drag, ctrl, _, cx| {
            let drag = drag.clone();
            this.update(cx, |_, cx| {
                cx.emit(MixerEvent::FxDrop { target, drag, ctrl })
            })
            .ok();
        })
    }

    fn strip(&self, track: &Track, project: &Project, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let opacity = strip_opacity(is_audible(project, id));
        let name = self.strip_name(track, cx);
        let (window_toggle, slots) = self.slot_list(Some(id), &track.inserts, cx);
        let pan = self.pans.get(&id).cloned();
        let strip_meter = self.meters.track(id);
        let frame = self
            .strip_frame(opacity)
            .id(format!("mixer-strip-{}", id.0));
        self.fx_zone(frame, FxTarget::Track(id), cx)
            .pt_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| cx.emit(MixerEvent::Select { track: id })),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.open_strip_menu(id, e.position, cx);
                }),
            )
            .child(
                div()
                    .w_full()
                    .h(px(COLOR_BAR_H))
                    .flex_none()
                    .bg(rgb_hsla(track.color)),
            )
            .child(name)
            .child(window_toggle)
            .child(slots)
            .children(pan.map(|pan| {
                midi_click(div().child(pan), ControlTarget::TrackPan(id), cx, midi_menu)
            }))
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(format_pan(track.pan)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(self.flag_button(track, TrackFlag::Mute, cx))
                    .child(self.flag_button(track, TrackFlag::Solo, cx))
                    .when(crate::monitor::has_monitor_button(track), |row| {
                        row.child(self.monitor_button(track, cx))
                    }),
            )
            .children(
                self.inputs
                    .meter(id)
                    .map(|m| div().w(px(READOUT_W)).child(m)),
            )
            .child(self.meter_readout(MeterTarget::Track(id), strip_meter, cx))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(self.fader(track, cx))
                    .children(self.meter(Some(id))),
            )
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(format!("{} dB", format_db(track.volume_db))),
            )
    }

    /// Umschalter des Insert Fensters und die fünf Plätze darin, für eine Spur oder (`None`)
    /// den Master. Linksklick auf ein Plugin einer Spur öffnet das Effektfenster, beim Master
    /// (das Fenster kennt nur Spuren) das Menü mit "Entfernen".
    fn slot_list(
        &self,
        track: Option<TrackId>,
        inserts: &[Slot],
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let t = self.theme;
        let key = track.map_or_else(|| "master".to_string(), |id| id.0.to_string());
        let slots = slot_rows_of(inserts, self.slot_window)
            .into_iter()
            .map(|row| {
                let (label, color) = match &row.plugin {
                    None => ("+".to_string(), t.text_muted),
                    Some(name) => (name.clone(), if row.bypass { t.text_dim } else { t.text }),
                };
                let slot = row.slot;
                let filled = row.plugin.is_some();
                let owner = track.map_or(FxOwner::Master, FxOwner::Track);
                let drop_target = match track {
                    Some(id) => FxTarget::Slot(id, slot),
                    None => FxTarget::MasterSlot(slot),
                };
                let drag = row.plugin.as_ref().map(|name| FxDrag {
                    source: FxSource::Slot { owner, slot },
                    label: name.clone(),
                });
                let item = div()
                    .id(format!("mixer-insert-{key}-{slot}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.0))
                    .w(px(STRIP_W - 12.0))
                    .h(px(SLOT_H))
                    .px(px(4.0))
                    .rounded(px(CHIP_RADIUS))
                    .bg(Hsla::from(t.control))
                    .text_size(px(FONT_SMALL))
                    .cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(t.border)))
                    .child(
                        div()
                            .text_color(Hsla::from(t.text_dim))
                            .child(row.letter.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(Hsla::from(color))
                            .child(label),
                    )
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        match (filled, track) {
                            (true, Some(track)) => {
                                this.menu = None;
                                cx.emit(MixerEvent::OpenEffect { track, slot });
                                cx.notify();
                            }
                            (true, None) => {
                                this.menu = None;
                                cx.emit(MixerEvent::OpenMasterEffect { slot });
                                cx.notify();
                            }
                            _ => this.open_slot_menu(track, slot, e.position(), cx),
                        }
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            // Der Platz hat sein eigenes Menü, nicht das des Kanalzugs.
                            cx.stop_propagation();
                            this.open_slot_menu(track, slot, e.position, cx);
                        }),
                    );
                let item = match drag {
                    Some(drag) => fxdrop::drag_source(item, drag, t),
                    None => item,
                };
                self.fx_zone(item, drop_target, cx)
            })
            .collect::<Vec<_>>();
        let window_toggle = div()
            .id(format!("mixer-insert-window-{key}"))
            .cursor_pointer()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text_muted))
            .hover(|s| s.text_color(Hsla::from(t.text)))
            .child(format!("INSERTS {}", self.slot_window.label()))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_slot_window(cx)));
        (
            window_toggle.into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(slots)
                .into_any_element(),
        )
    }

    fn master_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (window_toggle, slots) = self.slot_list(None, &self.project.master_inserts, cx);
        let frame = self.strip_frame(1.0).id("mixer-strip-master");
        self.fx_zone(frame, FxTarget::Master, cx)
            .border_l_1()
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text))
                    .child(strip_title(StripKind::Master, None)),
            )
            .child(window_toggle)
            .child(slots)
            .child(self.meter_readout(MeterTarget::Master, Some(self.meters.master()), cx))
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .children(self.meter(None))
                    .child(self.meter_scale()),
            )
    }
}

impl Render for MixerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_pending {
            self.focus_pending = false;
            if let Some(focus) = &self.rename_focus {
                if self.restore_focus.is_none() {
                    self.restore_focus = window.focused(cx);
                }
                window.focus(focus, cx);
            }
        } else if self.release_focus {
            self.release_focus = false;
            if let Some(back) = self.restore_focus.take() {
                window.focus(&back, cx);
            }
        }
        let t = self.theme;
        let project = self.project.clone();
        let order = strip_order(&project);
        self.sync_meter_views(&order, cx);
        let strips: Vec<_> = order
            .into_iter()
            .filter_map(|id| project.track(id))
            .map(|track| self.strip(track, &project, cx).into_any_element())
            .collect();
        let menu = self.slot_menu_element(cx);
        let strip_menu = self.strip_menu_element(cx);
        div()
            .flex()
            .size_full()
            .bg(Hsla::from(t.surface))
            .children(menu)
            .children(strip_menu)
            .child(
                div()
                    .id("mixer-strips")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .children(strips),
            )
            .child(self.master_strip(cx))
    }
}
