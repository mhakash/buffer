//! Tabs: each keeps its own place and back / forward history. One set of page views serves them
//! all: switching tab stashes the place shown and shows the other tab's (`show_place`).

use gpui_kit::component::{
    Icon, Sizable, Theme, h_flex,
    menu::{ContextMenuExt as _, PopupMenuItem},
};
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, SharedString, Window,
    assets::IconName, div, prelude::*, px,
};

use super::Workspace;
use crate::{
    components::icon_button,
    history::{History, Place},
    pages::Page,
};

/// A tab title is cut off past this width.
const TAB_MAX_W: f32 = 180.;
const TAB_MIN_W: f32 = 72.;

pub(super) struct Tab {
    place: Place,
    history: History<Place>,
}

impl Tab {
    pub(super) fn new(place: Place) -> Self {
        Self {
            place,
            history: History::default(),
        }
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
        self.tabs.insert(ix, Tab { place, history });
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

    /// A tab's icon and title: its note's or task's title, else the page's name.
    fn tab_label(&self, ix: usize, cx: &gpui_kit::App) -> (IconName, SharedString) {
        let place = self.tab_place(ix, cx);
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
            "New tab (⌘T)",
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
            .id("tabs")
            .flex_1()
            .min_w_0()
            .ml_2()
            .gap_1()
            .overflow_x_hidden()
            .children(tabs)
            .child(new_tab)
            .into_any_element()
    }

    fn render_tab(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let active = ix == self.active_tab;
        let (icon, title) = self.tab_label(ix, cx);
        let group = SharedString::from(format!("tab-{ix}"));
        let this = cx.entity().downgrade();
        let close = icon_button(
            ("tab-close", ix),
            IconName::X,
            theme.muted_foreground,
            "Close tab (⌘W)",
        )
        .xsmall()
        .flex_none()
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.close_tab(ix, window, cx);
        }));
        h_flex()
            .id(("tab", ix as u64))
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
            // Take the press, so the title bar doesn't start moving the window.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
                theme.primary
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
                menu.item(
                    PopupMenuItem::new("Duplicate tab")
                        .icon(IconName::CopyPlus)
                        .on_click(move |_, window, cx| {
                            dup.update(cx, |w, cx| w.duplicate_tab(ix, window, cx)).ok();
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
