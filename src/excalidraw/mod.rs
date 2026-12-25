//! Excalidraw drawings, viewed natively (Labs → Excalidraw). No GPUI here except the image type
//! a render produces, so all of it runs on background threads and is tested headless.
//!
//! | File | Holds |
//! |---|---|
//! | `model.rs` | The `.excalidraw` JSON, read leniently |
//! | `rough.rs` | rough.js's hand-drawn strokes, seeded per element |
//! | `svg.rs` | A drawing → SVG in scene coordinates (light or Excalidraw's dark mode) |
//! | `color.rs` | CSS colors and the dark-mode filter |
//! | `mod.rs` | [`Drawing`]: the SVG parsed once ([`resvg::usvg::Tree`]); [`Drawing::render`] rasterizes any part of it at any zoom |
//!
//! Rendering is by viewport: the view asks for the rectangle on screen at its zoom and device
//! scale, so panning and zooming never rasterize the whole drawing.

mod color;
mod model;
mod rough;
mod svg;

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, LazyLock},
};

use anyhow::{Context as _, Result};
use gpui_kit::RenderImage;
use resvg::{tiny_skia, usvg};

pub use color::Rgba;
pub use model::File;
pub use svg::Rect;

/// Biggest bitmap one render makes, per side (device pixels).
pub const MAX_RENDER_SIDE: u32 = 8192;

/// Excalidraw's own fonts, bundled (open licences: `assets/fonts/excalidraw/README.md`), so text
/// has the shapes and widths it had in Excalidraw.
const BUNDLED_FONTS: [&[u8]; 6] = [
    include_bytes!("../../assets/fonts/excalidraw/Excalifont.ttf"),
    include_bytes!("../../assets/fonts/excalidraw/Virgil.ttf"),
    include_bytes!("../../assets/fonts/excalidraw/ComicShanns.ttf"),
    include_bytes!("../../assets/fonts/excalidraw/Cascadia.ttf"),
    include_bytes!("../../assets/fonts/excalidraw/Nunito.ttf"),
    include_bytes!("../../assets/fonts/excalidraw/Lilita.ttf"),
];

/// Bundled and system fonts, loaded once (a fraction of a second), on the first drawing.
static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    for font in BUNDLED_FONTS {
        db.load_font_data(font.to_vec());
    }
    db.load_system_fonts();
    if cfg!(target_os = "macos") {
        db.set_sans_serif_family("Helvetica");
        db.set_monospace_family("Menlo");
        db.set_cursive_family("Chalkboard SE");
    } else if cfg!(windows) {
        db.set_sans_serif_family("Arial");
        db.set_monospace_family("Consolas");
        db.set_cursive_family("Segoe Print");
    }
    Arc::new(db)
});

