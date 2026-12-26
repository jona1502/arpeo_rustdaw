//! Vollbild Mixer als gpui Ansicht, siehe [`crate::mixer::full`].
//!
//! Wie der untere Mixer kennt die Ansicht keine Historie: Fader, Pan und Flags wendet sie
//! sofort lokal an, damit sie flüssig folgen, und meldet sie als [`FullMixerEvent::Mixer`].
//! Inserts und Sends meldet sie nur, den neuen Stand gibt die Shell über
//! [`FullMixerView::set_project`] zurück. Der Master Fader ist die Master Lautstärke der
//! Transportleiste ([`FullMixerEvent::MasterVolume`]), kein Projekt Edit.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Bounds, Context, DispatchPhase, Entity, EventEmitter, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, point, px,
};
use rustdaw_model::{Project, Slot, Track, TrackId};
use rustdaw_protocol::Event;

use crate::assets::{Icon, icon};
use crate::chrome::volume::wheel_db;
use crate::design::{
    CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL, ICON_S, INSERT_MENU_ITEM_H,
    INSERT_MENU_PAD_X, INSERT_MENU_W, MENU_MAX_H,
};
use crate::fx_chains::CHAINS_ENTRY;
use crate::fxdrop::{self, FxDrag, FxOwner, FxSource, FxTarget};
use crate::history::TrackFlag;
use crate::master_loudness::{LoudnessView, true_peak_over};
use crate::midi_learn::ControlTarget;
use crate::mixer::full::filter::{
    LoudnessSlot, MixerTab, OutputFilter, Rows, Sections, bus_label, buses, filter_label,
    filter_options, loudness_slot, resolve_bus, resolve_filter, sections, visible_strips,
};
use crate::mixer::full::inspector::{self, InspectorState};
use crate::mixer::full::layout::{
    AREA_PAD, BUTTONS_H, HEADER_H, INSERT_ROW_H, MIN_TICK_GAP, OUTPUT_H, PAN_BLOCK_H, PAN_KNOB,
    READOUT_H, ROW_GAP, SECTION_GAP, SECTION_LABEL_H, SEND_ROW_H, STRIP_GAP, STRIP_PAD, STRIP_W,
    SUBBAR_H, area_height, fader_height, fader_ticks, fixed_height, list_height,
};
use crate::mixer::full::rows::{
    InsertRow, SendLine, db_label, insert_rows_of, lufs_text, pan_label, send_lines, true_peak_text,
};
use crate::mixer::layout::{fader_pixel, strip_opacity, thumb_top};
use crate::mixer::meter_view::MeterBars;
use crate::mixer::meters::MixerMeters;
use crate::mixer::output::{output_label, output_options};
use crate::mixer::strip::is_audible;
use crate::mixer::view::MixerEvent;
use crate::mixer::view::NameTip;
use crate::mixer::{
    FADER_RESET_DB, InsertChoice, PAN_RESET, choice_label, clamp_db, clamp_pan, slot_menu_of,
};
use crate::mixer::{SlotMenu, slot_menu};
use crate::popup::effect_logic::InsertOwner;
use crate::shell::midi_learn::midi_click;
use crate::song::effect_menu::EffectMenu;
use crate::song::sends::send_targets;
use crate::song::track_list::rgb_hsla;
use crate::theme::Theme;
use crate::widgets::floating::Floating;
use crate::widgets::input_meter::InputShow;
use crate::widgets::knob::{KnobSpec, KnobState, Mapping, Unit};
use crate::widgets::slider::{Scale, SliderState};

/// Kennlinie des Pan Reglers: -1 links, 1 rechts, Mitte als Standard.
const PAN_SPEC: KnobSpec = KnobSpec::new(-1.0, 1.0, PAN_RESET, Mapping::Linear, Unit::None);
/// Beginn und Länge des Drehwegs in Grad (unten links, im Uhrzeigersinn, y nach unten).
const PAN_START_DEG: f32 = 135.0;
const PAN_SWEEP_DEG: f32 = 270.0;
/// Pixel eines Mausrad Schritts bei genauem Weg (Touchpad).
const WHEEL_PIXELS_PER_NOTCH: f32 = 20.0;
/// Breite der dB Skala neben dem Fader.
const SCALE_W: f32 = 24.0;
/// Schriftgröße der dB Skala.
const TICK_FONT: f32 = 9.0;
/// Fader Bahn und Griff.
const FADER_TRACK_W: f32 = 4.0;
const FADER_THUMB_W: f32 = 22.0;
const FADER_THUMB_H: f32 = 14.0;
/// Durchmesser des Rings an einem Insert und des Rec Knopfs.
const RING: f32 = 11.0;
/// Größe von M, S und R.
const FLAG_BUTTON: f32 = 22.0;
/// Breite eines Aufklappfelds in der oberen Leiste.
const DROPDOWN_W: f32 = 150.0;
/// Höhe von Reitern und Aufklappfeldern der oberen Leiste.
const SUBBAR_CONTROL_H: f32 = 30.0;
/// Seitenlänge der Spurfarbe in der Kopfzeile.
const SWATCH: f32 = 13.0;
/// Höhe der Felder LUFS und True Peak am Master.
const MASTER_FIELD_H: f32 = 40.0;
/// Rand des gewählten Kanalzugs.
const SELECTED_BORDER: f32 = 2.0;

/// Was der Vollbild Mixer meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum FullMixerEvent {
    /// Dieselben Ereignisse wie im unteren Mixer, die Shell macht daraus Edits.
    Mixer(MixerEvent),
    /// Neuer Wert der Master Lautstärke in dB (Fader am Master).
    MasterVolume(f32),
    /// Klick auf LUFS oder True Peak am Master: die Messung zurücksetzen.
    ResetLoudness,
    /// Ein Regler im Effekt Reiter des Inspektors: die Shell setzt den Wert in den Effektwerten
    /// und schickt ihn an die Engine (wie im Effektfenster, kein Undo).
    FxParam {
        /// Spur und Insert Platz.
        key: crate::popup::effect_logic::Key,
        /// Art des Effekts.
        kind: crate::fx_params::FxKind,
        /// Engine Index des Parameters.
        index: usize,
        /// Neuer Wert.
        value: f32,
    },
    /// "I" einer Spur wurde geklickt, die Shell schaltet das Mithören (ADR 0027).
    ToggleMonitor(TrackId),
    /// Der Inspektor wurde auf- (`true`) oder eingeklappt, die Shell merkt es sich.
    InspectorOpen(bool),
}

/// Welcher Fader: der einer Spur oder der Master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FaderKey {
    Track(TrackId),
    Master,
}

/// Welches kleine Menü offen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuKind {
    /// Filter "Output".
    Filter,
    /// Wahl "Bus".
    Bus,
    /// Insert Platz einer Spur: Effekte oder Entfernen.
    Insert { track: TrackId, slot: usize },
    /// Insert Platz des Masters: Effekte oder Entfernen.
    MasterInsert { slot: usize },
    /// "+" der Send Liste: die Send Spuren.
    AddSend { track: TrackId },
    /// Ein Send: Entfernen.
    Send { track: TrackId, slot: usize },
    /// Feld Ausgang einer Spur: Main und die Busse.
    Output { track: TrackId },
}

