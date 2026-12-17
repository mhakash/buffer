//! Full-window image viewer (Notion-style): click an image or diagram in Markdown to open it
//! over a dark backdrop; click anywhere or press Esc to close. A row of images opens as a
//! gallery: ←/→ (or the side buttons) step through it. Download and Copy (top right) save the
//! image shown or put it on the clipboard. State is a Global so Markdown plugins (which only
//! get `Window`/`App`) can open it; `Workspace` renders it on top.
//!
//! Zoom: pinch, ⌘/Ctrl + scroll, ⌘+ / ⌘− / ⌘0 (or + − 0), the zoom buttons, or a double-click
//! on the image (again: back to fit). Zoomed past the window, drag or scroll to move around.
//! Diagrams re-render at the zoom shown, so they stay sharp.

use std::{sync::Arc, time::Duration};

use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, CursorStyle, Div, FocusHandle, Global,
    Hsla, Image, ImageFormat, ImageSource, ImgResourceLoader, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, PinchEvent, Pixels, Point, Resource, ScrollDelta, ScrollEvent, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, Window, assets::IconName, black, div,
    ease_out_quint, img, prelude::FluentBuilder, px, white,
};

use super::diagram::scale_svg;
use super::download::Download;

/// Space kept between the image and the window edge.
const MARGIN: f32 = 48.;

/// Padding around a diagram on its surface.
const PAD: f32 = 32.;

/// A gallery's thumbnail size, and the room its strip takes below the image.
const THUMB: f32 = 52.;
const STRIP: f32 = THUMB + 40.;

/// How far an image slides in from when stepping through a gallery.
const SLIDE: f32 = 40.;

/// Zoom per button press, key press or scroll notch.
const ZOOM_STEP: f32 = 1.25;
/// Zoom is relative to the fitted size: up to this much, and at least to this share of the
/// natural size (a large photo fits small).
const MAX_ZOOM: f32 = 8.;
const MAX_NATURAL: f32 = 4.;
/// What a double-click zooms to.
const DOUBLE_CLICK_ZOOM: f32 = 2.5;
/// Trackpad scroll (points) per zoom step with ⌘/Ctrl held.
const SCROLL_PER_STEP: f32 = 50.;
/// How far a press moves before it's a drag (its release then doesn't close or zoom).
const DRAG_SLOP: f32 = 3.;

/// Scales a diagram is re-rendered at to stay sharp, and the most device pixels one may take.
const SHARP_SCALES: [f32; 8] = [1., 2., 3., 4., 6., 8., 12., 16.];
const SHARP_PIXELS: f32 = 40e6;
/// GPUI rasterizes SVG at 2× its natural size (`SMOOTH_SVG_SCALE_FACTOR`).
const SVG_RASTER: f32 = 2.;

/// How to frame a diagram: its natural size in points and the opaque surface it's drawn for
/// (its own canvas is transparent). `svg` re-renders it sharp when zoomed; `scale` is the
/// one `source` was rendered at.
#[derive(Clone)]
pub struct Canvas {
    pub size: (f32, f32),
    pub surface: Hsla,
    pub svg: Arc<str>,
    pub scale: f32,
}

/// One image of what's open.
#[derive(Clone)]
pub struct Item {
    pub source: ImageSource,
    /// Diagrams: how to frame it.
    pub canvas: Option<Canvas>,
    /// What its Download button saves (none: no button).
    pub download: Option<Download>,
}

#[derive(Default)]
struct Lightbox {
    /// The images open (empty: closed) and the one shown.
    items: Vec<Item>,
    index: usize,
    /// Whether Download's formats are showing.
    formats_shown: bool,
    /// Copy finished for the image shown: its button shows a check.
    copied: bool,
    /// Bumped per open: the backdrop fades in.
    opened: u64,
    /// Bumped per image shown: it slides in from the side it came from (`dir`).
    generation: u64,
    dir: isize,
    /// The viewer takes focus so keys don't reach the page; `restore` gets it back on close.
    focus: Option<FocusHandle>,
    restore: Option<FocusHandle>,
    /// Zoom over the fitted size (1: fit), and the image center's offset from the stage's.
    zoom: f32,
    pan: (f32, f32),
    /// Left button held over the view: where it went down and the pan then.
    drag: Option<((f32, f32), (f32, f32))>,
    /// The press moved: its release is a drag's end, not a click.
    moved: bool,
    /// Geometry of the last render, for the input handlers.
    frame: Frame,
    /// A diagram re-rendered for the zoom shown: the one wanted, and the last one loaded.
    sharp: Option<Sharp>,
    sharp_shown: Option<Sharp>,
}