/// Reads a `.excalidraw` file.
pub fn read(path: &Path) -> Result<File> {
    let bytes = std::fs::read(path).with_context(|| format!("couldn't read {}", path.display()))?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<File> {
    let file: File = serde_json::from_slice(bytes).context("not an Excalidraw file")?;
    Ok(file)
}

/// A drawing ready to render: its SVG, parsed.
pub struct Drawing {
    tree: usvg::Tree,
    /// Raster images, decoded once (resvg would decode them on every render), by their data.
    rasters: HashMap<usize, tiny_skia::Pixmap>,
    /// The SVG it was parsed from (for downloads).
    pub svg: String,
    /// What's drawn, in scene units (what fitting frames).
    pub content: Rect,
    /// The SVG's `viewBox`: the content plus a margin.
    view: Rect,
    pub background: Rgba,
    pub elements: usize,
}

/// A part of a drawing rasterized: scene point `origin` is the image's top-left corner and one
/// scene unit is `scale` device pixels.
pub struct Rendered {
    pub image: Arc<RenderImage>,
    pub origin: (f64, f64),
    pub scale: f64,
    /// Device pixels.
    pub size: (u32, u32),
}

impl Drawing {
    /// Draws `file` (light, or Excalidraw's dark mode) and parses the result.
    pub fn new(file: &File, dark: bool) -> Result<Self> {
        let svg = svg::build(file, dark);
        let options = usvg::Options {
            fontdb: FONTS.clone(),
            font_family: if cfg!(windows) { "Arial" } else { "Helvetica" }.into(),
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(&svg.text, &options).context("couldn't draw the file")?;
        let mut rasters = HashMap::new();
        decode_images(tree.root(), &mut rasters);
        Ok(Self {
            tree,
            rasters,
            svg: svg.text,
            content: svg.content,
            view: svg.view,
            background: svg.background,
            elements: svg.elements,
        })
    }

    /// Rasterizes `size` device pixels of the drawing whose top-left is scene point `origin`, at
    /// `scale` device pixels per scene unit.
    pub fn render(&self, origin: (f64, f64), scale: f64, size: (u32, u32)) -> Option<Rendered> {
        let (w, h) = (
            size.0.clamp(1, MAX_RENDER_SIDE),
            size.1.clamp(1, MAX_RENDER_SIDE),
        );
        let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
        let [r, g, b, _] = self.background.bytes();
        pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        let s = scale as f32;
        // The tree's origin is the viewBox's top-left.
        let transform = tiny_skia::Transform::from_row(
            s,
            0.,
            0.,
            s,
            ((self.view.x - origin.0) * scale) as f32,
            ((self.view.y - origin.1) * scale) as f32,
        );
        let root = self.tree.root();
        self.draw(
            root,
            transform,
            transform.pre_concat(root.transform()),
            &mut pixmap.as_mut(),
        );
        let mut data = pixmap.take();
        // tiny-skia: premultiplied RGBA; GPUI: straight BGRA.
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
            let a = px[3];
            if a > 0 && a < 255 {
                let f = 255. / a as f32;
                for c in &mut px[..3] {
                    *c = (*c as f32 * f).min(255.) as u8;
                }
            }
        }
        let buffer = image::RgbaImage::from_raw(w, h, data)?;
        Some(Rendered {
            image: Arc::new(RenderImage::new([image::Frame::new(buffer)])),
            origin,
            scale,
            size: (w, h),
        })
    }
}

impl Drawing {
    /// Draws `group`'s children, skipping those off the pixmap. Groups holding images are
    /// entered and their images drawn here: raster ones from [`Self::rasters`], vector ones
    /// straight onto the pixmap (resvg decodes the first on every render and gives the second a
    /// pixmap-sized layer each). Everything else goes to resvg whole. `canvas` maps the tree's
    /// coordinates to pixels; `at` is the transform `group`'s children are drawn with.
    fn draw(
        &self,
        group: &usvg::Group,
        canvas: tiny_skia::Transform,
        at: tiny_skia::Transform,
        pixmap: &mut tiny_skia::PixmapMut,
    ) {
        let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
        for node in group.children() {
            let bounds = node.abs_layer_bounding_box();
            let off = bounds
                .and_then(|b| b.transform(canvas))
                .is_some_and(|b| b.right() < 0. || b.bottom() < 0. || b.left() > w || b.top() > h);
            if off {
                continue;
            }
            match node {
                usvg::Node::Group(g) if !g.should_isolate() && has_image(g) => {
                    self.draw(g, canvas, at.pre_concat(g.transform()), pixmap)
                }
                usvg::Node::Image(image) if image.is_visible() => match image.kind() {
                    usvg::ImageKind::SVG(tree) => resvg::render(tree, at, pixmap),
                    usvg::ImageKind::PNG(data)
                    | usvg::ImageKind::JPEG(data)
                    | usvg::ImageKind::GIF(data)
                    | usvg::ImageKind::WEBP(data) => {
                        if let Some(raster) = self.rasters.get(&(Arc::as_ptr(data) as usize)) {
                            draw_raster(raster, at, pixmap);
                        }
                    }
                },
                _ => {
                    if let Some(b) = bounds {
                        // resvg places a node at its bounds' origin; undo that.
                        resvg::render_node(node, at.pre_translate(b.x(), b.y()), pixmap);
                    }
                }
            }
        }
    }
}

fn has_image(group: &usvg::Group) -> bool {
    group.children().iter().any(|node| match node {
        usvg::Node::Image(_) => true,
        usvg::Node::Group(g) => has_image(g),
        _ => false,
    })
}

fn decode_images(group: &usvg::Group, out: &mut HashMap<usize, tiny_skia::Pixmap>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => decode_images(g, out),
            usvg::Node::Image(image) => {
                let data = match image.kind() {
                    usvg::ImageKind::PNG(d)
                    | usvg::ImageKind::JPEG(d)
                    | usvg::ImageKind::GIF(d)
                    | usvg::ImageKind::WEBP(d) => d,
                    usvg::ImageKind::SVG(_) => continue,
                };
                let key = Arc::as_ptr(data) as usize;
                if out.contains_key(&key) {
                    continue;
                }
                if let Some(pixmap) = decode_raster(data) {
                    out.insert(key, pixmap);
                }
            }
            _ => {}
        }
    }
}