/// Wem eine Insert Liste gehört: einer Spur oder dem Master.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotOwner {
    Track(TrackId),
    Master,
}

impl SlotOwner {
    /// Teil der Element Kennungen, eindeutig je Besitzer.
    fn key(self) -> String {
        match self {
            SlotOwner::Track(id) => id.0.to_string(),
            SlotOwner::Master => "master".to_string(),
        }
    }

    /// Das Menü des Platzes `slot`.
    fn menu(self, slot: usize) -> MenuKind {
        match self {
            SlotOwner::Track(track) => MenuKind::Insert { track, slot },
            SlotOwner::Master => MenuKind::MasterInsert { slot },
        }
    }

    /// Das Ereignis für den Ring des Platzes `slot`.
    fn bypass(self, slot: usize) -> MixerEvent {
        match self {
            SlotOwner::Track(track) => MixerEvent::Bypass { track, slot },
            SlotOwner::Master => MixerEvent::MasterBypass { slot },
        }
    }
}

/// Das offene Menü an der Stelle `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OpenMenu {
    kind: MenuKind,
    at: Point<Pixels>,
}

/// Ein Eintrag eines Menüs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuPick {
    Filter(OutputFilter),
    Bus(TrackId),
    Insert(InsertChoice),
    /// Die Liste der Effektketten.
    Chains(InsertOwner),
    AddSend(TrackId),
    RemoveSend,
    Output(Option<TrackId>),
}

/// Stellt ein Menü an die Stelle `at`, im Fenster und über allem anderen.
fn menu_at(at: Point<Pixels>, panel: impl IntoElement) -> AnyElement {
    deferred(
        anchored()
            .position(at)
            .anchor(gpui::Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.0))
            .child(panel),
    )
    .with_priority(4)
    .into_any_element()
}

/// Ein Eintrag eines offenen Menüs.
struct MenuEntry {
    pick: MenuPick,
    label: String,
    /// Ob er gerade gilt (Akzent).
    current: bool,
    /// Ob er wählbar ist, gesperrte stehen gedämpft mit Grund in der Beschriftung.
    enabled: bool,
}

impl MenuEntry {
    fn new(pick: MenuPick, label: String, current: bool) -> Self {
        Self {
            pick,
            label,
            current,
            enabled: true,
        }
    }
}

/// Hinweis an LUFS und True Peak am Master.
pub const LOUDNESS_TIP: &str = "Klick setzt LUFS (I) und True Peak zurück";

/// Hinweis beim Überfahren von LUFS und True Peak.
struct LoudnessTip(Theme);

impl Render for LoudnessTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.0;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(LOUDNESS_TIP)
    }
}

/// Der Mixer im Vollbild.
pub struct FullMixerView {
    project: Arc<Project>,
    theme: Theme,
    meters: MixerMeters,
    /// Balken je Kanalzug (`None` ist der Master), damit ein Meter Takt nur sie neu zeichnet.
    meter_views: HashMap<Option<TrackId>, Entity<MeterBars>>,
    /// Gewählte Spur, dieselbe wie in der Spurliste.
    selected: Option<TrackId>,
    /// Master Lautstärke der Transportleiste in dB.
    master_db: f32,
    /// Lautheit des Masters, wie die Shell sie zuletzt gelesen hat.
    loudness: LoudnessView,
    tab: MixerTab,
    filter: OutputFilter,
    bus: Option<TrackId>,
    faders: HashMap<FaderKey, SliderState>,
    fader_bounds: HashMap<FaderKey, Rc<Cell<Bounds<Pixels>>>>,
    pans: HashMap<TrackId, KnobState>,
    /// Höhe der Fader Bahn im letzten Bild, für die Mausrechnung.
    fader_h: f32,
    menu: Option<OpenMenu>,
    /// Kontextmenü und Namenseingabe der Kanalzüge.
    pub(super) strip: super::strip_menu::StripUi,
    scroll: ScrollHandle,
    /// Zustand des Inspektors, siehe [`crate::mixer::full::inspector`].
    pub inspector: InspectorState,
    /// Spuren mit "I", wie die Shell sie kennt.
    monitored: std::collections::HashSet<TrackId>,
    /// Eingänge des Geräts und Eingangspegel, von der Shell gesetzt.
    inputs: InputShow,
}

impl EventEmitter<FullMixerEvent> for FullMixerView {}

/// Meldet einen Rechtsklick auf Fader oder Pan, die Shell zeigt das Menü.
fn midi_menu(
    this: &mut FullMixerView,
    target: ControlTarget,
    at: Point<Pixels>,
    cx: &mut Context<FullMixerView>,
) {
    this.emit_mixer(MixerEvent::MidiMenu { target, at }, cx);
}

impl FullMixerView {
    /// Leerer Mixer ohne Projekt.
    pub fn new(theme: Theme) -> Self {
        let mut faders = HashMap::new();
        faders.insert(
            FaderKey::Master,
            SliderState::new(Scale::Level, 0.0).with_default(FADER_RESET_DB),
        );
        Self {
            project: Arc::new(Project::new("")),
            theme,
            meters: MixerMeters::new(),
            meter_views: HashMap::new(),
            selected: None,
            master_db: 0.0,
            loudness: LoudnessView::NONE,
            tab: MixerTab::default(),
            filter: OutputFilter::default(),
            bus: None,
            faders,
            fader_bounds: HashMap::new(),
            pans: HashMap::new(),
            fader_h: crate::mixer::full::layout::FADER_MIN_H,
            menu: None,
            strip: Default::default(),
            scroll: ScrollHandle::new(),
            inspector: InspectorState::default(),
            monitored: std::collections::HashSet::new(),
            inputs: InputShow::default(),
        }
    }

    /// Das Projekt, das der Mixer zeigt (mit lokalen Änderungen eines laufenden Zugs).
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Die gewählte Spur.
    pub fn selected(&self) -> Option<TrackId> {
        self.selected
    }

    /// Die gewählte Spur, wenn es sie im Projekt gibt.
    pub fn selected_track(&self) -> Option<&Track> {
        self.selected.and_then(|id| self.project.track(id))
    }

    /// Das Farbschema.
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// Pegel aller Kanalzüge und des Masters.
    pub fn meters(&self) -> &MixerMeters {
        &self.meters
    }

    /// Meldet ein Ereignis an die Shell, die daraus den Edit macht (auch für den Inspektor).
    pub fn emit_mixer(&mut self, event: MixerEvent, cx: &mut Context<Self>) {
        cx.emit(FullMixerEvent::Mixer(event));
    }