impl Global for Lightbox {}

#[derive(Clone, Copy, Default)]
struct Frame {
    /// Stage (window minus a gallery's strip) center and size.
    center: (f32, f32),
    stage: (f32, f32),
    /// Size shown at zoom 1; zero until the image's size is known (no zoom then).
    base: (f32, f32),
    /// Natural size per shown size at zoom 1.
    fit: f32,
    max_zoom: f32,
}

#[derive(Clone)]
struct Sharp {
    scale: f32,
    image: Arc<Image>,
}

impl Lightbox {
    fn shown_size(&self) -> (f32, f32) {
        (self.frame.base.0 * self.zoom, self.frame.base.1 * self.zoom)
    }

    /// Bigger than the stage: dragging and scrolling move it.
    fn pannable(&self) -> bool {
        let (w, h) = self.shown_size();
        w > self.frame.stage.0 + 0.5 || h > self.frame.stage.1 + 0.5
    }

    /// Keeps the image covering the stage on each axis it overflows, centered on the others.
    fn clamp_pan(&mut self) {
        let (w, h) = self.shown_size();
        let limit = |size: f32, stage: f32| ((size - stage) / 2.).max(0.);
        let (x, y) = (limit(w, self.frame.stage.0), limit(h, self.frame.stage.1));
        self.pan = (self.pan.0.clamp(-x, x), self.pan.1.clamp(-y, y));
    }

    /// Zooms to `zoom`, keeping the point under `at` (window coordinates; none: the center) still.
    fn zoom_to(&mut self, zoom: f32, at: Option<(f32, f32)>) {
        let frame = self.frame;
        if frame.max_zoom <= 1. {
            return;
        }
        let zoom = zoom.clamp(1., frame.max_zoom);
        let zoom = if zoom < 1.001 { 1. } else { zoom };
        let (ax, ay) = at.unwrap_or(frame.center);
        let (rx, ry) = (ax - frame.center.0, ay - frame.center.1);
        let k = zoom / self.zoom;
        self.pan = (rx - (rx - self.pan.0) * k, ry - (ry - self.pan.1) * k);
        self.zoom = zoom;
        self.clamp_pan();
    }

    fn reset_zoom(&mut self) {
        self.zoom = 1.;
        self.pan = (0., 0.);
        self.drag = None;
    }
}

fn xy(point: Point<Pixels>) -> (f32, f32) {
    (f32::from(point.x), f32::from(point.y))
}

/// Applies `f` to the viewer's state and repaints.
fn update(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Lightbox)) {
    f(cx.default_global::<Lightbox>());
    window.refresh();
}

/// Shows `source` full-window; a diagram's `canvas` lets it scale up to fill the view.
/// `download` is what its Download button saves (none: no button).
pub fn open(
    source: ImageSource,
    canvas: Option<Canvas>,
    download: Option<Download>,
    window: &mut Window,
    cx: &mut App,
) {
    let item = Item {
        source,
        canvas,
        download,
    };
    open_gallery(vec![item], 0, window, cx);
}

/// Shows `items` full-window starting at `index`; ←/→ step through them.
pub fn open_gallery(items: Vec<Item>, index: usize, window: &mut Window, cx: &mut App) {
    if items.is_empty() {
        return;
    }
    let restore = window.focused(cx);
    let focus = cx.focus_handle();
    let state = cx.default_global::<Lightbox>();
    state.index = index.min(items.len() - 1);
    state.items = items;
    state.restore = restore;
    state.focus = Some(focus.clone());
    state.opened += 1;
    state.dir = 0;
    shown_changed(cx);
    focus.focus(window, cx);
    window.refresh();
}

