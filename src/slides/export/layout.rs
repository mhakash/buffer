//! Slides laid out for export: every slide becomes a [`Page`] of positioned shapes (text boxes
//! with wrapped lines, rectangles, images, tables) on the same 1280-wide canvas the presenter
//! draws, with the same paddings, layouts and shrink-to-fit. The PDF writer draws them; the PPTX
//! writer turns each into an editable shape.

pub mod document;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::fonts::{FontSpec, Fonts};
use crate::slides::{Block, BlockKind, Deck, Gap, Image, Layout, Side, Size, Slide, SlideImage};

/// Canvas width; the height follows the deck's aspect.
pub const W: f32 = 1280.;
const TEXT: f32 = 28.;
const PAD_X: f32 = 80.;
const PAD_Y: f32 = 64.;
const MIN_FIT: f32 = 0.4;
const LINE: f32 = 1.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const BLACK: Self = Self([0, 0, 0, 255]);

    pub fn hex(self) -> String {
        let [r, g, b, _] = self.0;
        format!("{r:02X}{g:02X}{b:02X}")
    }

    pub fn alpha(self) -> f32 {
        self.0[3] as f32 / 255.
    }

    pub fn with_alpha(self, a: f32) -> Self {
        let [r, g, b, _] = self.0;
        Self([r, g, b, (a.clamp(0., 1.) * 255.).round() as u8])
    }

    /// This color painted over opaque `bg`.
    pub fn over(self, bg: Self) -> Self {
        let a = self.alpha();
        let mix = |i: usize| (self.0[i] as f32 * a + bg.0[i] as f32 * (1. - a)).round() as u8;
        Self([mix(0), mix(1), mix(2), 255])
    }
}

/// A slide's colors and fonts, opaque except `bg` (transparent over a dimmed picture).
#[derive(Clone, Debug)]
pub struct Look {
    pub bg: Rgba,
    pub fg: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub surface: Rgba,
    pub border: Rgba,
    pub font: String,
    pub mono: String,
}

/// An image the deck shows, loaded.
pub struct Pic {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// `png`, `jpeg` or `gif`: what PPTX embeds as is (everything else became PNG).
    pub ext: &'static str,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub family: String,
    pub spec: FontSpec,
    pub size: f32,
    pub color: Rgba,
    pub link: Option<String>,
    pub strike: bool,
    /// Inline code: drawn on this background.
    pub code_bg: Option<Rgba>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct Bullet {
    pub text: String,
    pub color: Rgba,
    pub size: f32,
    pub face: usize,
}

#[derive(Clone, Debug)]
pub struct Para {
    pub runs: Vec<Run>,
    pub align: Align,
    /// Text starts this far right of the box (list nesting, quotes).
    pub margin: f32,
    pub bullet: Option<Bullet>,
    /// Space above, inside the box (PPTX keeps it as spacing before).
    pub before: f32,
    pub line: f32,
    pub lines: Vec<Line>,
}

impl Para {
    pub fn height(&self) -> f32 {
        self.before + self.lines.len() as f32 * self.line
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    /// From the paragraph's top (after `before`).
    pub baseline: f32,
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug)]
pub struct Piece {
    /// From the box's left edge.
    pub x: f32,
    pub width: f32,
    pub text: String,
    pub face: usize,
    pub run: usize,
}

#[derive(Clone, Debug)]
pub struct TextBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub paras: Vec<Para>,
    /// Code: lines never wrap (PPTX turns wrapping off).
    pub nowrap: bool,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub x: f32,
    pub y: f32,
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
    pub cells: Vec<Vec<TextBox>>,
    pub header: Option<Rgba>,
    pub border: Rgba,
    pub pad: f32,
}

#[derive(Clone, Debug)]
pub enum Shape {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<Rgba>,
        radius: f32,
        stroke: Option<(Rgba, f32)>,
    },
    Text(TextBox),
    /// `crop`: the part of the picture shown, as fractions cut from left, top, right, bottom.
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pic: usize,
        crop: [f32; 4],
    },
    Table(Table),
}

impl Shape {
    fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Shape::Rect { x, y, .. } | Shape::Image { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Shape::Text(t) => {
                t.x += dx;
                t.y += dy;
            }
            Shape::Table(t) => {
                t.x += dx;
                t.y += dy;
                for cell in t.cells.iter_mut().flatten() {
                    cell.x += dx;
                    cell.y += dy;
                }
            }
        }
    }
}

pub struct Page {
    pub w: f32,
    pub h: f32,
    pub bg: Rgba,
    pub shapes: Vec<Shape>,
    pub notes: String,
    /// The slide's first heading (PDF bookmarks, PPTX slide names).
    pub title: Option<String>,
    /// Headings on a document page (PDF bookmarks in their place); empty for slides.
    pub marks: Vec<Mark>,
}

/// A heading's place on a page, for the PDF outline.
#[derive(Clone, Debug)]
pub struct Mark {
    pub level: u8,
    pub title: String,
    pub y: f32,
}

