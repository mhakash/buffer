//! Draws a `RichTextState`: the formatted display text (GPUI `StyledText`, which also gives the
//! layout used for hit-testing), the selection behind it and the caret on top. Sizes and
//! weights come from the parent's text style, so it lines up with the rendered block.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme, Icon, Sizable, Theme, h_flex, tooltip::Tooltip};
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, ClipboardItem, CursorStyle, DispatchPhase, ElementId,
    ElementInputHandler, Entity, FontStyle, FontWeight, HighlightStyle, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement,
    StrikethroughStyle, Styled, StyledText, TextLayout, UnderlineStyle, Window, anchored,
    assets::IconName, canvas, deferred, div, fill, point, prelude::FluentBuilder, px, size,
};

use super::inline::{Bias, Marks, PAD_LEN, Pads};
use super::state::{Format, RichTextState};

const CARET_W: f32 = 2.;
/// Inline code background: the gap it leaves to the text around it (it fills its pads up to
/// that), corner radius, and the share of the line height left above and below it.
const CODE_GAP_X: f32 = 1.;
const CODE_RADIUS: f32 = 4.;
const CODE_INSET_Y: f32 = 0.1;

#[derive(IntoElement)]
pub struct RichText {
    state: Entity<RichTextState>,
}

impl RichText {
    pub fn new(state: &Entity<RichTextState>) -> Self {
        Self {
            state: state.clone(),
        }
    }
}

/// Called on a right-click on a link in `rich_text_view`, with a source offset inside the link
/// and the click's window position.
pub type LinkMenu = Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>;

/// `source` drawn exactly as `RichText` draws it while editing, so opening a block for
/// editing doesn't change how it looks.
pub fn rich_text_view(
    source: &str,
    theme: &Theme,
    on_link_menu: Option<LinkMenu>,
) -> impl IntoElement + use<> {
    let inline = super::inline::Inline::parse(source);
    let code = inline.code_ranges();
    let pads = Pads::around(&code);
    let drawn = pads.draw(&inline.display);
    let (runs, fonts) = highlights(&inline.display, &inline.styles, None, theme);
    let links = drawn_ranges(&pads, link_ranges(&inline.styles));
    let targets: Vec<(Range<usize>, usize)> = inline
        .styles
        .iter()
        .filter(|(_, m)| m.link)
        .map(|(r, _)| (pads.range(r), inline.to_source(r.start, Bias::Right)))
        .collect();
    let styled = StyledText::new(drawn.clone())
        .with_highlights(drawn_runs(&pads, runs))
        .with_font_family_overrides(drawn_runs(&pads, fonts));
    let layout = styled.layout().clone();
    div()
        .relative()
        .w_full()
        .child(code_backgrounds(
            layout.clone(),
            drawn.clone(),
            drawn_ranges(&pads, code),
            theme.accent,
        ))
        .child(styled)
        .when_some(on_link_menu, |d, on_menu| {
            d.child(link_menu(layout.clone(), drawn.clone(), targets, on_menu))
        })
        .child(link_cursor(layout, drawn, links, false))
}