/// A new image is showing: its own Download/Copy state and zoom, and its entrance animation.
fn shown_changed(cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    state.formats_shown = false;
    state.copied = false;
    state.generation += 1;
    state.reset_zoom();
    release_sharp(cx);
}

/// Drops the diagram re-renders (they can be large).
fn release_sharp(cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    let images = [state.sharp.take(), state.sharp_shown.take()];
    for sharp in images.into_iter().flatten() {
        sharp.image.remove_asset(cx);
    }
}

/// Shows the image `step` away, wrapping around.
fn step(step: isize, window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    let n = state.items.len() as isize;
    if n < 2 {
        return;
    }
    let index = (state.index as isize + step).rem_euclid(n) as usize;
    show(index, step.signum(), window, cx);
}

/// Shows image `index`, sliding in from the `dir` side (0: none).
fn show(index: usize, dir: isize, window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    if index == state.index || index >= state.items.len() {
        return;
    }
    state.index = index;
    state.dir = dir;
    shown_changed(cx);
    window.refresh();
}

fn close(window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    state.items.clear();
    state.focus = None;
    let restore = state.restore.take();
    release_sharp(cx);
    if let Some(handle) = restore {
        handle.focus(window, cx);
    }
    window.refresh();
}

fn is_open(cx: &App) -> bool {
    cx.try_global::<Lightbox>()
        .is_some_and(|state| !state.items.is_empty())
}

/// Root `capture_key_down` handler: while open, Esc closes, ←/→ step through a gallery,
/// + / − / 0 (with or without ⌘/Ctrl) zoom, and no key reaches the page.
pub fn capture_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if !is_open(cx) {
        return;
    }
    cx.stop_propagation();
    match event.keystroke.key.as_str() {
        "escape" => close(window, cx),
        "left" => step(-1, window, cx),
        "right" => step(1, window, cx),
        "=" | "+" => update(window, cx, |s| s.zoom_to(s.zoom * ZOOM_STEP, None)),
        "-" => update(window, cx, |s| s.zoom_to(s.zoom / ZOOM_STEP, None)),
        "0" => update(window, cx, Lightbox::reset_zoom),
        _ => {}
    }
}

/// ⌘/Ctrl + scroll zooms at the pointer; plain scroll moves a zoomed image.
fn on_scroll(event: &ScrollEvent, window: &mut Window, cx: &mut App) {
    let at = xy(event.position);
    let zoom = event.modifiers.control || event.modifiers.platform;
    let delta = event.delta;
    update(window, cx, |s| {
        if zoom {
            let steps = match delta {
                ScrollDelta::Pixels(d) => f32::from(d.y) / SCROLL_PER_STEP,
                ScrollDelta::Lines(d) => d.y,
            };
            s.zoom_to(s.zoom * ZOOM_STEP.powf(steps), Some(at));
        } else {
            let d = delta.pixel_delta(px(SCROLL_PER_STEP));
            s.pan = (s.pan.0 + f32::from(d.x), s.pan.1 + f32::from(d.y));
            s.clamp_pan();
        }
    });
}

fn on_pinch(event: &PinchEvent, window: &mut Window, cx: &mut App) {
    let at = xy(event.position);
    let factor = (1. + event.delta).max(0.1);
    update(window, cx, |s| s.zoom_to(s.zoom * factor, Some(at)));
}

fn on_mouse_down(event: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    state.moved = false;
    state.drag = state.pannable().then(|| (xy(event.position), state.pan));
}

fn on_mouse_move(event: &MouseMoveEvent, window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    let Some((start, pan)) = state.drag else {
        return;
    };
    if event.pressed_button != Some(MouseButton::Left) {
        update(window, cx, |s| s.drag = None);
        return;
    }
    let (x, y) = xy(event.position);
    let (dx, dy) = (x - start.0, y - start.1);
    if !state.moved && dx.hypot(dy) < DRAG_SLOP {
        return;
    }
    update(window, cx, |s| {
        s.moved = true;
        s.pan = (pan.0 + dx, pan.1 + dy);
        s.clamp_pan();
    });
}

