//! Sidechain und weitere Ausgänge eines Plugins im Effektfenster (ADR 0063): zwei Schaltflächen und
//! die Listen dahinter, aus denen man die andere Spur wählt. Ein eingebauter Kompressor oder ein
//! Gate hat stattdessen eine Auswahl in der Fußzeile ([`SidechainPick`]).

use std::collections::HashSet;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TextOverflow, div, prelude::FluentBuilder, px,
};
use rustdaw_model::{PluginCables, Project, RouteError, Slot, TrackId};

use crate::design::FONT_CHIP;
use crate::fx_params::FxKind;
use crate::layer;
use crate::plugin_instances::PluginView;
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::popup::effect_plugin::{LIST_H, ROW_H};
use crate::popup::fx_layout::small;
use crate::shell::Shell;
use crate::song::inserts::SetSlotEdit;
use crate::theme::Theme;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};

/// Breite der Auswahl "Sidechain" in Pixeln.
const PICK_W: f32 = 180.0;

/// Welche Liste das Fenster eines Plugins statt der Regler zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginList {
    /// Die Presets.
    Presets,
    /// Die Spuren für den Sidechain.
    Sidechain,
    /// Die weiteren Ausgänge.
    Outputs,
    /// Die Spuren für einen davon.
    Output(usize),
}

/// Eine andere Spur und ob ein Kabel mit ihr geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    /// Kennung.
    pub id: TrackId,
    /// Name.
    pub name: String,
    /// Warum der Sidechain nicht auf sie hören darf.
    pub source: Option<String>,
    /// Warum kein Ausgang auf ihr spielen darf.
    pub target: Option<String>,
}

/// Die Kabel eines Plugins und die Spuren zur Wahl.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wiring {
    /// Was gelegt ist.
    pub cables: PluginCables,
    /// Alle anderen Spuren.
    pub others: Vec<Other>,
}

/// Eine Zeile einer Liste.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    label: String,
    marked: bool,
    /// Was ein Klick tut, `None` für eine gesperrte Zeile.
    act: Option<Act>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Show(PluginList),
    Wire(PluginList, Option<TrackId>),
}

impl Wiring {
    /// Für den Effekt im Platz `key`, `None` am Master und ohne Sidechain. Auf einer Spur
    /// aus `frozen` kommt kein Ausgang an: ihre Inserts stecken schon in der Datei.
    pub fn of(project: &Project, key: Key, frozen: &HashSet<TrackId>) -> Option<Self> {
        let InsertOwner::Track(track) = key.0 else {
            return None;
        };
        let slot = project.track(track)?.inserts.get(key.1)?;
        let reason = |r: Result<(), RouteError>| r.err().map(|e| e.to_string());
        let others = project.tracks.iter().filter(|t| t.id != track);
        // Ein Kabel auf die eigene Spur, etwa nach dem Verschieben, zählt als frei.
        if !can_wire(slot) {
            return None;
        }
        let mut cables = slot.cables().unwrap_or_default().into_owned();
        cables.sidechain = cables.sidechain.filter(|s| *s != track);
        for target in &mut cables.outputs {
            *target = target.filter(|t| *t != track);
        }
        Some(Self {
            cables,
            others: others
                .map(|t| Other {
                    id: t.id,
                    name: t.name.clone(),
                    source: reason(project.check_sidechain(track, t.id)),
                    target: reason(project.check_plugin_output(track, t.id))
                        .or_else(|| frozen.contains(&t.id).then(|| "eingefroren".to_owned())),
                })
                .collect(),
        })
    }

    /// Die Einträge der Auswahl "Sidechain": "Aus" und die anderen Spuren, mit dem Grund, wenn eine
    /// nicht geht, dazu der gewählte.
    fn sources(&self) -> (Vec<String>, Option<usize>) {
        let others = self.others.iter().map(|o| label(o, &o.source));
        let items = std::iter::once("Aus".to_owned()).chain(others).collect();
        let wired = self.others.iter();
        let mut wired = wired.map(|o| Some(o.id) == self.cables.sidechain);
        (items, Some(wired.position(|on| on).map_or(0, |i| i + 1)))
    }

    fn other(&self, track: Option<TrackId>) -> Option<&Other> {
        self.others.iter().find(|o| Some(o.id) == track)
    }

