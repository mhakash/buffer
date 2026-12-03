//! The link editor: ⌘K (or the link card's edit button) opens a small popover under the link
//! with its title and URL, like Notion. Enter saves, Esc or clicking away cancels, Tab switches
//! fields. On text that isn't a link it makes one, labelled with the selection.

use std::ops::Range;

use gpui_kit::component::input::{Escape, IndentInline, Input, InputEvent, OutdentInline};
use gpui_kit::component::{Sizable, Theme, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, Focusable, FontWeight, MouseButton, Pixels, Point, Window,
    anchored, deferred, div, prelude::*, px,
};

use super::BlockEditor;
use super::link_markdown;
use super::rich::{EditLink, RichTextState};
use gpui_kit::component::input::InputState;

pub(super) struct LinkEdit {
    /// Source range of the active text replaced on save.
    range: Range<usize>,
    existing: bool,
    at: Point<Pixels>,
}

/// What a save writes: no URL keeps just the title; a URL with no other title stays bare.
fn link_text(title: &str, url: &str) -> String {
    let (title, url) = (title.trim(), url.trim());
    if url.is_empty() {
        return title.to_string();
    }
    let bare = crate::tasks::is_url(url) && !url.contains(char::is_whitespace);
    if (title.is_empty() || title == url) && bare {
        return url.to_string();
    }
    link_markdown(if title.is_empty() { url } else { title }, url)
}

impl BlockEditor {
    pub(super) fn on_edit_link(
        &mut self,
        _: &Entity<RichTextState>,
        _: &EditLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_link_edit(window, cx);
    }

    /// Open the link editor on the link at the caret, or on the selection.
    pub(super) fn open_link_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.input.read(cx).link_edit_target() else {
            return;
        };
        self.link_edit = Some(LinkEdit {
            range: target.range,
            existing: target.existing,
            at: target.at,
        });
        let focus_title = target.label.is_empty() && target.existing;
        self.link_title.update(cx, |input, cx| {
            input.set_value(target.label, window, cx);
        });
        self.link_url.update(cx, |input, cx| {
            input.set_value(target.url, window, cx);
        });
        let field = if focus_title {
            &self.link_title
        } else {
            &self.link_url
        };
        field.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn link_editing(&self) -> bool {
        self.link_edit.is_some()
    }

    pub(super) fn link_edit_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.link_title.focus_handle(cx).is_focused(window)
            || self.link_url.focus_handle(cx).is_focused(window)
    }

    /// Write the fields back (`remove`: drop the link, keep its title).
    fn save_link_edit(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.link_edit.take() else {
            return;
        };
        let title = self.link_title.read(cx).value().to_string();
        let url = if remove {
            String::new()
        } else {
            self.link_url.read(cx).value().to_string()
        };
        let text = link_text(&title, &url);
        self.input.update(cx, |input, cx| {
            input.replace_source(edit.range, &text, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_link_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_edit.take().is_some() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    pub(super) fn on_link_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.link_edit.is_none() {
            return;
        }
        match event {
            InputEvent::PressEnter { .. } => self.save_link_edit(false, window, cx),
            // Clicking away cancels (moving between the two fields doesn't).
            InputEvent::Blur => cx.defer_in(window, |this, window, cx| {
                if this.link_edit.is_some() && !this.link_edit_focused(window, cx) {
                    this.link_edit = None;
                    this.deactivate_if_unfocused(window, cx);
                    cx.notify();
                }
            }),
            _ => {}
        }
    }

    fn switch_link_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.link_title.focus_handle(cx).is_focused(window) {
            &self.link_url
        } else {
            &self.link_title
        };
        next.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
    }

    pub(super) fn render_link_edit(&self, theme: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let edit = self.link_edit.as_ref()?;
        let muted = theme.muted_foreground;
        let label = |text: &'static str| {
            div()
                .w(px(36.))
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(text)
        };
        let field = |name: &'static str, input: &Entity<InputState>| {
            h_flex()
                .gap_2()
                .items_center()
                .child(label(name))
                .child(div().flex_1().min_w_0().child(Input::new(input).small()))
        };
        let body = v_flex()
            .id("link-edit")
            .occlude()
            .w(px(360.))
            .p_2()
            .gap_1p5()
            .rounded_xl()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .text_size(px(13.))
            .line_height(px(18.))
            .font_weight(FontWeight::NORMAL)
            .text_color(theme.popover_foreground)
            // A press on the padding mustn't take focus from the fields.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.cancel_link_edit(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.switch_link_field(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.switch_link_field(window, cx);
            }))
            .child(field("Title", &self.link_title))
            .child(field("URL", &self.link_url))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .pt_0p5()
                    .text_xs()
                    .text_color(muted)
                    .child("Enter to save · Esc to cancel")
                    .when(edit.existing, |d| {
                        let hover = theme.secondary;
                        d.child(
                            div()
                                .id("link-edit-remove")
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .child("Remove link")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.save_link_edit(true, window, cx);
                                    }),
                                ),
                        )
                    }),
            );
        Some(
            deferred(
                anchored()
                    .position(edit.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(body),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::link_text;

    #[test]
    fn saving_writes_the_simplest_markdown() {
        assert_eq!(link_text("Docs", "https://x.y"), "[Docs](https://x.y)");
        assert_eq!(link_text("", "https://x.y"), "https://x.y");
        assert_eq!(link_text("https://x.y", "https://x.y"), "https://x.y");
        assert_eq!(link_text("Docs", ""), "Docs");
        assert_eq!(
            link_text("", "notes/a b.md"),
            "[notes/a b.md](<notes/a b.md>)"
        );
        assert_eq!(
            link_text(" Q ", " https://x.y/1) "),
            "[Q](<https://x.y/1)>)"
        );
    }
}
