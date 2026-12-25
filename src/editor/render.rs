//! How blocks look. The active block and its rendered form share text metrics so swapping
//! between them doesn't move the text. Each row reaches left into the gutter (so hovering the
//! handles keeps them shown) and records its bounds for pointer hit-testing.

use std::sync::Arc;

use gpui_kit::base::TextSelection;
use gpui_kit::component::{
    Icon, Sizable, Size, Theme,
    button::{Button, ButtonRounded, ButtonVariants},
    checkbox::Checkbox,
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, Hsla, MouseButton, MouseDownEvent,
    assets::IconName, canvas, div, prelude::*, px, rems,
};

use super::{
    BlockEditor,
    model::{Kind, inline_markdown},
    rich::{RichText, rich_text_view},
};
use crate::blocks::{self, model::ParamKind};
use crate::components::{
    BlockHost, diagram_download, document_style, hosted_markdown_view, markdown_style,
    markdown_view, take_claimed_click,
};

const INDENT: f32 = 24.;
const MARKER_W: f32 = 24.;

/// Text size, weight and line height (px) per kind.
fn metrics(kind: &Kind, compact: bool) -> (f32, FontWeight, f32) {
    if compact {
        return match kind {
            Kind::Heading(1) => (18., FontWeight::SEMIBOLD, 26.),
            Kind::Heading(2) => (16., FontWeight::SEMIBOLD, 24.),
            Kind::Heading(_) => (15., FontWeight::MEDIUM, 22.),
            Kind::Code(_) | Kind::Raw => (13., FontWeight::NORMAL, 19.),
            _ => (14., FontWeight::NORMAL, 22.),
        };
    }
    match kind {
        Kind::Heading(1) => (26., FontWeight::SEMIBOLD, 34.),
        Kind::Heading(2) => (21., FontWeight::SEMIBOLD, 29.),
        Kind::Heading(_) => (18., FontWeight::MEDIUM, 26.),
        Kind::Code(_) | Kind::Raw => (14., FontWeight::NORMAL, 21.),
        _ => (16., FontWeight::NORMAL, 26.),
    }
}

/// Space above a block, so headings start sections.
fn space_above(kind: &Kind, first: bool, compact: bool) -> f32 {
    let space = match kind {
        _ if first => 0.,
        Kind::Heading(1) => 20.,
        Kind::Heading(2) => 14.,
        Kind::Heading(_) => 10.,
        Kind::Code(_) | Kind::Raw | Kind::Divider | Kind::Table => 6.,
        Kind::Page(_) => 2.,
        _ => 1.,
    };
    if compact {
        (space * 0.6_f32).round()
    } else {
        space
    }
}

/// A numbered item's label at nesting `depth`: `1` → `a` → `i`, repeating.
fn list_number(n: usize, depth: usize) -> String {
    match depth % 3 {
        0 => n.to_string(),
        1 => letters(n),
        _ => roman(n),
    }
}

