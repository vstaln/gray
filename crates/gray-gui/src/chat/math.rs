use std::borrow::Cow;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use gpui_kit::base::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::color::Color;
use ratex_types::display_item::DisplayList;
use ratex_types::math_style::MathStyle;

use crate::chat::mermaid::run;
use crate::look::theme::{ink, rgb_of};

const LONGEST: usize = 4096;
const KEPT: usize = 512;
const PAD: f64 = 1.;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    tex: String,
    display: bool,
    color: u32,
    size: u32,
    scale: u32,
}

#[derive(Clone)]
struct Shape {
    image: Arc<RenderImage>,
    wide: f32,
    tall: f32,
    base: f32,
}

#[derive(Default)]
struct Shapes(HashMap<Key, Option<Shape>>);

impl Global for Shapes {}

struct Formula {
    tex: String,
    display: bool,
}

struct Math {
    block: bool,
}

fn listed(tex: &str, display: bool, color: u32) -> Option<DisplayList> {
    let part = |shift: u32| (color >> shift & 0xff) as f32 / 255.;
    let color = Color {
        r: part(16),
        g: part(8),
        b: part(0),
        a: 1.,
    };
    let style = match display {
        true => MathStyle::Display,
        false => MathStyle::Text,
    };
    let laid = layout(
        &ratex_parser::parse(tex).ok()?,
        &LayoutOptions::default().with_style(style).with_color(color),
    );
    validate_layout(&laid).ok()?;
    Some(to_display_list(&laid))
}

fn drawn(key: &Key, renderer: &SvgRenderer) -> Option<Shape> {
    if key.tex.len() > LONGEST {
        return None;
    }
    let size = f64::from(f32::from_bits(key.size));
    let list = listed(&key.tex, key.display, key.color)?;
    let options = SvgOptions {
        font_size: size,
        padding: PAD,
        stroke_width: size * 0.04,
        embed_glyphs: true,
        ..Default::default()
    };
    let svg = render_to_svg_with_color_syntax(&list, &options, SvgColorSyntax::Rgb);
    let scale = f64::from(f32::from_bits(key.scale));
    let dots = |em: f64| ((em * size + 2. * PAD) * scale).ceil();
    let (wide, tall) = (dots(list.width), dots(list.height + list.depth));
    let body = &svg[svg.find('>')? + 1..];
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{tall}" viewBox="0 0 {} {}">{body}"#,
        wide / scale,
        tall / scale,
    );
    let image = renderer
        .render_single_frame(svg.as_bytes(), 1. / SMOOTH_SVG_SCALE_FACTOR)
        .ok()?;
    Some(Shape {
        image,
        wide: (wide / scale) as f32,
        tall: (tall / scale) as f32,
        base: (list.height * size + PAD) as f32,
    })
}

fn shape(formula: &Formula, color: Hsla, size: Pixels, scale: f32, cx: &mut App) -> Option<Shape> {
    let key = Key {
        tex: formula.tex.clone(),
        display: formula.display,
        color: rgb_of(color),
        size: f32::from(size).to_bits(),
        scale: scale.to_bits(),
    };
    let renderer = cx.svg_renderer();
    let shapes = &mut cx.default_global::<Shapes>().0;
    if let Some(shape) = shapes.get(&key) {
        return shape.clone();
    }
    let old = match shapes.len() >= KEPT {
        true => std::mem::take(shapes),
        false => HashMap::default(),
    };
    let shape = catch_unwind(AssertUnwindSafe(|| drawn(&key, &renderer)))
        .ok()
        .flatten();
    shapes.insert(key, shape.clone());
    for shape in old.into_values().flatten() {
        cx.drop_image(shape.image, None);
    }
    shape
}

fn money(tex: &str, after: Option<char>) -> bool {
    tex.starts_with(char::is_whitespace)
        || tex.ends_with(char::is_whitespace)
        || after.is_some_and(char::is_alphanumeric)
}

impl MarkdownPlugin for Math {
    fn is_block(&self) -> bool {
        self.block
    }