fn on_mouse_up(_: &MouseUpEvent, window: &mut Window, cx: &mut App) {
    update(window, cx, |s| s.drag = None);
}

/// A click on the backdrop closes the view, unless it ended a drag.
fn on_backdrop_click(_: &ClickEvent, window: &mut Window, cx: &mut App) {
    if !cx.default_global::<Lightbox>().moved {
        close(window, cx);
    }
}

/// A double-click on the image zooms in at the pointer, or back to fit when zoomed.
fn on_image_click(event: &ClickEvent, window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
    let state = cx.default_global::<Lightbox>();
    if state.moved || event.click_count() != 2 {
        return;
    }
    let at = xy(event.position());
    update(window, cx, |s| {
        if s.zoom > 1. {
            s.reset_zoom();
        } else {
            s.zoom_to(DOUBLE_CLICK_ZOOM, Some(at));
        }
    });
}

fn round_button(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .p_2()
        .rounded_full()
        .hover(|s| s.bg(white().opacity(0.12)))
}

/// The Download button; a click shows the formats beside it, one click on a format saves.
/// Clicks stop here: anywhere else closes the view.
fn render_download(download: Download, shown: bool) -> impl IntoElement {
    let formats = download.formats();
    h_flex()
        .gap_1()
        .items_center()
        .when(shown, |row| {
            row.children(formats.iter().enumerate().map(|(i, &format)| {
                let download = download.clone();
                div()
                    .id(("lightbox-format", i))
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .text_sm()
                    .text_color(white().opacity(0.85))
                    .bg(white().opacity(0.08))
                    .hover(|s| s.bg(white().opacity(0.18)))
                    .child(format.label())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        download.save(format, cx);
                        cx.default_global::<Lightbox>().formats_shown = false;
                        window.refresh();
                    })
            }))
        })
        .child(
            round_button("lightbox-download")
                .child(Icon::new(IconName::Download).text_color(white().opacity(0.85)))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    let state = cx.default_global::<Lightbox>();
                    state.formats_shown = !state.formats_shown;
                    window.refresh();
                }),
        )
}

/// Copies the image (as PNG); a check replaces the icon once it's on the clipboard.
fn render_copy(download: Download, copied: bool, generation: u64) -> impl IntoElement {
    round_button("lightbox-copy")
        .child(
            Icon::new(if copied {
                IconName::Check
            } else {
                IconName::Copy
            })
            .text_color(white().opacity(0.85)),
        )
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            download.copy(cx, move |cx| {
                let state = cx.default_global::<Lightbox>();
                // Still the image that was copied.
                if state.generation == generation && !state.items.is_empty() {
                    state.copied = true;
                    cx.refresh_windows();
                }
            });
        })
}

/// A gallery's previous (`dir` < 0) or next button, centered on its side of the window.
fn render_step(id: &'static str, dir: isize) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .when(dir < 0, |d| d.left(px(8.)))
        .when(dir > 0, |d| d.right(px(8.)))
        .flex()
        .items_center()
        .child(
            round_button(id)
                .child(
                    Icon::new(if dir < 0 {
                        IconName::ChevronLeft
                    } else {
                        IconName::ChevronRight
                    })
                    .text_color(white().opacity(0.85)),
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    step(dir, window, cx);
                }),
        )
}

/// Zoom out, the zoom shown (of the natural size; a click fits it again), zoom in.
fn render_zoom(zoom: f32, frame: Frame) -> impl IntoElement {
    let button = |id: &'static str, icon: IconName, enabled: bool, factor: f32| {
        round_button(id)
            .when(!enabled, |b| b.opacity(0.35))
            .child(Icon::new(icon).text_color(white().opacity(0.85)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                update(window, cx, |s| s.zoom_to(s.zoom * factor, None));
            })
    };
    h_flex()
        .mr_2()
        .items_center()
        .child(button(
            "lightbox-zoom-out",
            IconName::ZoomOut,
            zoom > 1.,
            1. / ZOOM_STEP,
        ))
        .child(
            div()
                .id("lightbox-zoom-level")
                .w(px(56.))
                .py_1()
                .flex()
                .justify_center()
                .rounded_full()
                .text_sm()
                .text_color(white().opacity(0.85))
                .hover(|s| s.bg(white().opacity(0.12)))
                .child(format!("{:.0}%", frame.fit * zoom * 100.))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    update(window, cx, Lightbox::reset_zoom);
                }),
        )
        .child(button(
            "lightbox-zoom-in",
            IconName::ZoomIn,
            zoom < frame.max_zoom,
            ZOOM_STEP,
        ))
}

