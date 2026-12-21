//! Exporting a note's slides as PDF or PowerPoint, or the note itself as a PDF document. What needs the app (the deck, its colors,
//! where its pictures are, Mermaid diagrams drawn) is gathered on the main thread into a
//! [`Job`]; loading pictures, laying out and writing run in the background.

mod fonts;
mod layout;
mod pdf;
mod pptx;
mod zip;

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    App, Entity, Hsla, Window,
    component::{ActiveTheme, WindowExt},
};

use self::layout::{Look, Pic, Pictures, Rgba};
use super::{
    BlockKind, Deck,
    show::{deck_of, deck_theme, slide_colors},
    theme::Colors,
};
use crate::{
    components::{Download, diagram_png, resolve_image},
    notes::{NoteId, NoteStore, title_of},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The slides.
    Pdf,
    /// The slides.
    Pptx,
    /// The note as a document (A4 pages), not as slides.
    Document,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Pdf | Format::Document => "pdf",
            Format::Pptx => "pptx",
        }
    }
}

/// Everything an export needs from the app.
pub struct Job {
    title: String,
    deck: Deck,
    looks: Vec<Look>,
    /// The note's Markdown after its title, and the look it's printed in, for a document.
    body: String,
    paper: Look,
    images: Vec<(String, Download)>,
    diagrams: Vec<(String, Vec<u8>)>,
}

impl Job {
    pub fn new(note: NoteId, store: &NoteStore, cx: &App) -> Self {
        let text = store.read(note);
        let deck = deck_of(store, note, &text);
        let theme = deck_theme(&deck, cx);
        let looks = (0..deck.slides.len())
            .map(|ix| look(&slide_colors(&deck, ix, theme, cx)))
            .collect();
        let body = crate::notes::split(&text).content.to_string();
        // Pictures and diagrams of both the slides and the document.
        let (mut srcs, mut sources) = layout::sources(&body);
        for slide in deck.slides.iter().filter(|s| !s.hidden) {
            srcs.extend(slide.image.as_ref().map(|i| i.src.clone()));
            for block in slide.blocks() {
                match &block.kind {
                    BlockKind::Image(image) => srcs.push(image.src.clone()),
                    BlockKind::Markdown { text, .. } => {
                        let (images, diagrams) = layout::sources(text);
                        srcs.extend(images);
                        sources.extend(diagrams);
                    }
                    BlockKind::Code(_) => {}
                }
            }
        }
        srcs.sort();
        srcs.dedup();
        sources.sort();
        sources.dedup();
        let diagrams = sources
            .into_iter()
            .filter_map(|source| diagram_png(&source, cx).map(|png| (source, png)))
            .collect();
        let dir = NoteStore::dir();
        let images = srcs
            .into_iter()
            .filter_map(|src| {
                let download = Download::of(&resolve_image(&src.clone().into(), &dir))?;
                Some((src, download))
            })
            .collect();
        Self {
            title: title_of(&text),
            deck,
            looks,
            body,
            paper: paper(cx),
            images,
            diagrams,
        }
    }

    /// A file name for the export.
    pub fn file_name(&self, format: Format) -> String {
        let stem: String = self
            .title
            .chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c })
            .collect();
        let stem = stem.trim();
        let stem = match (stem.is_empty(), format) {
            (false, _) => stem,
            (true, Format::Document) => "Note",
            (true, _) => "Slides",
        };
        format!("{stem}.{}", format.extension())
    }

    /// The file's bytes (slow: loads fonts and pictures).
    pub fn run(self, format: Format) -> anyhow::Result<Vec<u8>> {
        let document = format == Format::Document;
        let (title, pages, mut fonts, pics) = self.lay_out(document)?;
        match format {
            Format::Pdf => pdf::write(&title, &pages, true, &mut fonts, &pics),
            Format::Document => pdf::write(&title, &pages, false, &mut fonts, &pics),
            Format::Pptx => pptx::write(&title, &pages, &mut fonts, &pics),
        }
    }

    fn lay_out(
        self,
        document: bool,
    ) -> anyhow::Result<(String, Vec<layout::Page>, fonts::Fonts, Vec<Pic>)> {
        let mut loaded = Loaded::default();
        for (src, download) in &self.images {
            // A picture that can't be read is left out, as on screen.
            if let Some(pic) = download.bytes().ok().and_then(pic) {
                loaded.by_src.insert(src.clone(), loaded.pics.len());
                loaded.pics.push(pic);
            }
        }
        for (source, png) in self.diagrams {
            if let Some(pic) = pic(png) {
                loaded.diagrams.insert(source, loaded.pics.len());
                loaded.pics.push(pic);
            }
        }
        let mut fonts = fonts::Fonts::system();
        let pages = if document {
            layout::document::pages(&self.title, &self.body, &self.paper, &mut fonts, &loaded)
        } else {
            layout::pages(&self.deck, &self.looks, &mut fonts, &loaded)
        };
        anyhow::ensure!(!pages.is_empty(), "the note has nothing to export");
        Ok((self.title, pages, fonts, loaded.pics))
    }
}