    fn name(&self) -> &str {
        match self.block {
            true => "math-block",
            false => "math",
        }
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let source = cx.node_source(node)?;
        let (tex, display) = match (node, self.block) {
            (Node::Math(math), true) => (&math.value, true),
            (Node::InlineMath(math), false) => {
                let double = source.starts_with("$$");
                let end = node.position()?.end.offset;
                if !double && money(&math.value, cx.source()[end..].chars().next()) {
                    return None;
                }
                (&math.value, double && source.contains(BIG))
            }
            _ => return None,
        };
        let tex = tex.replace(BIG, " ").trim().to_string();
        if tex.is_empty() {
            return None;
        }
        let node = MarkdownNode::new(
            self.name().to_string(),
            Formula {
                tex: tex.clone(),
                display,
            },
        );
        Some(node.text(tex).markdown(source.replace(BIG, "")))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(cx);
        let size = window.text_style().font_size.to_pixels(window.rem_size()) * 1.15;
        let shape = node
            .data::<Formula>()
            .and_then(|formula| shape(formula, ink.text, size, window.scale_factor(), cx));
        let id = node.source_range().map_or(0, |range| range.start);
        div()
            .id(("math", id))
            .w_full()
            .overflow_x_scroll()
            .map(|s| match shape {
                Some(shape) => s.child(
                    img(shape.image)
                        .flex_none()
                        .w(gpui_kit::px(shape.wide))
                        .h(gpui_kit::px(shape.tall)),
                ),
                None => s
                    .font_family(ink.mono.clone())
                    .text_size(ink.mono_size)
                    .child(node.as_text().to_string()),
            })
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let size = context.font_size() * 1.1;
        let shape = shape(
            node.data::<Formula>()?,
            context.text_style().color,
            size,
            window.scale_factor(),
            cx,
        )?;
        let picture = img(shape.image)
            .w(gpui_kit::px(shape.wide))
            .h(gpui_kit::px(shape.tall));
        Some(InlineElement::new(picture).with_baseline(gpui_kit::px(shape.base)))
    }
}

pub fn extensions() -> MarkdownExtensions {
    static MADE: OnceLock<MarkdownExtensions> = OnceLock::new();
    MADE.get_or_init(|| {
        MarkdownExtensions::default()
            .plugin(Math { block: true })
            .plugin(Math { block: false })
    })
    .clone()
}

const BIG: &str = "\\displaystyle{}";

fn closing<'a>(rest: &'a str, end: &str) -> Option<&'a str> {
    let body = &rest[..rest.find(end)?];
    (!body.trim().is_empty() && !body.contains("\n\n") && !body.contains('$')).then_some(body)
}

pub fn marked(text: &str) -> Cow<'_, str> {
    if !text.contains("\\(") && !text.contains("\\[") && !text.contains("$$") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut fence: Option<&str> = None;
    let (mut at, mut fresh) = (0, true);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if fresh {
            let line = rest.split_inclusive('\n').next().unwrap_or(rest);
            let mark = run(line.trim_start());
            let whole = match (fence, mark) {
                (None, Some((open, info))) if !(open.starts_with('`') && info.contains('`')) => {
                    fence = Some(open);
                    true
                }
                (Some(open), Some((mark, ""))) if mark.starts_with(open) => {
                    fence = None;
                    true
                }
                (Some(_), _) => true,
                _ => false,
            };
            if whole {
                out.push_str(line);
                at += line.len();
                continue;
            }
        }
        fresh = c == '\n';
        if c == '`' {
            let ticks = &rest[..rest.len() - rest.trim_start_matches('`').len()];
            let body = &rest[ticks.len()..];
            let end = body
                .find(ticks)
                .map_or(ticks.len(), |n| n + 2 * ticks.len());
            out.push_str(&rest[..end]);
            at += end;
            continue;
        }
        let (body, open) = if let Some(body) = rest.strip_prefix("\\(") {
            (closing(body, "\\)"), "\\(")
        } else if let Some(body) = rest.strip_prefix("\\[") {
            (closing(body, "\\]"), "\\[")
        } else if let Some(body) = rest.strip_prefix("$$") {
            (closing(body, "$$"), "$$")
        } else {
            (None, "")
        };
        let Some(body) = body else {
            let step = match rest.strip_prefix('\\').and_then(|r| r.chars().next()) {
                Some(next) if next != '\n' => 1 + next.len_utf8(),
                _ => c.len_utf8(),
            };
            out.push_str(&rest[..step]);
            at += step;
            continue;
        };
        at += open.len() * 2 + body.len();
        if open == "\\(" {
            out.push_str(&format!("$${}$$", body.trim()));
            continue;
        }
        let line = out.rfind('\n').map_or(0, |n| n + 1);
        let indent = out[line..].to_string();
        let after = text[at..].split('\n').next().unwrap_or("");
        if indent.trim().is_empty() && after.trim().is_empty() {
            let lines = body.trim().lines();
            let lines: Vec<_> = lines.map(|l| format!("{indent}{}", l.trim())).collect();
            out.push_str(&format!("$$\n{}\n{indent}$$", lines.join("\n")));
        } else {
            out.push_str(&format!("$${BIG}{}$$", body.trim()));
        }
    }
    out.into()
}