/// Where the pictures a deck uses come from: `src` → index into the loaded pictures.
pub trait Pictures {
    fn find(&self, src: &str) -> Option<usize>;
    fn size(&self, pic: usize) -> (u32, u32);
    /// A rendered Mermaid diagram.
    fn diagram(&self, source: &str) -> Option<usize>;
}

/// Every slide shown while presenting, laid out.
pub fn pages(deck: &Deck, looks: &[Look], fonts: &mut Fonts, pics: &dyn Pictures) -> Vec<Page> {
    deck.slides
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.hidden)
        .map(|(ix, slide)| page(deck, ix, slide, &looks[ix], fonts, pics))
        .collect()
}

fn page(
    deck: &Deck,
    ix: usize,
    slide: &Slide,
    look: &Look,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> Page {
    let h = W / deck.settings.aspect;
    let mut fit = 1.;
    let mut shapes;
    loop {
        let (content, used, available) = content(slide, look, h, fit, fonts, pics);
        shapes = content;
        if used <= available + 1. || fit <= MIN_FIT + 0.001 {
            break;
        }
        fit = (fit * available / used * 0.97).max(MIN_FIT);
    }
    let mut all = Vec::new();
    // The picture behind or beside the text.
    if let Some(image) = &slide.image
        && let Some(pic) = pics.find(&image.src)
    {
        let (x, w) = match image.side {
            Side::Full => (0., W),
            Side::Left => (0., W * image.share),
            Side::Right => (W * (1. - image.share), W * image.share),
        };
        all.push(cover(pics.size(pic), pic, x, 0., w, h, image.contain));
        if image.dim {
            let alpha = if image.side == Side::Full { 0.5 } else { 0.35 };
            all.push(Shape::Rect {
                x,
                y: 0.,
                w,
                h,
                fill: Some(Rgba::BLACK.with_alpha(alpha)),
                radius: 0.,
                stroke: None,
            });
        }
    }
    all.extend(shapes);
    all.extend(chrome(deck, ix, slide, look, h, fonts));
    let bg = if slide
        .image
        .as_ref()
        .is_some_and(|i| i.side == Side::Full && i.dim)
    {
        Rgba::BLACK
    } else {
        look.bg
    };
    Page {
        w: W,
        h,
        bg,
        shapes: all,
        notes: plain(&slide.notes),
        title: slide.heading().map(|h| plain(h)).filter(|h| !h.is_empty()),
        marks: Vec::new(),
    }
}

/// A picture filling `w`×`h` (cropped to it), or fitting inside it with `contain`.
fn cover((pw, ph): (u32, u32), pic: usize, x: f32, y: f32, w: f32, h: f32, contain: bool) -> Shape {
    let (pw, ph) = (pw.max(1) as f32, ph.max(1) as f32);
    if contain {
        let s = (w / pw).min(h / ph);
        let (iw, ih) = (pw * s, ph * s);
        return Shape::Image {
            x: x + (w - iw) / 2.,
            y: y + (h - ih) / 2.,
            w: iw,
            h: ih,
            pic,
            crop: [0.; 4],
        };
    }
    let s = (w / pw).max(h / ph);
    let cut_x = ((pw * s - w) / (pw * s) / 2.).max(0.);
    let cut_y = ((ph * s - h) / (ph * s) / 2.).max(0.);
    Shape::Image {
        x,
        y,
        w,
        h,
        pic,
        crop: [cut_x, cut_y, cut_x, cut_y],
    }
}

/// Footer and slide number.
fn chrome(
    deck: &Deck,
    ix: usize,
    slide: &Slide,
    look: &Look,
    h: f32,
    fonts: &mut Fonts,
) -> Vec<Shape> {
    let mut out = Vec::new();
    if slide.layout == Layout::Cover {
        return out;
    }
    let small = 14.;
    let mut tiny = |text: String, x: f32, w: f32, align: Align, fonts: &mut Fonts| {
        let run = Run {
            text,
            family: look.font.clone(),
            spec: FontSpec::default(),
            size: small,
            color: look.muted,
            link: None,
            strike: false,
            code_bg: None,
        };
        let para = para(vec![run], align, 0., None, 0., small * 1.3, w, fonts);
        let ph = para.height();
        out.push(Shape::Text(TextBox {
            x,
            y: h - 24. - ph,
            w,
            h: ph,
            paras: vec![para],
            nowrap: true,
        }));
    };
    if let Some(footer) = slide
        .footer
        .clone()
        .or_else(|| deck.settings.footer.clone())
        .filter(|f| !f.is_empty())
    {
        tiny(footer, PAD_X, W * 0.6, Align::Left, fonts);
    }
    if deck.settings.numbers && slide.numbers != Some(false) {
        tiny(
            (ix + 1).to_string(),
            W - PAD_X * 0.5 - 80.,
            80.,
            Align::Right,
            fonts,
        );
    }
    out
}

struct Ctx<'a> {
    look: &'a Look,
    text: f32,
    layout: Layout,
    available: f32,
}

