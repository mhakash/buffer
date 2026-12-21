//! Drawing slides. A slide is laid out at 1280 points wide (height from the deck's aspect) and
//! scaled to the width it is drawn at, so the audience view, the console's previews and the
//! overview all show the same slide. Blocks past the current build step keep their space but
//! stay invisible; the one just revealed fades up. A slide too full for its height shrinks its
//! text (`Show::fits`, measured after layout).

use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Bounds, CursorStyle, Div, Entity, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement, PathBuilder, Pixels, Point, Styled,
    StyledImage, StyledText, WeakEntity, canvas, div, ease_out_quint, img, point,
    prelude::FluentBuilder, px, relative, rgb,
};

use gpui_kit::component::highlighter::SyntaxColors;

use super::{
    Block, BlockKind, Code, Gap, Image, Layout, Side, Size, Transition,
    show::{Blank, Show},
    theme::Colors,
};
use crate::{
    components::{resolve_image, surface_markdown_view},
    notes::NoteStore,
};

/// Layout width of every slide.
pub const W: f32 = 1280.;
/// Body text size on a default slide.
const TEXT: f32 = 28.;
const PAD_X: f32 = 80.;
const PAD_TOP: f32 = 64.;
const PAD_BOTTOM: f32 = 64.;
/// The smallest a slide's text shrinks to fit (share of its size).
const MIN_FIT: f32 = 0.4;
/// Every build step shown, without code highlights (overview, thumbnails).
pub const BUILT: usize = usize::MAX;
const INK: u32 = 0xe5484d;

/// How to draw one slide.
pub struct Frame {
    pub width: f32,
    /// Build step shown; [`BUILT`]: all of it.
    pub step: usize,
    /// Keeps each place's Markdown state apart (`slide`, `next`, `thumb`, …).
    pub id: &'static str,
    pub radius: f32,
    /// The just-revealed block fades up.
    pub animate: bool,
    /// Draw the pen's ink and the laser pointer.
    pub marks: bool,
    /// Records where the slide is drawn (for the pointer).
    pub bounds: Option<Rc<Cell<Bounds<Pixels>>>>,
}

impl Frame {
    pub fn thumb(width: f32, id: &'static str) -> Self {
        Self {
            width,
            step: BUILT,
            id,
            radius: 6.,
            animate: false,
            marks: false,
            bounds: None,
        }
    }
}

/// Slide height for a deck of aspect `aspect`, at layout width.
pub fn height(aspect: f32) -> f32 {
    W / aspect
}

