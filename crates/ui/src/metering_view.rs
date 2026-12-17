//! Das Metering Panel als gpui Ansicht: große Master Meter, Lautheit (M, S, I, True Peak), ein
//! Verlauf der Kurzzeit Lautheit und der Überblick über die Pegel aller Spuren.
//!
//! Die Ansicht hält ihre eigenen Meter und den Verlauf. Die Shell füttert sie nur, solange das
//! Panel sichtbar ist (Pegel, Lautheit, Takt), sonst kostet es nichts.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AppContext, Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, TrackId};
use rustdaw_protocol::Event;

use crate::design::{CHIP_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL};
use crate::master_loudness::{LoudnessView, true_peak_over};
use crate::metering::{HISTORY_LEN, LoudnessHistory, TARGET_LUFS, lufs_frac};
use crate::mixer::full::rows::{lufs_text, true_peak_text};
use crate::mixer::meter_view::MeterBars;
use crate::mixer::meters::{MixerMeters, format_peak_db};
use crate::mixer::strip::strip_order;
use crate::song::track_list::rgb_hsla;
use crate::theme::Theme;

/// Höhe der großen Master Balken.
const MASTER_BAR_H: f32 = 150.0;
/// Breite eines großen Master Balkens.
const MASTER_BAR_W: f32 = 22.0;
/// Höhe der kleinen Balken je Spur im Überblick.
const CHANNEL_BAR_H: f32 = 64.0;
/// Breite der kleinen Balken je Spur.
const CHANNEL_BAR_W: f32 = 6.0;
/// Breite einer Spalte im Überblick.
const CHANNEL_W: f32 = 52.0;
/// Höhe des Verlaufsgraphen.
const GRAPH_H: f32 = 110.0;

/// Das Metering Panel.
pub struct MeteringView {
    theme: Theme,
    project: Arc<Project>,
    meters: MixerMeters,
    loudness: LoudnessView,
    history: LoudnessHistory,
    master_bars: Entity<MeterBars>,
    track_bars: HashMap<TrackId, Entity<MeterBars>>,
}

impl MeteringView {
    /// Leeres Panel.
    pub fn new(theme: Theme, project: Arc<Project>, cx: &mut Context<Self>) -> Self {
        let master_bars = cx.new(|_| MeterBars::with_bar_width(theme, MASTER_BAR_H, MASTER_BAR_W));
        let mut view = Self {
            theme,
            project,
            meters: MixerMeters::new(),
            loudness: LoudnessView::NONE,
            history: LoudnessHistory::new(),
            master_bars,
            track_bars: HashMap::new(),
        };
        view.sync_bars(cx);
        view
    }