    /// Übernimmt den maßgeblichen Projektstand. Ein Fader oder Pan Regler, der gerade
    /// gezogen wird, behält seinen Wert bis zum Loslassen.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.project = project;
        let ids: Vec<TrackId> = self.project.tracks.iter().map(|t| t.id).collect();
        self.faders.retain(|key, _| match key {
            FaderKey::Track(id) => ids.contains(id),
            FaderKey::Master => true,
        });
        self.fader_bounds.retain(|key, _| match key {
            FaderKey::Track(id) => ids.contains(id),
            FaderKey::Master => true,
        });
        self.pans.retain(|id, _| ids.contains(id));
        for track in &self.project.tracks {
            self.faders
                .entry(FaderKey::Track(track.id))
                .or_insert_with(|| {
                    SliderState::new(Scale::Level, track.volume_db).with_default(FADER_RESET_DB)
                })
                .set_value(track.volume_db);
            self.pans
                .entry(track.id)
                .or_insert_with(|| KnobState::new(PAN_SPEC))
                .set_value(track.pan);
        }
        self.filter = resolve_filter(&self.project, self.filter);
        self.bus = resolve_bus(&self.project, self.bus);
        cx.notify();
    }

    /// Übernimmt Eingänge und Eingangspegel von der Shell.
    pub(crate) fn set_inputs(&mut self, inputs: InputShow, cx: &mut Context<Self>) {
        self.inputs = inputs;
        cx.notify();
    }

    /// Eingänge des Geräts und Eingangspegel.
    pub(super) fn inputs(&self) -> &InputShow {
        &self.inputs
    }

    /// Übernimmt die Spuren mit "I" von der Shell.
    pub fn set_monitored(
        &mut self,
        monitored: &std::collections::HashSet<TrackId>,
        cx: &mut Context<Self>,
    ) {
        if self.monitored != *monitored {
            self.monitored.clone_from(monitored);
            cx.notify();
        }
    }

    /// Setzt die gewählte Spur (aus der Spurliste).
    pub fn set_selected(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
        if self.selected != track {
            self.selected = track;
            cx.notify();
        }
    }

    /// Setzt die Master Lautstärke, wie die Transportleiste sie zeigt.
    pub fn set_master_db(&mut self, db: f32, cx: &mut Context<Self>) {
        if self.master_db == db {
            return;
        }
        self.master_db = db;
        if let Some(state) = self.faders.get_mut(&FaderKey::Master) {
            state.set_value(db);
        }
        cx.notify();
    }

    /// Setzt die Lautheit des Masters (LUFS, True Peak) und zeichnet nur bei Änderung neu.
    pub fn set_loudness(&mut self, loudness: LoudnessView, cx: &mut Context<Self>) {
        if self.loudness != loudness {
            self.loudness = loudness;
            cx.notify();
        }
    }

    /// Wechselt das Farbschema.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Übernimmt die Pegel aus [`Event::Level`], andere Ereignisse werden übergangen. Nur die
    /// Balken zeichnen neu, nicht der ganze Mixer.
    pub fn apply_levels(&mut self, events: &[Event], cx: &mut Context<Self>) {
        let mut any = false;
        for event in events.iter().filter(|e| matches!(e, Event::Level { .. })) {
            self.meters.apply(event);
            any = true;
        }
        if any {
            self.push_meters(cx);
        }
    }

    /// Lässt die Meter um `dt` Sekunden altern. Nur Balken mit Änderung zeichnen neu.
    pub fn tick_meters(&mut self, dt: f32, cx: &mut Context<Self>) {
        if self.meters.tick(dt) {
            self.push_meters(cx);
        }
    }

    /// Gibt den Pegelstand an die Balken Ansichten, jede benachrichtigt sich nur bei Änderung.
    fn push_meters(&self, cx: &mut Context<Self>) {
        for (key, view) in &self.meter_views {
            let strip = match key {
                Some(id) => self.meters.track(*id).copied(),
                None => Some(*self.meters.master()),
            };
            view.update(cx, |bars, cx| {
                if bars.set_strip(strip) {
                    cx.notify();
                }
            });
        }
    }

    /// Legt für jeden sichtbaren Kanalzug und den Master die Balken Ansicht an und gibt allen
    /// Farbschema und Höhe des aktuellen Bildes.
    fn sync_meter_views(&mut self, visible: &[TrackId], cx: &mut Context<Self>) {
        let (theme, height) = (self.theme, self.fader_h);
        let keys = visible.iter().map(|id| Some(*id)).chain([None]);
        for key in keys {
            let strip = match key {
                Some(id) => self.meters.track(id).copied(),
                None => Some(*self.meters.master()),
            };
            let view = self.meter_views.entry(key).or_insert_with(|| {
                cx.new(|_| {
                    let mut bars = MeterBars::new(theme, height);
                    bars.set_strip(strip);
                    bars
                })
            });
            view.update(cx, |bars, cx| {
                if bars.set_look(theme, height) {
                    cx.notify();
                }
            });
        }
    }

    /// Schließt ein offenes Menü, liefert `true`, wenn eins offen war (Escape).
    pub fn close_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.menu.take().is_some() | self.strip.close_menu();
        if open {
            cx.notify();
        }
        open
    }

    fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        Arc::make_mut(&mut self.project).track_mut(id)
    }

    fn select(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            cx.notify();
        }
        self.emit_mixer(MixerEvent::Select { track: id }, cx);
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
        self.emit_mixer(
            MixerEvent::Volume {
                track: id,
                from,
                to,
            },
            cx,
        );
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
        self.emit_mixer(
            MixerEvent::Pan {
                track: id,
                from,
                to,
            },
            cx,
        );
        cx.notify();
    }

    fn toggle_flag(&mut self, id: TrackId, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let slot = match flag {
            TrackFlag::Mute => &mut track.mute,
            TrackFlag::Solo => &mut track.solo,
            TrackFlag::RecArm => &mut track.rec_arm,
        };
        *slot = !*slot;
        let value = *slot;
        self.emit_mixer(
            MixerEvent::Flag {
                track: id,
                flag,
                value,
            },
            cx,
        );
        cx.notify();
    }

    /// Das Projekt als geteilter Zeiger, damit der Inspektor daraus liest, während er seinen
    /// eigenen Zustand ändert.
    pub(super) fn project_rc(&self) -> Arc<Project> {
        self.project.clone()
    }

    /// Öffnet das Menü eines Insert Platzes an der Stelle `at` (Inspektor).
    pub(crate) fn open_insert_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(MenuKind::Insert { track, slot }, at, cx);
    }

    /// Öffnet das Menü eines Sends (Entfernen) an der Stelle `at` (Inspektor).
    pub(super) fn open_send_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(MenuKind::Send { track, slot }, at, cx);
    }

    /// Öffnet die Auswahl der Send Spuren für einen neuen Send an der Stelle `at` (Inspektor).
    pub(super) fn open_add_send_menu(
        &mut self,
        track: TrackId,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(MenuKind::AddSend { track }, at, cx);
    }

    /// Ein Mausrad Schritt auf einem Send: 0,5 dB, unten bis stumm. Lokal sofort, die Shell
    /// fasst die Schritte einer Geste zu einem Undo Schritt zusammen.
    pub(super) fn wheel_send(
        &mut self,
        id: TrackId,
        slot: usize,
        up: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(send) = self.track_mut(id).and_then(|t| t.sends.get_mut(slot)) else {
            return;
        };
        let to = clamp_db(wheel_db(send.level_db, up));
        if send.target.is_none() || send.level_db == to {
            return;
        }
        send.level_db = to;
        self.emit_mixer(
            MixerEvent::SendLevel {
                track: id,
                slot,
                to,
            },
            cx,
        );
        cx.notify();
    }

    /// Öffnet ein Menü, ein Menü ohne Einträge (etwa "Bus" ohne Send Spur) bleibt zu.
    fn open_menu(&mut self, kind: MenuKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        let free = matches!(self.slot_menu(kind), Some(SlotMenu::Free { .. }));
        let open = free || !self.menu_entries(kind).is_empty();
        self.menu = open.then_some(OpenMenu { kind, at });
        cx.notify();
    }

    fn set_tab(&mut self, tab: MixerTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.menu = None;
        cx.notify();
    }

    fn pick(&mut self, pick: MenuPick, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        match (pick, menu.kind) {
            (MenuPick::Filter(filter), _) => self.filter = filter,
            (MenuPick::Bus(bus), _) => self.bus = Some(bus),
            (MenuPick::Chains(owner), _) => {
                self.emit_mixer(MixerEvent::OpenChains { owner, at: menu.at }, cx);
            }
            (MenuPick::Insert(choice), MenuKind::Insert { track, slot }) => {
                self.emit_mixer(
                    MixerEvent::Insert {
                        track,
                        slot,
                        choice,
                    },
                    cx,
                );
            }
            (MenuPick::Insert(choice), MenuKind::MasterInsert { slot }) => {
                self.emit_mixer(MixerEvent::MasterInsert { slot, choice }, cx);
            }
            (MenuPick::AddSend(target), MenuKind::AddSend { track }) => {
                self.emit_mixer(MixerEvent::AddSend { track, target }, cx);
            }
            (MenuPick::RemoveSend, MenuKind::Send { track, slot }) => {
                self.emit_mixer(MixerEvent::RemoveSend { track, slot }, cx);
            }
            (MenuPick::Output(output), MenuKind::Output { track }) => {
                self.emit_mixer(MixerEvent::Output { track, output }, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Was das Menü eines Insert Platzes zeigt, `None` bei anderen Menüs und ohne den Platz.
    fn slot_menu(&self, kind: MenuKind) -> Option<SlotMenu> {
        match kind {
            MenuKind::Insert { track, slot } => slot_menu(self.project.track(track)?, slot),
            MenuKind::MasterInsert { slot } => slot_menu_of(&self.project.master_inserts, slot),
            _ => None,
        }
    }

    /// Die Einträge des offenen Menüs, leer bei der Auswahl eines Effekts.
    fn menu_entries(&self, kind: MenuKind) -> Vec<MenuEntry> {
        let p = &self.project;
        match kind {
            MenuKind::Filter => filter_options(p)
                .into_iter()
                .map(|f| MenuEntry::new(MenuPick::Filter(f), filter_label(p, f), f == self.filter))
                .collect(),
            MenuKind::Bus => buses(p)
                .into_iter()
                .map(|b| {
                    MenuEntry::new(MenuPick::Bus(b), bus_label(p, Some(b)), Some(b) == self.bus)
                })
                .collect(),
            MenuKind::Insert { .. } | MenuKind::MasterInsert { .. } => match self.slot_menu(kind) {
                Some(SlotMenu::Taken) => vec![MenuEntry::new(
                    MenuPick::Insert(InsertChoice::Remove),
                    choice_label(InsertChoice::Remove),
                    false,
                )],
                _ => Vec::new(),
            },
            MenuKind::AddSend { .. } => send_targets(p)
                .into_iter()
                .map(|t| MenuEntry::new(MenuPick::AddSend(t.id), t.name, false))
                .collect(),
            MenuKind::Send { .. } => vec![MenuEntry::new(
                MenuPick::RemoveSend,
                "Entfernen".to_string(),
                false,
            )],
            MenuKind::Output { track } => output_options(p, track)
                .into_iter()
                .map(|o| MenuEntry {
                    pick: MenuPick::Output(o.target),
                    label: match o.blocked {
                        Some(reason) => format!("{} ({reason})", o.label),
                        None => o.label,
                    },
                    current: o.current,
                    enabled: o.blocked.is_none(),
                })
                .collect(),
        }
    }

    fn menu_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let menu = self.menu?;
        let mut entries = self.menu_entries(menu.kind);
        let owner = match menu.kind {
            MenuKind::Insert { track, .. } => Some(InsertOwner::Track(track)),
            MenuKind::MasterInsert { .. } => Some(InsertOwner::Master),
            _ => None,
        };
        let free = match (owner, self.slot_menu(menu.kind)) {
            (Some(owner), Some(SlotMenu::Free { instruments })) => Some((owner, instruments)),
            _ => None,
        };
        if let Some((owner, instruments)) = free {
            let panel = EffectMenu::new(
                format!("full-mixer-menu-{:?}", menu.kind),
                instruments,
                &t,
                cx.listener(|this, index: &usize, _, cx| {
                    this.pick(MenuPick::Insert(InsertChoice::Effect(*index)), cx);
                }),
                cx.listener(|this, _: &(), _, cx| {
                    this.close_menu(cx);
                }),
            )
            .with_chains(cx.listener(move |this, _: &(), _, cx| {
                this.pick(MenuPick::Chains(owner), cx);
            }));
            return Some(menu_at(menu.at, panel));
        }
        if let Some(owner) = owner.filter(|_| !entries.is_empty()) {
            let pick = MenuPick::Chains(owner);
            entries.insert(0, MenuEntry::new(pick, CHAINS_ENTRY.into(), false));
        }
        if entries.is_empty() {
            return None;
        }
        let mut panel = div()
            .id("full-mixer-menu-panel")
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
                this.close_menu(cx);
            }));
        for (i, entry) in entries.into_iter().enumerate() {
            let pick = entry.pick;
            let color = match (entry.enabled, entry.current) {
                (false, _) => t.text_dim,
                (true, true) => t.accent,
                (true, false) => t.text,
            };
            let item = div()
                .id(("full-mixer-menu", i))
                .debug_selector(move || format!("full-mixer-menu-{i}"))
                .flex()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(color))
                .child(entry.label);
            panel = panel.child(if entry.enabled {
                item.cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(pick, cx)))
            } else {
                item
            });
        }
        Some(menu_at(menu.at, panel))
    }

    // ---- Fader ----

    fn fader_y(&self, key: FaderKey, y: Pixels) -> f32 {
        let origin = self
            .fader_bounds
            .get(&key)
            .map_or(0.0, |b| f32::from(b.get().origin.y));
        fader_pixel(f32::from(y) - origin, self.fader_h)
    }

    /// Gibt den neuen Wert eines Faders weiter: Spur als Edit, Master als Lautstärke.
    fn fader_changed(&mut self, key: FaderKey, value: f32, cx: &mut Context<Self>) {
        match key {
            FaderKey::Track(id) => self.set_volume(id, value, cx),
            FaderKey::Master => {
                self.master_db = value;
                cx.emit(FullMixerEvent::MasterVolume(value));
                cx.notify();
            }
        }
    }

    fn fader_down(&mut self, key: FaderKey, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let y = self.fader_y(key, event.position.y);
        let h = self.fader_h;
        let Some(state) = self.faders.get_mut(&key) else {
            return;
        };
        let changed = if event.click_count >= 2 {
            state.end_drag();
            state.reset()
        } else {
            state.begin_drag(y, h, event.modifiers.shift)
        };
        let value = state.value();
        if changed {
            self.fader_changed(key, value, cx);
        }
        cx.notify();
    }

    fn fader_move(&mut self, key: FaderKey, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let y = self.fader_y(key, event.position.y);
        let h = self.fader_h;
        let Some(state) = self.faders.get_mut(&key) else {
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
        let changed = state.drag_to(y, h, event.modifiers.shift);
        let value = state.value();
        if changed {
            self.fader_changed(key, value, cx);
        }
    }

    fn fader_up(&mut self, key: FaderKey, cx: &mut Context<Self>) {
        if let Some(state) = self.faders.get_mut(&key) {
            state.end_drag();
            cx.notify();
        }
    }

    fn fader(&self, key: FaderKey, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let h = self.fader_h;
        let state = self.faders.get(&key);
        let frac = state.map_or(0.0, SliderState::frac);
        let dragging = state.is_some_and(SliderState::is_dragging);
        let bounds = self.fader_bounds.get(&key).cloned().unwrap_or_default();
        let entity = cx.entity();
        let top = thumb_top(frac, h, FADER_THUMB_H);
        let bar_x = (FADER_THUMB_W - FADER_TRACK_W) / 2.0;
        let fader = div()
            .relative()
            .flex_none()
            .w(px(FADER_THUMB_W))
            .h(px(h))
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.fader_down(key, event, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(bar_x))
                    .top_0()
                    .w(px(FADER_TRACK_W))
                    .h(px(h))
                    .rounded_full()
                    .bg(Hsla::from(t.meter_bg)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(top))
                    .left_0()
                    .w(px(FADER_THUMB_W))
                    .h(px(FADER_THUMB_H))
                    .rounded(px(CHIP_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.border_strong))
                    .bg(Hsla::from(t.text_muted))
                    .child(
                        div()
                            .mt(px(FADER_THUMB_H / 2.0 - 1.0))
                            .h(px(1.0))
                            .w_full()
                            .bg(Hsla::from(t.background)),
                    ),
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
                                moved.update(cx, |this, cx| this.fader_move(key, event, cx));
                            }
                        });
                        let released = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                released.update(cx, |this, cx| this.fader_up(key, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        let target = match key {
            FaderKey::Track(id) => ControlTarget::TrackVolume(id),
            FaderKey::Master => ControlTarget::MasterVolume,
        };
        midi_click(fader, target, cx, midi_menu)
    }

    /// Die dB Skala links neben dem Fader.
    fn scale(&self) -> impl IntoElement {
        let t = self.theme;
        let marks = fader_ticks(self.fader_h, MIN_TICK_GAP)
            .into_iter()
            .map(|tick| {
                div()
                    .absolute()
                    .right_0()
                    .top(px(tick.y - TICK_FONT / 2.0 - 1.0))
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .text_size(px(TICK_FONT))
                    .text_color(Hsla::from(t.text_dim))
                    .child(tick.label)
                    .child(div().w(px(3.0)).h(px(1.0)).bg(Hsla::from(t.text_dim)))
            });
        div()
            .relative()
            .flex_none()
            .w(px(SCALE_W))
            .h(px(self.fader_h))
            .children(marks)
    }

    // ---- Meter ----

    /// Skala, Fader und Stereo Meter nebeneinander.
    fn fader_block(
        &self,
        key: FaderKey,
        meter: Option<Entity<MeterBars>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .justify_center()
            .gap(px(6.0))
            .w_full()
            .h(px(self.fader_h))
            .child(self.scale())
            .child(self.fader(key, cx))
            .children(meter)
    }

    // ---- Pan ----

    fn pan_down(&mut self, id: TrackId, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(state) = self.pans.get_mut(&id) else {
            return;
        };
        if event.click_count >= 2 {
            if state.reset() {
                let value = state.value();
                self.set_pan(id, value, cx);
            }
        } else {
            state.begin_drag(f32::from(event.position.y), event.modifiers.shift);
        }
        cx.notify();
    }

    fn pan_move(&mut self, id: TrackId, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(state) = self.pans.get_mut(&id) else {
            return;
        };
        if !state.is_dragging() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            state.end_drag();
            cx.notify();
            return;
        }
        if state.drag_to(f32::from(event.position.y), event.modifiers.shift) {
            let value = state.value();
            self.set_pan(id, value, cx);
        }
    }

    fn pan_up(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if let Some(state) = self.pans.get_mut(&id) {
            state.end_drag();
            cx.notify();
        }
    }

    fn pan_wheel(&mut self, id: TrackId, event: &ScrollEvent, cx: &mut Context<Self>) {
        let notches = match event.delta {
            gpui::ScrollDelta::Lines(l) => l.y,
            gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_PIXELS_PER_NOTCH,
        };
        let Some(state) = self.pans.get_mut(&id) else {
            return;
        };
        if state.wheel(notches, event.modifiers.shift) {
            let value = state.value();
            self.set_pan(id, value, cx);
        }
    }

    /// Pan Regler mit Beschriftung "C", "L 15", "R 30" darunter.
    fn pan(&self, track: &Track, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let state = self.pans.get(&id).copied();
        let frac = state.map_or(0.5, |s| s.frac());
        let dragging = state.is_some_and(|s| s.is_dragging());
        let entity = cx.entity();
        let pointer = Hsla::from(t.text);
        let face = div()
            .relative()
            .flex_none()
            .size(px(PAN_KNOB))
            .rounded_full()
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.control))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let c = bounds.center();
                        let r = PAN_KNOB / 2.0;
                        let deg = (PAN_START_DEG + PAN_SWEEP_DEG * frac).to_radians();
                        let at = |k: f32| {
                            point(c.x + px(r * k * deg.cos()), c.y + px(r * k * deg.sin()))
                        };
                        let mut line = gpui::PathBuilder::stroke(px(2.0));
                        line.move_to(at(0.25));
                        line.line_to(at(0.8));
                        if let Ok(line) = line.build() {
                            window.paint_path(line, pointer);
                        }
                        if !dragging {
                            return;
                        }
                        let moved = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                moved.update(cx, |this, cx| this.pan_move(id, event, cx));
                            }
                        });
                        let released = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                released.update(cx, |this, cx| this.pan_up(id, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        let pan = div()
            .id(("full-mixer-pan", id.0 as usize))
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .h(px(PAN_BLOCK_H))
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.pan_down(id, event, cx);
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                this.pan_wheel(id, event, cx);
            }))
            .child(face)
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(pan_label(track.pan)),
            );
        midi_click(pan, ControlTarget::TrackPan(id), cx, midi_menu)
    }

    // ---- Teile eines Kanalzugs ----

    fn header(&self, color: Option<Hsla>, name: AnyElement) -> impl IntoElement {
        let t = self.theme;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .h(px(HEADER_H))
            .px(px(10.0))
            .child(
                div()
                    .flex_none()
                    .size(px(SWATCH))
                    .rounded(px(3.0))
                    .bg(color.unwrap_or(Hsla::from(t.text))),
            )
            .child(name)
    }

    /// Feld für den Ausgang einer Spur: Main oder der Bus, ein Klick öffnet die Wahl. Der
    /// Master (`None`) hat ein leeres Feld ohne Wahl.
    fn output_box(&self, track: Option<TrackId>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .w(px(STRIP_W - 16.0))
            .h(px(OUTPUT_H))
            .px(px(8.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border));
        let Some(id) = track else {
            return field.into_any_element();
        };
        field
            .id(("full-mixer-output", id.0 as usize))
            .cursor_pointer()
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(output_label(&self.project, id)),
            )
            .child(
                icon(Icon::ChevronDown)
                    .size(px(ICON_S))
                    .text_color(Hsla::from(t.text_dim)),
            )
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                this.open_menu(MenuKind::Output { track: id }, e.position(), cx);
            }))
            .into_any_element()
    }

    /// Kleiner Ring: an (Akzent) oder aus (gedämpft), gefüllt wenn `filled`.
    fn ring(&self, on: bool, filled: Option<Hsla>) -> gpui::Div {
        let t = self.theme;
        let color = Hsla::from(if on { t.accent } else { t.text_dim });
        let ring = div()
            .flex_none()
            .size(px(RING))
            .rounded_full()
            .border_2()
            .border_color(color);
        match filled {
            Some(fill) => ring.bg(fill).border_color(fill),
            None => ring,
        }
    }

    /// Insert Liste einer Spur oder des Masters. Linksklick auf ein Plugin einer Spur öffnet das
    /// Effektfenster, beim Master (das Fenster kennt nur Spuren) das Menü mit "Entfernen".
    fn insert_list(
        &self,
        owner: SlotOwner,
        slots: &[Slot],
        rows: Rows,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let key = owner.key();
        let items = insert_rows_of(slots, rows).into_iter().map(|row| {
            let base = |key: String| {
                div()
                    .id(SharedString::from(key))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .w(px(STRIP_W - 16.0))
                    .h(px(INSERT_ROW_H))
                    .px(px(8.0))
                    .rounded(px(CHIP_RADIUS))
                    .text_size(px(FONT_CHIP))
                    .cursor_pointer()
            };
            let drop_target = |slot: usize| match owner {
                SlotOwner::Track(id) => FxTarget::Slot(id, slot),
                SlotOwner::Master => FxTarget::MasterSlot(slot),
            };
            match row {
                InsertRow::Plugin { slot, name, bypass } => {
                    let drag = FxDrag {
                        source: FxSource::Slot {
                            owner: match owner {
                                SlotOwner::Track(id) => FxOwner::Track(id),
                                SlotOwner::Master => FxOwner::Master,
                            },
                            slot,
                        },
                        label: name.to_string(),
                    };
                    let item = base(format!("fm-ins-{key}-{slot}"))
                        .bg(Hsla::from(t.control))
                        .hover(|s| s.bg(Hsla::from(t.border)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(Hsla::from(if bypass { t.text_dim } else { t.text }))
                                .child(name),
                        )
                        .child(
                            self.ring(!bypass, None)
                                .id(SharedString::from(format!("fm-ring-{key}-{slot}")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.emit_mixer(owner.bypass(slot), cx);
                                })),
                        )
                        .on_click(cx.listener(
                            move |this, _: &gpui::ClickEvent, _, cx| match owner {
                                SlotOwner::Track(track) => {
                                    this.menu = None;
                                    this.emit_mixer(MixerEvent::OpenEffect { track, slot }, cx);
                                    cx.notify();
                                }
                                SlotOwner::Master => {
                                    this.menu = None;
                                    this.emit_mixer(MixerEvent::OpenMasterEffect { slot }, cx);
                                    cx.notify();
                                }
                            },
                        ))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_menu(owner.menu(slot), e.position, cx);
                            }),
                        );
                    let item = fxdrop::drag_source(item, drag, t);
                    self.fx_zone(item, drop_target(slot), cx).into_any_element()
                }
                InsertRow::Add { slot } => {
                    let item = base(format!("fm-ins-{key}-{slot}"))
                        .justify_center()
                        .text_color(Hsla::from(t.text_muted))
                        .hover(|s| s.bg(Hsla::from(t.control)))
                        .child("+")
                        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                            this.open_menu(owner.menu(slot), e.position(), cx);
                        }));
                    self.fx_zone(item, drop_target(slot), cx).into_any_element()
                }
                InsertRow::More(n) => base(format!("fm-ins-more-{key}"))
                    .justify_center()
                    .text_color(Hsla::from(t.text_muted))
                    .hover(|s| s.text_color(Hsla::from(t.text)))
                    .child(format!("+{n}"))
                    .on_click(cx.listener(|this, _, _, cx| this.set_tab(MixerTab::Inserts, cx)))
                    .into_any_element(),
            }
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(ROW_GAP))
            .h(px(list_height(rows, INSERT_ROW_H)))
            .children(items)
    }

    fn send_list(
        &self,
        track: &Track,
        sections: Sections,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let bus = self.bus;
        let lines = send_lines(&self.project, track, sections.sends)
            .into_iter()
            .map(|line| {
                let base = |key: String| {
                    div()
                        .id(SharedString::from(key))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.0))
                        .w(px(STRIP_W - 16.0))
                        .h(px(SEND_ROW_H))
                        .px(px(8.0))
                        .rounded(px(CHIP_RADIUS))
                        .text_size(px(FONT_SMALL))
                };
                match line {
                    SendLine::Send(row) => {
                        let slot = row.slot;
                        let hot = sections.highlight_bus && Some(row.target) == bus;
                        let name = if sections.arrows {
                            format!("→ {}", row.name)
                        } else {
                            row.name
                        };
                        base(format!("fm-send-{}-{slot}", id.0))
                            .bg(Hsla::from(t.control))
                            .border_1()
                            .border_color(Hsla::from(if hot { t.accent } else { t.control }))
                            .text_color(Hsla::from(if row.mute { t.text_dim } else { t.text }))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(TICK_FONT))
                                    .text_color(Hsla::from(t.text_muted))
                                    .child(db_label(row.level_db)),
                            )
                            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                                cx.stop_propagation();
                                let dy = f32::from(e.delta.pixel_delta(px(20.0)).y);
                                if dy != 0.0 && dy.is_finite() {
                                    this.wheel_send(id, slot, dy > 0.0, cx);
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_menu(
                                        MenuKind::Send { track: id, slot },
                                        e.position,
                                        cx,
                                    );
                                }),
                            )
                            .into_any_element()
                    }
                    SendLine::Add => base(format!("fm-send-add-{}", id.0))
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text_muted))
                        .hover(|s| s.bg(Hsla::from(t.control)))
                        .child("+")
                        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                            this.open_menu(MenuKind::AddSend { track: id }, e.position(), cx);
                        }))
                        .into_any_element(),
                    SendLine::More(n) => base(format!("fm-send-more-{}", id.0))
                        .justify_center()
                        .cursor_pointer()
                        .text_color(Hsla::from(t.text_muted))
                        .hover(|s| s.text_color(Hsla::from(t.text)))
                        .child(format!("+{n}"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_tab(MixerTab::Sends, cx)))
                        .into_any_element(),
                }
            });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .child(
                div()
                    .h(px(SECTION_LABEL_H))
                    .px(px(10.0))
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(if sections.arrows { "Routing" } else { "Sends" }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(ROW_GAP))
                    .h(px(list_height(sections.sends, SEND_ROW_H)))
                    .children(lines),
            )
    }

    /// Feld mit Wert, wie das Pegelfeld unter dem Pan Regler.
    fn value_box(&self, text: String) -> impl IntoElement {
        let t = self.theme;
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(STRIP_W - 40.0))
            .h(px(READOUT_H))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(text)
    }

    /// "I" neben dem Aufnahme Knopf: den Eingang der Audio Spur mithören (ADR 0027).
    fn monitor_button(&self, track: &Track, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let id = track.id;
        let tip = SharedString::from(self.inputs.tip(track));
        let on = self.monitored.contains(&id);
        let button = div()
            .id(SharedString::from(format!("fm-i-{}", id.0)))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(FLAG_BUTTON))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                cx.emit(FullMixerEvent::ToggleMonitor(id));
                let _ = this;
            }));
        let button = if on {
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
            .child("I")
            .when(self.inputs.missing(track), |b| {
                b.border_color(Hsla::from(t.meter_warn))
            })
            .hint(move || NameTip(tip.clone(), t))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let at = e.position;
                    this.emit_mixer(MixerEvent::InputMenu { track: id, at }, cx);
                }),
            )
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .into_any_element()
    }

    fn flag_button(&self, track: &Track, flag: TrackFlag, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let id = track.id;
        let (tag, on, active) = match flag {
            TrackFlag::Mute => ("m", track.mute, t.mute),
            TrackFlag::Solo => ("s", track.solo, t.solo),
            TrackFlag::RecArm => ("r", track.rec_arm, t.rec),
        };
        let button = div()
            .id(SharedString::from(format!("fm-{tag}-{}", id.0)))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(FLAG_BUTTON))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_flag(id, flag, cx);
            }));
        let button = if flag == TrackFlag::RecArm {
            button
                .border_color(Hsla::from(t.border))
                .bg(Hsla::from(t.control))
                .child(
                    self.ring(true, on.then_some(Hsla::from(active)))
                        .border_color(Hsla::from(if on { active } else { t.rec_armed })),
                )
        } else if on {
            button
                .bg(Hsla::from(active))
                .border_color(Hsla::from(active))
                .text_color(Hsla::from(t.background))
                .child(if flag == TrackFlag::Mute { "M" } else { "S" })
        } else {
            button
                .bg(Hsla::from(t.control))
                .border_color(Hsla::from(t.border))
                .text_color(Hsla::from(t.text))
                .child(if flag == TrackFlag::Mute { "M" } else { "S" })
        };
        button
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .into_any_element()
    }

    fn strip_frame(&self, selected: bool) -> gpui::Div {
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(SECTION_GAP))
            .w(px(STRIP_W))
            .h(px(fixed_height(sections(self.tab)) + self.fader_h))
            .relative()
            .py(px(STRIP_PAD - SELECTED_BORDER))
            .rounded(px(FIELD_RADIUS))
            .border(px(SELECTED_BORDER))
            .border_color(Hsla::from(if selected { t.accent } else { t.border }))
            .bg(Hsla::from(t.surface))
            .text_color(Hsla::from(t.text))
    }

    /// Macht ein Element zum Ziel für gezogene Effekte.
    fn fx_zone<E: InteractiveElement>(&self, el: E, target: FxTarget, cx: &mut Context<Self>) -> E {
        let this = cx.entity().downgrade();
        fxdrop::drop_zone(el, &self.theme, move |drag, ctrl, _, cx| {
            let drag = drag.clone();
            this.update(cx, |this, cx| {
                this.emit_mixer(MixerEvent::FxDrop { target, drag, ctrl }, cx)
            })
            .ok();
        })
    }

    fn strip(&self, track: &Track, cx: &mut Context<Self>) -> impl IntoElement {
        let id = track.id;
        let sec = sections(self.tab);
        let selected = self.selected == Some(id);
        let opacity = strip_opacity(is_audible(&self.project, id));
        let meter = self.meter_views.get(&Some(id)).cloned();
        let frame = self
            .strip_frame(selected)
            .opacity(opacity)
            .id(("full-mixer-strip", id.0 as usize));
        self.fx_zone(frame, FxTarget::Track(id), cx)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.select(id, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.select(id, cx);
                    this.open_strip_menu(id, e.position, cx);
                }),
            )
            .child(self.header(Some(rgb_hsla(track.color)), self.strip_name(track, cx)))
            .child(self.output_box(Some(id), cx))
            .when(sec.inserts != Rows::Hidden, |s| {
                s.child(self.insert_list(SlotOwner::Track(id), &track.inserts, sec.inserts, cx))
            })
            .when(sec.sends != Rows::Hidden, |s| {
                s.child(self.send_list(track, sec, cx))
            })
            .child(self.pan(track, cx))
            .child(self.value_box(db_label(track.volume_db)))
            .child(self.fader_block(FaderKey::Track(id), meter, cx))
            // Im Abstand über den Knöpfen, die Höhe des Kanalzugs bleibt gleich.
            .children(self.inputs.meter(id).map(|m| {
                div()
                    .absolute()
                    .bottom(px(STRIP_PAD + BUTTONS_H + 2.0))
                    .left(px(8.0))
                    .right(px(8.0))
                    .child(m)
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(if crate::monitor::has_monitor_button(track) {
                        4.0
                    } else {
                        8.0
                    }))
                    .h(px(BUTTONS_H))
                    .child(self.flag_button(track, TrackFlag::Mute, cx))
                    .child(self.flag_button(track, TrackFlag::Solo, cx))
                    .child(self.flag_button(track, TrackFlag::RecArm, cx))
                    .when(crate::monitor::has_monitor_button(track), |row| {
                        row.child(self.monitor_button(track, cx))
                    }),
            )
    }

    /// Feld mit Titel und Wert am Master (LUFS, True Peak). Ein Klick setzt die Messung zurück.
    fn master_field(
        &self,
        title: &'static str,
        value: String,
        alarm: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let value_color = if alarm { t.meter_clip } else { t.text };
        let frame = div()
            .id(title)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(STRIP_W - 16.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border));
        let frame = if compact {
            // Eine Zeile, zwei Felder passen in den Platz des Pan Reglers.
            frame
                .h(px((PAN_BLOCK_H - ROW_GAP) / 2.0))
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(FONT_SMALL))
                        .text_color(Hsla::from(t.text_muted))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(FONT_SMALL))
                        .text_color(Hsla::from(value_color))
                        .child(value),
                )
        } else {
            frame
                .flex_col()
                .h(px(MASTER_FIELD_H))
                .child(
                    div()
                        .text_size(px(FONT_SMALL))
                        .text_color(Hsla::from(t.text_muted))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(value_color))
                        .child(value),
                )
        };
        frame
            .cursor_pointer()
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .hint(move || LoudnessTip(t))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(FullMixerEvent::ResetLoudness)))
    }

    /// LUFS (I) und True Peak aus [`Self::set_loudness`], "—" ohne Messung, True Peak rot über
    /// -1 dBTP.
    fn loudness(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let LoudnessView {
            integrated_lufs: lufs,
            true_peak_dbtp: true_peak,
            ..
        } = self.loudness;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(ROW_GAP))
            .child(self.master_field("LUFS (I)", lufs_text(lufs), false, compact, cx))
            .child(self.master_field(
                if compact { "TP" } else { "True Peak" },
                true_peak_text(true_peak),
                true_peak_over(true_peak),
                compact,
                cx,
            ))
    }

    /// Der Master: Insert Liste wie bei Spuren (aus `Project::master_inserts`), LUFS und True
    /// Peak an der Stelle der Sends, Fader der Master Lautstärke. Im Reiter Inserts füllt die
    /// Liste den Platz, LUFS und True Peak stehen dort klein anstelle des Pan Reglers.
    fn master_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let sec = sections(self.tab);
        let dim_button = |label: &'static str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(FLAG_BUTTON))
                .rounded(px(CHIP_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_dim))
                .child(label)
        };
        let mut strip = self
            .fx_zone(self.strip_frame(false), FxTarget::Master, cx)
            .child(
                self.header(
                    None,
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text))
                        .child("Master")
                        .into_any_element(),
                ),
            )
            .child(self.output_box(None, cx));
        if sec.inserts != Rows::Hidden {
            let slots = &self.project.master_inserts;
            strip = strip.child(self.insert_list(SlotOwner::Master, slots, sec.inserts, cx));
        }
        if sec.sends != Rows::Hidden {
            strip = strip.child(
                div()
                    .flex_none()
                    .h(px(SECTION_LABEL_H + list_height(sec.sends, SEND_ROW_H)))
                    .child(self.loudness(false, cx)),
            );
        }
        // Ohne Sends (Reiter Inserts) stehen LUFS und True Peak klein im Platz des Pan Reglers.
        let pan_block = div().flex_none().h(px(PAN_BLOCK_H));
        let pan_block = if loudness_slot(sec) == LoudnessSlot::PanBlock {
            pan_block.child(self.loudness(true, cx))
        } else {
            pan_block
        };
        strip
            .child(pan_block)
            .child(self.value_box(db_label(self.master_db)))
            .child(self.fader_block(FaderKey::Master, self.meter_views.get(&None).cloned(), cx))
            .child(
                // Der Master hat im Modell weder Mute noch Solo noch Aufnahme.
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.0))
                    .h(px(BUTTONS_H))
                    .child(dim_button("M"))
                    .child(dim_button("S"))
                    .child(dim_button("R")),
            )
    }

    // ---- Obere Leiste ----

    fn dropdown(
        &self,
        key: &'static str,
        label: String,
        kind: MenuKind,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(key)
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .w(px(DROPDOWN_W))
            .h(px(SUBBAR_CONTROL_H))
            .px(px(10.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .cursor_pointer()
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(div().min_w_0().truncate().child(label))
            .child(
                icon(Icon::ChevronDown)
                    .size(px(ICON_S))
                    .text_color(Hsla::from(t.text_muted)),
            )
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                this.open_menu(kind, e.position(), cx);
            }))
    }

    fn subbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let tabs = MixerTab::ALL.into_iter().map(|tab| {
            let active = tab == self.tab;
            div()
                .id(("full-mixer-tab", tab as usize))
                .flex()
                .items_center()
                .h(px(SUBBAR_CONTROL_H))
                .px(px(14.0))
                .rounded(px(CHIP_RADIUS))
                .border_1()
                .border_color(Hsla::from(if active { t.accent } else { t.surface }))
                .cursor_pointer()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(if active { t.accent } else { t.text }))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(tab.label())
                .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
        });
        let divider = || div().w(px(1.0)).h(px(22.0)).bg(Hsla::from(t.border));
        let label = |text: &'static str| {
            div()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text_muted))
                .child(text)
        };
        let has_bus = !buses(&self.project).is_empty();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .h(px(SUBBAR_H))
            .px(px(18.0))
            .bg(Hsla::from(t.surface))
            .border_b_1()
            .border_color(Hsla::from(t.border))
            .children(tabs)
            .child(divider())
            .child(label("Output:"))
            .child(self.dropdown(
                "full-mixer-output",
                filter_label(&self.project, self.filter),
                MenuKind::Filter,
                cx,
            ))
            .child(divider())
            .child(label("Bus:"))
            .child(
                div()
                    .when(!has_bus, |d| d.opacity(0.5))
                    .child(self.dropdown(
                        "full-mixer-bus",
                        bus_label(&self.project, self.bus),
                        MenuKind::Bus,
                        cx,
                    )),
            )
    }
}

