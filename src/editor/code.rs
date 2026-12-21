//! Code blocks: one card drawn the same whether edited or not (syntax colors from
//! `components::syntax`), with a header holding the language menu and Copy. Diagrams and
//! custom blocks render their own way; a diagram being edited uses this card too.

use std::time::Duration;

use gpui_kit::component::{
    Icon, Sizable, Theme, h_flex,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Pixels, Point, StyledText, Window,
    assets::IconName, div, prelude::*, px,
};

use super::{BlockEditor, model::Kind, rich::RichText};
use crate::components::syntax::{LANGUAGES, canonical, highlight, language_label};

/// How long Copy shows that it copied.
const COPIED_FOR: Duration = Duration::from_millis(1500);

/// A plain code fence: not a custom block (those have their own config UI).
pub(super) fn is_code(kind: &Kind) -> bool {
    matches!(kind, Kind::Code(lang) if crate::blocks::model::fence_type(lang).is_none())
}

impl BlockEditor {
    pub(super) fn render_code(
        &self,
        ix: usize,
        size: f32,
        line_h: f32,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let block = &self.doc.blocks[ix];
        let id = block.id;
        let Kind::Code(lang) = &block.kind else {
            return div().into_any_element();
        };
        let active = self.active == Some(ix);
        let body = if active {
            RichText::new(&self.input).into_any_element()
        } else {
            code_text(&block.text, lang, theme)
        };
        let copied = self.copied == Some(id);
        // Shown on hover, and while editing; the language stays visible as a quiet label.
        let reveal = |d: gpui_kit::Stateful<gpui_kit::Div>| {
            if active || copied {
                d
            } else {
                d.opacity(0.)
                    .group_hover(format!("blk-{id}"), |s| s.opacity(1.))
            }
        };
        let header = h_flex()
            .h(px(30.))
            .pl_4()
            .pr_3()
            .justify_between()
            .items_center()
            .font_family(theme.font_family.clone())
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .id(("code-lang", id))
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.foreground))
                    // "Plain text" only says something on hover.
                    .when(lang.trim().is_empty() && !active, |d| {
                        d.opacity(0.)
                            .group_hover(format!("blk-{id}"), |s| s.opacity(1.))
                    })
                    .child(language_label(lang))
                    .child(reveal(
                        div()
                            .id(("code-lang-chevron", id))
                            .child(Icon::new(IconName::ChevronDown).xsmall()),
                    ))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_language_menu(id, event.position(), window, cx);
                    })),
            )
            .child(reveal(
                h_flex()
                    .id(("code-copy", id))
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.foreground))
                    .child(
                        Icon::new(if copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        })
                        .xsmall(),
                    )
                    .child(if copied { "Copied" } else { "Copy" })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.copy_code(id, cx);
                    })),
            ));
        v_flex()
            .flex_1()
            .min_w_0()
            .rounded_xl()
            .bg(theme.accent)
            .border_1()
            .border_color(theme.border)
            .cursor_text()
            .child(header)
            .child(
                div()
                    .px_4()
                    .pb(px(14.))
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(size))
                    .line_height(px(line_h))
                    .child(body),
            )
            .into_any_element()
    }

    fn open_language_menu(
        &mut self,
        id: u64,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.index_of(id) else { return };
        let Kind::Code(lang) = &self.doc.blocks[ix].kind else {
            return;
        };
        let current = canonical(lang.split_whitespace().next().unwrap_or(""));
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            LANGUAGES
                .iter()
                .fold(menu, |menu, (lang, label)| {
                    let this = this.clone();
                    menu.item(
                        PopupMenuItem::new(*label)
                            .checked(current == *lang)
                            .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                this.update(cx, |editor, cx| {
                                    editor.set_code_language(id, lang, cx)
                                })
                                .ok();
                            }),
                    )
                })
                .min_w(px(180.))
                .max_h(px(360.))
                .scrollable(true)
        });
        self.show_menu(menu, position, window, cx);
    }

    /// Sets block `id`'s fence language, keeping anything after it on the info line
    /// (`py title=x` → `rust title=x`).
    pub(super) fn set_code_language(&mut self, id: u64, lang: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(id) else { return };
        let Kind::Code(old) = &self.doc.blocks[ix].kind else {
            return;
        };
        let rest = old.split_once(char::is_whitespace).map(|(_, r)| r.trim());
        let info = match rest {
            Some(rest) if !rest.is_empty() => format!("{lang} {rest}").trim().to_string(),
            _ => lang.to_string(),
        };
        if info == *old {
            return;
        }
        self.checkpoint();
        self.doc.blocks[ix].set_kind(Kind::Code(info.clone()));
        if self.active == Some(ix) {
            let lang = (!info.is_empty()).then_some(info);
            self.input
                .update(cx, |input, cx| input.set_code_language(lang, cx));
        }
        self.changed(cx);
    }

    fn copy_code(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(id) else { return };
        let text = if self.active == Some(ix) {
            self.input.read(cx).value().to_string()
        } else {
            self.doc.blocks[ix].text.clone()
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(id);
        cx.notify();
        self._copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            this.update(cx, |this, cx| {
                if this.copied == Some(id) {
                    this.copied = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}

/// Code as `RichText` draws it while editing (same text, same colors), so opening the block
/// doesn't change how it looks.
fn code_text(code: &str, lang: &str, theme: &Theme) -> AnyElement {
    if code.is_empty() {
        return div().child(" ").into_any_element();
    }
    StyledText::new(code.to_string())
        .with_highlights(highlight(lang, code, &theme.highlight_theme.style.syntax))
        .into_any_element()
}