/// Slide `ix` drawn per `frame`.
pub fn slide(show: &Show, entity: &WeakEntity<Show>, ix: usize, frame: Frame, cx: &App) -> Div {
    let deck = &show.deck;
    let slide = &deck.slides[ix];
    let colors = show.colors(ix, cx);
    let s = frame.width / W;
    let h = height(deck.settings.aspect) * s;
    let fit = show.fits.get(&ix).copied().unwrap_or(1.);
    let scale = match slide.layout {
        Layout::Cover => 1.2,
        Layout::Section => 1.45,
        Layout::Statement => 1.8,
        Layout::Quote => 1.35,
        _ => 1.,
    };
    let text = TEXT * s * fit * scale;
    let centered = slide.layout.centered();
    let side = slide.image.as_ref().filter(|i| i.side != Side::Full);
    let content_w = frame.width * side.map_or(1., |i| 1. - i.share);
    let (pad_top, pad_bottom) = if centered || slide.layout == Layout::Section {
        (PAD_BOTTOM * s, PAD_BOTTOM * s)
    } else {
        (PAD_TOP * s, PAD_BOTTOM * s)
    };
    let available = h - pad_top - pad_bottom;
    let ctx = Ctx {
        ix,
        id: frame.id,
        step: frame.step,
        text,
        s,
        available,
        syntax: crate::components::syntax::colors(colors.dark, cx),
        colors: colors.clone(),
        layout: slide.layout,
        animate: frame.animate && show.dir > 0.,
    };

    let mut blocks_ix = 0;
    let mut render_blocks = |blocks: &[Block]| -> Vec<AnyElement> {
        blocks
            .iter()
            .map(|b| {
                let el = block(b, blocks_ix, &ctx);
                blocks_ix += 1;
                el
            })
            .collect()
    };
    let header = render_blocks(&slide.header);
    let total: f32 = slide
        .columns
        .iter()
        .map(|c| c.weight)
        .sum::<f32>()
        .max(0.001);
    let columns: Vec<AnyElement> = slide
        .columns
        .iter()
        .map(|c| {
            v_stack()
                .flex_basis(relative(c.weight / total))
                .flex_shrink(1.)
                .min_w_0()
                .children(render_blocks(&c.blocks))
                .into_any_element()
        })
        .collect();

    // Too tall for the slide: shrink its text (once laid out) until it fits.
    let measure = {
        let entity = entity.clone();
        canvas(
            |bounds, _, _| f32::from(bounds.size.height),
            move |_, content, _, cx| {
                if content <= available + 1. || fit <= MIN_FIT + 0.001 {
                    return;
                }
                let next = (fit * available / content * 0.97).max(MIN_FIT);
                let entity = entity.clone();
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |show, cx| show.set_fit(ix, next, cx));
                });
            },
        )
        .absolute()
        .inset_0()
    };
    let has_columns = !columns.is_empty();
    let content = v_stack()
        .relative()
        .flex_none()
        .w_full()
        .text_size(px(text))
        .line_height(relative(1.35))
        .font_family(colors.font.clone())
        .text_color(colors.fg)
        .when(centered, |c| c.items_center().text_center())
        .when(slide.layout == Layout::Section, |c| {
            c.child(
                div()
                    .w(px(72. * s))
                    .h(px(6. * s))
                    .mb(px(28. * s))
                    .rounded(px(3. * s))
                    .bg(colors.accent),
            )
        })
        .when(slide.layout == Layout::Quote, |c| {
            c.child(
                div()
                    .h(px(70. * s))
                    .text_size(px(150. * s))
                    .line_height(px(150. * s))
                    .font_family("Georgia")
                    .text_color(colors.accent.opacity(0.55))
                    .child("\u{201C}"),
            )
        })
        .children(header)
        .when(has_columns, |c| {
            c.child(
                div()
                    .flex()
                    .w_full()
                    .items_start()
                    .gap(px(48. * s))
                    .mt(px(if slide.header.is_empty() {
                        0.
                    } else {
                        text * 0.8
                    }))
                    .children(columns),
            )
        })
        .child(measure);

    let body = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .when(centered || slide.layout == Layout::Section, |d| {
            d.justify_center()
        })
        .when(centered, |d| d.items_center())
        .px(px(PAD_X * s * if side.is_some() { 0.75 } else { 1. }))
        .pt(px(pad_top))
        .pb(px(pad_bottom))
        .w(px(content_w))
        .child(content);

    let dir = NoteStore::dir();
    let picture = |src: &str, contain: bool| {
        img(resolve_image(&src.to_string().into(), &dir))
            .size_full()
            .object_fit(if contain {
                ObjectFit::Contain
            } else {
                ObjectFit::Cover
            })
    };

    let show_numbers = deck.settings.numbers && slide.numbers != Some(false);
    let numbered = show_numbers && slide.layout != Layout::Cover;
    let footer = slide
        .footer
        .clone()
        .or_else(|| deck.settings.footer.clone())
        .filter(|f| !f.is_empty() && slide.layout != Layout::Cover);
    let small = 14. * s;

    let mut root = div()
        .relative()
        .flex_none()
        .w(px(frame.width))
        .h(px(h))
        .overflow_hidden()
        .rounded(px(frame.radius))
        .bg(colors.bg)
        .text_color(colors.fg)
        .flex();
    if let Some(image) = &slide.image {
        match image.side {
            Side::Full => {
                root = root
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(picture(&image.src, image.contain)),
                    )
                    .when(image.dim, |r| {
                        r.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(gpui_kit::black().opacity(0.5)),
                        )
                    })
                    .child(body);
            }
            Side::Left | Side::Right => {
                let panel = div()
                    .flex_none()
                    .w(px(frame.width * image.share))
                    .h_full()
                    .relative()
                    .child(picture(&image.src, image.contain))
                    .when(image.dim, |r| {
                        r.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(gpui_kit::black().opacity(0.35)),
                        )
                    });
                root = if image.side == Side::Left {
                    root.child(panel).child(body)
                } else {
                    root.child(body).child(panel)
                };
            }
        }
    } else {
        root = root.child(body);
    }
    root = root
        .when_some(footer, |r, footer| {
            r.child(
                div()
                    .absolute()
                    .left(px(PAD_X * s))
                    .bottom(px(24. * s))
                    .max_w(px(frame.width * 0.6))
                    .truncate()
                    .text_size(px(small))
                    .font_family(colors.font.clone())
                    .text_color(colors.muted)
                    .child(footer),
            )
        })
        .when(numbered, |r| {
            r.child(
                div()
                    .absolute()
                    .right(px(PAD_X * s * 0.5))
                    .bottom(px(24. * s))
                    .text_size(px(small))
                    .font_family(colors.font.clone())
                    .font_features(crate::components::fx::tabular())
                    .text_color(colors.muted)
                    .child(format!("{}", ix + 1)),
            )
        });
    if frame.marks {
        let strokes = show.ink.get(&ix).cloned().unwrap_or_default();
        let (w, hh) = (frame.width, h);
        root = root.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = |p: (f32, f32)| {
                        point(
                            bounds.origin.x + px(p.0 * w),
                            bounds.origin.y + px(p.1 * hh),
                        )
                    };
                    for stroke in &strokes {
                        let mut path = PathBuilder::stroke(px((4. * s).max(2.)));
                        let Some(first) = stroke.first() else {
                            continue;
                        };
                        path.move_to(at(*first));
                        if stroke.len() == 1 {
                            path.line_to(at((first.0 + 0.0005, first.1)));
                        }
                        for p in &stroke[1..] {
                            path.line_to(at(*p));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(INK));
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
        if show.laser
            && let Some((x, y)) = show.pointer
        {
            let d = (18. * s).max(10.);
            root = root.child(
                div()
                    .absolute()
                    .left(px(x * w - d / 2.))
                    .top(px(y * hh - d / 2.))
                    .size(px(d))
                    .rounded_full()
                    .bg(rgb(INK))
                    .border_2()
                    .border_color(gpui_kit::white().opacity(0.7)),
            );
        }
    }
    if let Some(cell) = frame.bounds {
        root = root.child(
            canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        );
    }
    root
}