/// The slide's text, images and code at text scale `fit`: (shapes, height used, height free).
fn content(
    slide: &Slide,
    look: &Look,
    h: f32,
    fit: f32,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> (Vec<Shape>, f32, f32) {
    let scale = match slide.layout {
        Layout::Cover => 1.2,
        Layout::Section => 1.45,
        Layout::Statement => 1.8,
        Layout::Quote => 1.35,
        _ => 1.,
    };
    let text = TEXT * fit * scale;
    let centered = slide.layout.centered();
    let side = slide.image.as_ref().filter(|i| i.side != Side::Full);
    let pad_x = PAD_X * if side.is_some() { 0.75 } else { 1. };
    let (area_x, area_w) = match side {
        Some(SlideImage {
            side: Side::Left,
            share,
            ..
        }) => (W * share, W * (1. - share)),
        Some(i) => (0., W * (1. - i.share)),
        None => (0., W),
    };
    let x = area_x + pad_x;
    let w = area_w - 2. * pad_x;
    let available = h - 2. * PAD_Y;
    let ctx = Ctx {
        look,
        text,
        layout: slide.layout,
        available,
    };

    let mut shapes = Vec::new();
    let mut y = 0.;
    if slide.layout == Layout::Section {
        shapes.push(Shape::Rect {
            x: if centered { x + (w - 72.) / 2. } else { x },
            y,
            w: 72.,
            h: 6.,
            fill: Some(look.accent),
            radius: 3.,
            stroke: None,
        });
        y += 34.;
    }
    if slide.layout == Layout::Quote {
        let run = Run {
            text: "\u{201C}".into(),
            family: "Georgia".into(),
            spec: FontSpec::default(),
            size: 150.,
            color: look.accent.with_alpha(0.55).over(look.bg_or_black()),
            link: None,
            strike: false,
            code_bg: None,
        };
        let para = para(vec![run], Align::Center, 0., None, 0., 150., w, fonts);
        shapes.push(Shape::Text(TextBox {
            x,
            y: y - 40.,
            w,
            h: 150.,
            paras: vec![para],
            nowrap: true,
        }));
        y += 70.;
    }
    let (header, used) = blocks(&slide.header, x, y, w, &ctx, fonts, pics);
    shapes.extend(header);
    y += used;
    if !slide.columns.is_empty() {
        if !slide.header.is_empty() {
            y += text * 0.8;
        }
        let gap = 48.;
        let total: f32 = slide
            .columns
            .iter()
            .map(|c| c.weight)
            .sum::<f32>()
            .max(0.001);
        let room = w - gap * (slide.columns.len() as f32 - 1.);
        let mut cx = x;
        let mut tallest: f32 = 0.;
        for column in &slide.columns {
            let cw = room * column.weight / total;
            let (col, used) = blocks(&column.blocks, cx, y, cw, &ctx, fonts, pics);
            shapes.extend(col);
            tallest = tallest.max(used);
            cx += cw + gap;
        }
        y += tallest;
    }
    // Centered layouts sit in the middle; the rest start at the top.
    let dy = if centered || slide.layout == Layout::Section {
        PAD_Y + ((available - y) / 2.).max(0.)
    } else {
        PAD_Y
    };
    for s in &mut shapes {
        s.shift(0., dy);
    }
    (shapes, y, available)
}

impl Look {
    fn bg_or_black(&self) -> Rgba {
        if self.bg.alpha() < 0.5 {
            Rgba::BLACK
        } else {
            self.bg
        }
    }
}

/// A column of blocks from `y` down: (shapes, height).
fn blocks(
    blocks: &[Block],
    x: f32,
    y0: f32,
    w: f32,
    ctx: &Ctx,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
) -> (Vec<Shape>, f32) {
    let mut shapes = Vec::new();
    let mut y = y0;
    for block in blocks {
        y += match block.gap {
            Gap::None => 0.,
            Gap::Item => 0.3,
            Gap::Heading => 0.5,
            Gap::Paragraph => 0.8,
        } * ctx.text;
        let items = match &block.kind {
            BlockKind::Markdown { text, .. } => items(text),
            BlockKind::Image(image) => vec![Item::Image(image.clone())],
            BlockKind::Code(code) => vec![Item::Code(code.lines.clone())],
        };
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                y += ctx.text * 0.55;
            }
            y += item_shapes(item, x, y, w, ctx, fonts, pics, &mut shapes);
        }
    }
    (shapes, y - y0)
}