#[derive(Default)]
struct Loaded {
    pics: Vec<Pic>,
    by_src: HashMap<String, usize>,
    diagrams: HashMap<String, usize>,
}

impl Pictures for Loaded {
    fn find(&self, src: &str) -> Option<usize> {
        self.by_src.get(src).copied()
    }

    fn size(&self, pic: usize) -> (u32, u32) {
        (self.pics[pic].width, self.pics[pic].height)
    }

    fn diagram(&self, source: &str) -> Option<usize> {
        self.diagrams.get(source).copied()
    }
}

/// A picture's bytes, kept as is when PowerPoint takes them (PNG, JPEG, GIF), else as PNG.
fn pic(bytes: Vec<u8>) -> Option<Pic> {
    let format = image::guess_format(&bytes).ok()?;
    let ext = match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpeg",
        image::ImageFormat::Gif => "gif",
        _ => {
            let img = image::load_from_memory(&bytes).ok()?;
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).ok()?;
            return pic(out.into_inner());
        }
    };
    let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    Some(Pic {
        bytes,
        width,
        height,
        ext,
    })
}

fn rgba(c: Hsla) -> Rgba {
    let c = c.to_rgb();
    let u = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    Rgba([u(c.r), u(c.g), u(c.b), u(c.a)])
}

/// The slide's colors made opaque against its background (black under a dimmed picture).
fn look(colors: &Colors) -> Look {
    let bg = rgba(colors.bg);
    let base = if bg.alpha() < 0.5 {
        Rgba::BLACK
    } else {
        bg.over(Rgba::BLACK)
    };
    let solid = |c: Hsla| rgba(c).over(base);
    Look {
        bg,
        fg: solid(colors.fg),
        muted: solid(colors.muted),
        accent: solid(colors.accent),
        surface: solid(colors.surface),
        border: solid(colors.border),
        font: colors.font.to_string(),
        mono: colors.mono.to_string(),
    }
}

/// Print colors (dark on white) in the app's fonts, whatever the app's theme.
fn paper(cx: &App) -> Look {
    let theme = cx.theme();
    let gray = |v: u8| Rgba([v, v, v, 255]);
    Look {
        bg: gray(255),
        fg: Rgba([0x1f, 0x23, 0x28, 255]),
        muted: Rgba([0x59, 0x63, 0x6e, 255]),
        accent: Rgba([0x09, 0x69, 0xda, 255]),
        surface: Rgba([0xf3, 0xf4, 0xf6, 255]),
        border: Rgba([0xd1, 0xd9, 0xe0, 255]),
        font: theme.font_family.to_string(),
        mono: theme.mono_font_family.to_string(),
    }
}