/// Right-clicks on links (drawn range, a source offset inside the link) go to `on_menu`.
fn link_menu(
    layout: TextLayout,
    display: String,
    targets: Vec<(Range<usize>, usize)>,
    on_menu: LinkMenu,
) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            targets
                .iter()
                .flat_map(|(range, s)| {
                    span_boxes(&layout, &display, std::slice::from_ref(range))
                        .into_iter()
                        .map(|b| (window.insert_hitbox(b, HitboxBehavior::Normal), *s))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        },
        move |_, hits, window, _| {
            if hits.is_empty() {
                return;
            }
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || event.button != MouseButton::Right {
                    return;
                }
                if let Some((_, s)) = hits.iter().find(|(h, _)| h.is_hovered(window)) {
                    cx.stop_propagation();
                    on_menu(*s, event.position, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// Display ranges as laid out (pads in).
fn drawn_ranges(pads: &Pads, ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.iter().map(|r| pads.range(r)).collect()
}

fn drawn_runs<T>(pads: &Pads, runs: Vec<(Range<usize>, T)>) -> Vec<(Range<usize>, T)> {
    runs.into_iter().map(|(r, t)| (pads.range(&r), t)).collect()
}

/// Rounded boxes behind inline code (drawn ranges of its glyphs), across its pads and shorter
/// than the line (a highlight run can only fill the glyphs' exact rectangle). Painted once the
/// text is laid out, so the element goes before the text.
fn code_backgrounds(
    layout: TextLayout,
    display: String,
    ranges: Vec<Range<usize>>,
    color: gpui_kit::Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            if ranges.is_empty() {
                return;
            }
            let inset = layout.line_height() * CODE_INSET_Y;
            let padded: Vec<Range<usize>> = ranges
                .iter()
                .map(|r| r.start.saturating_sub(PAD_LEN)..(r.end + PAD_LEN).min(display.len()))
                .collect();
            for b in span_boxes(&layout, &display, &padded) {
                let bounds = Bounds::new(
                    point(b.origin.x + px(CODE_GAP_X), b.origin.y + inset),
                    size(
                        b.size.width - px(2. * CODE_GAP_X),
                        b.size.height - inset * 2.,
                    ),
                );
                window.paint_quad(fill(bounds, color).corner_radii(px(CODE_RADIUS)));
            }
        },
    )
    .absolute()
    .size_full()
}

fn link_ranges(styles: &[(Range<usize>, Marks)]) -> Vec<Range<usize>> {
    styles
        .iter()
        .filter(|(_, m)| m.link)
        .map(|(r, _)| r.clone())
        .collect()
}

/// A pointing-hand cursor over links. While editing (`with_cmd`) a plain click places the
/// caret, so the hand shows only with ⌘ held (⌘-click opens).
fn link_cursor(
    layout: TextLayout,
    display: String,
    links: Vec<Range<usize>>,
    with_cmd: bool,
) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            span_boxes(&layout, &display, &links)
                .into_iter()
                .map(|b| window.insert_hitbox(b, HitboxBehavior::Normal))
                .collect::<Vec<_>>()
        },
        move |_, hitboxes, window, cx| {
            if hitboxes.is_empty() {
                return;
            }
            if with_cmd && !window.modifiers().secondary(cx) {
                return;
            }
            for hitbox in &hitboxes {
                window.set_cursor_style(CursorStyle::PointingHand, hitbox);
            }
        },
    )
    .absolute()
    .size_full()
}

/// Where the text of each range is drawn: one box per range per visual line.
fn span_boxes(layout: &TextLayout, display: &str, links: &[Range<usize>]) -> Vec<Bounds<Pixels>> {
    let lh = layout.line_height();
    let mut out = Vec::new();
    for range in links {
        let mut start: Option<Point<Pixels>> = None;
        let mut last: Option<Point<Pixels>> = None;
        let ends = display[range.clone()]
            .char_indices()
            .map(|(i, c)| range.start + i + c.len_utf8());
        for (d, end) in std::iter::once(range.start).chain(ends.clone()).zip(ends) {
            let (Some(a), Some(b)) = (layout.position_for_index(d), layout.position_for_index(end))
            else {
                continue;
            };
            // The character ends on the next line (wrapped): close this line's box.
            let b = if b.y != a.y {
                point(a.x + lh * 0.5, a.y)
            } else {
                b
            };
            match start {
                Some(s) if s.y == a.y => {}
                _ => {
                    if let (Some(s), Some(l)) = (start, last) {
                        out.push(Bounds::new(s, size(l.x - s.x, lh)));
                    }
                    start = Some(a);
                }
            }
            last = Some(b);
        }
        if let (Some(s), Some(l)) = (start, last) {
            out.push(Bounds::new(s, size(l.x - s.x, lh)));
        }
    }
    out
}

