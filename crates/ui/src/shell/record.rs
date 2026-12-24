//! Aufnahme von Automation in der Shell (ADR 0040, Aufnahme von Automation).
//!
//! Alle Regler laufen an der Shell vorbei, bevor ihr Wert weitergeht: Fader und Pan im Dock
//! Mixer, im Vollbild Mixer und im Fenster der Spur (`apply_mixer`), der Fader im Spurkopf und
//! Send Pegel der Spurliste (`SongEvent`), der Master Fader (`send_volume`) und die Regler der
//! Effekte (`set_effect_param`, `set_inspector_param`). Jede dieser Stellen ruft hier
//! [`Shell::rec_control`] **vor** dem Weitergeben des Werts: so geht der Override der Lane vor dem
//! ersten Wert an die Engine (Reihenfolge nach ADR 0040: Override an, Reglerwerte, Override aus).
//!
//! Die Regeln für Touch, Latch und Write stehen ohne gpui in [`crate::timeline::autorec`]. Hier
//! steht nur das Anschließen: Position und Transport je Bild, Zeiger, Befehle an die Engine, die
//! fertigen Edits an die Song Seite und die Vorschau in die Zeitleiste.

use super::*;
use crate::fx_values::FxValues;
use crate::mixer::{clamp_db, clamp_pan};
use crate::timeline::autorec::{Frame, Step};
use crate::timeline::plugin_params::ParamRange;
use crate::widgets::slider::Scale;
use rustdaw_model::{AutoTarget, ParamId};

/// Normalisierter Wert (0 bis 1) einer Spur Lautstärke oder eines Send Pegels in dB, dieselbe
/// Kennlinie wie die Fader und die Lane Zeile.
pub(super) fn level_frac(db: f32) -> f32 {
    Scale::Level.to_frac(clamp_db(db))
}

/// Normalisierter Wert des Panoramas.
pub(super) fn pan_frac(pan: f32) -> f32 {
    Scale::Pan.to_frac(clamp_pan(pan))
}

/// Das Ziel einer Lane für den Regler `index` des Effekts am Platz `key`, `None`, wenn der
/// Parameter nicht automatisierbar ist.
pub(super) fn insert_target(key: Key, kind: FxKind, index: usize) -> Option<AutoTarget> {
    if !kind.automatable(index) {
        return None;
    }
    let slot = u8::try_from(key.1).ok()?;
    let param = ParamId(u32::try_from(index).ok()?);
    Some(match key.0 {
        InsertOwner::Track(track) => AutoTarget::Insert { track, slot, param },
        InsertOwner::Master => AutoTarget::MasterInsert { slot, param },
    })
}

/// Der aktuelle Wert eines Ziels, normalisiert, soweit die Oberfläche ihn kennt: Spur Regler aus
/// dem Projekt, der Master Fader und die Effekt Regler aus ihren Zuständen. Ein Write Lauf
/// schreibt ihn bis zur ersten Bewegung des Reglers.
fn current_value(
    project: &Project,
    master_db: f32,
    values: &FxValues,
    target: AutoTarget,
) -> Option<f32> {
    match target {
        AutoTarget::TrackVolume(t) => Some(level_frac(project.track(t)?.volume_db)),
        AutoTarget::TrackPan(t) => Some(pan_frac(project.track(t)?.pan)),
        AutoTarget::TrackMute(t) => Some(f32::from(u8::from(project.track(t)?.mute))),
        AutoTarget::Send { track, slot } => {
            let send = project.track(track)?.sends.get(usize::from(slot))?;
            send.target?;
            Some(level_frac(send.level_db))
        }
        AutoTarget::MasterVolume => Some(level_frac(master_db)),
        AutoTarget::Insert { track, slot, param } => insert_value(
            project,
            values,
            (InsertOwner::Track(track), usize::from(slot)),
            param,
        ),
        AutoTarget::MasterInsert { slot, param } => insert_value(
            project,
            values,
            (InsertOwner::Master, usize::from(slot)),
            param,
        ),
    }
}

fn insert_value(project: &Project, values: &FxValues, key: Key, param: ParamId) -> Option<f32> {
    let info = effect_logic::info(project, key)?;
    if info.instance.is_some() {
        return None;
    }
    let kind = FxKind::from_name(&info.effect)?;
    let index = usize::try_from(param.0).ok()?;
    let value = *values.values(key, kind).get(index)?;
    Some(kind.param(index)?.frac_of(value))
}

