//! Alles, was über der Oberfläche schwebt, zeigt die eingebettete Schrift. Die Tests laufen mit
//! einer Schriftquelle, die nur diese kennt, wie ein System ohne passende Ersatzschrift.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, InteractiveElement,
    LineLayout, Modifiers, MouseButton, NoopTextSystem, ParentElement, Pixels, PlatformTextSystem,
    RenderGlyphParams, Size, Styled, TestAppContext, TestDispatcher, TextRenderingMode,
    VisualTestContext, div, point, px,
};

use super::*;
use crate::assets::FONT_FAMILY;

/// Kennt nur [`FONT_FAMILY`]. Jede andere Schrift lässt gpui abstürzen, wie im echten Programm.
struct OnlyOwnFont(NoopTextSystem);

impl PlatformTextSystem for OnlyOwnFont {
    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        if font.family.as_ref() != FONT_FAMILY {
            return Err(std::io::Error::other(format!("{} fehlt", font.family)).into());
        }
        self.0.font_id(font)
    }

    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.0.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        vec![FONT_FAMILY.to_owned()]
    }

    fn font_metrics(&self, id: FontId) -> FontMetrics {
        self.0.font_metrics(id)
    }

    fn typographic_bounds(&self, id: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.0.typographic_bounds(id, glyph)
    }

    fn advance(&self, id: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        self.0.advance(id, glyph)
    }

    fn glyph_for_char(&self, id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(id, ch)
    }

    fn glyph_raster_bounds(&self, p: &RenderGlyphParams) -> gpui::Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(p)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, bounds)
    }

    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.layout_line(text, size, runs)
    }

    fn recommended_rendering_mode(&self, id: FontId, size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(id, size)
    }
}

/// Ein Testprogramm, in dem es nur die eigene Schrift gibt.
pub(crate) fn only_own_font() -> TestAppContext {
    let fonts = Arc::new(OnlyOwnFont(NoopTextSystem::new()));
    TestAppContext::build_with_text_system(TestDispatcher::new(0), None, fonts)
}

struct Label;

impl Render for Label {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().debug_selector(|| "label".into()).child("Text")
    }
}

/// Eine Fläche mit Hinweis und Ziehbild.
struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("host")
            .size_full()
            .hint(|| Label)
            .drag_image(7_u8, |_| Label)
    }
}

fn host(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    cx
}

#[test]
fn a_hint_shows_the_own_font() {
    let mut cx = only_own_font();
    let cx = host(&mut cx);
    cx.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("label").is_some());
}

#[test]
fn a_drag_image_shows_the_own_font() {
    let mut cx = only_own_font();
    let cx = host(&mut cx);
    let (from, to) = (point(px(20.0), px(20.0)), point(px(60.0), px(60.0)));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("label").is_some());
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Fängt neue Hinweise und Ziehbilder, die an [`Floating`] vorbeigehen.
#[test]
fn every_hint_and_drag_image_goes_through_floating() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() > 50, "Quellen nicht gefunden");
    let own = src.join("widgets/floating");
    let mut found = Vec::new();
    for file in files {
        if file.starts_with(&own) || file == own.with_extension("rs") {
            continue;
        }
        let text: String = std::fs::read_to_string(&file).unwrap();
        for (at, line) in text.lines().enumerate() {
            // `tooltip()` ohne Argument ist eine eigene Funktion, nicht die von gpui.
            let line = line.replace(".tooltip()", "");
            let direct = [".tooltip(", ".hoverable_tooltip(", ".on_drag("];
            if direct.iter().any(|call| line.contains(call)) {
                found.push(format!("{}:{}", file.display(), at + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "nimm `hint` oder `drag_image`: {found:#?}"
    );
}
