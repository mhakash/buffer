//! Full-window image viewer (Notion-style): click an image or diagram in Markdown to open it
//! over a dark backdrop; click anywhere or press Esc to close. Download and Copy (top right)
//! save it or put it on the clipboard. State is a Global so Markdown
//! plugins (which only get `Window`/`App`) can open it; `Workspace` renders it on top.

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

/// How to frame a diagram: its natural size in points and the opaque surface it's drawn for
/// (its own canvas is transparent).
#[derive(Clone, Copy)]
pub struct Canvas {
    pub size: (f32, f32),
    pub surface: Hsla,
}

#[derive(Default)]
struct Lightbox {
    /// The image, plus its canvas for diagrams.
    open: Option<(ImageSource, Option<Canvas>)>,
    /// What "Download" saves, and whether its formats are showing.
    download: Option<Download>,
    formats_shown: bool,
    /// Copy finished for the image shown: its button shows a check.
    copied: bool,
    /// Bumped per open so the entrance animation replays.
    generation: u64,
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
    let restore = window.focused(cx);
    let focus = cx.focus_handle();
    let state = cx.default_global::<Lightbox>();
    state.open = Some((source, canvas));
    state.download = download;
    state.formats_shown = false;
    state.copied = false;
    state.generation += 1;
    state.restore = restore;
    state.focus = Some(focus.clone());
    focus.focus(window, cx);
    window.refresh();
}

fn close(window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<Lightbox>();
    state.open = None;
    state.download = None;
    state.focus = None;
    if let Some(handle) = state.restore.take() {
        handle.focus(window, cx);
    }
    window.refresh();
}

fn is_open(cx: &App) -> bool {
    cx.try_global::<Lightbox>()
        .is_some_and(|state| state.open.is_some())
}

/// Root `capture_key_down` handler: while open, Esc closes and no key reaches the page.
pub fn capture_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if !is_open(cx) {
        return;
    }
    cx.stop_propagation();
    if event.keystroke.key == "escape" {
        close(window, cx);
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
                if state.generation == generation && state.open.is_some() {
                    state.copied = true;
                    cx.refresh_windows();
                }
            });
        })
}

/// The overlay, or nothing when closed. Render as the last child of the root.
pub fn render(window: &Window, cx: &App) -> Option<AnyElement> {
    let state = cx.try_global::<Lightbox>()?;
    let (source, canvas) = state.open.clone()?;
    let focus = state.focus.clone()?;
    let generation = state.generation;

    let view = window.viewport_size();
    let (max_w, max_h) = (
        (f32::from(view.width) - 2. * MARGIN).max(1.),
        (f32::from(view.height) - 2. * MARGIN).max(1.),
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
            div()
                .p(px(PAD))
                .rounded_2xl()
                .bg(surface)
                .child(image.w(px(w * scale)).h(px(h * scale)))
                .into_any_element()
        }
        None => image
            .max_w(px(max_w))
            .max_h(px(max_h))
            .rounded_lg()
            .into_any_element(),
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
            .bg(black().opacity(0.85))
            .cursor_pointer()
            .on_click(|_, window, cx| close(window, cx))
            .child(
                h_flex()
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .gap_1()
                    .items_center()
                    .children(state.download.clone().map(|download| {
                        render_download(download, state.formats_shown).into_any_element()
                    }))
                    .children(
                        state
                            .download
                            .clone()
                            .map(|download| render_copy(download, state.copied, generation)),
                    )
                    .child(
                        round_button("lightbox-close")
                            .child(Icon::new(IconName::Close).text_color(white().opacity(0.85))),
                    ),
            )
            .child(image)
            .with_animation(
                ("lightbox-in", generation),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |el, t| el.opacity(t),
            )
            .into_any_element(),
    )
}