impl RenderOnce for RichText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let display = state.display().to_string();
        let focus = state.focus_handle.clone();
        let pads = Pads::around(&state.inline.code_ranges());
        let (text, highlights, fonts): (SharedString, _, _) = if display.is_empty() {
            let placeholder = if state.placeholder.is_empty() {
                SharedString::from(" ")
            } else {
                state.placeholder.clone()
            };
            let muted = HighlightStyle {
                color: Some(theme.muted_foreground),
                ..HighlightStyle::default()
            };
            let len = placeholder.len();
            (placeholder, vec![(0..len, muted)], Vec::new())
        } else {
            let (highlights, fonts) = match &state.code_lang {
                // Code is shown as typed: syntax colors are the only runs (not mid-composition,
                // which underlines its text instead).
                Some(lang) if state.marked.is_none() => (
                    crate::components::syntax::highlight(
                        lang,
                        &display,
                        &theme.highlight_theme.style.syntax,
                    ),
                    Vec::new(),
                ),
                _ => highlights(&display, &state.inline.styles, state.marked.clone(), &theme),
            };
            (
                pads.draw(&display).into(),
                drawn_runs(&pads, highlights),
                drawn_runs(&pads, fonts),
            )
        };
        let drawn = text.to_string();
        let styled = StyledText::new(text)
            .with_highlights(highlights)
            .with_font_family_overrides(fonts);
        let layout = styled.layout().clone();
        let links = drawn_ranges(&pads, link_ranges(&state.inline.styles));
        let codes = drawn_ranges(&pads, state.inline.code_ranges());
        let card = focus
            .is_focused(window)
            .then(|| state.link_card())
            .flatten()
            .map(|(url, label, bare, at)| link_card(&self.state, url, label, bare, at, &theme));
        let bar = focus
            .is_focused(window)
            .then(|| state.format_bar())
            .flatten()
            .map(|(marks, at)| format_bar(&self.state, marks, at, &theme));
        self.state
            .update(cx, |s, _| s.layout = Some((layout.clone(), display, pads)));

        let s = &self.state;
        let selection = self.state.clone();
        let caret = self.state.clone();
        let selection_color = theme.selection;
        let caret_color = theme.caret;
        div()
            .relative()
            .w_full()
            .key_context("Input")
            .track_focus(&focus)
            // Redraw when ⌘ goes down or up, so the cursor over a link follows it (the event
            // only reaches the focus path, so it's here, not on the link overlay).
            .on_modifiers_changed(|_, window, _| window.refresh())
            .cursor_text()
            .on_action(window.listener_for(s, RichTextState::backspace))
            .on_action(window.listener_for(s, RichTextState::delete))
            .on_action(window.listener_for(s, RichTextState::delete_to_line_start))
            .on_action(window.listener_for(s, RichTextState::delete_to_line_end))
            .on_action(window.listener_for(s, RichTextState::delete_word_back))
            .on_action(window.listener_for(s, RichTextState::delete_word_forward))
            .on_action(window.listener_for(s, RichTextState::left))
            .on_action(window.listener_for(s, RichTextState::right))
            .on_action(window.listener_for(s, RichTextState::up))
            .on_action(window.listener_for(s, RichTextState::down))
            .on_action(window.listener_for(s, RichTextState::select_left))
            .on_action(window.listener_for(s, RichTextState::select_right))
            .on_action(window.listener_for(s, RichTextState::select_up))
            .on_action(window.listener_for(s, RichTextState::select_down))
            .on_action(window.listener_for(s, RichTextState::home))
            .on_action(window.listener_for(s, RichTextState::end))
            .on_action(window.listener_for(s, RichTextState::line_start))
            .on_action(window.listener_for(s, RichTextState::line_end))
            .on_action(window.listener_for(s, RichTextState::to_start))
            .on_action(window.listener_for(s, RichTextState::to_end))
            .on_action(window.listener_for(s, RichTextState::word_left))
            .on_action(window.listener_for(s, RichTextState::word_right))
            .on_action(window.listener_for(s, RichTextState::select_all))
            .on_action(window.listener_for(s, RichTextState::select_line_start))
            .on_action(window.listener_for(s, RichTextState::select_line_end))
            .on_action(window.listener_for(s, RichTextState::select_start))
            .on_action(window.listener_for(s, RichTextState::select_end))
            .on_action(window.listener_for(s, RichTextState::select_word_left))
            .on_action(window.listener_for(s, RichTextState::select_word_right))
            .on_action(window.listener_for(s, RichTextState::copy))
            .on_action(window.listener_for(s, RichTextState::cut))
            .on_action(window.listener_for(s, RichTextState::paste))
            .on_action(window.listener_for(s, RichTextState::undo))
            .on_action(window.listener_for(s, RichTextState::redo))
            .on_action(window.listener_for(s, RichTextState::enter))
            .on_action(window.listener_for(s, RichTextState::tab))
            .on_action(window.listener_for(s, RichTextState::outdent))
            .on_action(window.listener_for(s, RichTextState::character_palette))
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(s, RichTextState::on_mouse_down),
            )
            // Behind the text: code backgrounds, then the selection (prepaint has laid the
            // text out by now).
            .child(code_backgrounds(
                layout.clone(),
                drawn.clone(),
                codes,
                theme.accent,
            ))
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        paint_selection(&selection, selection_color, window, cx)
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(styled)
            .child(link_cursor(layout.clone(), drawn, links, true))
            // On top: the caret, platform text input and drag-selection.
            .child(
                canvas(
                    move |_, _, cx| {
                        let bounds = layout.bounds();
                        caret.update(cx, |s, _| s.bounds = Some(bounds));
                        (caret, bounds)
                    },
                    move |_, (state, bounds), window, cx| {
                        paint_caret(&state, bounds, caret_color, window, cx)
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(card)
            .children(bar)
    }
}

/// Floats above selected text, like Notion: bold, italic, strikethrough, code and link, each
/// lit when it covers the whole selection. Acts on mouse down without taking focus.
fn format_bar(
    state: &Entity<RichTextState>,
    marks: Marks,
    at: Point<Pixels>,
    theme: &Theme,
) -> AnyElement {
    let (hover, lit, muted) = (theme.secondary, theme.ring, theme.muted_foreground);
    let button = |format: Format, tip: &'static str, active: bool| {
        let state = state.clone();
        let glyph = match format {
            Format::Link => Icon::new(IconName::Link).xsmall().into_any_element(),
            Format::Bold => div()
                .font_weight(FontWeight::BOLD)
                .child("B")
                .into_any_element(),
            Format::Italic => div().italic().child("I").into_any_element(),
            Format::Strike => div().line_through().child("S").into_any_element(),
            Format::Code => div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .child("<>")
                .into_any_element(),
        };
        div()
            .id(ElementId::Name(format!("format-{format:?}").into()))
            .flex_none()
            .h_6()
            .min_w_6()
            .px_1()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_color(if active { lit } else { muted })
            .hover(move |s| s.bg(hover))
            .child(glyph)
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                state.update(cx, |_, cx| cx.emit(format));
            })
    };
    let body = h_flex()
        .id("format-bar")
        .occlude()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        .text_size(px(13.))
        .line_height(px(16.))
        .font_weight(FontWeight::NORMAL)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(button(
            Format::Bold,
            crate::actions::keys("Bold  ⌘B"),
            marks.bold,
        ))
        .child(button(
            Format::Italic,
            crate::actions::keys("Italic  ⌘I"),
            marks.italic,
        ))
        .child(button(
            Format::Strike,
            crate::actions::keys("Strikethrough  ⌘⇧X"),
            marks.strike,
        ))
        .child(button(
            Format::Code,
            crate::actions::keys("Code  ⌘E"),
            marks.code,
        ))
        .child(div().w(px(1.)).h_4().mx_0p5().bg(theme.border))
        .child(button(
            Format::Link,
            crate::actions::keys("Link  ⌘K"),
            marks.link,
        ));
    deferred(
        anchored()
            .anchor(Anchor::BottomLeft)
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(body),
    )
    .with_priority(1)
    .into_any_element()
}

