//! Laid-out slides as a PDF: one page per slide, vector shapes, text in the system fonts
//! (subset and embedded, so it stays selectable), links clickable, a bookmark per slide (or, for
//! a document, per heading, nested by level).

use std::collections::HashMap;

use krilla::{
    Document,
    action::LinkAction,
    annotation::{Annotation, LinkAnnotation, Target},
    color::rgb,
    destination::XyzDestination,
    geom::{Path, PathBuilder, Point, Rect, Size, Transform},
    image::Image,
    metadata::Metadata,
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::{Fill, Stroke},
    text::{Font, TextDirection},
};

use super::{
    fonts::Fonts,
    layout::{Mark, Page, Para, Pic, Rgba, Shape, Table, TextBox, bullet_x},
};

/// PDF points per canvas unit: a 1280-wide slide is 960 pt (13.33 in), as PowerPoint's.
const PT: f32 = 0.75;

/// `slides`: one bookmark per page; else one per heading ([`Page::marks`]).
pub fn write(
    title: &str,
    pages: &[Page],
    slides: bool,
    fonts: &mut Fonts,
    pics: &[Pic],
) -> anyhow::Result<Vec<u8>> {
    let mut doc = Document::new();
    doc.set_metadata(Metadata::new().title(title.to_string()));
    let mut cache = Cache::default();
    let mut outline = Outline::new();
    for (n, page) in pages.iter().enumerate() {
        let settings = PageSettings::from_wh(page.w * PT, page.h * PT)
            .ok_or_else(|| anyhow::anyhow!("bad page size"))?;
        let mut pdf_page = doc.start_page_with(settings);
        let mut links = Vec::new();
        {
            let mut s = pdf_page.surface();
            s.push_transform(&Transform::from_scale(PT, PT));
            fill(&mut s, page.bg);
            if let Some(path) = rect(0., 0., page.w, page.h, 0.) {
                s.draw_path(&path);
            }
            for shape in &page.shapes {
                draw(&mut s, shape, fonts, pics, &mut cache, &mut links);
            }
            s.pop();
            s.finish();
        }
        for (r, url) in links {
            pdf_page.add_annotation(Annotation::new_link(
                LinkAnnotation::new(r, Target::Action(LinkAction::new(url).into())),
                None,
            ));
        }
        pdf_page.finish();
        if !slides {
            continue;
        }
        let label = page
            .title
            .clone()
            .unwrap_or_else(|| format!("Slide {}", n + 1));
        outline.push_child(OutlineNode::new(
            label,
            XyzDestination::new(n, Point::from_xy(0., 0.)),
        ));
    }
    if !slides {
        let marks: Vec<(usize, &Mark)> = pages
            .iter()
            .enumerate()
            .flat_map(|(n, p)| p.marks.iter().map(move |m| (n, m)))
            .collect();
        for node in headings(&marks) {
            outline.push_child(node);
        }
    }
    doc.set_outline(outline);
    doc.finish()
        .map_err(|e| anyhow::anyhow!("couldn't write the PDF: {e:?}"))
}

/// Bookmarks for headings in order, each holding the deeper ones after it.
fn headings(marks: &[(usize, &Mark)]) -> Vec<OutlineNode> {
    let mut nodes = Vec::new();
    let mut i = 0;
    while i < marks.len() {
        let (page, mark) = marks[i];
        let end = marks[i + 1..]
            .iter()
            .position(|(_, m)| m.level <= mark.level)
            .map_or(marks.len(), |p| i + 1 + p);
        let mut node = OutlineNode::new(
            mark.title.clone(),
            XyzDestination::new(page, Point::from_xy(0., mark.y * PT)),
        );
        for child in headings(&marks[i + 1..end]) {
            node.push_child(child);
        }
        nodes.push(node);
        i = end;
    }
    nodes
}

#[derive(Default)]
struct Cache {
    fonts: HashMap<usize, Font>,
    images: HashMap<(usize, [u32; 4]), Option<Image>>,
}

fn color(c: Rgba) -> rgb::Color {
    let [r, g, b, _] = c.0;
    rgb::Color::new(r, g, b)
}

