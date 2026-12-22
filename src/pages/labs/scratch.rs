//! Scratch: a plain-text pad, like Notepad. Nothing is formatted or rendered.

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, h_flex,
    input::{InputEvent, Textarea, TextareaState},
};
use gpui_kit::{
    ClipboardItem, Context, Entity, IntoElement, Render, Subscription, Window, assets::IconName,
    div, prelude::*, px,
};

use super::TextFile;
use crate::components::confirm::confirm;

pub(super) const FILE: &str = "labs/scratch.txt";
const GROUP: &str = "labs-scratch";

pub struct ScratchView {
    text: Entity<TextareaState>,
    file: TextFile,
    _subscriptions: Vec<Subscription>,
}

impl ScratchView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (file, saved) = TextFile::open(FILE);
        let text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder("Paste or type anything");
            state.set_value(saved, window, cx);
            state
        });
        let subscriptions = vec![cx.subscribe(&text, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.file.touch(cx, Self::save);
            }
        })];
        // The page goes away with its workspace: keep what was typed in the last moment.
        cx.on_release(|this, cx| this.flush(cx)).detach();
        Self {
            text,
            file,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |t, cx| t.focus(window, cx));
    }

    fn value(&self, cx: &gpui_kit::App) -> String {
        self.text.read(cx).value().to_string()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.write(cx);
    }

    fn write(&mut self, cx: &gpui_kit::App) {
        let text = self.value(cx);
        self.file.write(&text);
    }

    pub fn flush(&mut self, cx: &gpui_kit::App) {
        if self.file.dirty {
            self.write(cx);
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.value(cx)));
    }

    /// Asks first, then empties the pad and removes its file.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.value(cx).is_empty() {
            return;
        }
        let this = cx.entity().downgrade();
        let text = self.text.clone();
        confirm(
            window,
            cx,
            "Clear Scratch?",
            "Everything in the pad is removed.",
            "Clear",
            move |window, cx| {
                text.update(cx, |t, cx| t.set_value("", window, cx));
                this.update(cx, |this, cx| {
                    this.save(cx);
                    cx.notify();
                })
                .ok();
            },
        );
    }
}

impl Render for ScratchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let action = |id: &'static str, icon: IconName, label: &'static str| {
            h_flex()
                .id(id)
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(Icon::new(icon).xsmall())
                .child(label)
        };
        div()
            .group(GROUP)
            .relative()
            .size_full()
            .rounded_2xl()
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(
                div().size_full().px_5().py_4().child(
                    Textarea::new(&self.text)
                        .appearance(false)
                        .bordered(false)
                        .h_full()
                        .with_size(gpui_kit::component::Size::XSmall)
                        .text_size(px(15.)),
                ),
            )
            .child(
                h_flex()
                    .absolute()
                    .top(px(10.))
                    .right(px(16.))
                    .gap_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .opacity(0.)
                    .group_hover(GROUP, |s| s.opacity(1.))
                    .child(
                        action("labs-scratch-copy", IconName::Copy, "Copy")
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(
                        action("labs-scratch-clear", IconName::Eraser, "Clear")
                            .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
                    ),
            )
    }
}
