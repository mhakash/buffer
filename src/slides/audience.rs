//! The audience window: only the slide, following the [`Show`] the presenter drives — full screen
//! on a second display, or a plain window to share in a call. Keys typed here drive the show too.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Pixels, Render, Styled, Subscription, Window, div,
};

use super::{
    render,
    show::{Show, key_name},
};

pub struct Audience {
    show: Entity<Show>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    focus_handle: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Audience {
    pub fn new(
        show: Entity<Show>,
        fullscreen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&show, |_, _, cx| cx.notify()),
            // Closed by hand: the console stays, without its audience.
            cx.on_release(|this, cx| {
                this.show.update(cx, |s, cx| {
                    s.audience = false;
                    cx.notify();
                })
            }),
        ];
        if fullscreen {
            window.defer(cx, |window, _| {
                if !window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            });
        }
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            show,
            bounds: Rc::new(Cell::new(Bounds::default())),
            focus_handle,
            _subs: subs,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if k.modifiers.secondary(cx) || k.modifiers.control {
            return;
        }
        let key = key_name(k);
        cx.stop_propagation();
        if key == "f" {
            window.toggle_fullscreen();
            return;
        }
        self.show
            .update(cx, |s, cx| s.key(&key, k.modifiers.shift, 4, cx));
    }
}

impl Render for Audience {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let show = self.show.read(cx);
        div()
            .id("audience")
            .track_focus(&self.focus_handle)
            .size_full()
            .on_key_down(cx.listener(Self::key))
            .child(render::stage(
                show,
                &self.show,
                f32::from(viewport.width),
                f32::from(viewport.height),
                self.bounds.clone(),
                cx,
            ))
    }
}