/// Das Ziel einer Lane für den Parameter `id` der Instanz, `None` ohne Platz mit ihr.
fn plugin_target(project: &Project, instance: u64, id: u32) -> Option<AutoTarget> {
    let place = |slots: &[Slot]| {
        slots
            .iter()
            .position(|s| s.external().is_some_and(|p| p.instance == instance))
            .and_then(|slot| u8::try_from(slot).ok())
    };
    let param = ParamId(id);
    if let Some(slot) = place(&project.master_inserts) {
        return Some(AutoTarget::MasterInsert { slot, param });
    }
    project.tracks.iter().find_map(|t| {
        let slot = place(&t.inserts)?;
        let track = t.id;
        Some(AutoTarget::Insert { track, slot, param })
    })
}

/// Der Regler eines Plugins mit seinem aktuellen Wert.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PluginValue {
    instance: u64,
    id: u32,
    value: f64,
    /// Der Wert normalisiert.
    frac: f32,
}

/// Der aktuelle Wert des Parameters, den `target` in einem Plugin führt.
fn plugin_value(
    project: &Project,
    instances: &dyn PluginInstances,
    target: AutoTarget,
) -> Option<PluginValue> {
    let (slots, slot, param) = match target {
        AutoTarget::Insert { track, slot, param } => (&project.track(track)?.inserts, slot, param),
        AutoTarget::MasterInsert { slot, param } => (&project.master_inserts, slot, param),
        _ => return None,
    };
    let instance = slots.get(usize::from(slot))?.external()?.instance;
    let view = instances.view(instance)?;
    let p = view.params.iter().find(|p| p.id == param.0)?;
    Some(PluginValue {
        instance,
        id: p.id,
        value: p.value,
        frac: ParamRange::of(p).frac(p.value),
    })
}

impl Shell {
    /// Position, Transport und Uhr dieses Bildes. Die Position ist die des Abspielkopfs der
    /// Oberfläche (tempotreu interpoliert).
    fn rec_frame(&self, cx: &App) -> Frame {
        let now = Instant::now();
        Frame {
            tick: self.song_page.read(cx).playhead_at(now, cx),
            // Während eines Pads ist die Stelle die des Pads, Automation wird nicht geschrieben.
            playing: self.state.transport.playing && !self.song_page.read(cx).pad_playing(),
            now,
        }
    }

    /// Ein Regler bekommt `value` (normalisiert). Aufrufen **vor** dem Weitergeben des Werts, der
    /// Override der Lane geht dabei sofort an die Engine.
    pub(super) fn rec_control(&mut self, target: AutoTarget, value: f32, cx: &mut Context<Self>) {
        let at = self.rec_frame(cx);
        let step = self
            .rec
            .control(self.song_page.read(cx).project(), target, value, at);
        self.rec_apply(step, cx);
    }

    /// Ein Regler eines Effekts hat den Wert `value` in der Einheit des Reglers.
    pub(super) fn rec_insert(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        let (Some(target), Some(param)) = (insert_target(key, kind, index), kind.param(index))
        else {
            return;
        };
        self.rec_control(target, param.frac_of(value), cx);
    }

    /// Ein Parameter eines Plugins hat im Fenster der Oberfläche den Wert `value` bekommen.
    pub(super) fn rec_plugin(
        &mut self,
        instance: u64,
        id: u32,
        value: f64,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.lane_params.get(instance, id).map(|p| p.range) else {
            return;
        };
        if let Some(target) = plugin_target(self.song_page.read(cx).project(), instance, id) {
            self.rec_control(target, range.frac(value), cx);
        }
    }

    /// Der Zeiger (linke Maustaste) wurde gedrückt oder losgelassen.
    pub(super) fn rec_pointer(&mut self, down: bool, cx: &mut Context<Self>) {
        let at = self.rec_frame(cx);
        let step = self
            .rec
            .pointer(self.song_page.read(cx).project(), down, at);
        self.rec_apply(step, cx);
    }

    /// Ein Seek: die laufende Strecke endet, die nächste beginnt an der neuen Stelle.
    pub(super) fn rec_seek(&mut self) {
        self.rec.discontinuity();
    }