impl Render for FullMixerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_rename_focus(window, cx);
        let t = self.theme;
        let area = area_height(f32::from(window.viewport_size().height));
        self.fader_h = fader_height(area, sections(self.tab));
        let project = self.project.clone();
        let visible = visible_strips(&project, self.filter);
        self.sync_meter_views(&visible, cx);
        let strips: Vec<AnyElement> = visible
            .into_iter()
            .filter_map(|id| project.track(id))
            .map(|track| self.strip(track, cx).into_any_element())
            .collect();
        let menu = self.menu_element(cx);
        let strip_menu = self.strip_menu_element(cx);
        let inspector = inspector::view(self, cx);
        let inspector_w = inspector::column_width(&self.inspector);
        let strip_h = fixed_height(sections(self.tab)) + self.fader_h;
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .children(menu)
            .children(strip_menu)
            .child(self.subbar(cx))
            .child(
                div()
                    .id("full-mixer-body")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(strip_h + 2.0 * AREA_PAD))
                            .p(px(AREA_PAD))
                            .gap(px(STRIP_GAP))
                            .child(
                                div()
                                    .id("full-mixer-strips")
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(strip_h))
                                    .gap(px(STRIP_GAP))
                                    .overflow_x_scroll()
                                    .track_scroll(&self.scroll)
                                    .children(strips),
                            )
                            .child(self.master_strip(cx))
                            .children(inspector.map(|el| {
                                div()
                                    .flex_none()
                                    .w(px(inspector_w))
                                    .h(px(strip_h))
                                    .ml(px(STRIP_GAP))
                                    .border_l_1()
                                    .border_color(Hsla::from(t.border))
                                    .child(el)
                            })),
                    ),
            )
    }
}