    /// Wechselt das Farbschema.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.master_bars.update(cx, |b, cx| {
            if b.set_look(theme, MASTER_BAR_H) {
                cx.notify();
            }
        });
        for bars in self.track_bars.values() {
            bars.update(cx, |b, cx| {
                if b.set_look(theme, CHANNEL_BAR_H) {
                    cx.notify();
                }
            });
        }
        cx.notify();
    }

    /// Übernimmt das Projekt (Spurnamen, Farben, Reihenfolge).
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.project = project;
        self.sync_bars(cx);
        cx.notify();
    }

    /// Übernimmt die Pegel aus [`Event::Level`].
    pub fn apply_levels(&mut self, events: &[Event], cx: &mut Context<Self>) {
        let mut any = false;
        for event in events.iter().filter(|e| matches!(e, Event::Level { .. })) {
            self.meters.apply(event);
            any = true;
        }
        if any {
            self.sync_bars(cx);
        }
    }

    /// Übernimmt den Stand der Lautheit.
    pub fn set_loudness(&mut self, loudness: LoudnessView, cx: &mut Context<Self>) {
        if self.loudness != loudness {
            self.loudness = loudness;
            cx.notify();
        }
    }

    /// Ein Takt der Shell nach `dt` Sekunden: Balken altern, der Verlauf bekommt seine Punkte.
    pub fn tick(&mut self, dt: f32, cx: &mut Context<Self>) {
        let mut changed = self.meters.tick(dt);
        changed |= self.history.tick(dt, self.loudness.short_term_lufs);
        if changed {
            self.sync_bars(cx);
            cx.notify();
        }
    }

    /// Legt Balken für neue Spuren an, wirft die der gelöschten weg und gibt allen den Pegel.
    fn sync_bars(&mut self, cx: &mut Context<Self>) {
        let ids = strip_order(&self.project);
        self.track_bars.retain(|id, _| ids.contains(id));
        let theme = self.theme;
        for id in ids {
            let strip = self.meters.track(id).copied();
            let bars = self.track_bars.entry(id).or_insert_with(|| {
                cx.new(|_| MeterBars::with_bar_width(theme, CHANNEL_BAR_H, CHANNEL_BAR_W))
            });
            bars.update(cx, |b, cx| {
                if b.set_strip(strip) {
                    cx.notify();
                }
            });
        }
        let master = Some(*self.meters.master());
        self.master_bars.update(cx, |b, cx| {
            if b.set_strip(master) {
                cx.notify();
            }
        });
    }

    fn section_title(&self, text: &'static str) -> impl IntoElement {
        div()
            .flex_none()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(text)
    }

    fn master_block(&self) -> impl IntoElement {
        let t = self.theme;
        let master = self.meters.master();
        let rms = master.left.rms_db().max(master.right.rms_db());
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.0))
            .child(self.section_title("Master"))
            .child(self.master_bars.clone())
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text))
                    .child(format!("Peak {}", master.readout())),
            )
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child(format!("RMS {}", format_peak_db(rms))),
            )
    }

    fn lufs_box(&self, title: &'static str, value: String, alarm: bool) -> impl IntoElement {
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(96.0))
            .h(px(48.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(if alarm { t.meter_clip } else { t.text }))
                    .child(value),
            )
    }

    fn loudness_block(&self) -> impl IntoElement {
        let l = self.loudness;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.0))
            .child(self.section_title("Lautheit"))
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(self.lufs_box("LUFS M", lufs_text(l.momentary_lufs), false))
                    .child(self.lufs_box("LUFS S", lufs_text(l.short_term_lufs), false)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(self.lufs_box("LUFS I", lufs_text(l.integrated_lufs), false))
                    .child(self.lufs_box(
                        "True Peak",
                        true_peak_text(l.true_peak_dbtp),
                        true_peak_over(l.true_peak_dbtp),
                    )),
            )
    }

    fn graph_block(&self) -> impl IntoElement {
        let t = self.theme;
        let target = lufs_frac(TARGET_LUFS) * GRAPH_H;
        // Der Ring füllt sich von rechts: leere Plätze links bleiben leer.
        let padded =
            std::iter::repeat_n(None, HISTORY_LEN - self.history.len()).chain(self.history.iter());
        let columns = padded.map(|value| {
            let h = value.map_or(0.0, |v| lufs_frac(v) * GRAPH_H);
            div().flex_1().h(px(h)).bg(Hsla::from(t.accent))
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(6.0))
            .child(self.section_title("Kurzzeit Lautheit, letzte 60 s"))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_end()
                    .gap(px(1.0))
                    .h(px(GRAPH_H))
                    .rounded(px(CHIP_RADIUS))
                    .bg(Hsla::from(t.meter_bg))
                    .children(columns)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w_full()
                            .bottom(px(target))
                            .h(px(1.0))
                            .bg(Hsla::from(t.text_dim)),
                    ),
            )
    }

    fn channels_block(&self) -> impl IntoElement {
        let t = self.theme;
        let items = strip_order(&self.project)
            .into_iter()
            .filter_map(|id| {
                let track = self.project.track(id)?;
                let bars = self.track_bars.get(&id)?.clone();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .items_center()
                        .gap(px(3.0))
                        .w(px(CHANNEL_W))
                        .child(
                            div()
                                .w_full()
                                .h(px(3.0))
                                .rounded(px(1.0))
                                .bg(rgb_hsla(track.color)),
                        )
                        .child(bars)
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(FONT_SMALL))
                                .text_color(Hsla::from(t.text_muted))
                                .child(SharedString::from(track.name.clone())),
                        ),
                )
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(6.0))
            .child(self.section_title("Kanäle"))
            .child(
                div()
                    .id("metering-channels")
                    .flex()
                    .gap(px(4.0))
                    .overflow_x_scroll()
                    .children(items),
            )
    }
}

impl Render for MeteringView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .gap(px(24.0))
            .p(px(12.0))
            .overflow_hidden()
            .text_color(Hsla::from(self.theme.text))
            .child(self.master_block())
            .child(self.loudness_block())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(14.0))
                    .child(self.graph_block())
                    .child(self.channels_block()),
            )
    }
}