struct Ctx {
    ix: usize,
    id: &'static str,
    step: usize,
    text: f32,
    s: f32,
    available: f32,
    colors: Colors,
    /// Code colors for the slide theme's light or dark background.
    syntax: SyntaxColors,
    layout: Layout,
    animate: bool,
}

fn v_stack() -> Div {
    div().flex().flex_col()
}

fn block(b: &Block, n: usize, ctx: &Ctx) -> AnyElement {
    let text = ctx.text;
    let gap = match b.gap {
        Gap::None => 0.,
        Gap::Item => 0.3,
        Gap::Heading => 0.5,
        Gap::Paragraph => 0.8,
    } * text;
    let mut key = DefaultHasher::new();
    (ctx.ix, n).hash(&mut key);
    let id = (ctx.id, key.finish());
    let inner: AnyElement = match &b.kind {
        BlockKind::Markdown { text: md, heading } => {
            let mut colors = ctx.colors.clone();
            let mut md = md.clone();
            // A quote slide sets its quote as large plain text, the attribution under it muted.
            let quote = ctx.layout == Layout::Quote && md.trim_start().starts_with('>');
            if quote {
                md = md
                    .lines()
                    .map(|l| l.trim_start().trim_start_matches('>').trim_start())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            let size = if ctx.layout == Layout::Quote && !quote && heading.is_none() {
                colors.fg = colors.muted;
                text * 0.6
            } else {
                text
            };
            if ctx.layout == Layout::Cover && heading.is_none() {
                colors.fg = colors.muted;
            }
            div()
                .text_size(px(size))
                .child(surface_markdown_view(
                    id,
                    md,
                    colors.text_style(size),
                    NoteStore::dir(),
                ))
                .into_any_element()
        }
        BlockKind::Image(image) => picture(image, ctx).into_any_element(),
        BlockKind::Code(code) => code_block(code, ctx).into_any_element(),
    };
    let hidden = ctx.step != BUILT && b.step > ctx.step;
    let fresh = ctx.animate && b.step > 0 && b.step == ctx.step;
    let el = div().w_full().mt(px(gap)).child(inner);
    if hidden {
        return el.opacity(0.).into_any_element();
    }
    if fresh {
        return el
            .with_animation(
                ("slide-build", (ctx.ix * 10_000 + n) as u64),
                Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
                move |el, t| el.opacity(t).relative().top(px((1. - t) * 0.6 * text)),
            )
            .into_any_element();
    }
    el.into_any_element()
}

fn picture(image: &Image, ctx: &Ctx) -> Div {
    let source = resolve_image(&image.src.clone().into(), &NoteStore::dir());
    let length = |size: Size, of: f32| match size {
        Size::Points(p) => p * ctx.s,
        Size::Percent(p) => p * of,
    };
    let mut el = img(source)
        .object_fit(ObjectFit::Contain)
        .rounded(px(6. * ctx.s));
    el = match (image.width, image.height) {
        (None, None) => el.max_w_full().max_h(px(ctx.available * 0.85)),
        (w, h) => {
            let mut el = el;
            if let Some(w) = w {
                el = el.w(px(length(w, W * ctx.s)));
            }
            if let Some(h) = h {
                el = el.h(px(length(h, ctx.available)));
            }
            el.max_w_full()
        }
    };
    div()
        .flex()
        .w_full()
        .when(ctx.layout.centered(), |d| d.justify_center())
        .child(el)
}

fn code_block(code: &Code, ctx: &Ctx) -> Div {
    let size = ctx.text * 0.78;
    let hl = (ctx.step != BUILT)
        .then(|| code.highlight_at(ctx.step))
        .flatten()
        .map(<[(usize, usize)]>::to_vec);
    let accent = ctx.colors.accent;
    v_stack()
        .w_full()
        .py(px(size * 0.9))
        .px(px(size * 1.1))
        .rounded(px(size * 0.45))
        .bg(ctx.colors.surface)
        .border_1()
        .border_color(ctx.colors.border)
        .font_family(ctx.colors.mono.clone())
        .text_size(px(size))
        .line_height(relative(1.55))
        .text_left()
        .overflow_hidden()
        .children(
            {
                // Highlighted as a whole (block comments, multi-line strings), then cut per line.
                let lines: Vec<String> =
                    code.lines.iter().map(|l| l.replace('\t', "    ")).collect();
                let all = lines.join("\n");
                let runs = crate::components::syntax::highlight(&code.lang, &all, &ctx.syntax);
                let mut start = 0;
                lines.into_iter().map(move |line| {
                    let end = start + line.len();
                    let own = runs
                        .iter()
                        .filter(|(r, _)| r.start < end && r.end > start)
                        .map(|(r, h)| (r.start.max(start) - start..r.end.min(end) - start, *h))
                        .collect::<Vec<_>>();
                    start = end + 1;
                    (line, own)
                })
            }
            .enumerate()
            .map(|(i, (line, runs))| {
                let n = i + 1;
                let on = hl
                    .as_ref()
                    .map(|ranges| ranges.iter().any(|(a, b)| (*a..=*b).contains(&n)));
                div()
                    .whitespace_nowrap()
                    .px(px(size * 0.35))
                    .mx(px(-size * 0.35))
                    .rounded(px(size * 0.2))
                    .when(on == Some(true), |d| d.bg(accent.opacity(0.16)))
                    .when(on == Some(false), |d| d.opacity(0.4))
                    .child(if line.is_empty() {
                        StyledText::new(" ")
                    } else {
                        StyledText::new(line).with_highlights(runs)
                    })
            }),
        )
}

/// The audience's view of the show `width`×`height`: the current slide centered (with its
/// transition), the pointer and pen live on it, and a blanked screen over it.
pub fn stage(
    show: &Show,
    entity: &Entity<Show>,
    width: f32,
    height_px: f32,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let aspect = show.deck.settings.aspect;
    let slide_w = (width / W).min(height_px / height(aspect)) * W;
    let weak = entity.downgrade();
    let frame = Frame {
        width: slide_w,
        step: show.step,
        id: "slide",
        radius: 0.,
        animate: true,
        marks: true,
        bounds: Some(bounds.clone()),
    };
    let transition = show
        .slide()
        .transition
        .unwrap_or(show.deck.settings.transition);
    let el = slide(show, &weak, show.index, frame, cx);
    let id = ("slide-in", show.generation);
    let ease = || Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint());
    let dir = show.dir;
    let el: AnyElement = match transition {
        Transition::None => el.into_any_element(),
        Transition::Fade => el
            .with_animation(id, ease(), |el, t| el.opacity(t))
            .into_any_element(),
        Transition::Zoom => el
            .with_animation(id, ease(), move |el, t| {
                el.opacity(t).relative().top(px((1. - t) * 24.))
            })
            .into_any_element(),
        Transition::Slide => el
            .with_animation(id, ease(), move |el, t| {
                el.opacity(t).relative().left(px((1. - t) * dir * 64.))
            })
            .into_any_element(),
    };
    let blank = show.blank.map(|b| match b {
        Blank::Black => gpui_kit::black(),
        Blank::White => gpui_kit::white(),
    });
    let pen = show.pen;
    let (e1, e2, b1, b2) = (entity.clone(), entity.clone(), bounds.clone(), bounds);
    div()
        .id("slide-stage")
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(show.colors(show.index, cx).bg)
        .when(pen, |d| d.cursor(CursorStyle::Crosshair))
        .on_mouse_move(move |event, _, cx| {
            let at = to_slide(event.position, b1.get());
            let drawing = event.pressed_button == Some(MouseButton::Left);
            e1.update(cx, |show, cx| {
                show.point(at, cx);
                if show.pen
                    && drawing
                    && let Some(at) = at
                {
                    show.extend_stroke(at, cx);
                }
            });
        })
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            let Some(at) = to_slide(event.position, b2.get()) else {
                return;
            };
            e2.update(cx, |show, cx| {
                if show.pen {
                    cx.stop_propagation();
                    show.start_stroke(at, cx);
                }
            });
        })
        .child(el)
        .when_some(blank, |d, color| {
            d.child(div().absolute().inset_0().bg(color))
        })
}

/// A window point in slide coordinates (0–1), or none off the slide.
pub fn to_slide(at: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<(f32, f32)> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if w <= 0. || h <= 0. {
        return None;
    }
    let x = (f32::from(at.x) - f32::from(bounds.origin.x)) / w;
    let y = (f32::from(at.y) - f32::from(bounds.origin.y)) / h;
    ((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)).then_some((x, y))
}