/// 1 → a, 26 → z, 27 → aa.
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'a' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn roman(mut n: usize) -> String {
    const NUMERALS: [(usize, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

impl BlockEditor {
    pub(super) fn render_block(
        &self,
        ix: usize,
        number: usize,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let block = &self.doc.blocks[ix];
        let id = block.id;
        let kind = &block.kind;
        let compact = self.compact;
        let (_, _, line_h) = metrics(kind, compact);
        let above = space_above(kind, ix == 0, compact);
        let gutter = self.gutter();
        let indent_x = block.indent as f32 * INDENT;
        let selected = self.is_selected(ix);
        let bounds = self.row_bounds.clone();

        let row = h_flex()
            .id(("blk-row", id))
            .group(format!("blk-{id}"))
            .relative()
            .items_start()
            .pt(px(above))
            .ml(px(-gutter))
            .pl(px(gutter + indent_x))
            .when(self.is_dragged(id), |r| r.opacity(0.4))
            .child(
                canvas(
                    move |b, _, _| {
                        if let Some(slot) = bounds.borrow_mut().get_mut(ix) {
                            *slot = b;
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(self.drop_at == Some(ix), |r| {
                r.child(self.drop_line(gutter + indent_x, theme))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if let Some(ix) = this.index_of(id) {
                        this.open_context_menu(ix, None, event.position, window, cx);
                    }
                }),
            );

        let content = if *kind == Kind::Divider {
            h_flex()
                .flex_1()
                .h(px(25.))
                .items_center()
                .child(div().flex_1().h(px(1.)).bg(theme.border))
        } else if let Kind::Page(_) = kind {
            let title = block.text.trim();
            h_flex()
                .flex_1()
                .min_w_0()
                .h(px(line_h + 4.))
                .px_1()
                .gap_2()
                .cursor_pointer()
                .when(self.is_page_drop(id), |d| d.bg(theme.ring.opacity(0.18)))
                .when(!self.is_page_drop(id), |d| {
                    d.hover(|s| s.bg(theme.secondary))
                })
                .child(
                    Icon::new(IconName::FileText)
                        .small()
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .border_b_1()
                        .border_color(theme.border)
                        .when(title.is_empty(), |d| {
                            d.text_color(theme.muted_foreground).child("Untitled")
                        })
                        .when(!title.is_empty(), |d| d.child(title.to_string())),
                )
        } else {
            h_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .when(*kind == Kind::Quote, |d| {
                    d.pl_3()
                        .border_l_2()
                        .border_color(Hsla::from(theme.foreground).opacity(0.7))
                })
                .children(self.render_marker(kind, id, number, block.indent, line_h, theme, cx))
                .child(self.render_body(ix, theme, cx))
        }
        .rounded_md()
        .when(selected && !self.rings_selection(ix), |d| {
            d.bg(theme.ring.opacity(0.14))
        });

        let handle_top = above
            + match kind {
                Kind::Divider => 2.,
                k if !k.is_text() => 4.,
                _ => (line_h - 22.) / 2.,
            };
        let active = self.active == Some(ix);
        row.child(content)
            .child(self.render_handles(ix, indent_x, handle_top, theme, cx))
            // Text blocks open on press (`render_body`); code, custom blocks and tables on click.
            .when(
                !active && !kind.is_text() && *kind != Kind::Divider,
                |row| {
                    row.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        // A click in a custom block's output selects text or follows a link; a press
                        // that selected text leaves it selected for copying.
                        if this.drag_selecting
                            || take_claimed_click(event.position())
                            || TextSelection::has_selection(window, cx)
                        {
                            return;
                        }
                        let Some(ix) = this.index_of(id) else { return };
                        if let Kind::Page(note) = this.doc.blocks[ix].kind {
                            cx.emit(super::BlockEditorEvent::OpenPage(note));
                            return;
                        }
                        this.click_block(ix, event.position(), window, cx);
                    }))
                },
            )
            .into_any_element()
    }

    /// The block's text: the textarea when active, else rendered Markdown.
    /// Diagrams and images draw over most of their row, so a selection fill would only show
    /// around them: they ring their own edge instead.
    fn rings_selection(&self, ix: usize) -> bool {
        let block = &self.doc.blocks[ix];
        block.kind.is_diagram()
            || (block.kind == Kind::Paragraph
                && self.active != Some(ix)
                && super::images::parse(&block.text).is_some())
    }

    fn render_body(&self, ix: usize, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let block = &self.doc.blocks[ix];
        if block.kind == Kind::Table {
            return self.render_table(ix, theme, cx);
        }
        let id = block.id;
        let kind = &block.kind;
        let compact = self.compact;
        let (size, weight, line_h) = metrics(kind, compact);
        let code_like = !kind.is_text();
        // Code draws its own card, edited or not; a diagram only while its source is edited.
        if super::code::is_code(kind) && (self.active == Some(ix) || !kind.is_diagram()) {
            return self.render_code(ix, size, line_h, theme, cx);
        }
        let style = || {
            if compact {
                markdown_style()
            } else {
                document_style()
            }
        };

        if self.active == Some(ix) {
            return v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .relative()
                        .when(code_like, |d| {
                            d.px_3().py_2().rounded_xl().bg(theme.secondary)
                        })
                        .text_size(px(size))
                        .line_height(px(line_h))
                        .font_weight(weight)
                        .when(code_like, |d| d.font_family(theme.mono_font_family.clone()))
                        .when(matches!(kind, Kind::Todo(true)), |d| {
                            d.text_color(theme.muted_foreground).line_through()
                        })
                        .child(RichText::new(&self.input)),
                )
                .children(block_hint(kind, theme, cx))
                .when(self.slash.is_some(), |this| {
                    this.child(self.render_slash(theme, cx))
                })
                .into_any_element();
        }
        if *kind == Kind::Paragraph
            && let Some(refs) = super::images::parse(&block.text)
        {
            return self.render_images(ix, &refs, cx);
        }
        // Opens on press, so the drag that may follow selects text in place. Taken before the
        // rendered text sees it: that would start its own selection and take focus.
        let on_press = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            if event.button != MouseButton::Left || this.block_menu.is_some() {
                return;
            }
            if let Some(ix) = this.index_of(id) {
                cx.stop_propagation();
                this.press_block(ix, event.position, window, cx);
            }
        });
        if code_like {
            let host =
                matches!(kind, Kind::Code(lang) if blocks::model::fence_type(lang).is_some())
                    .then(|| self.block_host(id, cx));
            return div()
                .flex_1()
                .min_w_0()
                .relative()
                .cursor_text()
                .text_size(px(if compact { 14. } else { 16. }))
                .child(hosted_markdown_view(
                    ("blk-md", id),
                    block.source(),
                    style(),
                    self.dir.clone(),
                    host,
                ))
                // A fill would only show around the opaque card: a selected diagram gets a
                // ring just outside the card instead (the card is inset by its `my_2`), as
                // images get.
                .when(kind.is_diagram() && self.is_selected(ix), |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(rems(0.3125))
                            .bottom(rems(0.3125))
                            .left(px(-3.))
                            .right(px(-3.))
                            .rounded_2xl()
                            .border_2()
                            .border_color(theme.ring),
                    )
                })
                .when(kind.is_diagram(), |d| {
                    d.child(self.render_diagram_actions(id, theme, cx))
                })
                .into_any_element();
        }
        if block.text.trim().is_empty() {
            return div()
                .id(("blk-body", id))
                .flex_1()
                .h(px(line_h))
                .cursor_text()
                .capture_any_mouse_down(on_press)
                .into_any_element();
        }
        div()
            .id(("blk-body", id))
            .flex_1()
            .min_w_0()
            .cursor_text()
            .capture_any_mouse_down(on_press)
            .text_size(px(size))
            .line_height(px(line_h))
            .font_weight(weight)
            .when(matches!(kind, Kind::Todo(true)), |d| {
                d.text_color(theme.muted_foreground).line_through()
            })
            // Drawn like the block being edited, so a press doesn't restyle it; images still
            // need the Markdown renderer.
            .map(|d| {
                if block.text.contains("![") {
                    d.child(markdown_view(
                        ("blk-md", id),
                        inline_markdown(&block.text),
                        style().paragraph_gap(rems(0.)),
                        self.dir.clone(),
                    ))
                } else {
                    d.child(rich_text_view(
                        &block.text,
                        theme,
                        Some(self.link_menu_handler(id, None, cx)),
                    ))
                }
            })
            .into_any_element()
    }

    fn render_marker(
        &self,
        kind: &Kind,
        id: u64,
        number: usize,
        depth: usize,
        line_h: f32,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let cell = || {
            h_flex()
                .flex_none()
                .w(px(MARKER_W))
                .h(px(line_h))
                .items_center()
        };
        Some(match kind {
            // Notion-style: the marker changes with depth (disc → circle → square, 1 → a → i).
            Kind::Bullet => {
                let dot = div().size(px(6.)).flex_none();
                cell()
                    .justify_center()
                    .child(match depth % 3 {
                        0 => dot.rounded_full().bg(theme.foreground),
                        1 => dot.rounded_full().border_1().border_color(theme.foreground),
                        _ => dot.size(px(5.)).bg(theme.foreground),
                    })
                    .into_any_element()
            }
            Kind::Numbered => cell()
                .justify_end()
                .pr_1p5()
                .child(format!("{}.", list_number(number, depth)))
                .into_any_element(),
            Kind::Todo(done) => cell()
                .child(
                    Checkbox::new(("blk-todo", id))
                        .checked(*done)
                        .on_click(cx.listener(move |this, _: &bool, _, cx| {
                            cx.stop_propagation();
                            this.toggle_todo(id, cx);
                        })),
                )
                .into_any_element(),
            _ => return None,
        })
    }

    /// "Theme", "Download" and "Edit" in a rendered diagram's top corner, shown on hover: a click on
    /// the diagram itself opens the full view.
    fn render_diagram_actions(&self, id: u64, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let action = |name: &'static str, icon: IconName, label: &'static str| {
            h_flex()
                .id((name, id))
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(Icon::new(icon).xsmall())
                .child(label)
        };
        h_flex()
            .absolute()
            .top(px(10.))
            .right(px(12.))
            .gap_3()
            .text_xs()
            .text_color(theme.muted_foreground)
            .opacity(0.)
            .group_hover(format!("blk-{id}"), |s| s.opacity(1.))
            .child(
                h_flex()
                    .id(("blk-diagram-theme", id))
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.foreground))
                    .child(Icon::empty().path("icons/palette.svg").xsmall())
                    .child("Theme")
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_theme_menu(id, event.position(), window, cx);
                    })),
            )
            .child(
                action("blk-diagram-download", IconName::Download, "Download").on_click(
                    cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let Some(ix) = this.index_of(id) else { return };
                        if let Some(download) = diagram_download(&this.doc.blocks[ix].text, cx) {
                            this.open_download_menu(download, event.position(), window, cx);
                        }
                    }),
                ),
            )
            .child(
                action("blk-diagram-edit", IconName::Pencil, "Edit").on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if let Some(ix) = this.index_of(id) {
                            this.activate(ix, super::Caret::End, window, cx);
                        }
                    },
                )),
            )
            .into_any_element()
    }

    /// Lets controls in custom block `id`'s output write their values into its fence.
    fn block_host(&self, id: u64, cx: &Context<Self>) -> BlockHost {
        let editor = cx.entity().downgrade();
        BlockHost {
            // Block ids are per document; the notes page and the task panel can both be open.
            id: cx.entity_id().as_u64() << 32 ^ id,
            set: Arc::new(move |name: &str, value: &str, cx: &mut App| {
                let _ = editor.update(cx, |this, cx| this.set_block_param(id, name, value, cx));
            }),
        }
    }

    /// "+" (add below) and the drag handle, shown on hover (and on selected blocks).
    fn render_handles(
        &self,
        ix: usize,
        left: f32,
        top: f32,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = self.doc.blocks[ix].id;
        let add = Button::new(("blk-add", id))
            .ghost()
            .with_size(if self.compact {
                Size::Size(px(self.handle_size()))
            } else {
                Size::XSmall
            })
            .rounded(ButtonRounded::Size(px(6.)))
            .icon(Icon::new(IconName::Plus).text_color(theme.muted_foreground))
            .tooltip("Add a block below")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.add_below(id, window, cx);
            }));
        h_flex()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(self.gutter() - 4.))
            .justify_end()
            .when(!self.is_selected(ix), |h| {
                h.opacity(0.)
                    .group_hover(format!("blk-{id}"), |s| s.opacity(1.))
            })
            .child(add)
            .child(self.render_grip(ix, theme, cx))
            .into_any_element()
    }
}