/// Floats under the link holding the caret, like Notion: its URL (click to open), edit (⌘K),
/// copy and remove. A link to a note shows its label instead of the URL. Acts on mouse down and
/// never takes focus, so the block stays in editing.
fn link_card(
    state: &Entity<RichTextState>,
    url: String,
    label: String,
    bare: bool,
    at: Point<Pixels>,
    theme: &Theme,
) -> AnyElement {
    let hover = theme.secondary;
    let muted = theme.muted_foreground;
    let note = crate::notes::mentions::note_target(&url).is_some();
    let shown = if note {
        label.trim_start_matches('@').to_string()
    } else {
        url.clone()
    };
    let action = |id: &'static str,
                  icon: IconName,
                  tip: &'static str,
                  run: Box<dyn Fn(&mut Window, &mut App)>| {
        div()
            .id(ElementId::Name(id.into()))
            .flex_none()
            .size_6()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_color(muted)
            .hover(move |s| s.bg(hover))
            .child(Icon::new(icon).xsmall())
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                run(window, cx);
            })
    };
    let open = {
        let (state, url) = (state.clone(), url.clone());
        move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            let dir = state.read(cx).link_dir();
            crate::components::open_link(&url, event.position, &dir, window, cx);
        }
    };
    let edit = {
        let state = state.clone();
        Box::new(move |_: &mut Window, cx: &mut App| {
            state.update(cx, |_, cx| cx.emit(super::state::EditLink));
        })
    };
    let copy = {
        let url = url.clone();
        Box::new(move |_: &mut Window, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
        })
    };
    let unlink = {
        let state = state.clone();
        Box::new(move |_: &mut Window, cx: &mut App| state.update(cx, |s, cx| s.unlink(cx)))
    };
    let body = h_flex()
        .id("link-card")
        .occlude()
        .gap_0p5()
        .py_0p5()
        .pl_2()
        .pr_0p5()
        .rounded_lg()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        // Not the block's heading size or weight.
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::NORMAL)
        .text_color(theme.popover_foreground)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            Icon::new(if note {
                IconName::FileText
            } else {
                IconName::Globe
            })
            .xsmall()
            .flex_none()
            .text_color(muted),
        )
        .child(
            div()
                .id("link-card-url")
                .max_w(px(320.))
                .px_1()
                .truncate()
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(shown)
                .on_mouse_down(MouseButton::Left, open),
        )
        .child(action(
            "link-card-edit",
            IconName::Pencil,
            crate::actions::keys("Edit link  ⌘K"),
            edit,
        ))
        .child(action("link-card-copy", IconName::Copy, "Copy link", copy))
        .when(!bare, |d| {
            d.child(action(
                "link-card-unlink",
                IconName::X,
                "Remove link",
                unlink,
            ))
        });
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.))
            .child(body),
    )
    .with_priority(1)
    .into_any_element()
}