/// A piece of Markdown on a slide.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    Text {
        kind: Kind,
        runs: Vec<Span>,
    },
    Table {
        aligns: Vec<Alignment>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Code(Vec<String>),
    Image(Image),
    Diagram(String),
    Rule,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Heading(u8),
    Body,
    Quote,
    /// A list item at `depth` (0: top), with its marker (`None`: a later paragraph of it).
    Item {
        depth: usize,
        marker: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    link: Option<String>,
}

/// Markdown → the pieces a slide shows.
fn items(md: &str) -> Vec<Item> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let mut out = Vec::new();
    let mut current: Option<(Kind, Vec<Span>)> = None;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut item_open = false;
    let mut quote = 0usize;
    let (mut bold, mut italic, mut strike) = (0usize, 0usize, 0usize);
    let mut links: Vec<Option<String>> = Vec::new();
    let mut code: Option<(bool, String)> = None;
    let mut table: Option<(Vec<Alignment>, Vec<Vec<Vec<Span>>>)> = None;
    let mut in_image = false;

    fn flush(current: &mut Option<(Kind, Vec<Span>)>, out: &mut Vec<Item>) {
        if let Some((kind, runs)) = current.take()
            && runs.iter().any(|r| !r.text.trim().is_empty())
        {
            out.push(Item::Text { kind, runs });
        }
    }
    let context_kind = |lists: &Vec<Option<u64>>, item_open: bool, quote: usize| {
        if item_open {
            Kind::Item {
                depth: lists.len().saturating_sub(1),
                marker: None,
            }
        } else if quote > 0 {
            Kind::Quote
        } else {
            Kind::Body
        }
    };

    for event in Parser::new_ext(md, opts) {
        if let Some((_, text)) = code.as_mut() {
            match event {
                Event::Text(t) => text.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (mermaid, text) = code.take().unwrap_or_default();
                    out.push(if mermaid {
                        Item::Diagram(text)
                    } else {
                        Item::Code(
                            text.trim_end_matches('\n')
                                .lines()
                                .map(String::from)
                                .collect(),
                        )
                    });
                }
                _ => {}
            }
            continue;
        }
        if in_image {
            if let Event::End(TagEnd::Image) = event {
                in_image = false;
            }
            continue;
        }
        let span = |text: &str, code: bool| Span {
            text: text.to_string(),
            bold: bold > 0,
            italic: italic > 0,
            code,
            strike: strike > 0,
            link: links.iter().rev().flatten().next().cloned(),
        };
        let push = |current: &mut Option<(Kind, Vec<Span>)>,
                    table: &mut Option<(Vec<Alignment>, Vec<Vec<Vec<Span>>>)>,
                    s: Span| {
            if let Some((_, rows)) = table.as_mut() {
                if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                    cell.push(s);
                }
                return;
            }
            current
                .get_or_insert_with(|| (Kind::Body, Vec::new()))
                .1
                .push(s);
        };
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut current, &mut out);
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                current = Some((Kind::Heading(level), Vec::new()));
            }
            Event::Start(Tag::Paragraph) => {
                // The first paragraph of a list item continues its marker's line.
                let continues = matches!(&current, Some((Kind::Item { marker: Some(_), .. }, runs)) if runs.is_empty());
                if !continues {
                    flush(&mut current, &mut out);
                    current = Some((context_kind(&lists, item_open, quote), Vec::new()));
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_)) => flush(&mut current, &mut out),
            Event::Start(Tag::List(start)) => {
                flush(&mut current, &mut out);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut current, &mut out);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut current, &mut out);
                item_open = true;
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    _ => "•".to_string(),
                };
                current = Some((
                    Kind::Item {
                        depth: lists.len().saturating_sub(1),
                        marker: Some(marker),
                    },
                    Vec::new(),
                ));
            }
            Event::End(TagEnd::Item) => {
                flush(&mut current, &mut out);
                item_open = !lists.is_empty() && lists.len() > 1;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut current, &mut out);
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut current, &mut out);
                quote = quote.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut current, &mut out);
                let mermaid = matches!(&kind, CodeBlockKind::Fenced(lang) if lang.trim().eq_ignore_ascii_case("mermaid"));
                code = Some((mermaid, String::new()));
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let url = dest_url.to_string();
                let web = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|p| url.starts_with(p));
                links.push(web.then_some(url));
            }
            Event::End(TagEnd::Link) => {
                links.pop();
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                flush(&mut current, &mut out);
                out.push(Item::Image(Image {
                    src: dest_url.to_string(),
                    width: None,
                    height: None,
                }));
                in_image = true;
            }
            Event::Start(Tag::Table(aligns)) => {
                flush(&mut current, &mut out);
                table = Some((aligns, Vec::new()));
            }
            Event::End(TagEnd::Table) => {
                if let Some((aligns, rows)) = table.take() {
                    out.push(Item::Table { aligns, rows });
                }
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                if let Some((_, rows)) = table.as_mut() {
                    rows.push(Vec::new());
                }
            }
            Event::Start(Tag::TableCell) => {
                if let Some(row) = table.as_mut().and_then(|(_, rows)| rows.last_mut()) {
                    row.push(Vec::new());
                }
            }
            Event::Text(t) => push(&mut current, &mut table, span(&t, false)),
            Event::Code(t) => push(&mut current, &mut table, span(&t, true)),
            Event::SoftBreak => push(&mut current, &mut table, span(" ", false)),
            Event::HardBreak => push(&mut current, &mut table, span("\n", false)),
            Event::TaskListMarker(done) => push(
                &mut current,
                &mut table,
                span(if done { "☑ " } else { "☐ " }, false),
            ),
            Event::Rule => {
                flush(&mut current, &mut out);
                out.push(Item::Rule);
            }
            _ => {}
        }
    }
    flush(&mut current, &mut out);
    out
}

