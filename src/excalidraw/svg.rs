//! A drawing as SVG in scene coordinates (the `viewBox` is the content's bounds plus a margin),
//! drawn the way Excalidraw draws it: rough.js strokes, hachure fills, arrowheads, text with
//! Excalidraw's font metrics, images, frames clipping their children.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write;

use super::color::{self, Rgba};
use super::model::{
    Element, File, FillStyle, Kind, Roundness, StrokeStyle, TextAlign, VerticalAlign,
};
use super::rough::{Op, Options, P, Rough, Seg, num, path_data, segs_data};

/// Room around the content, in scene units.
const MARGIN: f64 = 40.;
const FRAME_STROKE: &str = "#bbbbbb";
const FRAME_NAME: &str = "#999999";

/// An axis-aligned rectangle in scene units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn union(self, o: Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect {
            x,
            y,
            w: (self.x + self.w).max(o.x + o.w) - x,
            h: (self.y + self.h).max(o.y + o.h) - y,
        }
    }

    fn pad(self, by: f64) -> Rect {
        Rect {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2. * by,
            h: self.h + 2. * by,
        }
    }
}

pub struct Svg {
    pub text: String,
    /// The drawn content, without the margin (what "fit" frames).
    pub content: Rect,
    /// The `viewBox`: content plus margin.
    pub view: Rect,
    pub background: Rgba,
    /// Elements drawn.
    pub elements: usize,
}

struct Ctx<'a> {
    dark: bool,
    file: &'a File,
    /// Frames that exist, by id (children clip to them).
    frames: HashMap<&'a str, usize>,
    /// Labels of arrows and lines, by the line's id: a number for the mask and the label's box
    /// in scene units. Excalidraw leaves a gap in the line where its label sits.
    labels: HashMap<&'a str, (usize, Rect)>,
    background: Rgba,
}

impl Ctx<'_> {
    fn color(&self, css: &str, default: Option<Rgba>) -> Option<Rgba> {
        let c = if css.trim().is_empty() {
            default
        } else {
            color::parse(css)
        };
        c.map(|c| if self.dark { c.dark() } else { c })
    }

    fn fixed(&self, hex: &str) -> String {
        self.color(hex, None).map(|c| c.hex()).unwrap_or_default()
    }
}