fn fill(s: &mut krilla::surface::Surface, c: Rgba) {
    s.set_stroke(None);
    s.set_fill(Some(Fill {
        paint: color(c).into(),
        opacity: NormalizedF32::new(c.alpha()).unwrap_or(NormalizedF32::ONE),
        ..Fill::default()
    }));
}

fn rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0. || h <= 0. {
        return None;
    }
    let r = radius.min(w / 2.).min(h / 2.).max(0.);
    let mut pb = PathBuilder::new();
    if r <= 0. {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    // Quarter circles as cubics.
    let k = r * 0.5523;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw(
    s: &mut krilla::surface::Surface,
    shape: &Shape,
    fonts: &mut Fonts,
    pics: &[Pic],
    cache: &mut Cache,
    links: &mut Vec<(Rect, String)>,
) {
    match shape {
        Shape::Rect {
            x,
            y,
            w,
            h,
            fill: f,
            radius,
            stroke,
        } => {
            let Some(path) = rect(*x, *y, *w, *h, *radius) else {
                return;
            };
            if let Some(f) = f {
                fill(s, *f);
                s.draw_path(&path);
            }
            if let Some((c, width)) = stroke {
                s.set_fill(None);
                s.set_stroke(Some(Stroke {
                    paint: color(*c).into(),
                    width: *width,
                    opacity: NormalizedF32::new(c.alpha()).unwrap_or(NormalizedF32::ONE),
                    ..Stroke::default()
                }));
                s.draw_path(&path);
                s.set_stroke(None);
            }
        }
        Shape::Text(tb) => text(s, tb, fonts, cache, links),
        Shape::Image {
            x,
            y,
            w,
            h,
            pic,
            crop,
        } => {
            let key = (*pic, crop.map(|c| (c * 10_000.) as u32));
            let image = cache
                .images
                .entry(key)
                .or_insert_with(|| image(&pics[*pic], *crop))
                .clone();
            let (Some(image), Some(size)) = (image, Size::from_wh(*w, *h)) else {
                return;
            };
            s.push_transform(&Transform::from_translate(*x, *y));
            s.draw_image(image, size);
            s.pop();
        }
        Shape::Table(t) => table(s, t, fonts, cache, links),
    }
}

/// A picture as PDF image: JPEG and PNG embedded as they are unless cropped.
fn image(pic: &Pic, crop: [f32; 4]) -> Option<Image> {
    let whole = crop.iter().all(|c| *c <= 0.);
    if whole {
        let data = || krilla::Data::from(pic.bytes.clone());
        match pic.ext {
            "jpeg" => return Image::from_jpeg(data(), true).ok(),
            "png" => return Image::from_png(data(), true).ok(),
            _ => {}
        }
    }
    let mut img = image::load_from_memory(&pic.bytes).ok()?;
    if !whole {
        let (w, h) = (img.width() as f32, img.height() as f32);
        let x0 = (crop[0] * w) as u32;
        let y0 = (crop[1] * h) as u32;
        let cw = ((1. - crop[0] - crop[2]) * w).max(1.) as u32;
        let ch = ((1. - crop[1] - crop[3]) * h).max(1.) as u32;
        img = img.crop_imm(x0, y0, cw, ch);
    }
    // Plenty for a full-screen slide; keeps files small.
    if img.width() > 3200 {
        img = img.resize(3200, u32::MAX, image::imageops::FilterType::Lanczos3);
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(Image::from_rgba8(rgba.into_raw(), w, h))
}

fn font(fonts: &Fonts, cache: &mut Cache, face: usize) -> Option<Font> {
    if let Some(f) = cache.fonts.get(&face) {
        return Some(f.clone());
    }
    let f = &fonts.faces[face];
    let font = Font::new(krilla::Data::from(f.data.clone()), f.index)?;
    cache.fonts.insert(face, font.clone());
    Some(font)
}

fn text(
    s: &mut krilla::surface::Surface,
    tb: &TextBox,
    fonts: &mut Fonts,
    cache: &mut Cache,
    links: &mut Vec<(Rect, String)>,
) {
    let mut top = tb.y;
    for para in &tb.paras {
        top += para.before;
        paragraph(s, tb.x, top, para, fonts, cache, links);
        top += para.lines.len() as f32 * para.line;
    }
}

fn paragraph(
    s: &mut krilla::surface::Surface,
    x: f32,
    top: f32,
    para: &Para,
    fonts: &mut Fonts,
    cache: &mut Cache,
    links: &mut Vec<(Rect, String)>,
) {
    if let (Some(b), Some(first)) = (&para.bullet, para.lines.first()) {
        let bx = x + bullet_x(para, fonts);
        if let Some(f) = font(fonts, cache, b.face) {
            fill(s, b.color);
            s.draw_text(
                Point::from_xy(bx, top + first.baseline),
                f,
                b.size,
                &b.text,
                false,
                TextDirection::Auto,
            );
        }
    }
    for line in &para.lines {
        let base = top + line.baseline;
        // Inline code backgrounds first, one per stretch of a run, so text sits on top.
        let mut i = 0;
        while i < line.pieces.len() {
            let run = &para.runs[line.pieces[i].run];
            let mut j = i;
            while j + 1 < line.pieces.len() && line.pieces[j + 1].run == line.pieces[i].run {
                j += 1;
            }
            if let Some(bg) = run.code_bg {
                let start = line.pieces[i].x;
                let last = &line.pieces[j];
                let end = last.x + fonts.width(last.face, last.text.trim_end(), run.size);
                if let Some(path) = rect(
                    x + start - run.size * 0.2,
                    base - run.size * 0.95,
                    end - start + run.size * 0.4,
                    run.size * 1.25,
                    run.size * 0.25,
                ) {
                    fill(s, bg);
                    s.draw_path(&path);
                }
            }
            i = j + 1;
        }
        for piece in &line.pieces {
            let run = &para.runs[piece.run];
            let px = x + piece.x;
            let Some(f) = font(fonts, cache, piece.face) else {
                continue;
            };
            fill(s, run.color);
            s.draw_text(
                Point::from_xy(px, base),
                f,
                run.size,
                &piece.text,
                false,
                TextDirection::Auto,
            );
            let visible = fonts.width(piece.face, piece.text.trim_end(), run.size);
            let rule = |s: &mut krilla::surface::Surface, y: f32| {
                if let Some(path) = rect(px, y, visible, (run.size * 0.06).max(0.8), 0.) {
                    fill(s, run.color);
                    s.draw_path(&path);
                }
            };
            if run.strike {
                rule(s, base - run.size * 0.3);
            }
            if let Some(url) = &run.link {
                rule(s, base + run.size * 0.12);
                if let Some(r) = Rect::from_xywh(
                    px * PT,
                    (base - run.size) * PT,
                    visible * PT,
                    run.size * 1.3 * PT,
                ) {
                    links.push((r, url.clone()));
                }
            }
        }
    }
}

fn table(
    s: &mut krilla::surface::Surface,
    t: &Table,
    fonts: &mut Fonts,
    cache: &mut Cache,
    links: &mut Vec<(Rect, String)>,
) {
    let w: f32 = t.cols.iter().sum();
    let h: f32 = t.rows.iter().sum();
    let radius = t.pad * 0.6;
    if let (Some(header), Some(first)) = (t.header, t.rows.first()) {
        // Rounded at the top only: a rounded rect, its lower half squared off.
        if let Some(path) = rect(t.x, t.y, w, *first, radius) {
            fill(s, header);
            s.draw_path(&path);
        }
        if let Some(path) = rect(t.x, t.y + first / 2., w, first / 2., 0.) {
            s.draw_path(&path);
        }
    }
    let stroke = Stroke {
        paint: color(t.border).into(),
        width: 1.,
        ..Stroke::default()
    };
    s.set_fill(None);
    s.set_stroke(Some(stroke));
    if let Some(path) = rect(t.x, t.y, w, h, radius) {
        s.draw_path(&path);
    }
    let mut pb = PathBuilder::new();
    let mut y = t.y;
    for row in &t.rows[..t.rows.len().saturating_sub(1)] {
        y += row;
        pb.move_to(t.x, y);
        pb.line_to(t.x + w, y);
    }
    let mut x = t.x;
    for col in &t.cols[..t.cols.len().saturating_sub(1)] {
        x += col;
        pb.move_to(x, t.y);
        pb.line_to(x, t.y + h);
    }
    if let Some(path) = pb.finish() {
        s.draw_path(&path);
    }
    s.set_stroke(None);
    for cell in t.cells.iter().flatten() {
        text(s, cell, fonts, cache, links);
    }
}