/// The pictures and Mermaid diagrams a slide's Markdown shows.
pub fn sources(md: &str) -> (Vec<String>, Vec<String>) {
    let (mut images, mut diagrams) = (Vec::new(), Vec::new());
    for item in items(md) {
        match item {
            Item::Image(image) => images.push(image.src),
            Item::Diagram(source) => diagrams.push(source),
            _ => {}
        }
    }
    (images, diagrams)
}

/// Markdown as plain text (speaker notes).
pub fn plain(md: &str) -> String {
    let mut out = String::new();
    for item in items(md) {
        if !out.is_empty() {
            out.push('\n');
        }
        match item {
            Item::Text { kind, runs } => {
                if let Kind::Item {
                    marker: Some(m),
                    depth,
                } = kind
                {
                    out.push_str(&"  ".repeat(depth));
                    out.push_str(&m);
                    out.push(' ');
                }
                out.extend(runs.iter().map(|r| r.text.as_str()));
            }
            Item::Code(lines) => out.push_str(&lines.join("\n")),
            Item::Table { rows, .. } => {
                let rows: Vec<String> = rows
                    .iter()
                    .map(|r| {
                        r.iter()
                            .map(|c| c.iter().map(|s| s.text.as_str()).collect::<String>())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    })
                    .collect();
                out.push_str(&rows.join("\n"));
            }
            _ => {}
        }
    }
    out
}

/// Lays out `item` at (`x`, `y`) in width `w`, adding its shapes; returns its height.
#[allow(clippy::too_many_arguments)]
fn item_shapes(
    item: &Item,
    x: f32,
    y: f32,
    w: f32,
    ctx: &Ctx,
    fonts: &mut Fonts,
    pics: &dyn Pictures,
    out: &mut Vec<Shape>,
) -> f32 {
    let look = ctx.look;
    let text = ctx.text;
    let centered = ctx.layout.centered();
    match item {
        Item::Text { kind, runs } => {
            let mut size = text;
            let mut color = look.fg;
            let mut kind = kind.clone();
            // A quote slide: the quote large and plain, the line under it muted and smaller.
            if ctx.layout == Layout::Quote {
                if kind == Kind::Quote {
                    kind = Kind::Body;
                } else if !matches!(kind, Kind::Heading(_)) {
                    color = look.muted;
                    size *= 0.6;
                }
            }
            if ctx.layout == Layout::Cover && !matches!(kind, Kind::Heading(_)) {
                color = look.muted;
            }
            let (bold, line) = match kind {
                Kind::Heading(l) => {
                    size *= [1.75, 1.4, 1.2, 1.05, 1., 1.][(l as usize - 1).min(5)];
                    (true, 1.2)
                }
                _ => (false, LINE),
            };
            if kind == Kind::Quote {
                color = look.muted;
            }
            let spans: Vec<Run> = runs
                .iter()
                .map(|s| Run {
                    text: s.text.clone(),
                    family: if s.code {
                        look.mono.clone()
                    } else {
                        look.font.clone()
                    },
                    spec: FontSpec {
                        mono: s.code,
                        bold: bold || s.bold,
                        italic: s.italic,
                    },
                    size: if s.code { size * 0.88 } else { size },
                    color: if s.link.is_some() { look.accent } else { color },
                    link: s.link.clone(),
                    strike: s.strike,
                    code_bg: s.code.then_some(look.surface),
                })
                .collect();
            let (margin, bullet) = match &kind {
                Kind::Item { depth, marker } => {
                    let margin = (*depth as f32) * size * 1.3 + size * 1.15;
                    let bullet = marker.as_ref().map(|m| Bullet {
                        text: m.clone(),
                        color: look.accent,
                        size: if m == "•" { size } else { size * 0.9 },
                        face: fonts.face(&look.font, FontSpec::default()),
                    });
                    (margin, bullet)
                }
                Kind::Quote => (size * 0.9, None),
                _ => (0., None),
            };
            let align = if centered && !matches!(kind, Kind::Item { .. }) {
                Align::Center
            } else {
                Align::Left
            };
            let p = para(spans, align, margin, bullet, 0., size * line, w, fonts);
            let h = p.height();
            if kind == Kind::Quote {
                out.push(Shape::Rect {
                    x,
                    y,
                    w: (size * 0.12).max(2.),
                    h,
                    fill: Some(look.accent),
                    radius: 1.,
                    stroke: None,
                });
            }
            out.push(Shape::Text(TextBox {
                x,
                y,
                w,
                h,
                paras: vec![p],
                nowrap: false,
            }));
            h
        }
        Item::Code(lines) => code_box(lines, x, y, w, ctx, fonts, out),
        Item::Image(image) => {
            let Some(pic) = pics.find(&image.src) else {
                return 0.;
            };
            picture(
                pic,
                pics.size(pic),
                image.width,
                image.height,
                1.,
                x,
                y,
                w,
                ctx,
                out,
            )
        }
        Item::Diagram(source) => {
            let Some(pic) = pics.diagram(source) else {
                return 0.;
            };
            // Rendered at twice its size.
            picture(pic, pics.size(pic), None, None, 0.5, x, y, w, ctx, out)
        }
        Item::Rule => {
            out.push(Shape::Rect {
                x,
                y: y + text * 0.4,
                w,
                h: 1.5,
                fill: Some(look.border),
                radius: 0.,
                stroke: None,
            });
            text * 0.8
        }
        Item::Table { aligns, rows } => table(aligns, rows, x, y, w, ctx, fonts, out),
    }
}