/// The image's natural size in points, once loaded.
fn natural_size(source: &ImageSource, window: &mut Window, cx: &mut App) -> Option<(f32, f32)> {
    let svg_path = |path: &str| path.to_ascii_lowercase().ends_with(".svg");
    let (data, svg) = match source {
        ImageSource::Resource(resource) => {
            let svg = match resource {
                Resource::Uri(uri) => svg_path(uri.as_ref()),
                Resource::Path(path) => svg_path(&path.to_string_lossy()),
                Resource::Embedded(name) => svg_path(name),
            };
            (
                window.use_asset::<ImgResourceLoader>(resource, cx)?.ok()?,
                svg,
            )
        }
        ImageSource::Render(data) => (data.clone(), false),
        ImageSource::Image(image) => (
            image.clone().use_render_image(window, cx)?,
            image.format() == ImageFormat::Svg,
        ),
        ImageSource::Custom(load) => (load(window, cx)?.ok()?, false),
    };
    let size = data.size(0);
    let raster = if svg { SVG_RASTER } else { 1. };
    let (w, h) = (size.width.0 as f32 / raster, size.height.0 as f32 / raster);
    (w > 0. && h > 0.).then_some((w, h))
}

/// The diagram rendered for `scale` (shown size per natural size), or the closest one loaded.
fn sharp_source(
    canvas: &Canvas,
    scale: f32,
    fallback: &ImageSource,
    window: &mut Window,
    cx: &mut App,
) -> ImageSource {
    let (w, h) = canvas.size;
    let most = (SHARP_PIXELS / (SVG_RASTER * SVG_RASTER * w * h)).sqrt();
    let scales = SHARP_SCALES.iter().copied().filter(|&s| s <= most.max(1.));
    let wanted = scales
        .clone()
        .find(|&s| s >= scale)
        .or_else(|| scales.last())
        .unwrap_or(1.);
    if wanted <= canvas.scale {
        return fallback.clone();
    }
    let state = cx.default_global::<Lightbox>();
    let image = match &state.sharp {
        Some(sharp) if sharp.scale == wanted => sharp.image.clone(),
        _ => {
            let svg = scale_svg(&canvas.svg, canvas.size, wanted);
            let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
            let old = state.sharp.replace(Sharp {
                scale: wanted,
                image: image.clone(),
            });
            // Replaced before it loaded: never shown.
            if let Some(old) = old
                && state
                    .sharp_shown
                    .as_ref()
                    .is_none_or(|s| s.scale != old.scale)
            {
                old.image.remove_asset(cx);
            }
            image
        }
    };
    if image.clone().use_render_image(window, cx).is_some() {
        let state = cx.default_global::<Lightbox>();
        if state.sharp_shown.as_ref().is_none_or(|s| s.scale != wanted) {
            let old = state.sharp_shown.replace(Sharp {
                scale: wanted,
                image: image.clone(),
            });
            if let Some(old) = old {
                old.image.remove_asset(cx);
            }
        }
        return ImageSource::Image(image);
    }
    match &cx.default_global::<Lightbox>().sharp_shown {
        Some(shown) => ImageSource::Image(shown.image.clone()),
        None => fallback.clone(),
    }
}

