//! A note as a document: its title and Markdown flowed down A4 pages in print colors, with the
//! slides' text, code, table and picture layout. An item that doesn't fit moves to the next
//! page; paragraphs, code and tables taller than what's left continue there (tables repeat their
//! header). Headings stay with the lines after them and become PDF bookmarks.

use super::{
    Align, Ctx, Item, Kind, LINE, Look, Mark, Page, Pictures, Run, Shape, TextBox, code_box,
    item_shapes, items, para, picture, table,
};
use crate::slides::{Layout, export::fonts::FontSpec, export::fonts::Fonts};

/// Canvas units per inch (a unit is 0.75 pt).
const IN: f32 = 96.;
/// A4 portrait.
const PAGE_W: f32 = 8.27 * IN;
const PAGE_H: f32 = 11.69 * IN;
const MARGIN_X: f32 = 0.9 * IN;
const MARGIN_Y: f32 = 0.85 * IN;
/// Body text: 11 pt.
const BODY: f32 = 11. / 0.75;
/// Splitting a paragraph, code or table only pays with at least this much room left.
const MIN_SPLIT: f32 = BODY * LINE * 3.;

/// Note `title` and its Markdown `md`, laid out as pages.
pub fn pages(
    title: &str,
    md: &str,
    look: &Look,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> Vec<Page> {
    let w = PAGE_W - 2. * MARGIN_X;
    let ctx = Ctx {
        look,
        text: BODY,
        layout: Layout::Default,
        available: PAGE_H - 2. * MARGIN_Y,
    };
    let mut flow = Flow {
        done: Vec::new(),
        shapes: Vec::new(),
        marks: Vec::new(),
        y: 0.,
        room: ctx.available,
    };
    let title = title.trim();
    if !title.is_empty() {
        let size = BODY * 2.1;
        let run = Run {
            text: title.into(),
            family: look.font.clone(),
            spec: FontSpec {
                bold: true,
                ..FontSpec::default()
            },
            size,
            color: look.fg,
            link: None,
            strike: false,
            code_bg: None,
        };
        let p = para(vec![run], Align::Left, 0., None, 0., size * 1.2, w, fonts);
        let h = p.height();
        let text = Shape::Text(TextBox {
            x: 0.,
            y: 0.,
            w,
            h,
            paras: vec![p],
            nowrap: false,
        });
        flow.put(vec![text], h);
    }
    let mut prev: Option<Item> = None;
    for item in items(md) {
        // An empty fence (a custom block's) shows nothing.
        if matches!(&item, Item::Code(lines) if lines.iter().all(|l| l.trim().is_empty())) {
            continue;
        }
        let gap = gap(prev.as_ref(), &item, flow.y > 0.);
        if place(&item, gap, &mut flow, &ctx, w, fonts, pics) {
            prev = Some(item);
        }
    }
    flow.finish(look, fonts)
}

/// Space above `item` after `prev`, in canvas units.
fn gap(prev: Option<&Item>, item: &Item, after_title: bool) -> f32 {
    let heading = |i: &Item| {
        matches!(
            i,
            Item::Text {
                kind: Kind::Heading(_),
                ..
            }
        )
    };
    let list = |i: &Item| {
        matches!(
            i,
            Item::Text {
                kind: Kind::Item { .. },
                ..
            }
        )
    };
    let em = match prev {
        None if after_title => 1.,
        None => 0.,
        Some(p) if heading(p) && heading(item) => 0.6,
        Some(_) if heading(item) => 1.2,
        Some(p) if heading(p) => 0.45,
        Some(p) if list(p) && list(item) => 0.3,
        Some(_) => 0.75,
    };
    em * BODY
}

/// The pages done so far and the one being filled (`y` down from its top, `room` tall).
struct Flow {
    done: Vec<(Vec<Shape>, Vec<Mark>)>,
    shapes: Vec<Shape>,
    marks: Vec<Mark>,
    y: f32,
    room: f32,
}

impl Flow {
    fn left(&self) -> f32 {
        self.room - self.y
    }

    /// Adds shapes laid out from y = 0, `h` tall, at the current place.
    fn put(&mut self, mut shapes: Vec<Shape>, h: f32) {
        for s in &mut shapes {
            s.shift(0., self.y);
        }
        self.shapes.extend(shapes);
        self.y += h;
    }

    fn new_page(&mut self) {
        if self.shapes.is_empty() && self.marks.is_empty() {
            return;
        }
        self.done.push((
            std::mem::take(&mut self.shapes),
            std::mem::take(&mut self.marks),
        ));
        self.y = 0.;
    }

    /// The pages inside their margins, numbered when more than one.
    fn finish(mut self, look: &Look, fonts: &mut Fonts) -> Vec<Page> {
        self.new_page();
        let count = self.done.len();
        self.done
            .into_iter()
            .enumerate()
            .map(|(n, (mut shapes, mut marks))| {
                for s in &mut shapes {
                    s.shift(MARGIN_X, MARGIN_Y);
                }
                for m in &mut marks {
                    m.y += MARGIN_Y;
                }
                if count > 1 {
                    let size = BODY * 0.8;
                    let run = Run {
                        text: (n + 1).to_string(),
                        family: look.font.clone(),
                        spec: FontSpec::default(),
                        size,
                        color: look.muted,
                        link: None,
                        strike: false,
                        code_bg: None,
                    };
                    let w = PAGE_W - 2. * MARGIN_X;
                    let p = para(
                        vec![run],
                        Align::Center,
                        0.,
                        None,
                        0.,
                        size * LINE,
                        w,
                        fonts,
                    );
                    shapes.push(Shape::Text(TextBox {
                        x: MARGIN_X,
                        y: PAGE_H - MARGIN_Y * 0.65,
                        w,
                        h: p.height(),
                        paras: vec![p],
                        nowrap: false,
                    }));
                }
                Page {
                    w: PAGE_W,
                    h: PAGE_H,
                    bg: look.bg,
                    shapes,
                    notes: String::new(),
                    title: None,
                    marks,
                }
            })
            .collect()
    }
}

/// Lays out `item` `gap` below what's on the page, breaking or splitting it across pages.
/// Returns whether it showed anything.
#[allow(clippy::too_many_arguments)]
fn place(
    item: &Item,
    mut gap: f32,
    flow: &mut Flow,
    ctx: &Ctx,
    w: f32,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> bool {
    let (h, shapes) = lay(item, ctx, w, fonts, pics);
    if h <= 0. {
        return false;
    }
    let heading = match item {
        Item::Text {
            kind: Kind::Heading(level),
            runs,
        } => Some(Mark {
            level: *level,
            title: runs.iter().map(|r| r.text.as_str()).collect(),
            y: 0.,
        }),
        _ => None,
    };
    // A heading keeps a few lines of what follows with it.
    let need = if heading.is_some() { h + MIN_SPLIT } else { h };
    if gap + need <= flow.left() {
        flow.y += gap;
        if let Some(mut mark) = heading {
            mark.y = flow.y;
            flow.marks.push(mark);
        }
        flow.put(shapes, h);
        return true;
    }
    let splits = matches!(item, Item::Text { .. } | Item::Code(_) | Item::Table { .. });
    if !splits || h < 2. * MIN_SPLIT || flow.left() - gap < MIN_SPLIT {
        flow.new_page();
        gap = 0.;
    }
    flow.y += gap;
    if let Some(mut mark) = heading {
        mark.y = flow.y;
        flow.marks.push(mark);
    }
    if h <= flow.left() || !splits {
        flow.put(shapes, h);
        return true;
    }
    match item {
        Item::Code(lines) => split(lines.len(), flow, |a, b| {
            let mut out = Vec::new();
            (code_box(&lines[a..b], 0., 0., w, ctx, fonts, &mut out), out)
        }),
        Item::Table { aligns, rows } if rows.len() > 1 => split(rows.len() - 1, flow, |a, b| {
            let mut part = vec![rows[0].clone()];
            part.extend_from_slice(&rows[1 + a..1 + b]);
            let mut out = Vec::new();
            (table(aligns, &part, 0., 0., w, ctx, fonts, &mut out), out)
        }),
        Item::Text { .. } => split_text(shapes, flow),
        _ => flow.put(shapes, h),
    }
    true
}

/// `item` laid out at the top left: (height, shapes).
fn lay(
    item: &Item,
    ctx: &Ctx,
    w: f32,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> (f32, Vec<Shape>) {
    let mut out = Vec::new();
    let h = match item {
        // At most its own size (a CSS pixel per canvas unit), not stretched to the width.
        Item::Image(image) => match pics.find(&image.src) {
            Some(pic) => picture(
                pic,
                pics.size(pic),
                image.width,
                image.height,
                0.9999,
                0.,
                0.,
                w,
                ctx,
                &mut out,
            ),
            None => 0.,
        },
        _ => item_shapes(item, 0., 0., w, ctx, fonts, pics, &mut out),
    };
    (h, out)
}

/// A paragraph's lines (and a quote's bar beside them) shared out across pages.
fn split_text(shapes: Vec<Shape>, flow: &mut Flow) {
    let mut bar = None;
    let mut text = None;
    for s in shapes {
        match s {
            Shape::Rect {
                w, fill, radius, ..
            } => bar = Some((w, fill, radius)),
            Shape::Text(t) => text = Some(t),
            _ => {}
        }
    }
    let Some(mut tb) = text else {
        return;
    };
    let Some(mut p) = tb.paras.pop() else {
        return;
    };
    let lines = std::mem::take(&mut p.lines);
    let line = p.line;
    split(lines.len(), flow, |a, b| {
        let mut chunk = p.clone();
        chunk.lines = lines[a..b].to_vec();
        for l in &mut chunk.lines {
            l.baseline -= a as f32 * line;
        }
        if a > 0 {
            chunk.bullet = None;
        }
        let h = (b - a) as f32 * line;
        let mut out = Vec::new();
        if let Some((w, fill, radius)) = bar {
            out.push(Shape::Rect {
                x: 0.,
                y: 0.,
                w,
                h,
                fill,
                radius,
                stroke: None,
            });
        }
        out.push(Shape::Text(TextBox {
            x: tb.x,
            y: 0.,
            w: tb.w,
            h,
            paras: vec![chunk],
            nowrap: tb.nowrap,
        }));
        (h, out)
    });
}

/// Places `n` rows (lines, table rows) as runs of as many as fit, a page each; `lay(a, b)`
/// lays out rows `a..b` from y = 0: (height, shapes).
fn split(n: usize, flow: &mut Flow, mut lay: impl FnMut(usize, usize) -> (f32, Vec<Shape>)) {
    let mut start = 0;
    while start < n {
        // The longest run from `start` that fits what's left of the page.
        let (mut lo, mut hi) = (start + 1, n);
        let mut best = None;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let (h, shapes) = lay(start, mid);
            if h <= flow.left() {
                best = Some((mid, h, shapes));
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let (end, h, shapes) = match best {
            Some(fit) => fit,
            None if flow.y > 0. => {
                flow.new_page();
                continue;
            }
            // Taller than a page on its own: shown anyway, cut off.
            None => {
                let (h, shapes) = lay(start, start + 1);
                (start + 1, h, shapes)
            }
        };
        flow.put(shapes, h);
        start = end;
        if start < n {
            flow.new_page();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoPics;

    impl Pictures for NoPics {
        fn find(&self, _: &str) -> Option<usize> {
            None
        }
        fn size(&self, _: usize) -> (u32, u32) {
            (1, 1)
        }
        fn diagram(&self, _: &str) -> Option<usize> {
            None
        }
    }

    fn paper() -> Look {
        let c = |v: u8| super::super::Rgba([v, v, v, 255]);
        Look {
            bg: c(255),
            fg: c(20),
            muted: c(110),
            accent: super::super::Rgba([9, 105, 218, 255]),
            surface: c(246),
            border: c(210),
            font: ".SystemUIFont".into(),
            mono: "Menlo".into(),
        }
    }

    #[test]
    fn long_code_and_paragraphs_continue_on_later_pages() {
        let code: String = (0..150).map(|i| format!("let x{i} = {i};\n")).collect();
        let words = "word ".repeat(2500);
        let md = format!("# One\n\nIntro.\n\n```rust\n{code}```\n\n## Two\n\n{words}\n");
        let mut fonts = Fonts::system();
        let pages = pages("Title", &md, &paper(), &mut fonts, &NoPics);
        assert!(pages.len() >= 4, "{} pages", pages.len());
        for page in &pages {
            for s in &page.shapes {
                if let Shape::Text(t) = s {
                    assert!(
                        t.y + t.h <= PAGE_H - MARGIN_Y * 0.3,
                        "text runs off the page"
                    );
                }
            }
        }
        let marks: Vec<_> = pages
            .iter()
            .flat_map(|p| &p.marks)
            .map(|m| (m.level, m.title.as_str()))
            .collect();
        assert_eq!(marks, [(1, "One"), (2, "Two")]);
    }
}
