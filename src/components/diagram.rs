//! Mermaid diagrams: ```mermaid fences rendered to SVG natively with `merman`, styled from the
//! app theme (neutral nodes, ELK routing, edge label chips, sequence avatars) or one of merman's
//! built-in themes ([`Look`]), shown at natural size, opened in the full view and offered as
//! downloads.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::{Arc, LazyLock, Mutex},
};

use gpui_kit::component::{
    ActiveTheme, Theme,
    menu::{PopupMenu, PopupMenuItem},
    text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, CursorStyle, Hsla, Image, ImageFormat, ImageSource,
    InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, TextSystem, Window, div, img, px,
};

use merman::theme::{
    Appearance as Shade, BuiltinPreset, ResolvedTheme, ThemeCompiler, ThemePrecedence,
    ThemeSelection,
};

use super::download::Download;
use super::lightbox;
use crate::prefs;

const MERMAID: &str = "mermaid";

/// Renders ```mermaid code fences as diagrams; invalid diagrams show the error and source.
pub struct MermaidPlugin;

struct Diagram {
    source: String,
}

/// A rendered diagram: SVG text (re-scaled for the full view), shown image, natural size, and
/// the card surface it sits on.
#[derive(Clone)]
struct Rendered {
    svg: Arc<str>,
    image: Arc<Image>,
    size: (f32, f32),
    surface: Hsla,
}

/// How a diagram is styled: the app's own look, or one of merman's built-in themes (in the
/// app's light/dark mode when the theme has it). Settings picks the default
/// (`Prefs::diagram_theme`); a diagram overrides it with a `%% theme: <id>` line, a Mermaid
/// comment other renderers ignore.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    App,
    Preset(BuiltinPreset),
}

/// The directive a diagram names its look with.
const LOOK_DIRECTIVE: &str = "theme:";

impl Look {
    /// "Match app", then every built-in theme in merman's catalog order.
    pub fn all() -> impl Iterator<Item = Look> {
        std::iter::once(Look::App).chain(BuiltinPreset::ALL.iter().map(|p| Look::Preset(*p)))
    }

    pub fn id(self) -> &'static str {
        match self {
            Look::App => "app",
            Look::Preset(p) => p.as_str(),
        }
    }

    pub fn from_id(id: &str) -> Option<Look> {
        match id.trim() {
            "app" => Some(Look::App),
            id => BuiltinPreset::from_id(id).map(Look::Preset),
        }
    }

    pub fn name(self) -> SharedString {
        match self {
            Look::App => "Match app".into(),
            Look::Preset(p) => catalog_entry(p)
                .map(|e| e.name.clone().into())
                .unwrap_or_else(|| p.as_str().into()),
        }
    }

    pub fn description(self) -> SharedString {
        match self {
            Look::App => "Buffer's own colors, in light and dark".into(),
            Look::Preset(p) => catalog_entry(p)
                .map(|e| e.description.clone().into())
                .unwrap_or_default(),
        }
    }

    /// The default from Settings.
    pub fn default(cx: &App) -> Look {
        prefs::get(cx)
            .diagram_theme
            .as_deref()
            .and_then(Look::from_id)
            .unwrap_or(Look::App)
    }
}

fn catalog_entry(preset: BuiltinPreset) -> Option<&'static merman::theme::ThemePresetEntry> {
    merman::theme::catalog()
        .ok()?
        .presets
        .iter()
        .find(|e| e.id == preset)
}

/// The `%% theme: <id>` line a diagram names its look with: its line index and look.
fn look_line(source: &str) -> Option<(usize, Look)> {
    source.lines().enumerate().find_map(|(ix, line)| {
        let id = line
            .trim()
            .strip_prefix("%%")?
            .trim_start()
            .strip_prefix(LOOK_DIRECTIVE)?;
        Some((ix, Look::from_id(id)?))
    })
}

/// The look a diagram's source names, if any.
pub fn diagram_look(source: &str) -> Option<Look> {
    look_line(source).map(|(_, look)| look)
}