    /// Ein Takt des Timers: Transport, Position, Write Läufe, Ende bei Stopp, und die Vorschau
    /// der Zeitleiste, wenn sich etwas geändert hat.
    pub(super) fn rec_tick(&mut self, cx: &mut Context<Self>) {
        let at = self.rec_frame(cx);
        let starts = std::cell::RefCell::new(Vec::new());
        let step = {
            let project = self.song_page.read(cx).project();
            let (master_db, effects) = (self.chrome.master_db, &self.effects);
            let plugins = &*self.plugin_instances;
            self.rec.frame(project, at, &|target| {
                current_value(project, master_db, effects.values(), target).or_else(|| {
                    let start = plugin_value(project, plugins, target)?;
                    starts
                        .borrow_mut()
                        .push((start.instance, start.id, start.value));
                    Some(start.frac)
                })
            })
        };
        self.rec_apply(step, cx);
        // Bisher führte die Lane den Regler. Ab jetzt schweigt sie, und das Plugin bekommt den Wert,
        // den der Lauf schreibt, sonst klänge die Aufnahme anders als ihre Wiedergabe.
        for (instance, id, value) in starts.into_inner() {
            self.plugin_instances.set_param(instance, id, value);
        }
        if self.rec.take_dirty() {
            let lanes = self.rec.previews(self.song_page.read(cx).project());
            self.song_page
                .update(cx, |page, cx| page.set_lane_recording(lanes, cx));
        }
    }

    /// Führt einen Schritt aus: erst die Override Befehle (Engine), dann die fertigen Edits (ein
    /// Undo Schritt je Strecke, über die Song Seite wie jeder Lane Edit).
    fn rec_apply(&mut self, step: Step, cx: &mut Context<Self>) {
        for command in &step.commands {
            self.state.send_command(*command);
        }
        if step.edits.is_empty() {
            return;
        }
        for edit in step.edits {
            self.song_page
                .update(cx, |page, cx| page.apply_recorded_lane(edit, cx));
        }
        cx.notify();
    }

    /// Ein Ereignis des Mixers: Pegel, Pan, Send Pegel und Mute sind Ziele von Lanes.
    pub(super) fn rec_mixer_event(&mut self, event: &MixerEvent, cx: &mut Context<Self>) {
        match *event {
            MixerEvent::Volume { track, to, .. } => {
                self.rec_control(AutoTarget::TrackVolume(track), level_frac(to), cx);
            }
            MixerEvent::Pan { track, to, .. } => {
                self.rec_control(AutoTarget::TrackPan(track), pan_frac(to), cx);
            }
            MixerEvent::SendLevel { track, slot, to } => {
                if let Ok(slot) = u8::try_from(slot) {
                    self.rec_control(AutoTarget::Send { track, slot }, level_frac(to), cx);
                }
            }
            MixerEvent::Flag {
                track,
                flag: crate::history::TrackFlag::Mute,
                value,
            } => self.rec_control(AutoTarget::TrackMute(track), f32::from(u8::from(value)), cx),
            _ => {}
        }
    }

    /// Ein Schalter der Spur wurde in der Spurliste umgelegt (Mute ist ein Ziel von Lanes).
    pub(super) fn rec_flag(
        &mut self,
        edit: &crate::history::TrackFlagEdit,
        cx: &mut Context<Self>,
    ) {
        if edit.flag == crate::history::TrackFlag::Mute {
            let value = f32::from(u8::from(edit.value));
            self.rec_control(AutoTarget::TrackMute(edit.track), value, cx);
        }
    }