    /// Name der Spur am Kabel, mit dem Grund, wenn es nicht wirkt.
    fn name(&self, track: Option<TrackId>, blocked: impl Fn(&Other) -> &Option<String>) -> String {
        match self.other(track) {
            None => "–".to_owned(),
            Some(o) => label(o, blocked(o)),
        }
    }

    /// Die Schaltflächen: Kennung, Beschriftung, Liste dahinter.
    fn buttons(&self, view: &PluginView) -> Vec<(&'static str, String, PluginList)> {
        let mut out = Vec::new();
        if view.sidechain {
            let label = format!(
                "Sidechain: {}",
                self.name(self.cables.sidechain, |o| &o.source)
            );
            out.push(("sidechain", label, PluginList::Sidechain));
        }
        if view.outputs > 0 {
            let wired = |(i, t): (usize, _)| {
                i < view.outputs && self.other(Some(t)).is_some_and(|o| o.target.is_none())
            };
            let n = self.cables.targets().filter(|&c| wired(c)).count();
            let label = format!("Ausgänge: {n} von {}", view.outputs);
            out.push(("outputs", label, PluginList::Outputs));
        }
        out
    }

    /// Die Zeilen der Liste, `None` für die Presets und was das Plugin nicht hat.
    fn rows(&self, view: &PluginView, list: PluginList) -> Option<Vec<Row>> {
        let current = match list {
            PluginList::Sidechain if view.sidechain => self.cables.sidechain,
            PluginList::Output(i) if i < view.outputs => self.cables.output(i),
            PluginList::Outputs if view.outputs > 0 => {
                let row = |i| Row {
                    // Der Haupt Ausgang ist der erste.
                    label: format!(
                        "Ausgang {}: {}",
                        i + 2,
                        self.name(self.cables.output(i), |o| &o.target)
                    ),
                    marked: false,
                    act: Some(Act::Show(PluginList::Output(i))),
                };
                return Some((0..view.outputs).map(row).collect());
            }
            _ => return None,
        };
        let none = Row {
            label: "Keine Spur".to_owned(),
            marked: current.is_none(),
            act: Some(Act::Wire(list, None)),
        };
        let others = self.others.iter().map(|o| {
            let marked = current == Some(o.id);
            let blocked = match list {
                PluginList::Sidechain => &o.source,
                _ => &o.target,
            };
            match blocked {
                Some(why) => Row {
                    label: format!("{} ({why})", o.name),
                    marked,
                    act: None,
                },
                None => Row {
                    label: o.name.clone(),
                    marked,
                    act: Some(Act::Wire(list, Some(o.id))),
                },
            }
        });
        Some(std::iter::once(none).chain(others).collect())
    }
}

/// Ob der Effekt Kabel kennt: jedes Plugin und die eingebauten mit Sidechain.
fn can_wire(slot: &Slot) -> bool {
    match slot {
        Slot::Plugin {
            external: None,
            name,
            ..
        } => FxKind::from_name(name).is_some_and(FxKind::takes_key),
        Slot::Plugin { .. } => true,
        Slot::Empty => false,
    }
}

/// Die Auswahl "Sidechain" im Fenster eines eingebauten Effekts.
pub struct SidechainPick {
    list: Entity<Dropdown>,
    /// Was die Liste zeigt, `None` am Master.
    shown: Option<Wiring>,
    _subscription: Subscription,
}

impl SidechainPick {
    /// Die Auswahl für den Platz `key`. Spuren bekommt sie mit [`SidechainPick::sync`].
    pub fn new(key: Key, theme: &Theme, cx: &mut Context<Shell>) -> Self {
        let list = cx.new(|_| {
            Dropdown::new(Vec::new(), None, *theme)
                .on_layer(layer::EFFECT_WINDOW)
                .with_width(PICK_W)
        });
        let subscription = cx.subscribe(&list, move |shell: &mut Shell, _, event, cx| {
            let DropdownEvent::Selected(at) = *event;
            shell.pick_sidechain(key, at, cx);
        });
        Self {
            list,
            shown: None,
            _subscription: subscription,
        }
    }

    /// Zeigt die Spuren aus `wiring`.
    pub fn sync(&mut self, wiring: Option<&Wiring>, cx: &mut Context<Shell>) {
        if self.shown.as_ref() == wiring {
            return;
        }
        self.shown = wiring.cloned();
        self.show(cx);
    }