/// `source` naming `look` (`None`: the Settings default). The line goes first, or right after
/// a frontmatter block, which Mermaid needs on the first line.
pub fn set_diagram_look(source: &str, look: Option<Look>) -> String {
    let mut lines: Vec<&str> = source.lines().collect();
    if let Some((ix, _)) = look_line(source) {
        lines.remove(ix);
    }
    let directive;
    if let Some(look) = look {
        directive = format!("%% {LOOK_DIRECTIVE} {}", look.id());
        let at = match lines.first().map(|l| l.trim()) {
            Some("---") => lines
                .iter()
                .skip(1)
                .position(|l| l.trim() == "---")
                .map_or(0, |end| end + 2),
            _ => 0,
        };
        lines.insert(at, &directive);
    }
    let mut out = lines.join("\n");
    if source.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// A built-in theme resolved for the app's mode, once per (theme, mode).
fn resolved(preset: BuiltinPreset, dark: bool) -> Result<Arc<ResolvedTheme>, String> {
    static RESOLVED: LazyLock<Mutex<HashMap<(BuiltinPreset, bool), Arc<ResolvedTheme>>>> =
        LazyLock::new(Default::default);
    let mut cache = RESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(theme) = cache.get(&(preset, dark)) {
        return Ok(theme.clone());
    }
    let shade = if dark { Shade::Dark } else { Shade::Light };
    let shade = preset
        .supported_appearances()
        .contains(&shade)
        .then_some(shade);
    let theme = ThemeCompiler::new()
        .compile_preset(preset, shade)
        .map_err(|e| format!("{e:#}"))?;
    cache.insert((preset, dark), theme.clone());
    Ok(theme)
}

/// A built-in theme's canvas as an opaque color (a gradient's first stop).
fn canvas_color(theme: &ResolvedTheme) -> Hsla {
    let [r, g, b, _] = theme.roles().canvas.first_color().channels();
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
    .into()
}

/// Rendered diagram (or the parse error) per (source, palette), so each renders once.
static CACHE: LazyLock<Mutex<HashMap<u64, Result<Rendered, String>>>> =
    LazyLock::new(Default::default);

/// Colors as `#rrggbb` for the SVG.
fn hex(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// `base` tinted `amount` (0–1) toward `tint`, opaque.
fn mix(base: Hsla, tint: Hsla, amount: f32) -> Hsla {
    let (a, b) = (Rgba::from(base.opacity(1.)), Rgba::from(tint.opacity(1.)));
    let lerp = |x: f32, y: f32| x + (y - x) * amount;
    Rgba {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
        a: 1.,
    }
    .into()
}

/// The diagram card's surface: opaque so node and label fills can match it exactly.
fn diagram_surface(theme: &Theme) -> Hsla {
    theme.popover.opacity(1.)
}

/// The font labels are measured and drawn in. The rasterizer (usvg) can't see the hidden
/// system font, so name one both it and GPUI's text system resolve the same way.
#[cfg(not(windows))]
const DIAGRAM_FONT: &str = "Helvetica Neue";
#[cfg(windows)]
const DIAGRAM_FONT: &str = "Segoe UI";
/// Monospace and serif stand-ins, installed on both platforms or the platform's own.
#[cfg(not(windows))]
const DIAGRAM_MONO: &str = "Menlo";
#[cfg(windows)]
const DIAGRAM_MONO: &str = "Consolas";
const DIAGRAM_SERIF: &str = "Georgia";

/// The installed font drawn for a CSS font list, by its generic family: built-in themes ask
/// for fonts that are rarely installed (IBM Plex, Inter, …), and labels must be measured in
/// the font they're drawn in.
fn font_for(list: &str) -> &'static str {
    let list = list.to_ascii_lowercase();
    if list.contains("monospace") {
        DIAGRAM_MONO
    } else if list.contains("serif") && !list.contains("sans-serif") {
        DIAGRAM_SERIF
    } else {
        DIAGRAM_FONT
    }
}

/// Every `font-family` (CSS in `<style>`, `style` attributes, presentation attributes) set to
/// the installed font [`font_for`] picks, quoted with `'` so it fits in all three.
fn use_fonts(svg: &str) -> String {
    const KEY: &str = "font-family";
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(ix) = rest.find(KEY) {
        let at = svg.len() - rest.len() + ix;
        out.push_str(&rest[..ix + KEY.len()]);
        rest = &rest[ix + KEY.len()..];
        let (sep, value_len) = if let Some(v) = rest.strip_prefix("=\"") {
            ("=\"", v.find('"').unwrap_or(v.len()))
        } else if let Some(v) = rest.strip_prefix(':') {
            let before = &svg[..at];
            let in_style = before.rfind("<style") > before.rfind("</style>");
            (":", css_value_len(v, in_style))
        } else {
            continue;
        };
        let value = &rest[sep.len()..sep.len() + value_len];
        out.push_str(sep);
        out.push_str(&format!("'{}'", font_for(&value.replace("&quot;", "\""))));
        rest = &rest[sep.len() + value_len..];
    }
    out.push_str(rest);
    out
}

/// Length of a CSS value: up to `;` or `}`. Inside `<style>`, quoted names are skipped whole;
/// in a `style` attribute quotes are `&quot;` and a bare `"` ends the attribute.
fn css_value_len(v: &str, in_style: bool) -> usize {
    let bytes = v.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b';' | b'}' => return i,
            b'"' if !in_style => return i,
            b'"' | b'\'' if in_style => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
            }
            b'&' => {
                while i < bytes.len() && bytes[i] != b';' {
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// A built-in theme's canvas layer (base color and texture). The card is painted the base
/// color instead, so the diagram sits seamlessly on it at any card width.
fn strip_canvas(svg: &str) -> String {
    const OPEN: &str = "<g class=\"merman-theme-canvas\"";
    let Some(start) = svg.find(OPEN) else {
        return svg.to_string();
    };
    let mut depth = 0;
    let mut i = start;
    while i < svg.len() {
        let rest = &svg[i..];
        if rest.starts_with("<g ") || rest.starts_with("<g>") {
            depth += 1;
        } else if rest.starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                return format!("{}{}", &svg[..start], &svg[i + 4..]);
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    svg.to_string()
}

/// Neutral node outline, also the edge label chip's.
fn diagram_border(theme: &Theme) -> Hsla {
    mix(diagram_surface(theme), theme.muted_foreground, 0.5)
}

/// Mermaid config from the app palette: neutral nodes and muted lines (color only where the
/// author styles a node), brand colors for charts. ELK routes edges at right angles with
/// rounded bends. `htmlLabels` lets merman wrap long labels; its raster-safe pipeline turns
/// them into plain SVG text.
fn diagram_config(theme: &Theme) -> serde_json::Value {
    let dark = theme.is_dark();
    let surface = diagram_surface(theme);
    let node = hex(mix(
        surface,
        theme.foreground,
        if dark { 0.06 } else { 0.03 },
    ));
    let border = hex(diagram_border(theme));
    let line = hex(mix(surface, theme.muted_foreground, 0.8));
    let text = hex(theme.foreground);
    let muted = hex(theme.muted_foreground);
    let bg = hex(surface);
    let font = format!("\"{DIAGRAM_FONT}\", Helvetica, Arial, sans-serif");
    let mut vars = serde_json::json!({
        "darkMode": dark,
        "fontFamily": font,
        "fontSize": "14px",
        "background": bg,
        "primaryColor": node,
        "primaryTextColor": text,
        "primaryBorderColor": border,
        "secondaryColor": node,
        "secondaryTextColor": text,
        "tertiaryColor": node,
        "tertiaryTextColor": text,
        "mainBkg": node,
        "nodeBorder": border,
        "nodeTextColor": text,
        "lineColor": line,
        "textColor": text,
        "titleColor": text,
        "labelTextColor": text,
        "edgeLabelBackground": bg,
        "clusterBkg": hex(mix(surface, theme.foreground, if dark { 0.03 } else { 0.015 })),
        "clusterBorder": border,
        "noteBkgColor": hex(mix(surface, theme.chart_4, if dark { 0.18 } else { 0.12 })),
        "noteBorderColor": hex(mix(surface, theme.chart_4, 0.45)),
        "noteTextColor": text,
        "actorBkg": node,
        "actorBorder": border,
        "actorTextColor": text,
        "actorLineColor": border,
        "signalColor": line,
        "signalTextColor": muted,
        "loopTextColor": text,
        "activationBkgColor": node,
        "activationBorderColor": border,
        "classText": text,
        "labelColor": text,
        "pieTitleTextColor": text,
        "pieSectionTextColor": text,
        "pieLegendTextColor": text,
        "pieStrokeColor": bg,
        "pieOuterStrokeColor": border,
        "pieOpacity": "1",
    });
    let charts = accents(theme);
    if let Some(map) = vars.as_object_mut() {
        // Edge label text, and the state diagram's start dot and end ring.
        map.insert("transitionLabelColor".into(), muted.into());
        map.insert("specialStateColor".into(), line.clone().into());
        map.insert("innerEndBackground".into(), line.clone().into());
        for i in 0..12 {
            let color = hex(mix(surface, charts[i % 5], if i < 5 { 0.85 } else { 0.5 }));
            map.insert(format!("cScale{i}"), color.clone().into());
            map.insert(format!("cScaleLabel{i}"), text.clone().into());
            map.insert(format!("pie{}", i + 1), color.into());
        }
    }
    serde_json::json!({
        "theme": "base",
        "look": "classic",
        "layout": "elk",
        "darkMode": dark,
        "fontFamily": font,
        "fontSize": 14,
        "htmlLabels": true,
        "flowchart": { "htmlLabels": true, "padding": 16, "wrappingWidth": 200, "minNodeWidth": 0 },
        "state": { "wrappingWidth": 200, "minNodeWidth": 0 },
        "sequence": { "wrap": true },
        "themeVariables": vars,
    })
}

fn accents(theme: &Theme) -> [Hsla; 5] {
    [
        theme.chart_1,
        theme.chart_2,
        theme.chart_3,
        theme.chart_4,
        theme.chart_5,
    ]
}

/// Edge labels as chips: a rounded, outlined surface behind each label (merman draws the
/// label as a nested SVG sized to its text, so the chip goes behind it, wider). Labels are
/// `<g class="label" transform="translate(-w/2, -h/2)">` inside each `edgeLabel`; empty ones
/// sit at `(0, 0)`. Paint goes in `style`: Mermaid's CSS fades `.edgeLabel rect`. The canvas
/// grows by the chip padding, as a label at the edge would otherwise be clipped.
fn chip_labels(svg: &str, theme: &Theme) -> String {
    const OPEN: &str = "<g class=\"edgeLabel\"";
    const PAD: f32 = 8.;
    /// Taller than one 14px line (21px high).
    const LINE: f32 = 24.;
    let (fill, stroke) = (hex(diagram_surface(theme)), hex(diagram_border(theme)));
    let mut out = String::with_capacity(svg.len() + 1024);
    let mut rest = svg;
    let mut chipped = false;
    while let Some(ix) = rest.find(OPEN) {
        let Some(end) = rest[ix..].find('>').map(|e| ix + e + 1) else {
            break;
        };
        out.push_str(&rest[..end]);
        rest = &rest[end..];
        let label = rest
            .trim_start()
            .strip_prefix("<g class=\"label\"")
            .and_then(|t| attr(&t[..t.find('>')?], "transform"))
            .and_then(|t| t.strip_prefix("translate(")?.strip_suffix(')'))
            .map(|t| t.split([',', ' ']).filter_map(|n| n.parse::<f32>().ok()));
        let Some([x, y]) = label.and_then(|mut n| Some([n.next()?, n.next()?])) else {
            continue;
        };
        let (w, h) = (-2. * x, -2. * y);
        if w < 1. || h < 1. {
            continue;
        }
        // One line: a pill. More: a rounded box, as a pill's ends would cut into the text.
        let (pad_y, r) = if h > LINE {
            (4., 8.)
        } else {
            (1., h / 2. + 1.)
        };
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{r}\" ry=\"{r}\" \
             style=\"fill:{fill};stroke:{stroke};stroke-width:1;opacity:1\"/>",
            x - PAD,
            y - pad_y,
            w + 2. * PAD,
            h + 2. * pad_y,
        ));
        chipped = true;
    }
    out.push_str(rest);
    if chipped {
        grow_view_box(&mut out, PAD + 1.);
    }
    out
}

/// Arrowheads point along the edge's last leg into the node. Two merman quirks tilt them:
/// - It trims the end by the arrow's length, so a bend just before the node leaves the path
///   ending inside the rounded bend, and `orient="auto"` follows the curve.
/// - ELK can end a route with a leg that runs along the node's border (down to the top edge,
///   then sideways on it): hidden by the border, but the arrow follows it.
///
/// The route is in `data-points` (base64 JSON). Legs along a node's border are dropped (the
/// path is redrawn from the route), and every arrow path ends in a straight stub along its
/// last leg, where the trimmed end belongs.
fn orient_arrows(svg: &str) -> String {
    const OPEN: &str = "<path ";
    /// merman's trim for the flowchart's 8px arrow, whose tip reaches the route's end.
    const TRIM: f64 = 4.;
    let boxes = node_boxes(svg);
    let along_border = |a: &Point, b: &Point| boxes.iter().any(|r| r.has_side_through(a, b));
    let mut out = String::with_capacity(svg.len() + 2048);
    let mut rest = svg;
    while let Some(ix) = rest.find(OPEN) {
        out.push_str(&rest[..ix]);
        rest = &rest[ix..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let mut tag = rest[..end].to_string();
        rest = &rest[end..];
        let d = attr(&tag, "marker-end")
            .filter(|m| m.contains("pointEnd"))
            .and(attr(&tag, "data-points"))
            .and_then(|p| data_url::forgiving_base64::decode_to_vec(p.as_bytes()).ok())
            .and_then(|json| serde_json::from_slice::<Vec<Point>>(&json).ok())
            .and_then(|mut points| {
                let mut cut = false;
                while let [.., a, b] = &points[..]
                    && points.len() > 2
                    && along_border(a, b)
                {
                    points.pop();
                    cut = true;
                }
                let last = *points.last()?;
                let prev = points.iter().rev().find(|p| p.dist(&last) > 0.01)?;
                let len = prev.dist(&last);
                let (dx, dy) = ((last.x - prev.x) / len, (last.y - prev.y) / len);
                let tip = Point {
                    x: last.x - dx * TRIM,
                    y: last.y - dy * TRIM,
                };
                let body = if cut {
                    *points.last_mut()? = tip;
                    rounded_path(&points)
                } else {
                    format!("{} L{:.3},{:.3}", attr(&tag, "d")?, tip.x, tip.y)
                };
                Some(format!(
                    "{body} M{:.3},{:.3} L{:.3},{:.3}",
                    tip.x - dx,
                    tip.y - dy,
                    tip.x,
                    tip.y
                ))
            });
        if let Some(d) = d {
            set_attr(&mut tag, "d", &d);
        }
        out.push_str(&tag);
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Copy, serde::Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    fn dist(&self, other: &Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// A node's box: left, top, right, bottom.
struct NodeBox([f64; 4]);

impl NodeBox {
    /// Whether `a`–`b` runs along one of the box's sides.
    fn has_side_through(&self, a: &Point, b: &Point) -> bool {
        const NEAR: f64 = 1.;
        let [l, t, r, bottom] = self.0;
        let in_x = |p: &Point| p.x > l - NEAR && p.x < r + NEAR;
        let in_y = |p: &Point| p.y > t - NEAR && p.y < bottom + NEAR;
        let on = |u: f64, v: f64, side: f64| (u - side).abs() < NEAR && (v - side).abs() < NEAR;
        (in_x(a) && in_x(b) && (on(a.y, b.y, t) || on(a.y, b.y, bottom)))
            || (in_y(a) && in_y(b) && (on(a.x, b.x, l) || on(a.x, b.x, r)))
    }
}

/// Boxes of the rectangular nodes: `<g class="node …" transform="translate(x, y)"><rect …>`.
fn node_boxes(svg: &str) -> Vec<NodeBox> {
    const OPEN: &str = "<g class=\"node";
    let mut boxes = Vec::new();
    let mut rest = svg;
    while let Some(ix) = rest.find(OPEN) {
        rest = &rest[ix + OPEN.len()..];
        let Some(end) = rest.find('>') else { break };
        let (group, after) = (&rest[..end], &rest[end + 1..]);
        let rect = after
            .strip_prefix("<rect")
            .map(|t| &t[..t.find('>').unwrap_or(t.len())]);
        let offset = attr(group, "transform")
            .and_then(|t| t.strip_prefix("translate(")?.strip_suffix(')'))
            .map(|t| t.split([',', ' ']).filter_map(|n| n.parse::<f64>().ok()));
        let num = |tag: &str, name| attr(tag, name)?.parse::<f64>().ok();
        let found = rect.zip(offset).and_then(|(rect, mut offset)| {
            let (cx, cy) = (offset.next()?, offset.next()?);
            let (x, y) = (cx + num(rect, "x")?, cy + num(rect, "y")?);
            Some(NodeBox([
                x,
                y,
                x + num(rect, "width")?,
                y + num(rect, "height")?,
            ]))
        });
        boxes.extend(found);
    }
    boxes
}

/// A route drawn as merman draws it: straight legs, bends rounded off.
fn rounded_path(points: &[Point]) -> String {
    const BEND: f64 = 7.071;
    let Some(first) = points.first() else {
        return String::new();
    };
    let mut d = format!("M{:.3},{:.3}", first.x, first.y);
    for w in points.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let (in_len, out_len) = (a.dist(&b), b.dist(&c));
        if in_len < 0.01 || out_len < 0.01 {
            d += &format!("L{:.3},{:.3}", b.x, b.y);
            continue;
        }
        let r = BEND.min(in_len / 2.).min(out_len / 2.);
        let (p, q) = (
            (
                b.x - (b.x - a.x) / in_len * r,
                b.y - (b.y - a.y) / in_len * r,
            ),
            (
                b.x + (c.x - b.x) / out_len * r,
                b.y + (c.y - b.y) / out_len * r,
            ),
        );
        d += &format!(
            "L{:.3},{:.3}Q{:.3},{:.3} {:.3},{:.3}",
            p.0, p.1, b.x, b.y, q.0, q.1
        );
    }
    if let Some(last) = points.last().filter(|_| points.len() > 1) {
        d += &format!("L{:.3},{:.3}", last.x, last.y);
    }
    d
}

/// Readable labels on shapes the author colors (`style`, `classDef`, a subgraph's `style`):
/// merman paints the fill inline on the shape but leaves the label in the theme's text color,
/// light on a light fill in dark mode. Such labels switch to the theme's text or background
/// color, whichever contrasts more with the fill. A label color the author set (`color:`) is
/// kept. Labels live in `<defs>` as `<g id="…label-N">`, used from the shape's group. `text`
/// and `back` are `#rrggbb`; built-in themes write hex in upper case.
fn contrast_labels(svg: &str, text: &str, back: &str) -> String {
    let (Some(text_rgb), Some(back_rgb)) = (parse_hex(text), parse_hex(back)) else {
        return svg.to_string();
    };
    let mut recolor = Vec::<(&str, &str)>::new();
    for open in ["<g class=\"node", "<g class=\"cluster"] {
        let mut rest = svg;
        while let Some(ix) = rest.find(open) {
            rest = &rest[ix + open.len()..];
            let Some(href) = rest.find("href=\"#") else {
                break;
            };
            let shape = &rest[..href];
            if shape.contains("<g class=\"node") || shape.contains("<g class=\"cluster") {
                continue;
            }
            let id = &rest[href + 7..];
            let Some(id) = id.find('"').map(|e| &id[..e]) else {
                break;
            };
            let fill = shape.find("fill:#").and_then(|f| {
                let v = &shape[f + 5..];
                parse_hex(&v[..v.find([';', ' ', '"', '!']).unwrap_or(v.len())])
            });
            if let Some(fill) = fill {
                let ink = if contrast(fill, text_rgb) >= contrast(fill, back_rgb) {
                    text
                } else {
                    back
                };
                recolor.push((id, ink));
            }
        }
    }
    let mut out = svg.to_string();
    for (id, ink) in recolor {
        let Some(start) = out.find(&format!("<g id=\"{id}\">")) else {
            continue;
        };
        let end = out[start..].find("</g>").map_or(out.len(), |e| start + e);
        let mut label = out[start..end].to_string();
        for text in [text.to_ascii_lowercase(), text.to_ascii_uppercase()] {
            label = label
                .replace(&format!("fill=\"{text}\""), &format!("fill=\"{ink}\""))
                .replace(&format!("fill:{text};"), &format!("fill:{ink};"));
        }
        out.replace_range(start..end, &label);
    }
    out
}

/// `#rgb` or `#rrggbb` → linear-light RGB.
fn parse_hex(color: &str) -> Option<[f32; 3]> {
    let digits = color.strip_prefix('#')?;
    let expanded: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    let channel = |i: usize| {
        let v = f32::from(u8::from_str_radix(expanded.get(i..i + 2)?, 16).ok()?) / 255.;
        Some(if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        })
    };
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// WCAG contrast ratio of two linear-light colors.
fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let luminance = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Widens the root `viewBox` by `margin` on every side.
fn grow_view_box(svg: &mut String, margin: f32) {
    let Some(root_end) = svg.find('>') else {
        return;
    };
    let mut root = svg[..root_end].to_string();
    let Some(nums) = attr(&root, "viewBox").map(|v| {
        v.split([' ', ','])
            .filter_map(|n| n.parse::<f32>().ok())
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    let [x, y, w, h] = nums[..] else {
        return;
    };
    let grown = format!(
        "{} {} {} {}",
        x - margin,
        y - margin,
        w + 2. * margin,
        h + 2. * margin
    );
    set_attr(&mut root, "viewBox", &grown);
    svg.replace_range(..root_end, &root);
}

/// Sequence diagrams: thin dashed lifelines (Mermaid's CSS widens every `line`), longer
/// dashes on replies, rounder participant boxes, and an avatar instead of the stick figure.
/// The figure is a `<g class="actor-man …">` of lines and a head `<circle cx cy r="15">`
/// above its label.
fn polish_sequence(svg: &str, theme: &Theme) -> String {
    let Some(root) = svg.find('>').map(|e| &svg[..e]) else {
        return svg.to_string();
    };
    if attr(root, "aria-roledescription") != Some("sequence") {
        return svg.to_string();
    }
    let (fill, stroke) = (hex(diagram_surface(theme)), hex(diagram_border(theme)));
    let svg = svg
        .replace(
            "rx=\"3\" ry=\"3\" class=\"actor actor-",
            "rx=\"6\" ry=\"6\" class=\"actor actor-",
        )
        .replace(
            "style=\"stroke-dasharray:3, 3;",
            "style=\"stroke-dasharray:6, 4;",
        );
    const MAN: &str = "<g class=\"actor-man";
    let mut out = String::with_capacity(svg.len() + 1024);
    let mut rest = svg.as_str();
    while let Some(ix) = rest.find(MAN) {
        let Some(end) = rest[ix..].find('>').map(|e| ix + e + 1) else {
            break;
        };
        out.push_str(&rest[..end]);
        rest = &rest[end..];
        let Some(text) = rest.find("<text") else {
            continue;
        };
        let head = rest[..text]
            .find("<circle")
            .map(|c| &rest[c..text])
            .and_then(|h| Some((attr(h, "cx")?.parse().ok()?, attr(h, "cy")?.parse().ok()?)));
        let Some::<(f32, f32)>((x, y)) = head else {
            continue;
        };
        out.push_str(&avatar(x, y + 14., 18., &fill, &stroke));
        rest = &rest[text..];
        // The label hangs below the actor box height; lift it so a note or message under the
        // actor doesn't touch it.
        let tag_end = rest.find('>').unwrap_or(rest.len());
        let mut tag = rest[..tag_end].to_string();
        if let Some(label_y) = attr(&tag, "y").and_then(|v| v.parse::<f32>().ok()) {
            set_attr(&mut tag, "y", &(label_y - 12.).to_string());
        }
        out.push_str(&tag);
        rest = &rest[tag_end..];
    }
    out.push_str(rest);
    let id = attr(root, "id").unwrap_or("merman");
    let css = format!(
        "#{id} line.actor-line {{ stroke-width: 1px; stroke-dasharray: 4 4; }}\n\
         #{id} .messageText {{ paint-order: stroke; stroke: {fill}; stroke-width: 6px; \
         stroke-linejoin: round; }}\n"
    );
    out.replacen("</style>", &(css + "</style>"), 1)
}

/// A person in a circle (head and shoulders), centered on `(x, y)`.
fn avatar(x: f32, y: f32, r: f32, fill: &str, stroke: &str) -> String {
    let line = format!("fill:none;stroke:{stroke};stroke-width:1.5");
    format!(
        "<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" style=\"fill:{fill};stroke:{stroke};stroke-width:1.5\"/>\
         <circle cx=\"{x}\" cy=\"{}\" r=\"{}\" style=\"{line}\"/>\
         <path d=\"M{} {} A{} {} 0 0 1 {} {}\" style=\"{line}\"/>",
        y - 0.22 * r,
        0.3 * r,
        x - 0.6 * r,
        y + 0.75 * r,
        0.6 * r,
        0.45 * r,
        x + 0.6 * r,
        y + 0.75 * r,
    )
}

/// merman sizes the root for a browser (`width="100%"`, CSS `max-width`); the rasterizer needs
/// the natural size as attributes. Also softer shapes in the app's look (`round`): rounded
/// boxes. Returns the size.
fn polish_svg(svg: &str, round: bool) -> Option<(String, (f32, f32))> {
    let root_end = svg.find('>')?;
    let (root, body) = svg.split_at(root_end);
    let view_box = attr(root, "viewBox")?;
    let nums: Vec<f32> = view_box
        .split([' ', ','])
        .filter_map(|n| n.parse().ok())
        .collect();
    let [_, _, w, h] = nums[..] else {
        return None;
    };
    let mut root = root.to_string();
    for (name, value) in [("width", w.to_string()), ("height", h.to_string())] {
        set_attr(&mut root, name, &value);
    }
    if let Some(style) = attr(&root, "style") {
        let kept = style
            .split(';')
            .filter(|d| !d.trim().is_empty() && !d.trim_start().starts_with("max-width"))
            .collect::<Vec<_>>()
            .join(";");
        set_attr(&mut root, "style", &kept);
    }
    let body = if round {
        round_boxes(body)
    } else {
        body.to_string()
    };
    Some((root + &body, (w, h)))
}

/// Square node boxes get rounded corners; boxes that set their own radius keep it (a second
/// `rx` would make the SVG invalid).
fn round_boxes(svg: &str) -> String {
    const BOX: &str = "<rect class=\"basic label-container\"";
    let mut out = String::with_capacity(svg.len() + 256);
    let mut rest = svg;
    while let Some(ix) = rest.find(BOX) {
        let (head, tail) = rest.split_at(ix + BOX.len());
        out.push_str(head);
        let tag = &tail[..tail.find('>').unwrap_or(tail.len())];
        if attr(tag, "rx").is_none() && attr(tag, "ry").is_none() {
            out.push_str(" rx=\"10\" ry=\"10\"");
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Mindmap branches start at their parent's center, hidden under it. merman starts them on the
/// parent's border with a short sideways jog, which leaves wedge-shaped gaps under the node at
/// the thick top-level stroke widths.
fn root_mindmap_edges(svg: &str) -> String {
    const NODE: &str = "mindmap-node_";
    const EDGE: &str = "mindmap-edge_";
    if !svg.contains(EDGE) {
        return svg.to_string();
    }
    let mut centers = HashMap::new();
    let mut rest = svg;
    while let Some(ix) = rest.find("<g ") {
        rest = &rest[ix..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let tag = &rest[..end];
        rest = &rest[end..];
        let center = attr(tag, "transform")
            .and_then(|t| t.strip_prefix("translate(")?.strip_suffix(')'))
            .and_then(|xy| {
                let (x, y) = xy.split_once(',')?;
                Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))
            });
        if let (Some(id), Some(center)) =
            (attr(tag, "id").and_then(|i| i.strip_prefix(NODE)), center)
        {
            centers.insert(id.to_string(), center);
        }
    }
    let mut out = String::with_capacity(svg.len() + 256);
    let mut rest = svg;
    while let Some(ix) = rest.find("<path ") {
        out.push_str(&rest[..ix]);
        rest = &rest[ix..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let mut tag = rest[..end].to_string();
        rest = &rest[end..];
        let d = attr(&tag, "id")
            .and_then(|id| id.strip_prefix(EDGE)?.split('_').next())
            .and_then(|parent| centers.get(parent))
            .zip(attr(&tag, "d").and_then(|d| d.strip_prefix('M')))
            .map(|((x, y), d)| format!("M{x:.3},{y:.3}L{d}"));
        if let Some(d) = d {
            set_attr(&mut tag, "d", &d);
        }
        out.push_str(&tag);
    }
    out.push_str(rest);
    out
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let len = tag[start..].find('"')?;
    Some(&tag[start..start + len])
}

/// Replaces `name`'s value in a start tag, or adds the attribute.
fn set_attr(tag: &mut String, name: &str, value: &str) {
    let key = format!(" {name}=\"");
    match tag.find(&key) {
        Some(start) => {
            let value_start = start + key.len();
            let len = tag[value_start..].find('"').unwrap_or(0);
            tag.replace_range(value_start..value_start + len, value);
        }
        None => tag.push_str(&format!("{key}{value}\"")),
    }
}

/// The same SVG drawn `scale`× larger, so the full view rasterizes sharp.
pub(super) fn scale_svg(svg: &str, (w, h): (f32, f32), scale: f32) -> String {
    let Some(tag_end) = svg.find('>') else {
        return svg.to_string();
    };
    let (root, body) = svg.split_at(tag_end);
    let mut root = root.to_string();
    for (attr, value) in [("width", w), ("height", h)] {
        let key = format!(" {attr}=\"");
        if let Some(start) = root.find(&key) {
            let value_start = start + key.len();
            if let Some(len) = root[value_start..].find('"') {
                root.replace_range(
                    value_start..value_start + len,
                    &format!("{}", value * scale),
                );
            }
        }
    }
    root + body
}

/// The diagram drawn from `source` in its own look, else `default`.
fn render_diagram(
    source: &str,
    theme: &Theme,
    default: Look,
    text: Arc<TextSystem>,
) -> Result<Rendered, String> {
    let look = diagram_look(source).unwrap_or(default);
    let config = diagram_config(theme);
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    config.to_string().hash(&mut hasher);
    look.hash(&mut hasher);
    [diagram_surface(theme), diagram_border(theme)]
        .map(hex)
        .hash(&mut hasher);
    let key = hasher.finish();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(key)
        .or_insert_with(|| {
            let native = match look {
                Look::App => None,
                Look::Preset(preset) => Some(resolved(preset, theme.is_dark())?),
            };
            let svg = render_mermaid(source, config, native.clone(), text)?;
            let svg = orient_arrows(&svg);
            let svg = root_mindmap_edges(&svg);
            // The source's own Mermaid `theme` wins over a built-in one; merman then draws no
            // canvas layer, and the app's styling applies as usual.
            let (svg, surface, app_look) = match native {
                Some(native) if svg.contains("merman-theme-canvas") => {
                    let canvas = canvas_color(&native);
                    let [r, g, b, _] = native.roles().text_primary.channels();
                    let text = format!("#{r:02x}{g:02x}{b:02x}");
                    let svg = contrast_labels(&svg, &text, &hex(canvas));
                    (strip_canvas(&use_fonts(&svg)), canvas, false)
                }
                _ => {
                    let svg = contrast_labels(&svg, &hex(theme.foreground), &hex(theme.background));
                    let svg = chip_labels(&svg, theme);
                    (polish_sequence(&svg, theme), diagram_surface(theme), true)
                }
            };
            let (svg, size) = polish_svg(&svg, app_look).ok_or("the renderer returned no size")?;
            Ok(Rendered {
                image: Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    svg.clone().into_bytes(),
                )),
                svg: svg.into(),
                size,
                surface,
            })
        })
        .clone()
}

/// Mermaid source → SVG, labels measured with the font they're drawn in so boxes fit them.
fn render_mermaid(
    source: &str,
    config: serde_json::Value,
    native: Option<Arc<ResolvedTheme>>,
    text: Arc<TextSystem>,
) -> Result<String, String> {
    use merman::svg::{
        DeterministicTextMeasurer, MeasurementProfileId, SvgPipeline, TextMeasurementPolicy,
        TextMeasurementProfile, TextMeasurementProfileIdentity,
    };
    let widths = Mutex::new(HashMap::<(String, u64, bool, &str), f64>::new());
    let measurer = DeterministicTextMeasurer::default().with_width_callback(move |s, style| {
        let bold = style
            .font_weight
            .as_deref()
            .is_some_and(|w| w == "bold" || w.parse::<u16>().is_ok_and(|w| w >= 600));
        let family = font_for(style.font_family.as_deref().unwrap_or_default());
        let key = (s.to_string(), style.font_size.to_bits(), bold, family);
        let mut widths = widths.lock().unwrap_or_else(|e| e.into_inner());
        *widths.entry(key).or_insert_with(|| {
            let mut f = gpui_kit::font(family);
            if bold {
                f.weight = gpui_kit::FontWeight::BOLD;
            }
            let id = text.resolve_font(&f);
            let size = px(style.font_size as f32);
            s.chars()
                .filter_map(|c| text.advance(id, size, c).ok())
                .map(|a| f64::from(f32::from(a.width)))
                .sum()
        })
    });
    let id = MeasurementProfileId::new("buffer").map_err(|e| format!("{e:#}"))?;
    let profile = TextMeasurementProfile::new(
        TextMeasurementProfileIdentity::new(id, "1").map_err(|e| format!("{e:#}"))?,
        measurer,
    );
    let mut request = merman::SvgRequest {
        environment: merman::SvgEnvironment::deterministic()
            .with_text_measurement_policy(TextMeasurementPolicy::uniform(profile)),
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..merman::SvgRequest::default()
    };
    if let Some(native) = native {
        request = request.with_native_theme(
            ThemeSelection::compiled(native).with_precedence(ThemePrecedence::Source),
        );
    }
    let output = merman::Renderer::new()
        .with_semantic_parser(
            merman::SemanticParser::new()
                .with_site_config(merman::MermaidConfig::from_value(config)),
        )
        .render(merman::RenderRequest::svg(
            source,
            merman::OperationControl::new(),
            request,
        ))
        .map_err(|e| format!("{e:#}"))?;
    let merman::RenderOutput::Svg(Some(svg)) = output else {
        return Err("nothing to draw".into());
    };
    Ok(svg.into_parts().0)
}

/// What theme previews draw: a few shapes, edges and labels.
const PREVIEW: &str = "flowchart LR\n  A[Draft] -->|review| B{Ready?}\n  B -->|yes| C([Ship])\n  \
                       B -->|no| D[(Notes)]\n";

/// A small card showing `look` on a sample diagram, filling its parent's width.
pub fn look_preview(look: Look, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let card = div()
        .w_full()
        .h(px(96.))
        .p_2()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden();
    match render_diagram(PREVIEW, theme, look, cx.text_system().clone()) {
        Ok(diagram) => card
            .bg(diagram.surface)
            .child(
                img(diagram.image.clone())
                    .size_full()
                    .object_fit(gpui_kit::ObjectFit::Contain),
            )
            .into_any_element(),
        Err(_) => card.bg(diagram_surface(theme)).into_any_element(),
    }
}

/// Menu items for a diagram's look: the Settings default, then each built-in one, with `own`
/// (the source's `%% theme:` line) checked. `pick` gets the choice (`None` = the default).
pub fn look_items(
    menu: PopupMenu,
    own: Option<Look>,
    default: Look,
    pick: impl Fn(Option<Look>, &mut Window, &mut App) + 'static,
) -> PopupMenu {
    let pick = Rc::new(pick);
    let on_pick = |look: Option<Look>| {
        let pick = pick.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| pick(look, window, cx)
    };
    let menu = menu
        .item(
            PopupMenuItem::new(format!("Default · {}", default.name()))
                .checked(own.is_none())
                .on_click(on_pick(None)),
        )
        .separator();
    Look::all().fold(menu, |menu, look| {
        menu.item(
            PopupMenuItem::new(look.name())
                .checked(own == Some(look))
                .on_click(on_pick(Some(look))),
        )
    })
}

/// The diagram drawn from `source` as a pane's content, the way a note draws it (its own
/// `%% theme:` look, else the Settings one): at natural size on its card surface, centred when
/// smaller than the pane and scrolling when larger; a click opens the full view. Empty source
/// shows a quiet hint, invalid source the error. The flag says whether a diagram is shown.
pub fn diagram_preview(source: &str, cx: &App) -> (AnyElement, bool) {
    let theme = cx.theme();
    let message = |text: String, color: Hsla| {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .text_sm()
            .text_color(color)
            .child(text)
            .into_any_element()
    };
    if source.trim().is_empty() {
        return (
            message("Type Mermaid on the left".into(), theme.muted_foreground),
            false,
        );
    }
    match render_diagram(source, theme, Look::default(cx), cx.text_system().clone()) {
        Ok(diagram) => {
            let (w, h) = diagram.size;
            let mut hasher = DefaultHasher::new();
            source.hash(&mut hasher);
            let shown = diagram.clone();
            let view = div()
                .id(("labs-diagram", hasher.finish()))
                .size_full()
                .bg(diagram.surface)
                .overflow_scroll()
                .child(
                    div().min_w_full().min_h_full().flex().p_5().child(
                        div()
                            .id("labs-diagram-image")
                            .flex_none()
                            // Auto margins centre it, yet let it scroll from its start
                            // when larger than the pane (`justify_center` would clip it).
                            .m_auto()
                            .w(px(w))
                            .h(px(h))
                            .cursor(CursorStyle::PointingHand)
                            .child(img(diagram.image.clone()).size_full())
                            .on_click(move |_, window, cx| open_diagram(&shown, window, cx)),
                    ),
                );
            (view.into_any_element(), true)
        }
        Err(err) => (message(format!("Mermaid: {err}"), theme.danger), false),
    }
}

/// Opens a diagram in the full view, re-rendered large enough to stay sharp.
fn open_diagram(diagram: &Rendered, window: &mut Window, cx: &mut App) {
    let view = window.viewport_size();
    let (w, h) = diagram.size;
    let fit = (f32::from(view.width) / w)
        .min(f32::from(view.height) / h)
        .clamp(1., 2.);
    let (image, scale) = if fit > 1.05 {
        let svg = scale_svg(&diagram.svg, diagram.size, fit);
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        (image, fit)
    } else {
        (diagram.image.clone(), 1.)
    };
    let surface = diagram.surface;
    let canvas = lightbox::Canvas {
        size: diagram.size,
        surface,
        svg: diagram.svg.clone(),
        scale,
    };
    let download = Download::svg(framed_svg(diagram), DIAGRAM_NAME);
    lightbox::open(
        ImageSource::Image(image),
        Some(canvas),
        Some(download),
        window,
        cx,
    );
}

/// Opens the diagram drawn from `source` in the full view; false when it doesn't parse.
pub fn open_mermaid(source: &str, window: &mut Window, cx: &mut App) -> bool {
    let Ok(diagram) = render_diagram(
        source,
        cx.theme(),
        Look::default(cx),
        cx.text_system().clone(),
    ) else {
        return false;
    };
    open_diagram(&diagram, window, cx);
    true
}

/// The name a downloaded diagram is offered under.
const DIAGRAM_NAME: &str = "diagram";

/// Space around a downloaded diagram, on its card surface.
const EXPORT_PAD: f32 = 24.;

/// The diagram drawn from `source` (in the current theme) as a file to save; `None` when it
/// doesn't parse.
pub fn diagram_download(source: &str, cx: &App) -> Option<Download> {
    let diagram = render_diagram(
        source,
        cx.theme(),
        Look::default(cx),
        cx.text_system().clone(),
    )
    .ok()?;
    Some(Download::svg(framed_svg(&diagram), DIAGRAM_NAME))
}

/// The diagram drawn from `source` as a PNG at twice its size, on its card surface (slide
/// export); `None` when it doesn't parse.
pub fn diagram_png(source: &str, cx: &App) -> Option<Vec<u8>> {
    let diagram = render_diagram(
        source,
        cx.theme(),
        Look::default(cx),
        cx.text_system().clone(),
    )
    .ok()?;
    let svg = framed_svg(&diagram);
    super::download::encode(
        svg.as_bytes(),
        super::download::DownloadFormat::Png,
        &cx.svg_renderer(),
    )
    .ok()
}

/// A standalone SVG of the diagram on its card surface: its own canvas is transparent and
/// its text is the theme's foreground, which could vanish on a viewer's background.
fn framed_svg(diagram: &Rendered) -> String {
    let (w, h) = diagram.size;
    let (outer_w, outer_h) = (w + 2. * EXPORT_PAD, h + 2. * EXPORT_PAD);
    let root_end = diagram.svg.find('>').unwrap_or(0);
    let (root, body) = diagram.svg.split_at(root_end);
    let mut root = root.to_string();
    set_attr(&mut root, "x", &EXPORT_PAD.to_string());
    set_attr(&mut root, "y", &EXPORT_PAD.to_string());
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{outer_w}\" height=\"{outer_h}\" \
         viewBox=\"0 0 {outer_w} {outer_h}\"><rect width=\"{outer_w}\" height=\"{outer_h}\" \
         fill=\"{}\"/>{root}{body}</svg>",
        hex(diagram.surface)
    )
}

impl MarkdownPlugin for MermaidPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        MERMAID
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        if !code
            .lang
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case(MERMAID))
        {
            return None;
        }
        Some(
            MarkdownNode::new(
                MERMAID,
                Diagram {
                    source: code.value.clone(),
                },
            )
            .text(code.value.clone())
            .markdown(cx.node_source(node).unwrap_or(&code.value).to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let source = node
            .data::<Diagram>()
            .map(|d| d.source.as_str())
            .unwrap_or_default();
        let frame = v_flex()
            .w_full()
            .my_2()
            .p_5()
            .gap_2()
            .rounded_2xl()
            .border_1()
            .border_color(theme.border);
        match render_diagram(source, theme, Look::default(cx), cx.text_system().clone()) {
            // Natural size, shrunk to the column. `img` alone keeps its intrinsic height when
            // shrunk, so a box sized by aspect ratio carries the layout and the image fills it.
            // Taffy derives the height from the full-column width before `max_w` clamps it, so
            // a narrow diagram would get a far taller box: `max_h` caps it at natural height.
            Ok(diagram) => {
                let (w, h) = diagram.size;
                let mut hasher = DefaultHasher::new();
                source.hash(&mut hasher);
                frame.bg(diagram.surface).items_center().child(
                    div()
                        .id(("mermaid", hasher.finish()))
                        .w_full()
                        .max_w(px(w))
                        .max_h(px(h))
                        .aspect_ratio(w / h.max(1.))
                        .cursor(CursorStyle::PointingHand)
                        .child(img(diagram.image.clone()).size_full())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            open_diagram(&diagram, window, cx);
                        }),
                )
            }
            Err(err) => frame
                .bg(diagram_surface(theme))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(format!("Mermaid: {err}")),
                )
                .child(
                    div()
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(source.to_string()),
                ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_the_diagram_on_its_surface() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"m\" width=\"40\" height=\"20\" \
                   viewBox=\"0 0 40 20\"><rect width=\"40\" height=\"20\" fill=\"#ff0000\"/></svg>";
        let surface = Hsla::from(Rgba {
            r: 0.,
            g: 0.,
            b: 1.,
            a: 1.,
        });
        let diagram = Rendered {
            svg: svg.into(),
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec())),
            size: (40., 20.),
            surface,
        };
        let framed = framed_svg(&diagram);
        let renderer = gpui_kit::SvgRenderer::new(Arc::new(super::super::Assets));
        let png = super::super::download::encode(
            framed.as_bytes(),
            super::super::download::DownloadFormat::Png,
            &renderer,
        )
        .unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgb8();
        let pad = EXPORT_PAD as u32 * 2;
        assert_eq!(image.dimensions(), (80 + 2 * pad, 40 + 2 * pad));
        assert_eq!(image.get_pixel(2, 2).0, [0, 0, 255]);
        let (w, h) = image.dimensions();
        assert_eq!(image.get_pixel(w / 2, h / 2).0, [255, 0, 0]);
    }

    #[test]
    fn rounds_only_boxes_without_a_radius() {
        assert_eq!(
            round_boxes(
                "<rect class=\"basic label-container\" x=\"1\"/><rect class=\"basic label-container\" rx=\"5\" ry=\"5\"/>"
            ),
            "<rect class=\"basic label-container\" rx=\"10\" ry=\"10\" x=\"1\"/><rect class=\"basic label-container\" rx=\"5\" ry=\"5\"/>"
        );
    }

    #[test]
    fn sequence_actor_becomes_an_avatar() {
        let theme = Theme::from(gpui_kit::component::ThemeColor::light().as_ref());
        let svg = "<svg id=\"m\" aria-roledescription=\"sequence\"><style>a{}</style>\
                   <g class=\"actor-man actor-top\"><line x1=\"1\"/><circle cx=\"75\" cy=\"10\" r=\"15\"/>\
                   <text x=\"75\" y=\"67.5\">User</text></g></svg>";
        let out = polish_sequence(svg, &theme);
        assert!(!out.contains("<line"));
        assert!(out.contains("<circle cx=\"75\" cy=\"24\" r=\"18\""));
        assert!(out.contains("<text x=\"75\" y=\"55.5\">User</text>"));
        assert!(out.contains("#m line.actor-line"));
        assert_eq!(
            polish_sequence("<svg aria-roledescription=\"flowchart\"><line/>", &theme),
            "<svg aria-roledescription=\"flowchart\"><line/>"
        );
    }

    #[test]
    fn chips_only_non_empty_edge_labels() {
        let theme = Theme::from(gpui_kit::component::ThemeColor::light().as_ref());
        let svg = "<g class=\"edgeLabel\" transform=\"translate(5, 5)\"><g class=\"label\" transform=\"translate(-20, -10)\"></g></g>\
                   <g class=\"edgeLabel\"><g class=\"label\" transform=\"translate(0, 0)\"></g></g>";
        let out = chip_labels(svg, &theme);
        assert_eq!(out.matches("<rect").count(), 1);
        let framed = chip_labels(&format!("<svg viewBox=\"0 0 100 50\">{svg}</svg>"), &theme);
        assert!(framed.starts_with("<svg viewBox=\"-9 -9 118 68\">"));
        assert!(out.contains(
            "<g class=\"edgeLabel\" transform=\"translate(5, 5)\"><rect x=\"-28\" y=\"-11\" width=\"56\" height=\"22\" rx=\"11\" ry=\"11\""
        ));
    }

    #[test]
    fn arrow_follows_the_last_leg() {
        // (0,0) → (0,10) → (30,10) → (30,12): the trimmed end is inside the last bend.
        let points =
            "W3sieCI6MCwieSI6MH0seyJ4IjowLCJ5IjoxMH0seyJ4IjozMCwieSI6MTB9LHsieCI6MzAsInkiOjEyfV0=";
        let path = format!(
            "<path d=\"M0,0Q0,10 7,10L29,10\" data-points=\"{points}\" marker-end=\"url(#x_pointEnd)\" />"
        );
        assert_eq!(
            orient_arrows(&path),
            format!(
                "<path d=\"M0,0Q0,10 7,10L29,10 L30.000,8.000 M30.000,7.000 L30.000,8.000\" \
                 data-points=\"{points}\" marker-end=\"url(#x_pointEnd)\" />"
            )
        );
        // Route along the top of a node at y = 20: the last leg (30,20)→(10,20) is dropped.
        let points = "W3sieCI6MzAsInkiOjB9LHsieCI6MzAsInkiOjIwfSx7IngiOjEwLCJ5IjoyMH1d";
        let svg = format!(
            "<path d=\"M30,0L30,20L10,20\" data-points=\"{points}\" marker-end=\"url(#x_pointEnd)\" />\
             <g class=\"node default\" transform=\"translate(20, 30)\"><rect x=\"-20\" y=\"-10\" width=\"40\" height=\"20\" /></g>"
        );
        assert!(
            orient_arrows(&svg).starts_with(
                "<path d=\"M30.000,0.000L30.000,16.000 M30.000,15.000 L30.000,16.000\""
            )
        );
        let plain = "<path d=\"M0,0L1,1\" />";
        assert_eq!(orient_arrows(plain), plain);
    }

    #[test]
    fn labels_contrast_with_author_fills() {
        let theme = Theme::from(gpui_kit::component::ThemeColor::dark().as_ref());
        let (text, back) = (hex(theme.foreground), hex(theme.background));
        let label = |n: u8, color: &str| {
            format!(
                "<defs><g id=\"l-{n}\"><text fill=\"{color}\" style=\"fill:{color};x:1\">T</text></g></defs>"
            )
        };
        let svg = format!(
            "<g class=\"node default\" id=\"a\"><rect style=\"fill:#f9d71c !important\"/><use href=\"#l-1\"/></g>\
             <g class=\"node default\" id=\"b\"><rect/><use href=\"#l-2\"/></g>\
             <g class=\"node default\" id=\"c\"><rect style=\"fill:#fff !important\"/><use href=\"#l-3\"/></g>\
             <g class=\"cluster\" id=\"d\"><rect style=\"fill:#222 !important\"/><use href=\"#l-4\"/></g>{}{}{}{}",
            label(1, &text),
            label(2, &text),
            label(3, "#123456"),
            label(4, &text)
        );
        let out = contrast_labels(&svg, &hex(theme.foreground), &hex(theme.background));
        // Light fill → dark text; no fill, an author color, a dark fill → unchanged.
        assert!(out.contains(&format!(
            "<g id=\"l-1\"><text fill=\"{back}\" style=\"fill:{back};x:1\">"
        )));
        assert!(out.contains(&format!("<g id=\"l-2\"><text fill=\"{text}\"")));
        assert!(out.contains("<g id=\"l-3\"><text fill=\"#123456\""));
        assert!(out.contains(&format!("<g id=\"l-4\"><text fill=\"{text}\"")));
    }

    /// Every family merman ships must parse. A missing Cargo feature fails here with
    /// "Unsupported diagram type: …; enable the `diagram-…` Cargo feature".
    #[test]
    fn mindmap_edges_start_under_the_parent() {
        let svg = "<g class=\"node\" id=\"mindmap-node_0\" transform=\"translate(120, 40)\">\
                   <g class=\"node\" id=\"mindmap-node_1\" transform=\"translate(60, 130)\">\
                   <path d=\"M116,75L113,75L60,115\" id=\"mindmap-edge_0_1\" class=\"edge\"/>\
                   <path d=\"M1,2L3,4\" id=\"flowchart-edge\"/>";
        let out = root_mindmap_edges(svg);
        assert!(out.contains("d=\"M120.000,40.000L116,75L113,75L60,115\""));
        assert!(out.contains("d=\"M1,2L3,4\""));
    }

    #[test]
    fn diagram_names_its_look_in_a_comment() {
        let blueprint = Look::Preset(BuiltinPreset::Blueprint);
        let plain = "flowchart LR\n  A --> B\n";
        let themed = set_diagram_look(plain, Some(blueprint));
        assert_eq!(themed, "%% theme: blueprint\nflowchart LR\n  A --> B\n");
        assert_eq!(diagram_look(&themed), Some(blueprint));
        // Replaced, not added twice; then removed for the default.
        let app = set_diagram_look(&themed, Some(Look::App));
        assert_eq!(app, "%% theme: app\nflowchart LR\n  A --> B\n");
        assert_eq!(set_diagram_look(&app, None), plain);
        // Frontmatter has to stay on the first line.
        let front = "---\ntitle: Flow\n---\nflowchart LR\n  A --> B";
        assert_eq!(
            set_diagram_look(front, Some(blueprint)),
            "---\ntitle: Flow\n---\n%% theme: blueprint\nflowchart LR\n  A --> B"
        );
        // Unknown names and other comments are left alone.
        assert_eq!(diagram_look("%% theme: nope\nflowchart LR"), None);
        assert_eq!(diagram_look("%% a note\nflowchart LR"), None);
    }

    #[test]
    fn fonts_become_installed_ones_by_generic_family() {
        let svg = "<style>#m{font-family:\"IBM Plex Mono\", \"Consolas\", monospace;fill:#fff}</style>\
                   <text style=\"font-family:&quot;Inter&quot;, sans-serif;font-size:12px\">a</text>\
                   <text font-family=\"&quot;Georgia&quot;, serif\">b</text>";
        let out = use_fonts(svg);
        assert!(out.contains(&format!("font-family:'{DIAGRAM_MONO}';fill:#fff}}")));
        assert!(out.contains(&format!(
            "style=\"font-family:'{DIAGRAM_FONT}';font-size:12px\""
        )));
        assert!(out.contains(&format!("font-family=\"'{DIAGRAM_SERIF}'\"")));
    }

    #[test]
    fn drops_the_theme_canvas_layer() {
        let svg = "<svg><g class=\"merman-theme-canvas\"><rect/><defs><pattern><g><path/></g>\
                   </pattern></defs></g><g class=\"root\"><rect/></g></svg>";
        assert_eq!(
            strip_canvas(svg),
            "<svg><g class=\"root\"><rect/></g></svg>"
        );
    }

    #[test]
    fn every_diagram_family_parses() {
        let samples = [
            ("flowchart-v2", "flowchart TD\nA-->B\n"),
            ("sequence", "sequenceDiagram\nAlice->>Bob: Hello\n"),
            ("classDiagram", "classDiagram\nclass Animal\n"),
            ("stateDiagram", "stateDiagram-v2\n[*] --> Idle\n"),
            ("er", "erDiagram\nCUSTOMER\n"),
            (
                "gantt",
                "gantt\ndateFormat YYYY-MM-DD\nsection Work\nTask :a, 2024-01-01, 1d\n",
            ),
            ("mindmap", "mindmap\n  root\n    child\n"),
            ("info", "info\n"),
            ("journey", "journey\nsection Work\nTask: 5\n"),
            ("timeline", "timeline\n2024 : Event\n"),
            ("gitGraph", "gitGraph\ncommit id:\"first\"\n"),
            ("pie", "pie\n\"A\": 1\n"),
            (
                "requirement",
                "requirementDiagram\nrequirement req1 {\n  id: 1\n  text: Test\n  risk: low\n  verifymethod: analysis\n}\n",
            ),
            (
                "quadrantChart",
                "quadrantChart\nx-axis Low --> High\ny-axis Low --> High\nA: [0.5, 0.5]\n",
            ),
            ("sankey", "sankey\nA,B,1\n"),
            ("packet", "packet-beta\n0-7: \"A\"\n"),
            ("xychart", "xychart-beta\nline [10, 30, 20]\n"),
            ("block", "block\n  a b c\n"),
            ("eventmodeling", "eventmodeling\ntf 01 ui Shop.Cart\n"),
            ("treeView", "treeView-beta\n  root\n    child\n"),
            ("radar", "radar-beta\naxis A,B,C\ncurve sample{1,2,3}\n"),
            ("ishikawa", "ishikawa-beta\n  Effect\n    Cause\n"),
            ("treemap", "treemap-beta\n\"Root\"\n  \"Child\": 1\n"),
            ("railroad", "railroad-beta\nrule = terminal(\"a\") ;\n"),
            ("railroadEbnf", "railroad-ebnf-beta\nrule = \"a\" ;\n"),
            ("railroadAbnf", "railroad-abnf-beta\nrule = \"a\" ;\n"),
            ("railroadPeg", "railroad-peg-beta\nrule <- \"a\" ;\n"),
            (
                "venn",
                "venn-beta\nset Frontend\nset Backend\nunion Frontend,Backend[\"API\"]\n",
            ),
            ("wardley", "wardley-beta\ncomponent API [0.6, 0.7]\n"),
            ("cynefin", "cynefin-beta\n  complex\n"),
            ("agentflow", "agentflow-beta\nA --> B\n"),
            (
                "usecase",
                "usecase-beta\nactor Customer(\"Customer\")\nCheckout(\"Place order\")\nCustomer --> Checkout\n",
            ),
            ("swimlane", "swimlane-beta LR\nA-->B\n"),
            ("c4", "C4Context\nPerson(user, \"User\")\n"),
            ("kanban", "kanban\n  Todo\n    item1\n"),
            (
                "architecture",
                "architecture-beta\n  service api(server)[API]\n",
            ),
            ("zenuml", "zenuml\n  Alice->Bob: Hello\n"),
            (
                "treeView",
                "---\nconfig:\n  treeView:\n    showIcons: true\n---\ntreeView-beta\n  src/\n    App.tsx :::highlight icon(logos:react) ## main component\n    index.js ## entry point\n    styles.css icon(none)\n  data/\n    model.bin icon(logos:mysql)\n.env ## environment variables\nDockerfile\npackage.json\n",
            ),
        ];
        let renderer = merman::Renderer::new();
        let mut misses = Vec::new();
        for (family, source) in samples {
            match renderer.parse_semantic(source, merman::OperationControl::new()) {
                Ok(Some(semantic)) if semantic.diagram_type() == family => {}
                Ok(Some(semantic)) => {
                    misses.push(format!("{family} parsed as {}", semantic.diagram_type()))
                }
                Ok(None) => misses.push(format!("{family} produced no diagram")),
                Err(error) => misses.push(format!("{family} failed: {error:#}")),
            }
        }
        assert!(misses.is_empty(), "{}", misses.join("\n"));

        // The tree view from notes, including icon markers, has to draw, not only parse.
        let source = samples
            .iter()
            .rev()
            .find(|(family, _)| *family == "treeView")
            .map(|(_, source)| *source)
            .unwrap();
        let output = renderer
            .render(merman::RenderRequest::svg(
                source,
                merman::OperationControl::new(),
                merman::SvgRequest::default(),
            ))
            .unwrap_or_else(|error| panic!("{error:#}"));
        let merman::RenderOutput::Svg(Some(svg)) = output else {
            panic!("tree view produced no SVG");
        };
        assert!(svg.svg().contains("<svg"));
        assert!(svg.svg().contains("App.tsx"));
    }

    #[test]
    fn scales_svg_root_size() {
        assert_eq!(
            scale_svg(
                "<svg width=\"10\" height=\"20\" viewBox=\"0 0 10 20\"><rect width=\"10\"/>",
                (10., 20.),
                2.
            ),
            "<svg width=\"20\" height=\"40\" viewBox=\"0 0 10 20\"><rect width=\"10\"/>"
        );
    }
}
