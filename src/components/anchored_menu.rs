//! A popup menu opened at a point (a click) over a view, dismissed with the view's focus back.

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    AnyElement, Context, DismissEvent, Entity, Focusable, IntoElement, ParentElement, Pixels,
    Point, Subscription, WeakEntity, Window, anchored, deferred, px,
};

/// A menu shown at `position` until it is dismissed.
pub struct AnchoredMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _dismiss: Subscription,
}

impl AnchoredMenu {
    /// Shows `menu` and focuses it; `on_dismiss` runs when it closes (the owner drops it).
    pub fn open<T: 'static>(
        menu: Entity<PopupMenu>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<T>,
        on_dismiss: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    ) -> Self {
        let dismiss = cx.subscribe_in(
            &menu,
            window,
            move |this, _, _: &DismissEvent, window, cx| on_dismiss(this, window, cx),
        );
        menu.focus_handle(cx).focus(window, cx);
        nudge(menu.downgrade(), 4, window);
        cx.notify();
        Self {
            menu,
            position,
            _dismiss: dismiss,
        }
    }

    pub fn render(&self) -> AnyElement {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(8.))
                .child(self.menu.clone()),
        )
        .with_priority(2)
        .into_any_element()
    }
}

/// Re-notifies a just-opened menu for a few frames: its list lays out after the first paint.
pub fn nudge(menu: WeakEntity<PopupMenu>, frames: u8, window: &mut Window) {
    if frames == 0 {
        return;
    }
    window.on_next_frame(move |window, cx| {
        if menu.update(cx, |_, cx| cx.notify()).is_ok() {
            nudge(menu, frames - 1, window);
        }
    });
}