fn paint_selection(
    state: &Entity<RichTextState>,
    color: gpui_kit::Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let s = state.read(cx);
    if s.sel.is_empty() || !s.focus_handle.is_focused(window) {
        return;
    }
    let Some(bounds) = s.bounds else { return };
    let lh = s.line_height();
    let sel = s.sel.clone();
    for r in s.rows() {
        let (a, b) = (sel.start.max(r.start), sel.end.min(r.end));
        // A selection running past the end of a row (onto the next line) shows a sliver there.
        let past_end = sel.end > r.end && sel.start <= r.end;
        if a > b || (a == b && !past_end) {
            continue;
        }
        let x = |d: usize| {
            if d == r.start {
                bounds.left()
            } else {
                s.position_of(d).map_or(bounds.left(), |p| p.x)
            }
        };
        let left = x(a);
        let mut right = x(b);
        if past_end {
            right += px(4.);
        }
        window.paint_quad(fill(
            Bounds::new(point(left, r.top), size(right - left, lh)),
            color,
        ));
    }
}

fn paint_caret(
    state: &Entity<RichTextState>,
    bounds: Bounds<Pixels>,
    color: gpui_kit::Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let s = state.read(cx);
    let focus = s.focus_handle.clone();
    window.handle_input(&focus, ElementInputHandler::new(bounds, state.clone()), cx);
    let s = state.read(cx);
    if s.selecting {
        let drag = state.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if !phase.bubble() {
                return;
            }
            // A move with the button up: its release never reached us (let go outside the
            // window, or while another app was in front).
            drag.update(cx, |s, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    s.on_drag(event.position, cx);
                } else {
                    s.end_selecting(cx);
                }
            });
        });
    }
    if s.selecting || s.press_link_pending() {
        let up = state.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() {
                up.update(cx, |s, cx| s.on_mouse_up(event, window, cx));
            }
        });
    }
    if !focus.is_focused(window) || !s.sel.is_empty() {
        return;
    }
    let Some(at) = s.position_of(s.cursor()) else {
        return;
    };
    window.paint_quad(fill(
        Bounds::new(at, size(px(CARET_W), s.line_height())),
        color,
    ));
}

/// Highlight runs (sorted, non-overlapping) and monospace ranges for the display text.
fn highlights(
    display: &str,
    styles: &[(Range<usize>, Marks)],
    marked: Option<Range<usize>>,
    theme: &Theme,
) -> (
    Vec<(Range<usize>, HighlightStyle)>,
    Vec<(Range<usize>, SharedString)>,
) {
    let mut cuts = vec![0, display.len()];
    for (r, _) in styles {
        cuts.extend([r.start, r.end]);
    }
    if let Some(m) = &marked {
        cuts.extend([m.start, m.end]);
    }
    cuts.retain(|&c| c <= display.len());
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs = Vec::new();
    let mut fonts = Vec::new();
    for w in cuts.windows(2) {
        let range = w[0]..w[1];
        if range.is_empty() {
            continue;
        }
        let marks = styles
            .iter()
            .find(|(r, _)| r.start <= range.start && range.end <= r.end)
            .map(|(_, m)| *m)
            .unwrap_or_default();
        let in_marked = marked
            .as_ref()
            .is_some_and(|m| m.start <= range.start && range.end <= m.end);
        let mut h = HighlightStyle::default();
        if marks.bold {
            h.font_weight = Some(FontWeight::BOLD);
        }
        if marks.italic {
            h.font_style = Some(FontStyle::Italic);
        }
        if marks.strike {
            h.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            });
        }
        if marks.code {
            // The real background is `code_backgrounds`; this keeps code a run of its own,
            // which the mono font override needs.
            h.background_color = Some(gpui_kit::transparent_black());
            fonts.push((range.clone(), theme.mono_font_family.clone()));
        }
        if marks.mention {
            h.color = Some(theme.link);
            h.font_weight = Some(if marks.bold {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            });
        } else if marks.link {
            h.color = Some(theme.link);
            h.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(theme.link.opacity(0.4)),
                wavy: false,
            });
        }
        if in_marked {
            h.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            });
        }
        if h != HighlightStyle::default() {
            runs.push((range, h));
        }
    }
    (runs, fonts)
}
