//! Saving an image shown in a note (a file, a URL, pasted bytes or a diagram) where the user
//! picks, in the format they pick: SVG stays SVG, bitmaps convert between PNG, JPG and WebP.
//! Also copying it to the clipboard.

use std::{io::Cursor, path::Path, sync::Arc};

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, ClipboardItem, Image, ImageFormat, ImageSource, Resource, SMOOTH_SVG_SCALE_FACTOR,
    SvgRenderer,
};
use image::{DynamicImage, ImageFormat as Encoding, RgbaImage, codecs::jpeg::JpegEncoder};

/// One menu item per file type `download` saves as.
pub fn download_items(menu: PopupMenu, download: &Download) -> PopupMenu {
    download.formats().iter().fold(menu, |menu, &format| {
        let download = download.clone();
        menu.item(
            PopupMenuItem::new(format.label()).on_click(move |_, _, cx| download.save(format, cx)),
        )
    })
}

/// A file type an image downloads as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadFormat {
    Svg,
    Png,
    Jpg,
    Webp,
}

use DownloadFormat::*;

impl DownloadFormat {
    pub fn label(self) -> &'static str {
        match self {
            Svg => "SVG",
            Png => "PNG",
            Jpg => "JPG",
            Webp => "WebP",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Svg => "svg",
            Png => "png",
            Jpg => "jpg",
            Webp => "webp",
        }
    }
}

/// Pixels per point when an SVG becomes a bitmap.
const SVG_SCALE: f32 = 2.;
/// Remote images larger than this aren't fetched.
const MAX_FETCH: u64 = 25 * 1024 * 1024;

#[derive(Clone)]
enum Origin {
    Path(Arc<Path>),
    Url(String),
    Bytes(Arc<Image>),
}

/// An image that can be saved, and the file name the save dialog suggests (without extension).
#[derive(Clone)]
pub struct Download {
    origin: Origin,
    stem: String,
}

impl Download {
    /// What an `img` shows; `None` for sources with no bytes to save.
    pub fn of(source: &ImageSource) -> Option<Self> {
        let (origin, name) = match source {
            ImageSource::Resource(Resource::Path(path)) => (
                Origin::Path(path.clone()),
                path.file_name()?.to_string_lossy().into_owned(),
            ),
            ImageSource::Resource(Resource::Uri(uri)) => {
                let name = without_query(uri).rsplit('/').next().unwrap_or_default();
                (
                    Origin::Url(uri.to_string()),
                    crate::files::percent_decode(name),
                )
            }
            ImageSource::Image(image) => (Origin::Bytes(image.clone()), String::new()),
            _ => return None,
        };
        let stem = Path::new(&name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "image".into());
        Some(Self { origin, stem })
    }

    /// An SVG document, e.g. a diagram.
    pub fn svg(svg: String, stem: &str) -> Self {
        Self {
            origin: Origin::Bytes(Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                svg.into_bytes(),
            ))),
            stem: stem.into(),
        }
    }

    /// The image's bytes, as stored (blocks: may fetch a URL).
    pub fn bytes(&self) -> anyhow::Result<Vec<u8>> {
        self.origin.load()
    }

    /// SVG only for SVGs: a bitmap can't become one.
    pub fn formats(&self) -> &'static [DownloadFormat] {
        let svg = match &self.origin {
            Origin::Bytes(image) => image.format == ImageFormat::Svg,
            Origin::Path(path) => svg_name(&path.to_string_lossy()),
            Origin::Url(url) => svg_name(without_query(url)),
        };
        if svg {
            &[Svg, Png, Jpg, Webp]
        } else {
            &[Png, Jpg, Webp]
        }
    }

    /// Asks where to save it (in Downloads by default), then writes it as `format`.
    pub fn save(&self, format: DownloadFormat, cx: &mut App) {
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let name = format!("{}.{}", self.stem, format.extension());
        let path = cx.prompt_for_new_path(&dir, Some(&name));
        let origin = self.origin.clone();
        let renderer = cx.svg_renderer();
        cx.spawn(async move |cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let bytes = cx
                .background_executor()
                .spawn(async move { origin.load() })
                .await;
            let written = bytes
                .and_then(|bytes| encode(&bytes, format, &renderer))
                .and_then(|out| Ok(std::fs::write(&path, out)?));
            if let Err(err) = written {
                eprintln!("couldn't save {}: {err:#}", path.display());
            }
        })
        .detach();
    }
}

impl Download {
    /// Puts it on the clipboard as a PNG (what apps take on paste), then runs `done`.
    pub fn copy(&self, cx: &mut App, done: impl FnOnce(&mut App) + 'static) {
        let origin = self.origin.clone();
        let renderer = cx.svg_renderer();
        cx.spawn(async move |cx| {
            let bytes = cx
                .background_executor()
                .spawn(async move { origin.load() })
                .await
                .and_then(|bytes| encode(&bytes, Png, &renderer));
            match bytes {
                Ok(png) => cx.update(|cx| {
                    let image = Image::from_bytes(ImageFormat::Png, png);
                    cx.write_to_clipboard(ClipboardItem::new_image(&image));
                    done(cx);
                }),
                Err(err) => eprintln!("couldn't copy the image: {err:#}"),
            }
        })
        .detach();
    }
}