    /// Ein Send der Spurliste hat sich geändert: ändert sich sein Pegel, ist das ein Regler.
    pub(super) fn rec_send(
        &mut self,
        edit: &crate::song::sends::SetSendEdit,
        cx: &mut Context<Self>,
    ) {
        if edit.old.level_db != edit.new.level_db
            && let Ok(slot) = u8::try_from(edit.slot)
        {
            let target = AutoTarget::Send {
                track: edit.track,
                slot,
            };
            self.rec_control(target, level_frac(edit.new.level_db), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{MASTER_VOLUME, RecordingLink};
    use crate::timeline::autolane_edit::add_lane_edit;
    use crate::timeline::autorec::Recorder;
    use crate::timeline::lane_target::LaneOwner;
    use rustdaw_model::{AutoMode, Rgb, Track, TrackId};

    const T: TrackId = TrackId(2);

    fn project() -> Project {
        let mut p = Project::new("t");
        let mut track = Track::new(T, "Spur", Rgb(1, 2, 3), TrackKind::Audio);
        track.inserts[0] = Slot::Plugin {
            name: "Comp".into(),
            bypass: false,
            external: None,
        };
        p.tracks.push(track);
        p.master_inserts[1] = Slot::Plugin {
            name: "Delay".into(),
            bypass: false,
            external: None,
        };
        p
    }

    #[test]
    fn levels_and_pan_use_the_curves_of_the_faders() {
        assert!((level_frac(0.0) - Scale::Level.to_frac(0.0)).abs() < 1e-6);
        assert!(level_frac(-200.0) <= 0.0 + 1e-6, "klemmt nach unten");
        assert!(level_frac(60.0) <= 1.0, "klemmt nach oben");
        assert!((pan_frac(0.0) - 0.5).abs() < 1e-6);
        assert_eq!((pan_frac(-1.0), pan_frac(1.0)), (0.0, 1.0));
    }

    #[test]
    fn effect_knobs_map_to_insert_targets_of_track_and_master() {
        let key = (InsertOwner::Track(T), 0);
        assert_eq!(
            insert_target(key, FxKind::Compressor, 3),
            Some(AutoTarget::Insert {
                track: T,
                slot: 0,
                param: ParamId(3)
            })
        );
        assert_eq!(
            insert_target((InsertOwner::Master, 1), FxKind::Delay, 0),
            Some(AutoTarget::MasterInsert {
                slot: 1,
                param: ParamId(0)
            })
        );
        // Was `app` nicht automatisiert (Phaser Stufen), gibt kein Ziel.
        assert_eq!(insert_target(key, FxKind::Phaser, 6), None);
        assert_eq!(insert_target(key, FxKind::Phaser, 99), None);
    }

    #[test]
    fn the_current_value_comes_from_the_project_the_master_and_the_effect_state() {
        let mut p = project();
        p.tracks[0].volume_db = -6.0;
        p.tracks[0].pan = 0.5;
        p.tracks[0].mute = true;
        let values = FxValues::default();
        let cur = |t| current_value(&p, -3.0, &values, t);
        assert_eq!(cur(AutoTarget::TrackVolume(T)), Some(level_frac(-6.0)));
        assert_eq!(cur(AutoTarget::TrackPan(T)), Some(pan_frac(0.5)));
        assert_eq!(cur(AutoTarget::TrackMute(T)), Some(1.0));
        assert_eq!(cur(AutoTarget::MasterVolume), Some(level_frac(-3.0)));
        assert_eq!(cur(AutoTarget::TrackVolume(TrackId(9))), None);
        // Ein Send ohne Ziel hat keinen Pegel zum Schreiben.
        assert_eq!(cur(AutoTarget::Send { track: T, slot: 0 }), None);
        // Ein Effekt ohne bewegte Regler hat den Standard, mit Wert den gesetzten.
        let default = FxKind::Compressor.param(3).expect("Attack").default_frac();
        let attack = AutoTarget::Insert {
            track: T,
            slot: 0,
            param: ParamId(3),
        };
        assert_eq!(cur(attack), Some(default));
        let mut values = FxValues::default();
        assert!(values.set((InsertOwner::Track(T), 0), FxKind::Compressor, 3, 100.0));
        let moved = current_value(&p, 0.0, &values, attack).expect("Wert");
        assert!(moved > default);
        // Leerer Platz: kein Effekt, kein Wert.
        let empty = AutoTarget::Insert {
            track: T,
            slot: 4,
            param: ParamId(0),
        };
        assert_eq!(cur(empty), None);
    }

    #[test]
    fn a_master_gesture_sends_override_on_then_the_values_then_off() {
        // Der Weg der Shell in klein: `rec_control` vor jedem Wert, `rec_apply` für die Befehle.
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        let mut p = project();
        let add = add_lane_edit(&mut p, LaneOwner::Master, AutoTarget::MasterVolume).unwrap();
        add.apply_project(&mut p);
        p.master_lanes[0].mode = AutoMode::Touch;
        let lane = p.master_lanes[0].id.0;
        let mut rec = Recorder::new();
        let base = Instant::now();
        let at = |ms: u64, playing| Frame {
            tick: Tick(ms * 2),
            playing,
            now: base + Duration::from_millis(ms),
        };
        let step = |state: &mut ShellState, step: Step| {
            for c in &step.commands {
                state.send_command(*c);
            }
            step.edits
        };
        let mut edits = Vec::new();
        for (ms, value) in [(1000, 0.5_f32), (1100, 0.6), (1200, 0.7)] {
            // Wie `send_volume`: erst die Aufnahme, dann der Befehl für den Wert.
            let s = rec.control(&p, AutoTarget::MasterVolume, value, at(ms, true));
            edits.extend(step(&mut state, s));
            state.send_command(Command::SetParam {
                param: MASTER_VOLUME,
                value,
            });
        }
        let s = rec.pointer(&p, false, at(1300, true));
        edits.extend(step(&mut state, s));
        let sent = probe.sent();
        let on = Command::SetLaneOverride { lane, on: true };
        let off = Command::SetLaneOverride { lane, on: false };
        assert_eq!(sent.first(), Some(&on), "{sent:?}");
        assert_eq!(sent.last(), Some(&off), "{sent:?}");
        assert_eq!(sent.iter().filter(|c| **c == on).count(), 1);
        assert_eq!(sent.len(), 5, "an, drei Werte, aus: {sent:?}");
        assert_eq!(edits.len(), 1);
    }
}