#[allow(clippy::too_many_arguments)]
fn picture(
    pic: usize,
    (pw, ph): (u32, u32),
    width: Option<Size>,
    height: Option<Size>,
    natural: f32,
    x: f32,
    y: f32,
    w: f32,
    ctx: &Ctx,
    out: &mut Vec<Shape>,
) -> f32 {
    let (pw, ph) = (pw.max(1) as f32, ph.max(1) as f32);
    let len = |s: Size, of: f32| match s {
        Size::Points(p) => p,
        Size::Percent(p) => p * of,
    };
    let max_h = ctx.available * 0.85;
    let (mut iw, mut ih) = match (width, height) {
        (Some(sw), Some(sh)) => (len(sw, W), len(sh, ctx.available)),
        (Some(sw), None) => {
            let iw = len(sw, W);
            (iw, iw * ph / pw)
        }
        (None, Some(sh)) => {
            let ih = len(sh, ctx.available);
            (ih * pw / ph, ih)
        }
        (None, None) => {
            let s = (w / pw)
                .min(max_h / ph)
                .min(if natural < 1. { natural } else { f32::MAX });
            (pw * s, ph * s)
        }
    };
    if iw > w {
        ih *= w / iw;
        iw = w;
    }
    let ix = if ctx.layout.centered() {
        x + (w - iw) / 2.
    } else {
        x
    };
    out.push(Shape::Image {
        x: ix,
        y,
        w: iw,
        h: ih,
        pic,
        crop: [0.; 4],
    });
    ih
}

fn code_box(
    lines: &[String],
    x: f32,
    y: f32,
    w: f32,
    ctx: &Ctx,
    fonts: &mut Fonts,
    out: &mut Vec<Shape>,
) -> f32 {
    let look = ctx.look;
    let mut size = ctx.text * 0.78;
    let face = fonts.face(
        &look.mono,
        FontSpec {
            mono: true,
            ..FontSpec::default()
        },
    );
    let lines: Vec<String> = lines.iter().map(|l| l.replace('\t', "    ")).collect();
    let widest = lines
        .iter()
        .map(|l| fonts.width(face, l, 1.))
        .fold(0., f32::max);
    let (px, py) = (1.1, 0.9);
    // Lines don't wrap: a wide one shrinks the code instead.
    if widest * size + 2. * px * size > w {
        size = (w / (widest + 2. * px)).max(ctx.text * 0.4);
    }
    let line = size * 1.55;
    let paras: Vec<Para> = lines
        .iter()
        .map(|l| {
            let run = Run {
                text: if l.is_empty() { " ".into() } else { l.clone() },
                family: look.mono.clone(),
                spec: FontSpec {
                    mono: true,
                    ..FontSpec::default()
                },
                size,
                color: look.fg,
                link: None,
                strike: false,
                code_bg: None,
            };
            para(vec![run], Align::Left, 0., None, 0., line, f32::MAX, fonts)
        })
        .collect();
    let inner_h = line * paras.len() as f32;
    let h = inner_h + 2. * py * size;
    out.push(Shape::Rect {
        x,
        y,
        w,
        h,
        fill: Some(look.surface),
        radius: size * 0.45,
        stroke: Some((look.border, 1.)),
    });
    out.push(Shape::Text(TextBox {
        x: x + px * size,
        y: y + py * size,
        w: w - 2. * px * size,
        h: inner_h,
        paras,
        nowrap: true,
    }));
    h
}