    fn show(&self, cx: &mut Context<Shell>) {
        let (items, at) = self
            .shown
            .as_ref()
            .map_or_else(Default::default, Wiring::sources);
        self.list.update(cx, |l, cx| {
            l.set_items(items, cx);
            l.set_selected(at, cx);
        });
    }

    /// Die Spur zum Eintrag `at`. Eine gesperrte lässt alles, wie es ist, die Liste springt zurück.
    pub fn choice(&self, at: usize, cx: &mut Context<Shell>) -> Option<Option<TrackId>> {
        let Some(at) = at.checked_sub(1) else {
            return Some(None);
        };
        let other = self.shown.as_ref()?.others.get(at)?;
        if other.source.is_some() {
            self.show(cx);
            return None;
        }
        Some(Some(other.id))
    }

    /// Gleicht die Farben an.
    pub fn set_theme(&self, theme: &Theme, cx: &mut Context<Shell>) {
        self.list.update(cx, |l, cx| l.set_theme(*theme, cx));
    }

    /// Beschriftung und Liste, `None` am Master.
    pub fn view(&self, theme: &Theme) -> Option<AnyElement> {
        self.shown.as_ref()?;
        let row = div().flex().items_center().gap(px(8.0));
        let row = row.child(small("Sidechain", theme)).child(
            div()
                .debug_selector(|| "effect-sidechain".into())
                .child(self.list.clone()),
        );
        Some(row.into_any_element())
    }
}

fn label(other: &Other, blocked: &Option<String>) -> String {
    match blocked {
        Some(why) => format!("{} ({why})", other.name),
        None => other.name.clone(),
    }
}

/// Der Edit, der ein Kabel des Plugins im Platz `slot` auf `other` legt. `None` ohne Änderung, und
/// wenn das Kabel nicht geht.
pub fn cable_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    list: PluginList,
    other: Option<TrackId>,
) -> Option<SetSlotEdit> {
    let t = project.track(track)?;
    let old = t.inserts.get(slot)?;
    let mut new = old.clone();
    if !can_wire(old) {
        return None;
    }
    let Slot::Plugin {
        external,
        sidechain,
        ..
    } = &mut new
    else {
        return None;
    };
    match list {
        PluginList::Sidechain => {
            if let Some(other) = other {
                project.check_sidechain(track, other).ok()?;
            }
            match external {
                Some(plugin) => plugin.cables.sidechain = other,
                None => *sidechain = other,
            }
        }
        PluginList::Output(i) => {
            let plugin = external.as_mut()?;
            if let Some(other) = other {
                project.check_plugin_output(track, other).ok()?;
            }
            plugin.cables.set_output(i, other);
        }
        PluginList::Presets | PluginList::Outputs => return None,
    }
    (new != *old).then(|| SetSlotEdit {
        track,
        name: t.name.clone(),
        slot,
        old: old.clone(),
        new,
    })
}

/// Die Schaltflächen mit der Liste, die sie öffnen.
pub(super) fn buttons(
    wiring: &Wiring,
    view: &PluginView,
) -> Vec<(&'static str, SharedString, PluginList)> {
    let all = wiring.buttons(view).into_iter();
    all.map(|(id, label, list)| (id, label.into(), list))
        .collect()
}

