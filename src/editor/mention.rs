//! The `@` menu: `@` typed at the start of a text block, or after a space or bracket, opens it
//! under the `@` with its own search field (focused). It lists the notes, most recently edited
//! first; Enter or a click mentions the page. Tab, `#` or a row's chevron lists that page's
//! sections (its headings) instead; ⇧Tab or Backspace on an empty search goes back. Esc, a
//! leading space, or a space after a query with no match closes it and puts the query back
//! after the `@`; Backspace on an empty page search drops the `@`. The mention replaces the `@`
//! (`crate::notes::mentions` has the Markdown).

use std::ops::Range;

use gpui_kit::component::{
    Icon, Sizable, Theme, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable, FontWeight, MouseButton, SharedString, Window,
    anchored, assets::IconName, deferred, div, prelude::*, px,
};

use super::{BlockEditor, model::Kind};
use crate::notes::{
    NoteId,
    mentions::{Section, mention_markdown, sections},
    split,
};

/// Pages listed at most (the search narrows them).
const MAX_PAGES: usize = 50;

pub(super) struct MentionMenu {
    /// The block holding the `@`.
    block: u64,
    /// Source offset of the `@` in it.
    at: usize,
    selected: usize,
    /// Listing this page's sections instead of the pages.
    page: Option<Drill>,
}

struct Drill {
    id: NoteId,
    title: String,
    sections: Vec<Section>,
    /// The page search, restored on the way back.
    query: String,
}

enum Item {
    Page {
        id: NoteId,
        title: String,
        /// Titles of the pages above it.
        path: String,
    },
    Whole {
        id: NoteId,
        title: String,
    },
    Section {
        id: NoteId,
        title: String,
        section: Section,
    },
}

impl Item {
    fn markdown(&self) -> String {
        match self {
            Item::Page { id, title, .. } | Item::Whole { id, title } => {
                mention_markdown(*id, title, None)
            }
            Item::Section { id, title, section } => mention_markdown(*id, title, Some(section)),
        }
    }
}

impl BlockEditor {
    /// The `/` or `@` menu has the keyboard.
    pub(super) fn menu_open(&self) -> bool {
        self.slash.is_some() || self.mention.is_some()
    }