#[allow(clippy::too_many_arguments)]
fn table(
    aligns: &[Alignment],
    rows: &[Vec<Vec<Span>>],
    x: f32,
    y: f32,
    w: f32,
    ctx: &Ctx,
    fonts: &mut Fonts,
    out: &mut Vec<Shape>,
) -> f32 {
    let look = ctx.look;
    let size = ctx.text * 0.85;
    let pad = size * 0.55;
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return 0.;
    }
    let runs = |cell: &[Span], header: bool| -> Vec<Run> {
        cell.iter()
            .map(|s| Run {
                text: s.text.clone(),
                family: if s.code {
                    look.mono.clone()
                } else {
                    look.font.clone()
                },
                spec: FontSpec {
                    mono: s.code,
                    bold: header || s.bold,
                    italic: s.italic,
                },
                size: if s.code { size * 0.88 } else { size },
                color: if s.link.is_some() {
                    look.accent
                } else {
                    look.fg
                },
                link: s.link.clone(),
                strike: s.strike,
                code_bg: None,
            })
            .collect()
    };
    // Natural column widths, shrunk in proportion when the table is too wide.
    let mut cols = vec![0f32; ncols];
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let p = para(
                runs(cell, r == 0),
                Align::Left,
                0.,
                None,
                0.,
                size * LINE,
                f32::MAX,
                fonts,
            );
            let natural = p
                .lines
                .iter()
                .map(|l| l.pieces.iter().map(|p| p.x + p.width).fold(0., f32::max))
                .fold(0., f32::max);
            cols[c] = cols[c].max(natural + 2. * pad);
        }
    }
    let total: f32 = cols.iter().sum();
    if total > w {
        let min = size * 3.;
        let k = w / total;
        for c in &mut cols {
            *c = (*c * k).max(min);
        }
    }
    let table_w: f32 = cols.iter().sum();
    let tx = if ctx.layout.centered() {
        x + ((w - table_w) / 2.).max(0.)
    } else {
        x
    };
    let mut cells = Vec::new();
    let mut heights = Vec::new();
    let mut cy = y;
    for (r, row) in rows.iter().enumerate() {
        let mut boxes = Vec::new();
        let mut row_h: f32 = size * LINE + 2. * pad;
        let mut cx = tx;
        for (c, &cw) in cols.iter().enumerate() {
            let cell = row.get(c).map(Vec::as_slice).unwrap_or(&[]);
            let align = match aligns.get(c) {
                Some(Alignment::Center) => Align::Center,
                Some(Alignment::Right) => Align::Right,
                _ => Align::Left,
            };
            let p = para(
                runs(cell, r == 0),
                align,
                0.,
                None,
                0.,
                size * LINE,
                cw - 2. * pad,
                fonts,
            );
            row_h = row_h.max(p.height() + 2. * pad);
            boxes.push(TextBox {
                x: cx + pad,
                y: cy + pad,
                w: cw - 2. * pad,
                h: p.height(),
                paras: vec![p],
                nowrap: false,
            });
            cx += cw;
        }
        for b in &mut boxes {
            b.h = row_h - 2. * pad;
        }
        cells.push(boxes);
        heights.push(row_h);
        cy += row_h;
    }
    out.push(Shape::Table(Table {
        x: tx,
        y,
        cols,
        rows: heights,
        cells,
        header: Some(look.surface),
        border: look.border,
        pad,
    }));
    cy - y
}