/// Asks where to save note `note`'s slides as `format`, then writes them, saying when done.
pub fn export(
    note: NoteId,
    store: &Entity<NoteStore>,
    format: Format,
    window: &mut Window,
    cx: &mut App,
) {
    let job = Job::new(note, store.read(cx), cx);
    let dir: PathBuf = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    let path = cx.prompt_for_new_path(&dir, Some(&job.file_name(format)));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let written = cx
                .background_executor()
                .spawn({
                    let path = path.clone();
                    async move {
                        let bytes = job.run(format)?;
                        std::fs::write(&path, bytes)?;
                        anyhow::Ok(())
                    }
                })
                .await;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let message = match written {
                Ok(()) => format!("Exported {name}"),
                Err(err) if format == Format::Document => {
                    format!("Couldn't export the note: {err:#}")
                }
                Err(err) => format!("Couldn't export the slides: {err:#}"),
            };
            let _ = cx.update(|window, cx| window.push_notification(message, cx));
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn night() -> Look {
        Look {
            bg: Rgba([0x11, 0x11, 0x11, 255]),
            fg: Rgba([0xee, 0xee, 0xee, 255]),
            muted: Rgba([0x99, 0x99, 0x99, 255]),
            accent: Rgba([0xe7, 0xad, 0x52, 255]),
            surface: Rgba([0x22, 0x22, 0x22, 255]),
            border: Rgba([0x33, 0x33, 0x33, 255]),
            font: ".SystemUIFont".into(),
            mono: "Menlo".into(),
        }
    }

    fn job(title: &str, md: &str) -> Job {
        let deck = crate::slides::parse(title, md, []);
        let looks = vec![night(); deck.slides.len()];
        let dir = std::env::temp_dir();
        let mut images = Vec::new();
        for slide in &deck.slides {
            let mut srcs: Vec<String> = slide.image.iter().map(|i| i.src.clone()).collect();
            for block in slide.blocks() {
                match &block.kind {
                    BlockKind::Image(i) => srcs.push(i.src.clone()),
                    BlockKind::Markdown { text, .. } => srcs.extend(layout::sources(text).0),
                    _ => {}
                }
            }
            for src in srcs {
                if let Some(d) = Download::of(&resolve_image(&src.clone().into(), &dir)) {
                    images.push((src, d));
                }
            }
        }
        Job {
            title: title.into(),
            body: md.into(),
            paper: Look {
                bg: Rgba([255, 255, 255, 255]),
                fg: Rgba([0x1f, 0x23, 0x28, 255]),
                muted: Rgba([0x59, 0x63, 0x6e, 255]),
                accent: Rgba([0x09, 0x69, 0xda, 255]),
                surface: Rgba([0xf3, 0xf4, 0xf6, 255]),
                border: Rgba([0xd1, 0xd9, 0xe0, 255]),
                ..night()
            },
            deck,
            looks,
            images,
            diagrams: Vec::new(),
        }
    }

    const DECK: &str = "## Agenda\n\n+ One **bold** item\n+ A [link](https://example.com) and `code`\n\nNote: say hi & wave\n\n---\n\n## Table\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n---\n\n```rust\nfn main() {}\n```\n";

    #[test]
    fn writes_document_pdf() {
        let pdf = job("Doc", DECK).run(Format::Document).unwrap();
        assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);
    }

    #[test]
    fn writes_pdf() {
        let pdf = job("Deck <1>", DECK).run(Format::Pdf).unwrap();
        assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);
    }

    #[test]
    fn writes_pptx_that_unzips_to_well_formed_xml() {
        let pptx = job("Deck <1>", DECK).run(Format::Pptx).unwrap();
        let dir = std::env::temp_dir().join(format!("buffer-pptx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.pptx");
        std::fs::write(&file, pptx).unwrap();
        let unzipped = std::process::Command::new("unzip")
            .args(["-q", "-o"])
            .arg(&file)
            .arg("-d")
            .arg(&dir)
            .status();
        if !unzipped.is_ok_and(|s| s.success()) {
            return;
        }
        let slide = std::fs::read_to_string(dir.join("ppt/slides/slide2.xml")).unwrap();
        assert!(slide.contains("One ") && slide.contains("<a:buChar"));
        assert!(slide.contains("hlinkClick"));
        let notes = std::fs::read_to_string(dir.join("ppt/notesSlides/notesSlide2.xml")).unwrap();
        assert!(notes.contains("say hi &amp; wave"));
        let table = std::fs::read_to_string(dir.join("ppt/slides/slide3.xml")).unwrap();
        assert!(table.contains("<a:tbl>"));
        let mut xmls = Vec::new();
        let mut stack = vec![dir.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "xml" || x == "rels") {
                    xmls.push(p);
                }
            }
        }
        if let Ok(out) = std::process::Command::new("xmllint")
            .arg("--noout")
            .args(&xmls)
            .output()
        {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `BUFFER_SLIDES_SAMPLE=deck.md BUFFER_SLIDES_OUT=dir cargo test export_sample -- --ignored`
    #[test]
    #[ignore]
    fn export_sample() {
        let md = std::fs::read_to_string(std::env::var("BUFFER_SLIDES_SAMPLE").unwrap()).unwrap();
        let out = PathBuf::from(std::env::var("BUFFER_SLIDES_OUT").unwrap());
        let parts = crate::notes::split(&md);
        for format in [Format::Pdf, Format::Pptx, Format::Document] {
            let mut j = job(&title_of(&md), parts.content);
            j.title = title_of(&md);
            let bytes = j.run(format).unwrap();
            let name = match format {
                Format::Document => "document.pdf".to_string(),
                _ => format!("sample.{}", format.extension()),
            };
            std::fs::write(out.join(name), bytes).unwrap();
        }
        // One PowerPoint file per slide: Quick Look previews only a file's first slide.
        let (title, pages, mut fonts, pics) =
            job(&title_of(&md), parts.content).lay_out(false).unwrap();
        for (n, page) in pages.into_iter().enumerate() {
            let bytes = pptx::write(&title, &[page], &mut fonts, &pics).unwrap();
            std::fs::write(out.join(format!("slide-{:02}.pptx", n + 1)), bytes).unwrap();
        }
    }
}