/// The overlay, or nothing when closed. Render as the last child of the root.
pub fn render(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let state = cx.try_global::<Lightbox>()?;
    let Item {
        source,
        canvas,
        download,
    } = state.items.get(state.index)?.clone();
    let count = state.items.len();
    let focus = state.focus.clone()?;
    let generation = state.generation;
    let strip = if count > 1 { STRIP } else { 0. };

    let view = window.viewport_size();
    let (vw, vh) = (f32::from(view.width), f32::from(view.height));
    let stage = (vw, (vh - strip).max(1.));
    let (max_w, max_h) = ((vw - 2. * MARGIN).max(1.), (stage.1 - 2. * MARGIN).max(1.));
    let mut frame = Frame {
        center: (vw / 2., stage.1 / 2.),
        stage,
        fit: 1.,
        max_zoom: 1.,
        ..Frame::default()
    };
    match &canvas {
        // Diagrams: fit the window, up to 2× their natural size, on their own surface.
        Some(Canvas { size: (w, h), .. }) => {
            frame.fit = ((max_w - 2. * PAD) / w)
                .min((max_h - 2. * PAD) / h)
                .clamp(0.1, 2.);
            frame.base = (w * frame.fit + 2. * PAD, h * frame.fit + 2. * PAD);
        }
        // Images: fit the window, never above their natural size.
        None => {
            if let Some((w, h)) = natural_size(&source, window, cx) {
                frame.fit = (max_w / w).min(max_h / h).min(1.);
                frame.base = (w * frame.fit, h * frame.fit);
            }
        }
    }
    if frame.base.0 > 0. {
        frame.max_zoom = MAX_ZOOM.max(MAX_NATURAL / frame.fit);
    }

    let state = cx.default_global::<Lightbox>();
    state.frame = frame;
    state.zoom = state.zoom.clamp(1., frame.max_zoom);
    state.clamp_pan();
    let (zoom, pan, dir) = (state.zoom, state.pan, state.dir);
    let pannable = state.pannable();
    let dragging = state.drag.is_some() && state.moved;
    let zoomable = frame.max_zoom > 1.;

    let (w, h) = (frame.base.0 * zoom, frame.base.1 * zoom);
    let origin = (
        frame.center.0 + pan.0 - w / 2.,
        frame.center.1 + pan.1 - h / 2.,
    );
    let image = match &canvas {
        Some(canvas) => {
            let source = sharp_source(canvas, frame.fit * zoom, &source, window, cx);
            let (nw, nh) = canvas.size;
            let inner = (nw * frame.fit * zoom, nh * frame.fit * zoom);
            place(
                zoomable_image(
                    div()
                        .id("lightbox-image")
                        .w(px(w))
                        .h(px(h))
                        .p(px(PAD * zoom))
                        .rounded_2xl()
                        .bg(canvas.surface)
                        .child(
                            img(source)
                                .object_fit(ObjectFit::Contain)
                                .w(px(inner.0))
                                .h(px(inner.1)),
                        ),
                    pannable,
                ),
                origin,
                generation,
                dir,
            )
        }
        None if zoomable => place(
            zoomable_image(
                img(source)
                    .object_fit(ObjectFit::Contain)
                    .id("lightbox-image")
                    .w(px(w))
                    .h(px(h))
                    .rounded_lg(),
                pannable,
            ),
            origin,
            generation,
            dir,
        ),
        // Size not known yet: laid out by the overlay's centering, which makes `max_w`/`max_h`
        // hold. Animated itself, not through a wrapper, for the same reason.
        None => slide_in(
            img(source)
                .object_fit(ObjectFit::Contain)
                .max_w(px(max_w))
                .max_h(px(max_h))
                .rounded_lg(),
            generation,
            dir,
        ),
    };
    let state = cx.default_global::<Lightbox>();

    Some(
        div()
            .id("lightbox")
            .track_focus(&focus)
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .pb(px(strip))
            .bg(black().opacity(0.85))
            .cursor(if dragging {
                CursorStyle::ClosedHand
            } else if pannable {
                CursorStyle::OpenHand
            } else {
                CursorStyle::PointingHand
            })
            .on_click(on_backdrop_click)
            .on_scroll(on_scroll)
            .on_pinch(on_pinch)
            .on_mouse_down(MouseButton::Left, on_mouse_down)
            .on_mouse_move(on_mouse_move)
            .on_mouse_up(MouseButton::Left, on_mouse_up)
            // First, so the controls and thumbnails paint over a large image.
            .child(image)
            .child(
                h_flex()
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .gap_1()
                    .p_1()
                    .rounded_full()
                    // Readable over a zoomed image.
                    .bg(black().opacity(0.55))
                    .items_center()
                    .when(zoomable, |d| d.child(render_zoom(zoom, frame)))
                    .children(download.clone().map(|download| {
                        render_download(download, state.formats_shown).into_any_element()
                    }))
                    .children(
                        download.map(|download| render_copy(download, state.copied, generation)),
                    )
                    .child(
                        round_button("lightbox-close")
                            .child(Icon::new(IconName::Close).text_color(white().opacity(0.85)))
                            .on_click(|_, window, cx| {
                                cx.stop_propagation();
                                close(window, cx);
                            }),
                    ),
            )
            .when(count > 1, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(22.))
                        .left(px(24.))
                        .text_sm()
                        .text_color(white().opacity(0.7))
                        .child(format!("{} / {count}", state.index + 1)),
                )
                .child(render_step("lightbox-prev", -1))
                .child(render_step("lightbox-next", 1))
                .child(render_strip(&state.items, state.index))
            })
            .with_animation(
                ("lightbox-in", state.opened),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |el, t| el.opacity(t),
            )
            .into_any_element(),
    )
}