/// Die Liste als Element, `None`, wenn es sie bei diesem Plugin nicht gibt.
pub(super) fn cable_list(
    key: Key,
    instance: u64,
    (wiring, view): (&Wiring, &PluginView),
    list: PluginList,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let t = *t;
    let rows = wiring.rows(view, list)?;
    let mut out = div()
        .id(format!("effect-plugin-cables-{}-{}", key.0, key.1))
        .flex()
        .flex_col()
        .max_h(px(LIST_H))
        .overflow_y_scroll();
    for (index, row) in rows.into_iter().enumerate() {
        let act = row.act;
        out = out.child(
            div()
                .id(index)
                .debug_selector(|| format!("plugin-cable-{index}"))
                .flex_none()
                .h(px(ROW_H))
                .px(px(8.0))
                .rounded(px(3.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_overflow(TextOverflow::Truncate("…".into()))
                .text_size(px(FONT_CHIP))
                .when(row.marked, |s| s.bg(Hsla::from(t.accent).opacity(0.3)))
                .when(act.is_none(), |s| s.text_color(Hsla::from(t.text_muted)))
                .when_some(act, |s, act| {
                    s.cursor_pointer()
                        .hover(move |s| s.bg(Hsla::from(t.control)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _, _, cx| {
                                match act {
                                    Act::Show(list) => shell.effects.show_list(instance, list),
                                    Act::Wire(list, other) => {
                                        shell.wire_plugin(key, list, other, cx);
                                        // Zurück zu den Reglern oder zur Liste der Ausgänge.
                                        match list {
                                            PluginList::Output(_) => shell
                                                .effects
                                                .show_list(instance, PluginList::Outputs),
                                            _ => shell.effects.toggle_list(instance, list),
                                        }
                                    }
                                }
                                cx.notify();
                            }),
                        )
                })
                .child(row.label),
        );
    }
    Some(out.into_any_element())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustdaw_model::{PluginRef, Rgb, Track, TrackKind};

    use super::*;
    use crate::history::Edit;
    use crate::plugin_instances::PluginHealth;

    const DRUMS: TrackId = TrackId(0);
    const BASS: TrackId = TrackId(1);
    const KEYS: TrackId = TrackId(2);
    const KEY: Key = (InsertOwner::Track(BASS), 4);

    fn project() -> Project {
        let mut p = Project::new("t");
        for (name, kind) in [
            ("Drums", TrackKind::Audio),
            ("Bass", TrackKind::Audio),
            ("Keys", TrackKind::Midi),
        ] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        }
        p.tracks[1].inserts[4] = Slot::Plugin {
            name: "Comp".to_owned(),
            bypass: false,
            external: Some(PluginRef {
                id: "a.b".to_owned(),
                path: "/x.clap".into(),
                instance: 1,
                instrument: false,
                cables: Box::default(),
            }),
            sidechain: None,
        };
        p
    }

    fn view(sidechain: bool, outputs: usize) -> PluginView {
        PluginView {
            health: PluginHealth::Ready,
            has_window: false,
            window_open: false,
            params: Vec::new(),
            presets: Arc::default(),
            preset: None,
            latency: 0,
            misses: 0,
            note: None,
            sidechain,
            outputs,
        }
    }

    #[test]
    fn an_edit_wires_the_plugin_and_undo_removes_the_cable() {
        let mut p = project();
        let before = p.clone();
        let edit = cable_edit(&p, BASS, 4, PluginList::Sidechain, Some(DRUMS)).unwrap();
        edit.apply_project(&mut p);
        let cables = |p: &Project| p.tracks[1].inserts[4].external().unwrap().cables.clone();
        assert_eq!(cables(&p).sidechain, Some(DRUMS));
        assert_eq!(edit.label(), "Comp in Bass verkabeln");
        assert_eq!(
            cable_edit(&p, BASS, 4, PluginList::Sidechain, Some(DRUMS)),
            None,
            "schon gelegt"
        );
        // Zurück auf die Quelle wäre ein Kreis, eine MIDI Spur nimmt kein Audio.
        for bad in [DRUMS, KEYS, BASS] {
            let edit = cable_edit(&p, BASS, 4, PluginList::Output(0), Some(bad));
            assert_eq!(edit, None, "{bad:?}");
        }
        assert_eq!(cable_edit(&p, BASS, 3, PluginList::Sidechain, None), None);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn the_lists_offer_what_the_plugin_has_and_say_what_is_blocked() {
        let mut p = project();
        let of = |p: &Project| Wiring::of(p, KEY, &HashSet::new()).unwrap();
        let w = of(&p);
        assert!(w.buttons(&view(false, 0)).is_empty());
        assert_eq!(w.rows(&view(false, 0), PluginList::Sidechain), None);
        assert_eq!(w.rows(&view(true, 1), PluginList::Output(1)), None);
        let labels = |w: &Wiring, list| -> Vec<(String, bool)> {
            let rows = w.rows(&view(true, 2), list).unwrap();
            rows.into_iter()
                .map(|r| (r.label, r.act.is_some()))
                .collect()
        };
        let row = |s: &str, on| (s.to_owned(), on);
        assert_eq!(
            labels(&w, PluginList::Sidechain),
            [
                row("Keine Spur", true),
                row("Drums", true),
                row("Keys", true)
            ]
        );
        assert_eq!(
            labels(&w, PluginList::Output(0)),
            [
                row("Keine Spur", true),
                row("Drums", true),
                row("Keys (nimmt kein Audio)", false)
            ]
        );
        let edit = cable_edit(&p, BASS, 4, PluginList::Output(1), Some(DRUMS)).unwrap();
        edit.apply_project(&mut p);
        let w = of(&p);
        assert_eq!(
            labels(&w, PluginList::Outputs),
            [row("Ausgang 2: –", true), row("Ausgang 3: Drums", true)]
        );
        let buttons: Vec<String> = w.buttons(&view(true, 2)).into_iter().map(|b| b.1).collect();
        assert_eq!(buttons, ["Sidechain: –", "Ausgänge: 1 von 2"]);
        assert_eq!(
            labels(&w, PluginList::Sidechain)[1],
            row("Drums (Kreis)", false)
        );
        // Ein später gelegter Weg schließt den Kreis, das Fenster sagt es.
        let mut circle = p.clone();
        circle.tracks[0].output = Some(BASS);
        assert_eq!(
            of(&circle).buttons(&view(false, 2))[0].1,
            "Ausgänge: 0 von 2"
        );
        let rows = labels(&of(&circle), PluginList::Outputs);
        assert_eq!(rows[1], row("Ausgang 3: Drums (Kreis)", true));
        // Ein Kabel auf die eigene Spur, etwa nach dem Verschieben, zählt als frei.
        let mut own = p.clone();
        if let Slot::Plugin {
            external: Some(plugin),
            ..
        } = &mut own.tracks[1].inserts[4]
        {
            plugin.cables.sidechain = Some(BASS);
        }
        let rows = of(&own)
            .rows(&view(true, 0), PluginList::Sidechain)
            .unwrap();
        assert!(rows[0].marked);
        let frozen = Wiring::of(&p, KEY, &HashSet::from([DRUMS])).unwrap();
        assert_eq!(
            labels(&frozen, PluginList::Output(0))[1],
            row("Drums (eingefroren)", false)
        );
        // Gelöscht: das Kabel zeigt ins Leere.
        p.tracks.remove(0);
        assert_eq!(of(&p).buttons(&view(false, 2))[0].1, "Ausgänge: 0 von 2");
    }

    #[test]
    fn a_built_in_compressor_takes_a_source_and_undo_takes_it_back() {
        let mut p = project();
        for name in ["Comp", "Gate", "Vintage"] {
            p.tracks[1].inserts[4] = Slot::built_in(name);
            let before = p.clone();
            let edit = cable_edit(&p, BASS, 4, PluginList::Sidechain, Some(DRUMS)).unwrap();
            edit.apply_project(&mut p);
            let wiring = Wiring::of(&p, KEY, &HashSet::new()).unwrap();
            let items = ["Aus", "Drums", "Keys"].map(str::to_owned).to_vec();
            assert_eq!(wiring.sources(), (items, Some(1)));
            assert_eq!(edit.label(), format!("{name} in Bass verkabeln"));
            assert_eq!(p.active_cables(&p.tracks[1]).len(), 1);
            // Im Kreis geht es nicht, einen weiteren Ausgang gibt es nicht.
            p.tracks[2].output = None;
            p.tracks[1].output = Some(KEYS);
            assert_eq!(
                cable_edit(&p, BASS, 4, PluginList::Sidechain, Some(KEYS)),
                None
            );
            assert_eq!(
                cable_edit(&p, BASS, 4, PluginList::Output(0), Some(DRUMS)),
                None
            );
            let sources = Wiring::of(&p, KEY, &HashSet::new()).unwrap().sources().0;
            assert!(sources[2].starts_with("Keys ("), "{sources:?}");
            p.tracks[1].output = None;
            edit.revert_project(&mut p);
            assert_eq!(p, before);
        }
    }

    #[test]
    fn the_master_and_built_in_effects_have_no_cables() {
        let mut p = project();
        let none = HashSet::new();
        p.master_inserts[0] = p.tracks[1].inserts[4].clone();
        assert_eq!(Wiring::of(&p, (InsertOwner::Master, 0), &none), None);
        p.tracks[1].inserts[4] = Slot::built_in("EQ");
        assert_eq!(Wiring::of(&p, KEY, &none), None);
    }
}
