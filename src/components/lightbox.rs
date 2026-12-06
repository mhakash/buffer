//! Full-window image viewer (Notion-style): click an image or diagram in Markdown to open it
//! over a dark backdrop; click anywhere or press Esc to close. A row of images opens as a
//! gallery: ←/→ (or the side buttons) step through it. Download and Copy (top right) save the
//! image shown or put it on the clipboard. State is a Global so Markdown plugins (which only
//! get `Window`/`App`) can open it; `Workspace` renders it on top.

use std::time::Duration;

use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Div, FocusHandle, Global, Hsla, ImageSource,
    InteractiveElement, IntoElement, KeyDownEvent, ObjectFit, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, Window, assets::IconName, black, div,
    ease_out_quint, img, prelude::FluentBuilder as _, px, white,
};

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

/// How to frame a diagram: its natural size in points and the opaque surface it's drawn for
/// (its own canvas is transparent).
#[derive(Clone, Copy)]
pub struct Canvas {
    pub size: (f32, f32),
    pub surface: Hsla,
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
}

impl Global for Lightbox {}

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
    shown_changed(state);
    focus.focus(window, cx);
    window.refresh();
}

/// A new image is showing: its own Download/Copy state, and its entrance animation.
fn shown_changed(state: &mut Lightbox) {
    state.formats_shown = false;
    state.copied = false;
    state.generation += 1;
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
    shown_changed(state);
    window.refresh();
}

fn close(window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    state.items.clear();
    state.focus = None;
    if let Some(handle) = state.restore.take() {
        handle.focus(window, cx);
    }
    window.refresh();
}

fn is_open(cx: &App) -> bool {
    cx.try_global::<Lightbox>()
        .is_some_and(|state| !state.items.is_empty())
}

/// Root `capture_key_down` handler: while open, Esc closes, ←/→ step through a gallery, and
/// no key reaches the page.
pub fn capture_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if !is_open(cx) {
        return;
    }
    cx.stop_propagation();
    match event.keystroke.key.as_str() {
        "escape" => close(window, cx),
        "left" => step(-1, window, cx),
        "right" => step(1, window, cx),
        _ => {}
    }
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

/// The overlay, or nothing when closed. Render as the last child of the root.
pub fn render(window: &Window, cx: &App) -> Option<AnyElement> {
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
    let (max_w, max_h) = (
        (f32::from(view.width) - 2. * MARGIN).max(1.),
        (f32::from(view.height) - 2. * MARGIN - strip).max(1.),
    );
    let image = img(source).object_fit(ObjectFit::Contain);
    let image = match canvas {
        // Diagrams: fit the window, up to 2× their natural size, on their own surface.
        Some(Canvas {
            size: (w, h),
            surface,
        }) => {
            let scale = ((max_w - 2. * PAD) / w)
                .min((max_h - 2. * PAD) / h)
                .clamp(0.1, 2.);
            slide_in(
                div()
                    .p(px(PAD))
                    .rounded_2xl()
                    .bg(surface)
                    .child(image.w(px(w * scale)).h(px(h * scale))),
                generation,
                state.dir,
            )
        }
        // Animated itself, not through a wrapper: the overlay's centering is what makes
        // `max_w`/`max_h` hold.
        None => slide_in(
            image.max_w(px(max_w)).max_h(px(max_h)).rounded_lg(),
            generation,
            state.dir,
        ),
    };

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
            .cursor_pointer()
            .on_click(|_, window, cx| close(window, cx))
            // First, so the controls and thumbnails paint over a large image.
            .child(image)
            .child(
                h_flex()
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .gap_1()
                    .items_center()
                    .children(download.clone().map(|download| {
                        render_download(download, state.formats_shown).into_any_element()
                    }))
                    .children(
                        download.map(|download| render_copy(download, state.copied, generation)),
                    )
                    .child(
                        round_button("lightbox-close")
                            .child(Icon::new(IconName::Close).text_color(white().opacity(0.85))),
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
                        .when_some(item.canvas, |d, canvas| d.bg(canvas.surface))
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