fn decode_raster(data: &[u8]) -> Option<tiny_skia::Pixmap> {
    let rgba = image::load_from_memory(data).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut bytes = rgba.into_raw();
    // tiny-skia wants premultiplied alpha.
    for px in bytes.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    tiny_skia::Pixmap::from_vec(bytes, tiny_skia::IntSize::from_wh(w, h)?)
}

/// What resvg does for a raster image, from the decoded pixels.
fn draw_raster(
    raster: &tiny_skia::Pixmap,
    at: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    let Some(rect) =
        tiny_skia::Rect::from_xywh(0., 0., raster.width() as f32, raster.height() as f32)
    else {
        return;
    };
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            raster.as_ref(),
            tiny_skia::SpreadMode::Pad,
            tiny_skia::FilterQuality::Bicubic,
            1.,
            tiny_skia::Transform::default(),
        ),
        ..tiny_skia::Paint::default()
    };
    pixmap.fill_rect(rect, &paint, at, None);
}

/// Whether `path` names a drawing this viewer opens.
pub fn is_drawing(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("excalidraw"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{"type":"excalidraw","elements":[
        {"type":"rectangle","x":0,"y":0,"width":100,"height":100,"strokeColor":"#e03131",
         "backgroundColor":"#e03131","fillStyle":"solid","roughness":0,"strokeWidth":1},
        {"type":"text","x":0,"y":120,"width":200,"height":25,"text":"Label","fontSize":20}
    ],"appState":{"viewBackgroundColor":"#ffffff"}}"##;

    fn pixel(r: &Rendered, x: u32, y: u32) -> [u8; 4] {
        let bytes = r.image.as_bytes(0).unwrap();
        let i = ((y * r.size.0 + x) * 4) as usize;
        // BGRA → RGBA.
        [bytes[i + 2], bytes[i + 1], bytes[i], bytes[i + 3]]
    }

    #[test]
    fn renders_the_viewport_asked_for() {
        let drawing = Drawing::new(&parse(SAMPLE.as_bytes()).unwrap(), false).unwrap();
        assert_eq!(drawing.elements, 2);
        assert!(drawing.content.x <= 0. && drawing.content.w >= 100.);
        // Scene (0,0)–(100,100) at 1:1 from (-50,-50): the square fills 50..150.
        let r = drawing.render((-50., -50.), 1., (200, 200)).unwrap();
        assert_eq!(r.size, (200, 200));
        assert_eq!(pixel(&r, 100, 100), [0xe0, 0x31, 0x31, 255]);
        assert_eq!(pixel(&r, 10, 10), [255, 255, 255, 255]);
        // Twice the scale from the square's center: all square.
        let r = drawing.render((50., 50.), 2., (40, 40)).unwrap();
        assert_eq!(pixel(&r, 20, 20), [0xe0, 0x31, 0x31, 255]);
        // Dark mode: dark canvas.
        let dark = Drawing::new(&parse(SAMPLE.as_bytes()).unwrap(), true).unwrap();
        let r = dark.render((-50., -50.), 1., (20, 20)).unwrap();
        assert_eq!(pixel(&r, 5, 5), [0x12, 0x12, 0x12, 255]);
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"not json").is_err());
        assert!(is_drawing(Path::new("a/b.Excalidraw")));
        assert!(!is_drawing(Path::new("a/b.excalidraw.png")));
    }

    #[test]
    fn excalidraw_fonts_are_bundled() {
        let families: Vec<String> = FONTS
            .faces()
            .flat_map(|f| f.families.iter().map(|(name, _)| name.clone()))
            .collect();
        for name in [
            "Excalifont",
            "Virgil",
            "Comic Shanns",
            "Cascadia Code",
            "Nunito",
            "Lilita One",
        ] {
            assert!(families.iter().any(|f| f == name), "{name} missing");
        }
    }
}