/// Wraps `runs` into lines `w` wide (`f32::MAX`: never wraps).
#[allow(clippy::too_many_arguments)]
fn para(
    runs: Vec<Run>,
    align: Align,
    margin: f32,
    bullet: Option<Bullet>,
    before: f32,
    line: f32,
    w: f32,
    fonts: &mut Fonts,
) -> Para {
    let avail = (w - margin).max(1.);
    // Words with their trailing spaces, each split by the face that draws it.
    struct Word {
        pieces: Vec<(usize, String, f32, usize)>,
        width: f32,
        trailing: f32,
        newline: bool,
    }
    let mut words: Vec<Word> = Vec::new();
    let mut ascent: f32 = 0.;
    let mut descent: f32 = 0.;
    let mut biggest: f32 = 0.;
    for (ri, run) in runs.iter().enumerate() {
        let face = fonts.face(&run.family, run.spec);
        let f = &fonts.faces[face];
        if run.size >= biggest {
            biggest = run.size;
            ascent = f.ascender;
            descent = f.descender;
        }
        let mut rest = run.text.as_str();
        while !rest.is_empty() {
            if let Some(stripped) = rest.strip_prefix('\n') {
                words.push(Word {
                    pieces: Vec::new(),
                    width: 0.,
                    trailing: 0.,
                    newline: true,
                });
                rest = stripped;
                continue;
            }
            // Up to and including the next run of spaces.
            let word_end = rest.find([' ', '\n']).unwrap_or(rest.len());
            let space_end = word_end
                + rest[word_end..]
                    .find(|c: char| c != ' ')
                    .unwrap_or(rest.len() - word_end);
            let (word, spaces) = (&rest[..word_end], &rest[word_end..space_end]);
            let mut pieces = Vec::new();
            let mut width = 0.;
            for (sf, text) in fonts.segments(face, word) {
                let wd = fonts.width(sf, &text, run.size);
                pieces.push((sf, text, wd, ri));
                width += wd;
            }
            let trailing = fonts.width(face, spaces, run.size);
            if !spaces.is_empty() {
                pieces.push((face, spaces.to_string(), trailing, ri));
            }
            // A word glued to the previous one (no space between runs) moves with it.
            match words.last_mut() {
                Some(last) if last.trailing == 0. && !last.newline && !last.pieces.is_empty() => {
                    last.width += last.trailing + width;
                    last.trailing = trailing;
                    last.pieces.extend(pieces);
                }
                _ => words.push(Word {
                    pieces,
                    width,
                    trailing,
                    newline: false,
                }),
            }
            rest = &rest[space_end..];
        }
    }
    // Greedy line filling; a word wider than the line breaks between characters.
    let mut lines: Vec<(Vec<(usize, String, f32, usize)>, f32)> = vec![(Vec::new(), 0.)];
    for word in words {
        if word.newline {
            lines.push((Vec::new(), 0.));
            continue;
        }
        let (cur, used) = lines.last_mut().unwrap_or_else(|| unreachable!());
        if *used + word.width > avail && !cur.is_empty() {
            lines.push((Vec::new(), 0.));
        }
        let (cur, used) = lines.last_mut().unwrap_or_else(|| unreachable!());
        if word.width > avail && cur.is_empty() {
            for (face, text, _, ri) in word.pieces {
                let size = runs[ri].size;
                for c in text.chars() {
                    let cw = fonts.width(face, &c.to_string(), size);
                    let (cur, used) = lines.last_mut().unwrap_or_else(|| unreachable!());
                    if *used + cw > avail && !cur.is_empty() {
                        lines.push((Vec::new(), 0.));
                    }
                    let (cur, used) = lines.last_mut().unwrap_or_else(|| unreachable!());
                    match cur.last_mut() {
                        Some(last) if last.0 == face && last.3 == ri => {
                            last.1.push(c);
                            last.2 += cw;
                        }
                        _ => cur.push((face, c.to_string(), cw, ri)),
                    }
                    *used += cw;
                }
            }
            continue;
        }
        *used += word.width + word.trailing;
        cur.extend(word.pieces);
    }
    let size = biggest.max(1.);
    let baseline = (line - (ascent - descent) * size) / 2. + ascent * size;
    let lines = lines
        .into_iter()
        .enumerate()
        .map(|(i, (pieces, _))| {
            // Trailing spaces don't count when centering.
            let mut width: f32 = pieces.iter().map(|p| p.2).sum();
            if let Some(last) = pieces.last() {
                let trimmed = last.1.trim_end();
                if trimmed.len() != last.1.len() {
                    let size = runs[last.3].size;
                    width -= fonts.width(last.0, &last.1[trimmed.len()..], size);
                }
            }
            let mut x = margin
                + match align {
                    Align::Left => 0.,
                    _ if avail >= f32::MAX / 2. => 0.,
                    Align::Center => ((avail - width) / 2.).max(0.),
                    Align::Right => (avail - width).max(0.),
                };
            let pieces = pieces
                .into_iter()
                .map(|(face, text, wd, run)| {
                    let p = Piece {
                        x,
                        width: wd,
                        text,
                        face,
                        run,
                    };
                    x += wd;
                    p
                })
                .collect();
            Line {
                baseline: i as f32 * line + baseline,
                pieces,
            }
        })
        .collect();
    Para {
        runs,
        align,
        margin,
        bullet,
        before,
        line,
        lines,
    }
}

/// Where a paragraph's bullet is drawn: its left edge from the box's left, just before the text.
pub fn bullet_x(para: &Para, fonts: &mut Fonts) -> f32 {
    match &para.bullet {
        Some(b) => {
            let width = fonts.width(b.face, &b.text, b.size);
            (para.margin - b.size * 0.55 - width).max(0.)
        }
        None => 0.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_items() {
        let items = items(
            "# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n  1. a\n\n> quoted\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph TD\n```\n",
        );
        let kinds: Vec<String> = items
            .iter()
            .map(|i| match i {
                Item::Text { kind, runs } => format!(
                    "{kind:?}:{}",
                    runs.iter().map(|r| r.text.as_str()).collect::<String>()
                ),
                Item::Table { rows, .. } => format!("table {}", rows.len()),
                Item::Diagram(_) => "diagram".into(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "Heading(1):Title",
                "Body:Some bold and code.",
                "Item { depth: 0, marker: Some(\"•\") }:one",
                "Item { depth: 0, marker: Some(\"•\") }:two",
                "Item { depth: 1, marker: Some(\"1.\") }:a",
                "Quote:quoted",
                "table 2",
                "diagram",
            ]
        );
        let Item::Text { runs, .. } = &items[1] else {
            unreachable!()
        };
        assert!(runs[1].bold && runs[3].code);
    }

    #[test]
    fn notes_as_plain_text() {
        assert_eq!(plain("Say **hi**\n\n- wave"), "Say hi\n• wave");
    }

    #[test]
    fn colors() {
        let half = Rgba([255, 255, 255, 128]);
        assert_eq!(half.over(Rgba::BLACK), Rgba([128, 128, 128, 255]));
        assert_eq!(Rgba([1, 171, 255, 255]).hex(), "01ABFF");
    }
}