    /// After the active block's text went from `before` to `text`: an `@` just typed where a
    /// word starts opens the menu.
    pub(super) fn update_mention(
        &mut self,
        before: &str,
        text: &str,
        kind: &Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes.is_none()
            || self.mention.is_some()
            || !kind.is_text()
            || text.len() != before.len() + 1
        {
            return;
        }
        let caret = self.input.read(cx).selected_range();
        let Some(at) = caret.start.checked_sub(1).filter(|_| caret.is_empty()) else {
            return;
        };
        if text.get(at..caret.start) != Some("@") {
            return;
        }
        let word_start = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "([{\"'".contains(c));
        if word_start {
            self.open_mention(at, window, cx);
        }
    }

    fn open_mention(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        self.mention = Some(MentionMenu {
            block: self.doc.blocks[ix].id,
            at,
            selected: 0,
            page: None,
        });
        self.mention_scroll.scroll_to_item(0);
        self.mention_input.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.set_placeholder("Search pages", window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn mention_items(&self, query: &str, cx: &App) -> Vec<Item> {
        let (Some(menu), Some(notes)) = (&self.mention, &self.notes) else {
            return Vec::new();
        };
        let query = query.trim().to_lowercase();
        let store = notes.read(cx);
        match &menu.page {
            None => store
                .recent()
                .into_iter()
                .filter_map(|id| {
                    let title = store.note(id)?.title();
                    title.to_lowercase().contains(&query).then(|| Item::Page {
                        id,
                        path: store
                            .ancestors(id)
                            .iter()
                            .filter_map(|a| store.note(*a))
                            .map(|n| n.title())
                            .collect::<Vec<_>>()
                            .join(" / "),
                        title,
                    })
                })
                .take(MAX_PAGES)
                .collect(),
            Some(d) => {
                let whole =
                    (query.is_empty() || d.title.to_lowercase().contains(&query)).then(|| {
                        Item::Whole {
                            id: d.id,
                            title: d.title.clone(),
                        }
                    });
                let sections = d
                    .sections
                    .iter()
                    .filter(|s| s.text.to_lowercase().contains(&query))
                    .map(|s| Item::Section {
                        id: d.id,
                        title: d.title.clone(),
                        section: s.clone(),
                    });
                whole.into_iter().chain(sections).collect()
            }
        }
    }

    fn current_mention_items(&self, cx: &App) -> Vec<Item> {
        self.mention_items(&self.mention_input.read(cx).value(), cx)
    }

    /// List the sections of page `id`; `back` is the page search to return to, `query` the
    /// section search to start with.
    fn drill(
        &mut self,
        id: NoteId,
        title: String,
        back: String,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(notes) = &self.notes else { return };
        let text = notes.read(cx).read(id);
        let sections = sections(split(&text).content);
        let Some(menu) = &mut self.mention else {
            return;
        };
        menu.page = Some(Drill {
            id,
            title,
            sections,
            query: back,
        });
        menu.selected = 0;
        self.mention_scroll.scroll_to_item(0);
        let query = query.to_string();
        self.mention_input.update(cx, |i, cx| {
            i.set_value(query, window, cx);
            i.set_placeholder("Search sections", window, cx);
        });
        cx.notify();
    }

    /// Tab: into the highlighted page's sections.
    fn drill_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.mention.as_ref().map(|m| m.selected) else {
            return;
        };
        if let Some(Item::Page { id, title, .. }) =
            self.current_mention_items(cx).into_iter().nth(sel)
        {
            let back = self.mention_input.read(cx).value().to_string();
            self.drill(id, title, back, "", window, cx);
        }
    }

    /// Back from a page's sections to the pages.
    fn undrill(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drill) = self.mention.as_mut().and_then(|m| m.page.take()) else {
            return false;
        };
        if let Some(menu) = &mut self.mention {
            menu.selected = 0;
        }
        self.mention_scroll.scroll_to_item(0);
        self.mention_input.update(cx, |i, cx| {
            i.set_value(drill.query, window, cx);
            i.set_placeholder("Search pages", window, cx);
        });
        cx.notify();
        true
    }

    /// Replace source range `range` of the block that held the `@` with `text`, and go back
    /// to writing there.
    fn write_back(
        &mut self,
        block: u64,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.map(|ix| self.doc.blocks[ix].id) != Some(block) {
            return;
        }
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            if range.is_empty() && text.is_empty() {
                input.set_selected_range(range, cx);
            } else {
                input.replace_source(range, text, cx);
            }
        });
        cx.notify();
    }

    /// Where the `@` is now (`at..at + 1`), or just `at` if it's gone.
    fn at_sign(&self, at: usize, cx: &App) -> Range<usize> {
        if self.text(cx).get(at..at + 1) == Some("@") {
            at..at + 1
        } else {
            at..at
        }
    }

    /// Close the menu: `restore` puts the page search back after the `@`, otherwise the `@` goes.
    pub(super) fn close_mention(
        &mut self,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.mention.take() else {
            return;
        };
        let sign = self.at_sign(menu.at, cx);
        if restore {
            let query = match menu.page {
                Some(d) => d.query,
                None => self.mention_input.read(cx).value().to_string(),
            };
            self.write_back(menu.block, sign.end..sign.end, &query, window, cx);
        } else {
            self.write_back(menu.block, sign, "", window, cx);
        }
    }

    pub(super) fn apply_mention(
        &mut self,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.current_mention_items(cx).into_iter().nth(item) else {
            return;
        };
        let Some(menu) = self.mention.take() else {
            return;
        };
        let sign = self.at_sign(menu.at, cx);
        let markdown = format!("{} ", item.markdown());
        self.write_back(menu.block, sign, &markdown, window, cx);
    }

    pub(super) fn on_mention_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &self.mention else { return };
        match event {
            InputEvent::Change => {
                let raw = self.mention_input.read(cx).value().to_string();
                if raw.starts_with(char::is_whitespace) {
                    self.close_mention(true, window, cx);
                    return;
                }
                // `@Page#section`: on into the highlighted page's sections.
                if menu.page.is_none()
                    && let Some((page, rest)) = raw.split_once('#')
                {
                    let items = self.mention_items(page, cx);
                    let pick = items.get(menu.selected).or(items.first());
                    if let Some(Item::Page { id, title, .. }) = pick {
                        let (id, title, page, rest) =
                            (*id, title.clone(), page.to_string(), rest.to_string());
                        self.drill(id, title, page, &rest, window, cx);
                        return;
                    }
                }
                // Writing on past a query that matches nothing: it was text, not a mention.
                if raw.ends_with(char::is_whitespace) && self.mention_items(&raw, cx).is_empty() {
                    self.close_mention(true, window, cx);
                    return;
                }
                if let Some(menu) = &mut self.mention {
                    menu.selected = 0;
                }
                self.mention_scroll.scroll_to_item(0);
                cx.notify();
            }
            InputEvent::Blur => cx.defer_in(window, |this, window, cx| {
                if !this.mention_input.focus_handle(cx).is_focused(window) {
                    this.mention = None;
                    this.deactivate_if_unfocused(window, cx);
                    cx.notify();
                }
            }),
            _ => {}
        }
    }

    /// Enter: mention the highlighted row.
    pub(super) fn mention_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sel) = self.mention.as_ref().map(|m| m.selected) {
            self.apply_mention(sel, window, cx);
        }
    }

    /// Backspace in the search field: on an empty search it goes back to the pages, or closes
    /// the menu and drops the `@`.
    pub(super) fn mention_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.mention_input.read(cx).value().is_empty() {
            return;
        }
        cx.stop_propagation();
        if !self.undrill(window, cx) {
            self.close_mention(false, window, cx);
        }
    }

    /// Tab / ⇧Tab: into the highlighted page's sections / back to the pages.
    pub(super) fn mention_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if step > 0 {
            self.drill_selected(window, cx);
        } else {
            self.undrill(window, cx);
        }
    }

    /// ↑/↓ while the menu is open; false when it isn't.
    pub(super) fn move_mention(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        if self.mention.is_none() {
            return false;
        }
        let n = self.current_mention_items(cx).len().max(1) as isize;
        let Some(menu) = &mut self.mention else {
            return false;
        };
        menu.selected = (menu.selected as isize + step).rem_euclid(n) as usize;
        self.mention_scroll.scroll_to_item(menu.selected);
        cx.notify();
        true
    }

    pub(super) fn render_mention(&self, theme: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let menu = self.mention.as_ref()?;
        // Always drawn: focus leaves a search field that isn't.
        let input = self.input.read(cx);
        let at = input
            .point_below(menu.at)
            .or_else(|| input.text_bounds().map(|b| b.bottom_left()))
            .unwrap_or_default();
        let items = self.current_mention_items(cx);
        let selected = menu.selected.min(items.len().saturating_sub(1));
        let muted = theme.muted_foreground;
        let note = |text: SharedString| div().px_2().py_1().text_xs().text_color(muted).child(text);
        let empty = match &menu.page {
            _ if !items.is_empty() => None,
            None => Some("No matching pages"),
            Some(_) => Some("No matching sections"),
        };
        let no_sections = menu
            .page
            .as_ref()
            .is_some_and(|d| d.sections.is_empty() && !items.is_empty());
        let rows = items.into_iter().enumerate().map(|(i, item)| {
            let group = SharedString::from(format!("mention-row-{i}"));
            let row = h_flex()
                .id(("mention-item", i))
                .group(group.clone())
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_lg()
                .text_sm()
                .cursor_pointer()
                .when(i == selected, |s| s.bg(theme.secondary_active))
                .when(i != selected, |s| s.hover(|s| s.bg(theme.secondary)))
                // Mouse down, so the search field keeps focus.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.apply_mention(i, window, cx);
                    }),
                );
            match item {
                Item::Page { title, path, .. } => row
                    .child(Icon::new(IconName::FileText).small().text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(title))
                            .when(!path.is_empty(), |d| {
                                d.child(div().truncate().text_xs().text_color(muted).child(path))
                            }),
                    )
                    .child(
                        div()
                            .id(("mention-into", i))
                            .flex_none()
                            .p_0p5()
                            .rounded_md()
                            .when(i != selected, |d| {
                                d.opacity(0.).group_hover(group, |s| s.opacity(1.))
                            })
                            .hover(|s| s.bg(theme.secondary))
                            .child(Icon::new(IconName::ChevronRight).small().text_color(muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(menu) = &mut this.mention {
                                        menu.selected = i;
                                    }
                                    this.drill_selected(window, cx);
                                }),
                            ),
                    ),
                Item::Whole { .. } => row
                    .child(Icon::new(IconName::FileText).small().text_color(muted))
                    .child("Whole page"),
                Item::Section { section, .. } => row
                    .pl(px(8. + section.level.saturating_sub(1) as f32 * 12.))
                    .child(Icon::new(IconName::Hash).small().text_color(muted))
                    .child(div().min_w_0().truncate().child(section.text)),
            }
        });
        let header = menu.page.as_ref().map(|d| {
            h_flex()
                .id("mention-back")
                .gap_1p5()
                .px_2()
                .py_1()
                .rounded_lg()
                .text_xs()
                .text_color(muted)
                .cursor_pointer()
                .hover(|s| s.bg(theme.secondary))
                .child(Icon::new(IconName::ArrowLeft).xsmall().text_color(muted))
                .child(div().min_w_0().truncate().child(d.title.clone()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.undrill(window, cx);
                    }),
                )
        });
        let list = v_flex()
            .id("mention-list")
            .max_h(px(300.))
            .overflow_y_scroll()
            .track_scroll(&self.mention_scroll)
            .children(rows);
        let search = Input::new(&self.mention_input)
            .small()
            .appearance(false)
            .prefix(Icon::new(IconName::AtSign).small().text_color(muted));
        let hint = if menu.page.is_some() {
            crate::actions::keys("↵ mention · ⇧⇥ back to pages")
        } else {
            crate::actions::keys("↵ mention · ⇥ or # for sections")
        };
        let body = v_flex()
            .id("mention-menu")
            .occlude()
            .w(px(300.))
            .p_1()
            .rounded_xl()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::NORMAL)
            .text_color(theme.popover_foreground)
            // A press on the menu's padding mustn't take focus from the search field.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .pb_1()
                    .mb_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(search),
            )
            .children(header)
            .children(empty.map(|e| note(e.into())))
            .child(list)
            .when(no_sections, |d| {
                d.child(note("No headings on this page".into()))
            })
            .child(
                div()
                    .mt_1()
                    .pt_1()
                    .px_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(muted)
                    .child(hint),
            );
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(body),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}
