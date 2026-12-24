//! Hinweise und Ziehbilder, die über der Oberfläche schweben.
//!
//! gpui zeichnet beide als eigene Wurzel: sie erben nichts, auch nicht die Schrift. Ohne Angabe
//! fragt gpui nach der Schrift des Systems und stürzt ab, wenn es keine der erwarteten findet.
//! Deshalb gehen alle Hinweise und Ziehbilder über [`Floating`], nie direkt über `tooltip` oder
//! `on_drag` von gpui. Menüs und Dialoge mit `deferred` erben dagegen von der äußeren Hülle der
//! Shell und brauchen nichts.

use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div,
};

use crate::assets::FONT_FAMILY;

/// Hinweis und Ziehbild in der Schrift der Oberfläche.
pub trait Floating: StatefulInteractiveElement + Sized {
    /// Zeigt beim Überfahren den Hinweis, den `build` liefert.
    fn hint<V: Render>(self, build: impl Fn() -> V + 'static) -> Self {
        self.tooltip(move |_, cx| in_font(build(), cx).into())
    }

    /// Macht das Element ziehbar mit der Nutzlast `value`. Am Zeiger hängt, was `build` liefert.
    fn drag_image<T: 'static, V: Render>(
        self,
        value: T,
        build: impl Fn(&T) -> V + 'static,
    ) -> Self {
        self.on_drag(value, move |value, _, _, cx| in_font(build(value), cx))
    }
}

impl<E: StatefulInteractiveElement> Floating for E {}

/// Eine Ansicht mit der Schrift der Oberfläche darum.
struct InFont<V>(Entity<V>);

impl<V: Render> Render for InFont<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().font_family(FONT_FAMILY).child(self.0.clone())
    }
}

fn in_font<V: Render>(view: V, cx: &mut App) -> Entity<InFont<V>> {
    let view = cx.new(|_| view);
    cx.new(|_| InFont(view))
}

#[cfg(test)]
pub(crate) mod tests;