impl Origin {
    fn load(&self) -> anyhow::Result<Vec<u8>> {
        Ok(match self {
            Origin::Path(path) => std::fs::read(path)?,
            Origin::Url(url) => ureq::get(url)
                .call()?
                .body_mut()
                .with_config()
                .limit(MAX_FETCH)
                .read_to_vec()?,
            Origin::Bytes(image) => image.bytes.clone(),
        })
    }
}

fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn svg_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

fn is_svg(bytes: &[u8]) -> bool {
    image::guess_format(bytes).is_err()
        && String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).contains("<svg")
}

/// `bytes` (any image) as `format`. SVGs are drawn by GPUI's renderer, with the fonts shown on
/// screen; a bitmap already in `format` is kept byte for byte.
pub(super) fn encode(
    bytes: &[u8],
    format: DownloadFormat,
    renderer: &SvgRenderer,
) -> anyhow::Result<Vec<u8>> {
    let svg = is_svg(bytes);
    if format == Svg {
        anyhow::ensure!(svg, "only an SVG saves as SVG");
        return Ok(bytes.to_vec());
    }
    let encoding = match format {
        Jpg => Encoding::Jpeg,
        Webp => Encoding::WebP,
        _ => Encoding::Png,
    };
    let image = if svg {
        rasterize(bytes, renderer)?
    } else if image::guess_format(bytes).ok() == Some(encoding) {
        return Ok(bytes.to_vec());
    } else {
        image::load_from_memory(bytes)?.to_rgba8()
    };
    let mut out = Cursor::new(Vec::new());
    match format {
        // The default quality (75) smears thin lines and text.
        Jpg => JpegEncoder::new_with_quality(&mut out, 92).encode_image(&on_white(&image))?,
        _ => DynamicImage::ImageRgba8(image).write_to(&mut out, encoding)?,
    }
    Ok(out.into_inner())
}

fn rasterize(svg: &[u8], renderer: &SvgRenderer) -> anyhow::Result<RgbaImage> {
    let parsed = renderer.parse_svg(svg)?;
    let frame = renderer.render_parsed(&parsed, SVG_SCALE / SMOOTH_SVG_SCALE_FACTOR)?;
    let size = frame.size(0);
    // GPUI hands back straight-alpha BGRA.
    let mut pixels = frame.as_bytes(0).unwrap_or_default().to_vec();
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)
        .ok_or_else(|| anyhow::anyhow!("the renderer returned no pixels"))
}

/// JPEG has no alpha: transparent parts go white rather than black.
fn on_white(image: &RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        let blend = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renderer() -> SvgRenderer {
        SvgRenderer::new(Arc::new(super::super::Assets))
    }

    fn near(p: &image::Rgb<u8>, want: [u8; 3]) -> bool {
        p.0.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12)
    }

    #[test]
    fn svg_saves_in_every_format() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\">\
                   <rect width=\"20\" height=\"20\" fill=\"#ff0000\"/></svg>";
        let download = Download::svg(svg.into(), "diagram");
        assert_eq!(download.formats(), &[Svg, Png, Jpg, Webp]);
        for &format in download.formats() {
            let bytes = encode(svg.as_bytes(), format, &renderer()).unwrap();
            if format == Svg {
                assert_eq!(bytes, svg.as_bytes());
                continue;
            }
            let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
            assert_eq!(image.dimensions(), (80, 40), "{format:?}");
            assert!(near(image.get_pixel(10, 20), [255, 0, 0]), "{format:?}");
        }
        // The transparent half: white in a JPEG.
        let jpg = encode(svg.as_bytes(), Jpg, &renderer()).unwrap();
        let jpg = image::load_from_memory(&jpg).unwrap().to_rgb8();
        assert!(near(jpg.get_pixel(70, 20), [255, 255, 255]));
    }

    #[test]
    fn bitmaps_convert_but_never_to_svg() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 2, image::Rgba([0, 0, 255, 255])))
            .write_to(&mut png, Encoding::Png)
            .unwrap();
        let png = png.into_inner();
        let source = ImageSource::Resource(Resource::Path(Path::new("/x/Photo 1.png").into()));
        let download = Download::of(&source).unwrap();
        assert_eq!(download.stem, "Photo 1");
        assert_eq!(download.formats(), &[Png, Jpg, Webp]);
        assert_eq!(encode(&png, Png, &renderer()).unwrap(), png);
        assert!(encode(&png, Svg, &renderer()).is_err());
        for format in [Jpg, Webp] {
            let out = encode(&png, format, &renderer()).unwrap();
            let image = image::load_from_memory(&out).unwrap().to_rgb8();
            assert_eq!(image.dimensions(), (4, 2));
            assert!(near(image.get_pixel(1, 1), [0, 0, 255]), "{format:?}");
        }
    }

    #[test]
    fn names_and_svg_from_urls() {
        let source =
            ImageSource::Resource(Resource::Uri("https://x.io/a/My%20chart.svg?v=2".into()));
        let download = Download::of(&source).unwrap();
        assert_eq!(download.stem, "My chart");
        assert_eq!(download.formats()[0], Svg);
    }
}
