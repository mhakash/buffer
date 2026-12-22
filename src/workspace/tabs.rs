//! Tabs: each keeps its own place and back / forward history. One set of page views serves them
//! all: switching tab stashes the place shown and shows the other tab's (`show_place`).

use gpui_kit::component::{
    Icon, Sizable, Theme, h_flex,
    menu::{ContextMenuExt as _, PopupMenuItem},
};
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, DragMoveEvent, FontWeight, MouseButton, SharedString, Window,
    assets::IconName, div, prelude::*, px,
};

use super::Workspace;
use crate::{
    components::icon_button,
    deeplink::Link,
    history::{History, Place},
    pages::Page,
};

/// A tab title is cut off past this width.
const TAB_MAX_W: f32 = 180.;
const TAB_MIN_W: f32 = 72.;

pub(super) struct Tab {
    /// Stable across reordering: element ids and drags follow it.
    id: u64,
    place: Place,
    history: History<Place>,
}

impl Tab {
    pub(super) fn new(place: Place) -> Self {
        Self::with_history(place, History::default())
    }

    fn with_history(place: Place, history: History<Place>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            place,
            history,
        }
    }
}

/// Drag payload of a tab being moved.
#[derive(Clone)]
pub(super) struct TabDrag {
    id: u64,
    icon: IconName,
    title: SharedString,
}

/// What follows the pointer while a tab is dragged.
struct TabDragPreview(TabDrag);

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .max_w(px(TAB_MAX_W))
            .h(px(26.))
            .px_2()
            .gap_1p5()
            .rounded_lg()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .bg(theme.secondary_active)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.foreground)
            .child(
                Icon::new(self.0.icon.clone())
                    .xsmall()
                    .text_color(theme.ring),
            )
            .child(div().min_w_0().truncate().child(self.0.title.clone()))
    }
}

/// Index `from` moved to `to`, with the other indices shifting to make room; returns where
/// index `keep` ends up.
fn moved_index(keep: usize, from: usize, to: usize) -> usize {
    if keep == from {
        to
    } else if from < keep && keep <= to {
        keep - 1
    } else if to <= keep && keep < from {
        keep + 1
    } else {
        keep
    }
}

impl Workspace {
    /// Every tab's place, for the session (none while there's only one).
    pub(super) fn tab_places(&self, cx: &gpui_kit::App) -> Vec<Place> {
        if self.tabs.len() < 2 {
            return Vec::new();
        }
        (0..self.tabs.len())
            .map(|ix| self.tab_place(ix, cx))
            .collect()
    }

    /// Saved tabs back, around the active one `restore` has just shown.
    pub(super) fn restore_tabs(&mut self, places: &[Place], active: usize) {
        if active < places.len() {
            self.tabs = places.iter().copied().map(Tab::new).collect();
            self.active_tab = active;
        } else {
            self.tabs = vec![Tab::new(Place::page(self.active))];
            self.active_tab = 0;
        }
    }

    fn tab_place(&self, ix: usize, cx: &gpui_kit::App) -> Place {
        if ix == self.active_tab {
            self.place(cx)
        } else {
            self.tabs[ix].place
        }
    }

    /// Puts the active tab's live place and history into its slot.
    fn stash_tab(&mut self, cx: &gpui_kit::App) {
        let place = self.place(cx);
        let tab = &mut self.tabs[self.active_tab];
        tab.place = place;
        tab.history = std::mem::take(&mut self.history);
    }