/// Under a custom block's config while it's edited: which block it is and the params it takes.
fn block_hint(kind: &Kind, theme: &Theme, cx: &App) -> Option<AnyElement> {
    let Kind::Code(lang) = kind else { return None };
    let name = blocks::model::fence_type(lang)?;
    let text = match blocks::find(name, cx) {
        Some(ty) if ty.params.is_empty() => ty.label().to_string(),
        Some(ty) => {
            let params = ty
                .params
                .iter()
                .map(|p| {
                    let kind = match p.kind {
                        ParamKind::Text => "text",
                        ParamKind::Number => "number",
                        ParamKind::Bool => "yes/no",
                    };
                    if p.default.is_empty() {
                        format!("{} ({kind})", p.name)
                    } else {
                        format!("{} ({kind}, default {})", p.name, p.default)
                    }
                })
                .collect::<Vec<_>>()
                .join(" · ");
            format!("{} — {params}", ty.label())
        }
        None => format!("Unknown block type “{name}”"),
    };
    Some(
        div()
            .mt_1()
            .px_3()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element(),
    )
}

#[cfg(test)]
mod list_tests {
    use super::list_number;

    #[test]
    fn numbers_change_style_with_depth() {
        assert_eq!(list_number(3, 0), "3");
        assert_eq!(list_number(1, 1), "a");
        assert_eq!(list_number(27, 1), "aa");
        assert_eq!(list_number(4, 2), "iv");
        assert_eq!(list_number(14, 2), "xiv");
        assert_eq!(list_number(2, 3), "2");
    }
}