/// `fill="…"` (or `stroke`), with its opacity when not opaque; `none` for no color.
fn paint(out: &mut String, attr: &str, c: Option<Rgba>) {
    match c {
        Some(c) => {
            let _ = write!(out, r#" {attr}="{}""#, c.hex());
            if c.a < 1. {
                let _ = write!(out, r#" {attr}-opacity="{:.3}""#, c.a);
            }
        }
        None => {
            let _ = write!(out, r#" {attr}="none""#);
        }
    }
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
}

/// The drawing as SVG; `dark` draws it in Excalidraw's dark mode.
pub fn build(file: &File, dark: bool) -> Svg {
    let elements: Vec<&Element> = file
        .elements
        .iter()
        .filter(|e| !e.is_deleted && e.kind != Kind::Unknown && e.kind != Kind::Selection)
        .collect();
    let mut ctx = Ctx {
        dark,
        file,
        frames: HashMap::new(),
        labels: HashMap::new(),
        background: Rgba::WHITE,
    };
    let mut lines = HashMap::new();
    for (i, e) in elements.iter().enumerate() {
        if e.is_frame() {
            ctx.frames.insert(e.id.as_str(), i);
        }
        if e.is_linear() {
            lines.insert(e.id.as_str(), e);
        }
    }
    for e in &elements {
        let line = e.container_id.as_deref().and_then(|id| lines.get(id));
        if let (Kind::Text, Some(line)) = (e.kind, line) {
            if !e.text.trim().is_empty() && e.width > 0. && e.height > 0. {
                let at = Rect {
                    x: e.x,
                    y: e.y,
                    w: e.width,
                    h: e.height,
                };
                let n = ctx.labels.len();
                ctx.labels.insert(line.id.as_str(), (n, at));
            }
        }
    }
    let content = elements
        .iter()
        .map(|e| bounds(e))
        .reduce(Rect::union)
        .unwrap_or(Rect {
            x: 0.,
            y: 0.,
            w: 0.,
            h: 0.,
        });
    let view = content.pad(MARGIN);
    let background = ctx
        .color(&file.app_state.view_background_color, Some(Rgba::WHITE))
        .unwrap_or(Rgba::WHITE);
    ctx.background = background;

    let mut body = String::with_capacity(elements.len() * 400);
    let mut defs = String::new();
    // Clip paths of frames, defined once.
    for &i in ctx.frames.values() {
        let f = elements[i];
        let _ = write!(defs, r#"<clipPath id="frame-{i}"><path d=""#);
        defs.push_str(&rect_path(f.width, f.height, 8., f.x, f.y));
        defs.push_str(r#""/></clipPath>"#);
    }
    for e in &elements {
        // Children clip to their frame, but only those reaching outside it pay for a clip.
        let clip = e
            .frame_id
            .as_deref()
            .and_then(|id| ctx.frames.get(id))
            .copied()
            .filter(|&i| !inside(bounds(e), elements[i]));
        if let Some(i) = clip {
            let _ = write!(body, r#"<g clip-path="url(#frame-{i})">"#);
        }
        element(&mut body, e, &ctx);
        if clip.is_some() {
            body.push_str("</g>");
        }
    }

    let mut text = String::with_capacity(body.len() + defs.len() + 400);
    text.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width=""#);
    num(&mut text, view.w);
    text.push_str(r#"" height=""#);
    num(&mut text, view.h);
    text.push_str(r#"" viewBox=""#);
    for (i, v) in [view.x, view.y, view.w, view.h].into_iter().enumerate() {
        if i > 0 {
            text.push(' ');
        }
        num(&mut text, v);
    }
    text.push_str(r#"">"#);
    if !defs.is_empty() {
        let _ = write!(text, "<defs>{defs}</defs>");
    }
    text.push_str("<rect x=\"");
    num(&mut text, view.x);
    text.push_str("\" y=\"");
    num(&mut text, view.y);
    text.push_str("\" width=\"");
    num(&mut text, view.w);
    text.push_str("\" height=\"");
    num(&mut text, view.h);
    text.push('"');
    paint(&mut text, "fill", Some(background));
    text.push_str("/>");
    text.push_str(&body);
    text.push_str("</svg>");
    Svg {
        text,
        content,
        view,
        background,
        elements: elements.len(),
    }
}

/// Whether `b` lies within the frame `f`.
fn inside(b: Rect, f: &Element) -> bool {
    f.angle == 0.
        && b.x >= f.x.min(f.x + f.width)
        && b.y >= f.y.min(f.y + f.height)
        && b.x + b.w <= f.x.max(f.x + f.width)
        && b.y + b.h <= f.y.max(f.y + f.height)
}

/// Points of a linear element or freedraw, relative to its `x`, `y`.
fn points_box(points: &[P]) -> (f64, f64, f64, f64) {
    points.iter().fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(x0, y0, x1, y1), p| (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])),
    )
}

/// The element's local box (relative to `x`, `y`) and the center it rotates around.
fn local_box(e: &Element) -> Rect {
    if (e.is_linear() || e.kind == Kind::Freedraw) && !e.points.is_empty() {
        let (x0, y0, x1, y1) = points_box(&e.points);
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    } else {
        Rect {
            x: e.width.min(0.),
            y: e.height.min(0.),
            w: e.width.abs(),
            h: e.height.abs(),
        }
    }
}

fn bounds(e: &Element) -> Rect {
    let b = local_box(e);
    let (cx, cy) = (b.x + b.w / 2., b.y + b.h / 2.);
    let (sin, cos) = e.angle.sin_cos();
    let corners = [
        [b.x, b.y],
        [b.x + b.w, b.y],
        [b.x, b.y + b.h],
        [b.x + b.w, b.y + b.h],
    ]
    .map(|[x, y]| {
        let (dx, dy) = (x - cx, y - cy);
        [
            e.x + cx + dx * cos - dy * sin,
            e.y + cy + dx * sin + dy * cos,
        ]
    });
    let (x0, y0, x1, y1) = points_box(&corners);
    let mut r = Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
    .pad(e.stroke_width.max(0.) + if e.is_linear() { 15. } else { 0. });
    if e.is_frame() {
        // The name sits above.
        r = r.union(Rect {
            x: e.x,
            y: e.y - 24.,
            w: 1.,
            h: 1.,
        });
    }
    r
}

/// Excalidraw's corner radius for a side of length `x`.
fn corner_radius(x: f64, roundness: Option<Roundness>) -> f64 {
    match roundness {
        None => 0.,
        Some(r) if r.kind == 3 => {
            let fixed = r.value.unwrap_or(32.);
            if x <= fixed / 0.25 { x * 0.25 } else { fixed }
        }
        Some(_) => x * 0.25,
    }
}

/// Quadratic corner as a cubic.
fn quad(from: P, c: P, to: P) -> Seg {
    let c1 = [
        from[0] + 2. / 3. * (c[0] - from[0]),
        from[1] + 2. / 3. * (c[1] - from[1]),
    ];
    let c2 = [
        to[0] + 2. / 3. * (c[0] - to[0]),
        to[1] + 2. / 3. * (c[1] - to[1]),
    ];
    Seg::Cubic(from, c1, c2, to)
}

fn rect_segs(w: f64, h: f64, r: f64) -> Vec<Seg> {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    if r == 0. {
        return vec![
            Seg::Line([0., 0.], [w, 0.]),
            Seg::Line([w, 0.], [w, h]),
            Seg::Line([w, h], [0., h]),
            Seg::Line([0., h], [0., 0.]),
        ];
    }
    vec![
        Seg::Line([r, 0.], [w - r, 0.]),
        quad([w - r, 0.], [w, 0.], [w, r]),
        Seg::Line([w, r], [w, h - r]),
        quad([w, h - r], [w, h], [w - r, h]),
        Seg::Line([w - r, h], [r, h]),
        quad([r, h], [0., h], [0., h - r]),
        Seg::Line([0., h - r], [0., r]),
        quad([0., r], [0., 0.], [r, 0.]),
    ]
}

fn shift(segs: &[Seg], dx: f64, dy: f64) -> Vec<Seg> {
    let m = |p: P| [p[0] + dx, p[1] + dy];
    segs.iter()
        .map(|s| match *s {
            Seg::Line(a, b) => Seg::Line(m(a), m(b)),
            Seg::Cubic(a, b, c, d) => Seg::Cubic(m(a), m(b), m(c), m(d)),
        })
        .collect()
}

fn rect_path(w: f64, h: f64, r: f64, x: f64, y: f64) -> String {
    segs_data(&shift(&rect_segs(w, h, r), x, y))
}

fn diamond_segs(w: f64, h: f64, roundness: Option<Roundness>) -> Vec<Seg> {
    let (top, right, bottom, left) = ([w / 2., 0.], [w, h / 2.], [w / 2., h], [0., h / 2.]);
    let vr = corner_radius((top[0] - left[0]).abs(), roundness);
    let hr = corner_radius((right[1] - top[1]).abs(), roundness);
    if roundness.is_none() || vr == 0. {
        return vec![
            Seg::Line(top, right),
            Seg::Line(right, bottom),
            Seg::Line(bottom, left),
            Seg::Line(left, top),
        ];
    }
    let a = [top[0] + vr, top[1] + hr];
    let b = [right[0] - vr, right[1] - hr];
    let c = [right[0] - vr, right[1] + hr];
    let d = [bottom[0] + vr, bottom[1] - hr];
    let e = [bottom[0] - vr, bottom[1] - hr];
    let f = [left[0] + vr, left[1] + hr];
    let g = [left[0] + vr, left[1] - hr];
    let h2 = [top[0] - vr, top[1] + hr];
    vec![
        Seg::Line(a, b),
        Seg::Cubic(b, right, right, c),
        Seg::Line(c, d),
        Seg::Cubic(d, bottom, bottom, e),
        Seg::Line(e, f),
        Seg::Cubic(f, left, left, g),
        Seg::Line(g, h2),
        Seg::Cubic(h2, top, top, a),
    ]
}

/// rough.js options for an element, as Excalidraw sets them.
fn options(e: &Element) -> Options {
    let max = e.width.abs().max(e.height.abs());
    let min = e.width.abs().min(e.height.abs());
    let keep = (min >= 20. && max >= 50.) || min >= 15. || (e.is_linear() && max >= 50.);
    let roughness = if keep {
        e.roughness
    } else {
        (e.roughness / if max < 10. { 3. } else { 2. }).min(2.5)
    };
    Options {
        roughness: roughness.max(0.),
        disable_multi_stroke: e.stroke_style != StrokeStyle::Solid,
        preserve_vertices: e.roughness < 2.,
        ..Options::default()
    }
}

fn stroke_width(e: &Element) -> f64 {
    if e.stroke_style == StrokeStyle::Solid {
        e.stroke_width
    } else {
        e.stroke_width + 0.5
    }
}

/// `stroke="…" stroke-width=… fill="none"` plus the dash pattern.
fn stroke_attrs(out: &mut String, e: &Element, color: Option<Rgba>, width: f64) {
    paint(out, "stroke", color);
    out.push_str(r#" stroke-width=""#);
    num(out, width);
    out.push_str(r#"" fill="none" stroke-linecap="round" stroke-linejoin="round""#);
    let sw = e.stroke_width;
    match e.stroke_style {
        StrokeStyle::Dashed => {
            out.push_str(r#" stroke-dasharray=""#);
            num(out, 8.);
            out.push(' ');
            num(out, 8. + sw);
            out.push('"');
        }
        StrokeStyle::Dotted => {
            out.push_str(r#" stroke-dasharray=""#);
            num(out, 1.5);
            out.push(' ');
            num(out, 6. + sw);
            out.push('"');
        }
        _ => {}
    }
}

fn stroke_path(out: &mut String, e: &Element, color: Option<Rgba>, d: &str) {
    if d.is_empty() || color.is_none() {
        return;
    }
    let _ = write!(out, r#"<path d="{d}""#);
    stroke_attrs(out, e, color, stroke_width(e));
    out.push_str("/>");
}

/// Points along a clean outline (curves sampled), for hatching.
fn polygon(segs: &[Seg]) -> Vec<P> {
    let mut pts = Vec::with_capacity(segs.len() * 4);
    for seg in segs {
        match *seg {
            Seg::Line(a, b) => {
                pts.push(a);
                pts.push(b);
            }
            Seg::Cubic(a, c1, c2, b) => {
                for i in 0..=8 {
                    let t = i as f64 / 8.;
                    let u = 1. - t;
                    let w = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
                    pts.push([
                        w[0] * a[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * b[0],
                        w[0] * a[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * b[1],
                    ]);
                }
            }
        }
    }
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    pts
}

/// Parallel lines `gap` apart at `angle` degrees, cut to the inside of `poly` (even-odd), as
/// rough.js hachures: computed, so no clip path is needed to draw them.
fn hatch(poly: &[P], angle: f64, gap: f64) -> Vec<(P, P)> {
    let mut lines = Vec::new();
    if poly.len() < 3 || gap <= 0. {
        return lines;
    }
    // Rotate so the lines are horizontal, scan, rotate back.
    let (s, c) = (-angle * PI / 180.).sin_cos();
    let rot = |p: P, s: f64, c: f64| [p[0] * c - p[1] * s, p[0] * s + p[1] * c];
    let pts: Vec<P> = poly.iter().map(|&p| rot(p, s, c)).collect();
    let (y0, y1) = pts
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let mut y = y0 + gap / 2.;
    let mut xs = Vec::new();
    while y < y1 {
        xs.clear();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a[1] <= y) != (b[1] <= y) {
                xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] > 0.5 {
                lines.push((rot([pair[0], y], -s, c), rot([pair[1], y], -s, c)));
            }
        }
        y += gap;
    }
    lines
}

/// The element's background: `outline` (clean path data) filled solid, or hachures across
/// `poly` (the same outline as points).
fn fill(out: &mut String, e: &Element, ctx: &Ctx, outline: &str, poly: &[P], rough: &mut Rough) {
    let Some(bg) = ctx.color(&e.background_color, None) else {
        return;
    };
    if outline.is_empty() {
        return;
    }
    if !matches!(
        e.fill_style,
        FillStyle::Hachure | FillStyle::CrossHatch | FillStyle::Zigzag
    ) {
        let _ = write!(out, r#"<path d="{outline}""#);
        paint(out, "fill", Some(bg));
        out.push_str(r#" fill-rule="evenodd"/>"#);
        return;
    }
    let gap = (e.stroke_width * 4.).max(2.);
    let weight = (e.stroke_width / 2.).max(0.5);
    let mut angles = vec![-41f64];
    if e.fill_style == FillStyle::CrossHatch {
        angles.push(49.);
    }
    let mut ops = Vec::new();
    for angle in angles {
        let lines = hatch(poly, angle, gap);
        if e.fill_style == FillStyle::Zigzag {
            // One stroke back and forth across the lines.
            for (i, (a, b)) in lines.iter().enumerate() {
                let (from, to) = if i % 2 == 0 { (*a, *b) } else { (*b, *a) };
                ops.push(if i == 0 {
                    Op::Move(from)
                } else {
                    Op::Line(from)
                });
                ops.push(Op::Line(to));
            }
        } else {
            for (a, b) in lines {
                ops.extend(rough.line(a, b));
            }
        }
    }
    let _ = write!(out, r#"<path d="{}""#, path_data(&ops));
    paint(out, "stroke", Some(bg));
    out.push_str(r#" stroke-width=""#);
    num(out, weight);
    out.push_str(r#"" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#);
}

fn element(out: &mut String, e: &Element, ctx: &Ctx) {
    let b = local_box(e);
    let opacity = (e.opacity / 100.).clamp(0., 1.);
    out.push_str("<g");
    if opacity < 1. {
        let _ = write!(out, r#" opacity="{opacity:.3}""#);
    }
    out.push_str(r#" transform="translate("#);
    num(out, e.x);
    out.push(' ');
    num(out, e.y);
    out.push(')');
    if e.angle != 0. {
        out.push_str(" rotate(");
        num(out, e.angle * 180. / PI);
        out.push(' ');
        num(out, b.x + b.w / 2.);
        out.push(' ');
        num(out, b.y + b.h / 2.);
        out.push(')');
    }
    out.push_str(r#"">"#);
    let stroke = ctx.color(&e.stroke_color, Some(Rgba::BLACK));
    let mut rough = Rough::new(e.seed, options(e));
    match e.kind {
        Kind::Rectangle | Kind::Diamond | Kind::Embeddable | Kind::Iframe => {
            let (w, h) = (e.width.abs(), e.height.abs());
            let segs = if e.kind == Kind::Diamond {
                diamond_segs(w, h, e.roundness)
            } else {
                rect_segs(w, h, corner_radius(w.min(h), e.roundness))
            };
            let outline = segs_data(&segs);
            fill(out, e, ctx, &outline, &polygon(&segs), &mut rough);
            stroke_path(out, e, stroke, &path_data(&rough.path(&segs)));
            if matches!(e.kind, Kind::Embeddable | Kind::Iframe) {
                let label = e.link.as_deref().unwrap_or("Embed");
                caption(out, label, w / 2., h / 2., 14., ctx.color("#868e96", None));
            }
        }
        Kind::Ellipse => {
            let (w, h) = (e.width.abs(), e.height.abs());
            let (rx, ry) = (w / 2., h / 2.);
            let mut outline = String::new();
            outline.push('M');
            num(&mut outline, 0.);
            outline.push(' ');
            num(&mut outline, ry);
            for sweep in [[w, ry], [0., ry]] {
                outline.push('A');
                num(&mut outline, rx);
                outline.push(' ');
                num(&mut outline, ry);
                outline.push_str(" 0 1 0 ");
                num(&mut outline, sweep[0]);
                outline.push(' ');
                num(&mut outline, sweep[1]);
            }
            outline.push('Z');
            let poly: Vec<P> = (0..64)
                .map(|i| {
                    let a = i as f64 / 64. * PI * 2.;
                    [rx + rx * a.cos(), ry + ry * a.sin()]
                })
                .collect();
            fill(out, e, ctx, &outline, &poly, &mut rough);
            rough.o.curve_fitting = 1.;
            let ops = rough.ellipse([rx, ry], w, h);
            stroke_path(out, e, stroke, &path_data(&ops));
        }
        Kind::Line | Kind::Arrow => match ctx.labels.get(e.id.as_str()) {
            Some(&(n, label)) => {
                gap(out, e, n, label);
                linear(out, e, ctx, stroke, &mut rough);
                out.push_str("</g>");
            }
            None => linear(out, e, ctx, stroke, &mut rough),
        },
        Kind::Freedraw => freedraw(out, e, stroke),
        Kind::Text => text(out, e, stroke),
        Kind::Image => image(out, e, ctx),
        Kind::Frame | Kind::MagicFrame => {
            let (w, h) = (e.width.abs(), e.height.abs());
            let _ = write!(
                out,
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="2"/>"#,
                rect_path(w, h, 8., 0., 0.),
                ctx.fixed(FRAME_STROKE)
            );
            let name = e
                .name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or("Frame");
            let _ = write!(
                out,
                r#"<text x="0" y="-7" font-size="14" font-family="{}" fill="{}" xml:space="preserve">"#,
                family(Some(6)),
                ctx.fixed(FRAME_NAME)
            );
            escape(out, name);
            out.push_str("</text>");
        }
        Kind::Selection | Kind::Unknown => {}
    }
    out.push_str("</g>");
}

/// A centred one-line label (embeds).
fn caption(out: &mut String, label: &str, x: f64, y: f64, size: f64, color: Option<Rgba>) {
    out.push_str(r#"<text text-anchor="middle" x=""#);
    num(out, x);
    out.push_str(r#"" y=""#);
    num(out, y + size * 0.35);
    let _ = write!(
        out,
        r#"" font-size="{size}" font-family="{}""#,
        family(Some(6))
    );
    paint(out, "fill", color);
    out.push('>');
    escape(out, label);
    out.push_str("</text>");
}

/// Elbow arrows bend with rounded corners (radius up to 16).
fn elbow_segs(points: &[P]) -> Vec<Seg> {
    let mut segs = Vec::new();
    if points.len() < 2 {
        return segs;
    }
    let mut at = points[0];
    for i in 1..points.len() {
        let p = points[i];
        if i + 1 == points.len() {
            segs.push(Seg::Line(at, p));
            break;
        }
        let next = points[i + 1];
        let len_in = ((p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2)).sqrt();
        let len_out = ((next[0] - p[0]).powi(2) + (next[1] - p[1]).powi(2)).sqrt();
        let r = 16f64.min(len_in / 2.).min(len_out / 2.);
        if r < 0.5 {
            segs.push(Seg::Line(at, p));
            at = p;
            continue;
        }
        let toward = |from: P, to: P, len: f64, d: f64| -> P {
            [
                from[0] + (to[0] - from[0]) / len * d,
                from[1] + (to[1] - from[1]) / len * d,
            ]
        };
        let a = toward(p, at, len_in, r);
        let b = toward(p, next, len_out, r);
        segs.push(Seg::Line(at, a));
        segs.push(quad(a, p, b));
        at = b;
    }
    segs
}

/// Opens a group masked to leave out `label` (scene units), like Excalidraw does under an arrow's
/// label; the caller closes it.
fn gap(out: &mut String, e: &Element, n: usize, label: Rect) {
    // In the element's own units; wide enough for strokes and arrowheads.
    let all = local_box(e).pad(e.stroke_width * 4. + 40.);
    let cut = Rect {
        x: label.x - e.x,
        y: label.y - e.y,
        ..label
    };
    let _ = write!(out, r#"<mask id="label-{n}" maskUnits="userSpaceOnUse""#);
    rect_attrs(out, all);
    out.push_str(r#"><rect"#);
    rect_attrs(out, all);
    out.push_str(r##" fill="#fff"/><rect"##);
    rect_attrs(out, cut);
    let _ = write!(out, r##" fill="#000"/></mask><g mask="url(#label-{n})">"##);
}

fn rect_attrs(out: &mut String, r: Rect) {
    for (name, v) in [("x", r.x), ("y", r.y), ("width", r.w), ("height", r.h)] {
        let _ = write!(out, r#" {name}=""#);
        num(out, v);
        out.push('"');
    }
}

fn linear(out: &mut String, e: &Element, ctx: &Ctx, stroke: Option<Rgba>, rough: &mut Rough) {
    let pts = &e.points;
    if pts.len() < 2 {
        return;
    }
    let closed = e.kind == Kind::Line
        && pts.len() > 2
        && (e.polygon || {
            let (f, l) = (pts[0], pts[pts.len() - 1]);
            (f[0] - l[0]).abs() < 1e-6 && (f[1] - l[1]).abs() < 1e-6
        });
    let curved = e.roundness.is_some() && !e.elbowed && pts.len() > 2;
    if closed {
        let mut outline = String::new();
        for (i, p) in pts.iter().enumerate() {
            outline.push(if i == 0 { 'M' } else { 'L' });
            num(&mut outline, p[0]);
            outline.push(' ');
            num(&mut outline, p[1]);
        }
        outline.push('Z');
        fill(out, e, ctx, &outline, pts, rough);
    }
    let ops = if e.elbowed {
        rough.path(&elbow_segs(pts))
    } else if curved {
        rough.curve(pts)
    } else {
        rough.linear_path(pts, false)
    };
    stroke_path(out, e, stroke, &path_data(&ops));
    if e.kind == Kind::Arrow {
        let n = pts.len();
        if let Some(head) = e.end_arrowhead.as_deref() {
            arrowhead(out, e, rough, head, pts[n - 1], pts[n - 2], stroke, ctx);
        }
        if let Some(head) = e.start_arrowhead.as_deref() {
            arrowhead(out, e, rough, head, pts[0], pts[1], stroke, ctx);
        }
    }
}

/// An arrowhead at `tip`, pointing away from `from`.
#[allow(clippy::too_many_arguments)]
fn arrowhead(
    out: &mut String,
    e: &Element,
    rough: &mut Rough,
    head: &str,
    tip: P,
    from: P,
    stroke: Option<Rgba>,
    ctx: &Ctx,
) {
    let (dx, dy) = (tip[0] - from[0], tip[1] - from[1]);
    let length = (dx * dx + dy * dy).sqrt();
    if length < 1e-6 {
        return;
    }
    let (nx, ny) = (dx / length, dy / length);
    let size: f64 = match head {
        "arrow" => 25.,
        "diamond" | "diamond_outline" => 12.,
        h if h.starts_with("crowfoot") => 20.,
        _ => 15.,
    };
    let multiplier = if head.starts_with("diamond") {
        0.25
    } else {
        0.5
    };
    let size = size.min(length * multiplier);
    let back = [tip[0] - nx * size, tip[1] - ny * size];
    let rotate = |p: P, deg: f64| -> P {
        let (s, c) = (deg * PI / 180.).sin_cos();
        let (x, y) = (p[0] - tip[0], p[1] - tip[1]);
        [tip[0] + x * c - y * s, tip[1] + x * s + y * c]
    };
    let width = stroke_width(e);
    let solid = |out: &mut String, d: &str, fill: Option<Rgba>| {
        let _ = write!(out, r#"<path d="{d}""#);
        paint(out, "stroke", stroke);
        out.push_str(r#" stroke-width=""#);
        num(out, width);
        out.push('"');
        paint(out, "fill", fill);
        out.push_str(r#" stroke-linecap="round" stroke-linejoin="round"/>"#);
    };
    // Outlined heads are filled with the canvas, as in Excalidraw.
    let background = Some(ctx.background);
    match head {
        "arrow" => {
            let mut ops = rough.line(rotate(back, -20.), tip);
            ops.extend(rough.line(rotate(back, 20.), tip));
            solid(out, &path_data(&ops), None);
        }
        "bar" => {
            let ops = rough.line(rotate(back, -90.), rotate(back, 90.));
            solid(out, &path_data(&ops), None);
        }
        "triangle" | "triangle_outline" => {
            let pts = [tip, rotate(back, -25.), rotate(back, 25.)];
            let d = segs_data(&[
                Seg::Line(pts[0], pts[1]),
                Seg::Line(pts[1], pts[2]),
                Seg::Line(pts[2], pts[0]),
            ]);
            solid(
                out,
                &d,
                if head == "triangle" {
                    stroke
                } else {
                    background
                },
            );
        }
        "dot" | "circle" | "circle_outline" => {
            let r = (size + e.stroke_width - 2.).max(2.) / 2.;
            let _ = write!(out, r#"<circle cx="{}" cy="{}" r="{}""#, tip[0], tip[1], r);
            paint(out, "stroke", stroke);
            out.push_str(r#" stroke-width=""#);
            num(out, width);
            out.push('"');
            paint(
                out,
                "fill",
                if head == "circle_outline" {
                    background
                } else {
                    stroke
                },
            );
            out.push_str("/>");
        }
        "diamond" | "diamond_outline" => {
            let far = [tip[0] - nx * size * 2., tip[1] - ny * size * 2.];
            let mid = [tip[0] - nx * size, tip[1] - ny * size];
            let side = [-ny * size * 0.6, nx * size * 0.6];
            let l = [mid[0] + side[0], mid[1] + side[1]];
            let r = [mid[0] - side[0], mid[1] - side[1]];
            let d = segs_data(&[
                Seg::Line(tip, l),
                Seg::Line(l, far),
                Seg::Line(far, r),
                Seg::Line(r, tip),
            ]);
            solid(
                out,
                &d,
                if head == "diamond" {
                    stroke
                } else {
                    background
                },
            );
        }
        h if h.starts_with("crowfoot") => {
            let spread = [-ny * size * 0.6, nx * size * 0.6];
            let base = back;
            let mut ops = Vec::new();
            if h != "crowfoot_one" {
                ops.extend(rough.line(base, [tip[0] + spread[0], tip[1] + spread[1]]));
                ops.extend(rough.line(base, [tip[0] - spread[0], tip[1] - spread[1]]));
            }
            if h != "crowfoot_many" {
                let bar = [tip[0] - nx * size * 0.5, tip[1] - ny * size * 0.5];
                ops.extend(rough.line(
                    [bar[0] + spread[0], bar[1] + spread[1]],
                    [bar[0] - spread[0], bar[1] - spread[1]],
                ));
            }
            solid(out, &path_data(&ops), None);
        }
        _ => {}
    }
}

fn freedraw(out: &mut String, e: &Element, stroke: Option<Rgba>) {
    let pts = &e.points;
    if pts.is_empty() {
        return;
    }
    let mut d = String::new();
    d.push('M');
    num(&mut d, pts[0][0]);
    d.push(' ');
    num(&mut d, pts[0][1]);
    if pts.len() == 1 {
        d.push('L');
        num(&mut d, pts[0][0] + 0.01);
        d.push(' ');
        num(&mut d, pts[0][1]);
    }
    // Smoothed through the midpoints, as hand-drawn strokes look.
    for i in 1..pts.len() {
        let (p, q) = (pts[i - 1], pts[i]);
        let mid = [(p[0] + q[0]) / 2., (p[1] + q[1]) / 2.];
        d.push('Q');
        num(&mut d, p[0]);
        d.push(' ');
        num(&mut d, p[1]);
        d.push(' ');
        num(&mut d, mid[0]);
        d.push(' ');
        num(&mut d, mid[1]);
    }
    if let Some(last) = pts.last() {
        d.push('L');
        num(&mut d, last[0]);
        d.push(' ');
        num(&mut d, last[1]);
    }
    let _ = write!(out, r#"<path d="{d}""#);
    paint(out, "stroke", stroke);
    out.push_str(r#" stroke-width=""#);
    num(out, (e.stroke_width * 2.2).max(1.));
    out.push_str(r#"" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#);
}

/// Font families for an Excalidraw font id: its own font (bundled), then system fonts for the
/// characters it lacks, as a browser would.
fn family(id: Option<u32>) -> &'static str {
    match id.unwrap_or(5) {
        1 => "Virgil, Excalifont, 'Segoe Print', 'Chalkboard SE', 'Comic Sans MS', cursive",
        5 => "Excalifont, Virgil, 'Segoe Print', 'Chalkboard SE', 'Comic Sans MS', cursive",
        3 => "'Cascadia Code', 'Comic Shanns', Menlo, Consolas, monospace",
        8 => "'Comic Shanns', 'Cascadia Code', Menlo, Consolas, monospace",
        7 => "'Lilita One', 'Arial Rounded MT Bold', 'Helvetica Neue', Arial, sans-serif",
        6 => "Nunito, 'Helvetica Neue', Helvetica, 'Segoe UI', Arial, sans-serif",
        // Helvetica, Liberation Sans, others.
        _ => "Helvetica, 'Helvetica Neue', 'Liberation Sans', Arial, sans-serif",
    }
}

/// Excalidraw's metrics for a font id: units per em, ascender, descender (negative). Lines are
/// placed with these, so text sits where it did in Excalidraw whichever font draws it.
fn metrics(id: Option<u32>) -> (f64, f64, f64) {
    match id.unwrap_or(5) {
        1 => (1000., 886., -374.),
        5 => (1000., 886., -374.),
        2 => (2048., 1577., -471.),
        3 => (2048., 1900., -480.),
        6 => (1000., 1011., -353.),
        7 => (1000., 923., -220.),
        8 => (1000., 750., -250.),
        9 => (2048., 1854., -434.),
        _ => (1000., 886., -374.),
    }
}

fn text(out: &mut String, e: &Element, color: Option<Rgba>) {
    if e.text.is_empty() {
        return;
    }
    let size = if e.font_size > 0. { e.font_size } else { 20. };
    let line_px = size * e.line_height.filter(|l| *l > 0.).unwrap_or(1.25);
    let (upm, asc, desc) = metrics(e.font_family);
    let em = size / upm;
    let gap = line_px - em * asc + em * desc;
    let baseline = em * asc + gap / 2.;
    let (anchor, x) = match e.text_align {
        TextAlign::Center => ("middle", e.width / 2.),
        TextAlign::Right => ("end", e.width),
        _ => ("start", 0.),
    };
    let lines: Vec<&str> = e.text.split('\n').collect();
    // Bound text is laid out by Excalidraw already; free text aligns in its own box.
    let top = match e.vertical_align {
        VerticalAlign::Middle if e.height > 0. => (e.height - line_px * lines.len() as f64) / 2.,
        VerticalAlign::Bottom if e.height > 0. => e.height - line_px * lines.len() as f64,
        _ => 0.,
    }
    .max(0.);
    let _ = write!(
        out,
        r#"<g font-family="{}" font-size=""#,
        family(e.font_family)
    );
    num(out, size);
    let _ = write!(out, r#"" text-anchor="{anchor}""#);
    paint(out, "fill", color);
    out.push('>');
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        out.push_str(r#"<text xml:space="preserve" x=""#);
        num(out, x);
        out.push_str(r#"" y=""#);
        num(out, top + i as f64 * line_px + baseline);
        out.push_str(r#"">"#);
        escape(out, line.trim_end_matches('\r'));
        out.push_str("</text>");
    }
    out.push_str("</g>");
}

fn image(out: &mut String, e: &Element, ctx: &Ctx) {
    let (w, h) = (e.width.abs(), e.height.abs());
    let data = e
        .file_id
        .as_deref()
        .and_then(|id| ctx.file.files.get(id))
        .map(|f| f.data_url.as_str())
        .filter(|url| url.starts_with("data:image/"));
    let Some(url) = data else {
        // Not in the file (Excalidraw keeps some images elsewhere): a placeholder.
        let _ = write!(
            out,
            r#"<rect width="{w}" height="{h}" rx="6" fill="{}" stroke="{}"/>"#,
            ctx.fixed("#f1f3f5"),
            ctx.fixed("#ced4da")
        );
        caption(
            out,
            "Image",
            w / 2.,
            h / 2.,
            14.,
            ctx.color("#868e96", None),
        );
        return;
    };
    let [sx, sy] = e.scale.unwrap_or([1., 1.]);
    let flip = sx < 0. || sy < 0.;
    if flip {
        let _ = write!(
            out,
            r#"<g transform="translate({} {}) scale({} {})">"#,
            if sx < 0. { w } else { 0. },
            if sy < 0. { h } else { 0. },
            sx.signum(),
            sy.signum()
        );
    }
    match e.crop {
        Some(c) if c.width > 0. && c.height > 0. && c.natural_width > 0. => {
            let _ = write!(
                out,
                r#"<svg width="{w}" height="{h}" viewBox="{} {} {} {}" preserveAspectRatio="none"><image width="{}" height="{}" preserveAspectRatio="none" xlink:href="{url}"/></svg>"#,
                c.x, c.y, c.width, c.height, c.natural_width, c.natural_height
            );
        }
        _ => {
            let _ = write!(
                out,
                r#"<image width="{w}" height="{h}" preserveAspectRatio="none" xlink:href="{url}"/>"#
            );
        }
    }
    if flip {
        out.push_str("</g>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(json: &str) -> File {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn draws_every_kind() {
        let f = file(
            r##"{"elements":[
            {"id":"f","type":"frame","x":-50,"y":-50,"width":100,"height":80,"name":"Board"},
            {"id":"r","type":"rectangle","x":0,"y":0,"width":100,"height":50,"backgroundColor":"#a5d8ff","fillStyle":"hachure","roundness":{"type":3},"frameId":"f"},
            {"id":"d","type":"diamond","x":120,"y":0,"width":80,"height":80,"backgroundColor":"#ffc9c9","fillStyle":"cross-hatch","roundness":{"type":2}},
            {"id":"e","type":"ellipse","x":220,"y":0,"width":90,"height":60,"strokeStyle":"dashed","angle":0.5},
            {"id":"a","type":"arrow","x":0,"y":100,"width":200,"height":40,"points":[[0,0],[100,40],[200,0]],"roundness":{"type":2},"endArrowhead":"triangle","startArrowhead":"dot"},
            {"id":"b","type":"arrow","x":0,"y":200,"points":[[0,0],[50,0],[50,50],[100,50]],"elbowed":true,"endArrowhead":"arrow"},
            {"id":"l","type":"line","x":300,"y":200,"points":[[0,0],[40,0],[20,30],[0,0]],"backgroundColor":"#b2f2bb","fillStyle":"solid"},
            {"id":"p","type":"freedraw","x":0,"y":300,"points":[[0,0],[5,3],[10,1]]},
            {"id":"t","type":"text","x":0,"y":350,"width":120,"height":50,"text":"Hello <world>\n& more","fontFamily":6,"textAlign":"center"},
            {"id":"i","type":"image","x":400,"y":300,"width":50,"height":50,"fileId":"img","scale":[-1,1]},
            {"id":"m","type":"image","x":460,"y":300,"width":50,"height":50,"fileId":"missing"},
            {"id":"x","type":"rectangle","x":9999,"y":9999,"width":1,"height":1,"isDeleted":true}
        ],"files":{"img":{"dataURL":"data:image/png;base64,iVBORw0KGgo="}}}"##,
        );
        let svg = build(&f, false);
        assert_eq!(svg.elements, 11);
        let t = &svg.text;
        assert!(t.starts_with("<svg") && t.ends_with("</svg>"));
        assert!(t.contains(r#"clip-path="url(#frame-0)""#));
        // Hachures are lines, not clipped fills; the rectangle reaching outside its frame clips.
        assert!(!t.contains("fill-1"));
        assert!(t.contains("Hello &lt;world&gt;") && t.contains("&amp; more"));
        assert!(t.contains(">Board</text>"));
        assert!(t.contains("data:image/png") && t.contains("scale(-1 1)"));
        assert!(t.contains("stroke-dasharray"));
        assert!(t.contains("rotate("));
        // The deleted element is left out of the bounds.
        assert!(svg.content.x + svg.content.w < 1000.);
        assert!(svg.view.w > svg.content.w);
    }

    #[test]
    fn dark_mode_changes_colors() {
        let f = file(
            r##"{"elements":[{"type":"rectangle","width":10,"height":10,"strokeColor":"#1e1e1e"}]}"##,
        );
        let light = build(&f, false);
        let dark = build(&f, true);
        assert_eq!(light.background.hex(), "#ffffff");
        assert_eq!(dark.background.hex(), "#121212");
        assert!(light.text.contains("#1e1e1e"));
        assert!(!dark.text.contains("#1e1e1e"));
    }

    #[test]
    fn arrows_leave_a_gap_for_their_label() {
        let file = crate::excalidraw::parse(
            br#"{"elements":[
            {"id":"a","type":"arrow","x":10,"y":10,"width":200,"height":0,"points":[[0,0],[200,0]]},
            {"id":"t","type":"text","x":80,"y":0,"width":60,"height":20,"text":"go","containerId":"a"},
            {"id":"b","type":"arrow","x":0,"y":100,"width":100,"height":0,"points":[[0,0],[100,0]]}
        ]}"#,
        )
        .unwrap();
        let t = build(&file, false).text;
        assert_eq!(t.matches("<mask ").count(), 1);
        // The label's box, in the arrow's own units.
        assert!(t.contains(r##"<rect x="70" y="-10" width="60" height="20" fill="#000"/>"##));
        assert!(t.contains(r#"<g mask="url(#label-0)">"#));
    }

    #[test]
    fn empty_drawing() {
        let svg = build(&File::default(), false);
        assert_eq!(svg.elements, 0);
        assert!(svg.text.contains("<rect"));
    }

    #[test]
    fn corner_radius_follows_excalidraw() {
        let adaptive = Some(Roundness {
            kind: 3,
            value: None,
        });
        assert_eq!(corner_radius(100., adaptive), 25.);
        assert_eq!(corner_radius(400., adaptive), 32.);
        assert_eq!(
            corner_radius(
                400.,
                Some(Roundness {
                    kind: 2,
                    value: None
                })
            ),
            100.
        );
        assert_eq!(corner_radius(400., None), 0.);
    }
}

#[cfg(test)]
mod hatch_tests {
    use super::*;

    #[test]
    fn hatches_stay_inside() {
        let square = [[0., 0.], [100., 0.], [100., 100.], [0., 100.]];
        let lines = hatch(&square, -41., 8.);
        assert!(lines.len() > 10);
        for (a, b) in &lines {
            for p in [a, b] {
                assert!(
                    p[0] > -0.01 && p[0] < 100.01 && p[1] > -0.01 && p[1] < 100.01,
                    "{p:?}"
                );
            }
        }
        assert!(hatch(&square[..2], 0., 8.).is_empty());
    }
}