    /// Makes tab `ix` (already stashed away from) the active one and shows it.
    fn activate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active_tab = ix;
        self.history = std::mem::take(&mut self.tabs[ix].history);
        let place = self.valid(self.tabs[ix].place, cx);
        self.show_place(place, window, cx);
        self.tab_scroll.scroll_to_item(ix);
    }

    /// The dragged tab passes over tab `ix`: it takes that slot.
    fn drag_tab_over(&mut self, id: u64, ix: usize, cx: &mut Context<Self>) {
        self.dragging_tab = Some(id);
        let Some(from) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        if from != ix {
            let tab = self.tabs.remove(from);
            self.tabs.insert(ix, tab);
            self.active_tab = moved_index(self.active_tab, from, ix);
        }
        cx.notify();
    }

    pub(super) fn end_tab_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging_tab.take().is_some() {
            cx.notify();
        }
    }

    /// `place` with what was deleted since it was shown taken out.
    fn valid(&self, mut place: Place, cx: &gpui_kit::App) -> Place {
        if place
            .note
            .is_some_and(|id| !self.notes.read(cx).store().read(cx).exists(id))
        {
            place.note = None;
        }
        if place
            .task
            .is_some_and(|id| self.store.read(cx).task(id).is_none())
        {
            place.task = None;
        }
        place
    }

    pub(super) fn select_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix == self.active_tab || ix >= self.tabs.len() {
            return;
        }
        self.stash_tab(cx);
        self.activate_tab(ix, window, cx);
    }

    /// The next (`step` 1) or previous (-1) tab, wrapping around.
    pub(super) fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.tabs.len() as isize;
        let ix = (self.active_tab as isize + step).rem_euclid(len) as usize;
        self.select_tab(ix, window, cx);
    }

    /// A new tab right after the active one, showing `place`.
    pub(super) fn open_tab(
        &mut self,
        place: Place,
        history: History<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stash_tab(cx);
        let ix = self.active_tab + 1;
        self.tabs.insert(ix, Tab::with_history(place, history));
        self.activate_tab(ix, window, cx);
    }

    /// A new tab on the Tasks page, like a browser's start page.
    pub(super) fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(Place::page(Page::Tasks), History::default(), window, cx);
    }

    /// A copy of tab `ix`, history included, opened after it.
    pub(super) fn duplicate_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(ix, window, cx);
        let place = self.place(cx);
        let history = self.history.clone();
        self.open_tab(place, history, window, cx);
    }

    /// Closes tab `ix`; the last tab stays.
    pub(super) fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 || ix >= self.tabs.len() {
            return;
        }
        if ix != self.active_tab {
            self.tabs.remove(ix);
            if ix < self.active_tab {
                self.active_tab -= 1;
            }
            cx.notify();
            return;
        }
        self.tabs.remove(ix);
        self.activate_tab(ix.min(self.tabs.len() - 1), window, cx);
    }

    /// Closes every tab but `ix`.
    fn close_other_tabs(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(ix, window, cx);
        let keep = self.tabs.swap_remove(self.active_tab);
        self.tabs = vec![keep];
        self.active_tab = 0;
        cx.notify();
    }

    /// A tab's icon and title: its note's or task's title, its Labs tool, else the page's name.
    fn tab_label(&self, ix: usize, cx: &gpui_kit::App) -> (IconName, SharedString) {
        let place = self.tab_place(ix, cx);
        if let Some(tool) = place.lab.filter(|_| place.page == Page::Labs) {
            return (tool.icon(), tool.label().into());
        }
        let note = place.note.and_then(|id| {
            self.notes
                .read(cx)
                .store()
                .read(cx)
                .note(id)
                .map(|n| n.title())
        });
        if let Some(title) = note {
            return (IconName::FileText, title.into());
        }
        let task = place
            .task
            .and_then(|id| self.store.read(cx).task(id).map(|t| t.title.clone()));
        match task {
            Some(title) if !title.is_empty() => (place.page.icon(), title.into()),
            _ => (place.page.icon(), place.page.label().into()),
        }
    }

    /// The tab strip after back / forward: tabs (only when there's more than one) and ＋.
    pub(super) fn render_tabs(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let new_tab = icon_button(
            "new-tab",
            IconName::Plus,
            theme.muted_foreground,
            crate::actions::keys("New tab (⌘T)"),
        )
        .xsmall()
        .flex_none()
        .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx)));
        let tabs: Vec<AnyElement> = if self.tabs.len() > 1 {
            (0..self.tabs.len())
                .map(|ix| self.render_tab(ix, theme, cx))
                .collect()
        } else {
            Vec::new()
        };
        h_flex()
            .w_0()
            .flex_1()
            .min_w_0()
            .ml_2()
            .gap_1()
            .child(
                h_flex()
                    .id("tabs")
                    .min_w_0()
                    .gap_1()
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(tabs),
            )
            .child(super::title_control(new_tab))
            .into_any_element()
    }

    fn render_tab(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let active = ix == self.active_tab;
        let id = self.tabs[ix].id;
        let dragged = self.dragging_tab == Some(id);
        let (icon, title) = self.tab_label(ix, cx);
        let group = SharedString::from(format!("tab-{id}"));
        let drag = TabDrag {
            id,
            icon: icon.clone(),
            title: title.clone(),
        };
        let this = cx.entity().downgrade();
        let close = icon_button(
            ("tab-close", id),
            IconName::X,
            theme.muted_foreground,
            crate::actions::keys("Close tab (⌘W)"),
        )
        .xsmall()
        .flex_none()
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.close_tab(ix, window, cx);
        }));
        h_flex()
            .id(("tab", id))
            .group(group.clone())
            .flex_shrink(1.)
            .min_w(px(TAB_MIN_W))
            .max_w(px(TAB_MAX_W))
            .h(px(26.))
            .pl_2()
            .pr_0p5()
            .gap_1p5()
            .rounded_lg()
            .text_xs()
            .cursor_pointer()
            .when(active, |s| {
                s.bg(theme.secondary_active)
                    .text_color(theme.foreground)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |s| {
                s.text_color(theme.muted_foreground)
                    .hover(|s| s.bg(theme.secondary))
            })
            .when(dragged, |s| s.opacity(0.4))
            .on_drag(drag, |drag: &TabDrag, _, _, cx| {
                cx.new(|_| TabDragPreview(drag.clone()))
            })
            // Over the far half of a neighbour, the dragged tab takes its slot (the half keeps
            // tabs of different widths from swapping back and forth).
            .on_drag_move::<TabDrag>(cx.listener(
                move |this, event: &DragMoveEvent<TabDrag>, _, cx| {
                    let pos = event.event.position;
                    if !event.bounds.contains(&pos) {
                        return;
                    }
                    let dragged = event.drag(cx).id;
                    let Some(from) = this.tabs.iter().position(|t| t.id == dragged) else {
                        return;
                    };
                    let center = event.bounds.center().x;
                    let past = (from < ix && pos.x > center) || (from > ix && pos.x < center);
                    if from == ix || past {
                        this.drag_tab_over(dragged, ix, cx);
                    }
                },
            ))
            // Take the press, so the title bar doesn't start moving the window (on Windows the
            // bar's drag area beneath must be hidden too, see `title_control`)...
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .occlude()
            // ...which hides the root's drop target as well.
            .on_drop::<TabDrag>(cx.listener(|this, _, _, cx| this.end_tab_drag(cx)))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_tab(ix, window, cx)),
            )
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.select_tab(ix, window, cx)
                }),
            )
            .child(Icon::new(icon).xsmall().flex_none().text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            }))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(
                div()
                    .flex_none()
                    .opacity(if active { 1. } else { 0. })
                    .group_hover(group, |s| s.opacity(1.))
                    .child(close),
            )
            .context_menu(move |menu, _, _| {
                let (dup, close, others) = (this.clone(), this.clone(), this.clone());
                let link = this.clone();
                menu.item(
                    PopupMenuItem::new("Duplicate tab")
                        .icon(IconName::CopyPlus)
                        .on_click(move |_, window, cx| {
                            dup.update(cx, |w, cx| w.duplicate_tab(ix, window, cx)).ok();
                        }),
                )
                .item(
                    PopupMenuItem::new("Copy link")
                        .icon(IconName::Link)
                        .on_click(move |_, window, cx| {
                            let Ok(place) = link.read_with(cx, |w, cx| w.tab_place(ix, cx)) else {
                                return;
                            };
                            let link = Link::here(Link::of_place(place), cx);
                            crate::deeplink::copy(&link, window, cx);
                        }),
                )
                .separator()
                .item(PopupMenuItem::new("Close tab").icon(IconName::X).on_click(
                    move |_, window, cx| {
                        close.update(cx, |w, cx| w.close_tab(ix, window, cx)).ok();
                    },
                ))
                .item(
                    PopupMenuItem::new("Close other tabs").on_click(move |_, window, cx| {
                        others
                            .update(cx, |w, cx| w.close_other_tabs(ix, window, cx))
                            .ok();
                    }),
                )
                .min_w(px(180.))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::moved_index;

    #[test]
    fn indices_follow_a_moved_tab() {
        // [a b c d]: b (1) moves to 3 → [a c d b].
        assert_eq!(moved_index(1, 1, 3), 3);
        assert_eq!(moved_index(2, 1, 3), 1);
        assert_eq!(moved_index(3, 1, 3), 2);
        assert_eq!(moved_index(0, 1, 3), 0);
        // d (3) moves to 0 → [d a b c].
        assert_eq!(moved_index(0, 3, 0), 1);
        assert_eq!(moved_index(2, 3, 0), 3);
    }
}