/// The image's own clicks: a double-click zooms; a single one stays (only the backdrop closes).
/// Unzoomed, it shows an arrow rather than the backdrop's pointer.
fn zoomable_image<E>(el: E, pannable: bool) -> E
where
    E: StatefulInteractiveElement + Styled + FluentBuilder,
{
    el.when(!pannable, |el| el.cursor(CursorStyle::Arrow))
        .on_click(on_image_click)
}

/// The image shown at `left`/`top`, fading in and sliding from the `dir` side (0: just fading).
fn place<E: Styled + IntoElement + 'static>(
    el: E,
    (left, top): (f32, f32),
    generation: u64,
    dir: isize,
) -> AnyElement {
    let shift = dir as f32 * SLIDE;
    el.absolute()
        .top(px(top))
        .with_animation(
            ("lightbox-image", generation),
            Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
            move |el, t| el.opacity(t).left(px(left + shift * (1. - t))),
        )
        .into_any_element()
}

/// The image shown, fading in and sliding from the `dir` side (0: just fading).
fn slide_in<E: Styled + IntoElement + 'static>(el: E, generation: u64, dir: isize) -> AnyElement {
    let shift = dir as f32 * SLIDE;
    el.relative()
        .with_animation(
            ("lightbox-image", generation),
            Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
            move |el, t| el.opacity(t).left(px(shift * (1. - t))),
        )
        .into_any_element()
}

/// A gallery's thumbnails along the bottom; the one shown is outlined, a click shows another.
/// They also load every image, so stepping doesn't wait on decoding.
fn render_strip(items: &[Item], shown: usize) -> impl IntoElement {
    h_flex()
        .absolute()
        .bottom(px(16.))
        .left_0()
        .right_0()
        .justify_center()
        .child(
            h_flex()
                .id("lightbox-strip")
                .gap_2()
                .p_2()
                .rounded_xl()
                .bg(white().opacity(0.06))
                .on_click(|_, _, cx| cx.stop_propagation())
                .children(items.iter().enumerate().map(|(i, item)| {
                    let current = i == shown;
                    div()
                        .id(("lightbox-thumb", i))
                        .size(px(THUMB))
                        .flex_none()
                        .rounded_md()
                        .overflow_hidden()
                        .border_2()
                        .border_color(white().opacity(if current { 0.9 } else { 0. }))
                        .opacity(if current { 1. } else { 0.5 })
                        .hover(|s| s.opacity(if current { 1. } else { 0.85 }))
                        .when_some(item.canvas.as_ref(), |d, canvas| d.bg(canvas.surface))
                        .child(
                            img(item.source.clone())
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            let dir = (i as isize - shown as isize).signum();
                            show(i, dir, window, cx);
                        })
                })),
        )
}
