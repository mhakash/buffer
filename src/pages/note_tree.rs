//! The Notes section of the sidebar, Notion-style: a search field, then every note as a tree
//! of one-line rows (sub-pages nested under a disclosure chevron, in the order of their page
//! blocks). Rows drag to reorder or nest; hover shows add-sub-page and a menu. Opening and
//! creating notes goes through [`TreeEvent`] (Workspace switches to the Notes page); the tree
//! only moves and deletes.
//!
//! Dragging: one handler on the list maps the pointer to a row from the last layout (rows are
//! all `ROW_H`), so there are no gaps between targets. Top 30% of a row = before it, bottom
//! 30% = after it, the middle = inside it; below the rows = end of the top level. A collapsed
//! note held over opens after `EXPAND_MS`. Releasing anywhere on the tree drops.

use std::{collections::HashSet, time::Duration};

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme, h_flex,
    input::{Escape, Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, ClickEvent, Context, DragMoveEvent, Entity, EventEmitter, FocusHandle, FontWeight,
    ScrollHandle, SharedString, Subscription, Task, Window, assets::IconName, div, prelude::*, px,
};

use super::notes::{NoteSelected, NotesPage, delete_message};
use crate::{
    components::{confirm::confirm_delete, icon_button},
    notes::{IndexChanged, NoteId, NoteStore, Placement, search},
};

pub const ROW_H: f32 = 28.;
/// Extra left padding per nesting level.
const INDENT: f32 = 12.;
/// Hovering a collapsed note this long while dragging opens it.
const EXPAND_MS: u64 = 600;
/// Search starts this long after the last keystroke.
const SEARCH_DELAY_MS: u64 = 120;

pub enum TreeEvent {
    Open(NoteId),
    /// ⌘-click or the row menu: open in a new tab.
    OpenInNewTab(NoteId),
    /// New note; a sub-page of the given note, if any.
    Create(Option<NoteId>),
}

/// What a dragged row would do if dropped now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DropTarget {
    Row(NoteId, Placement),
    /// Below the rows: the end of the top level.
    End,
    /// On the "Notes" header: the end of the top level too.
    Header,
}

/// A visible row, as last laid out.
#[derive(Clone, Copy)]
struct Row {
    id: NoteId,
    depth: usize,
    has_children: bool,
    expanded: bool,
}

#[derive(Clone)]
struct NoteDrag {
    id: NoteId,
    title: SharedString,
}

struct NoteDragPreview {
    title: SharedString,
}

impl Render for NoteDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .h(px(ROW_H))
            .px_2()
            .gap_2()
            .rounded_md()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .text_sm()
            .text_color(theme.foreground)
            .child(
                Icon::new(IconName::FileText)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .child(self.title.clone())
    }
}

pub struct NoteTree {
    store: Entity<NoteStore>,
    selected: Option<NoteId>,
    /// The Notes page is showing (otherwise nothing is highlighted).
    active: bool,
    expanded: HashSet<NoteId>,
    search: Entity<InputState>,
    /// Notes matching the search, newest edit first (filled in the background).
    results: Vec<NoteId>,
    /// A search is running for the current query.
    pending: bool,
    _searching: Option<Task<()>>,
    drop_target: Option<DropTarget>,
    /// The note being dragged and everything under it (no target inside it).
    dragging: Option<Vec<NoteId>>,
    /// Rows of the last render, top to bottom.
    layout: Vec<Row>,
    scroll: ScrollHandle,
    _expand_timer: Option<Task<()>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl NoteTree {
    pub fn new(notes: &Entity<NotesPage>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = notes.read(cx).store();
        let selected = notes.read(cx).selected();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes"));
        let subscriptions = vec![
            // Titles and structure only: typing in a note doesn't redraw the tree.
            cx.subscribe(&store, |_, _, _: &IndexChanged, cx| cx.notify()),
            cx.subscribe(notes, |this, _, event: &NoteSelected, cx| {
                this.selected = event.0;
                this.reveal(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.run_search(cx),
                    InputEvent::PressEnter { .. } => {
                        if let Some(first) = this.results.first().copied() {
                            this.open(first, window, cx);
                        }
                    }
                    _ => {}
                },
            ),
        ];
        let mut this = Self {
            store,
            selected,
            active: false,
            expanded: HashSet::new(),
            search,
            results: Vec::new(),
            pending: false,
            _searching: None,
            drop_target: None,
            dragging: None,
            layout: Vec::new(),
            scroll: ScrollHandle::new(),
            _expand_timer: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.reveal(cx);
        this
    }

    /// Expanded rows, for the session.
    pub fn expanded(&self) -> Vec<NoteId> {
        let mut ids: Vec<NoteId> = self.expanded.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Re-expands saved rows that still exist.
    pub fn restore_expanded(&mut self, ids: &[NoteId], cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let ids: Vec<NoteId> = ids.iter().copied().filter(|id| store.exists(*id)).collect();
        self.expanded.extend(ids);
        cx.notify();
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            cx.notify();
        }
    }

    /// ⌘P: put the caret in the search field.
    pub fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Expands the selected note's ancestors so its row is visible.
    fn reveal(&mut self, cx: &Context<Self>) {
        if let Some(id) = self.selected {
            let store = self.store.read(cx);
            self.expanded.extend(store.ancestors(id));
        }
    }

    fn query(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    /// Searches titles and properties (in the index) and the note files, off the UI thread.
    fn run_search(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if query.is_empty() {
            self.results.clear();
            self.pending = false;
            self._searching = None;
            cx.notify();
            return;
        }
        self._searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SEARCH_DELAY_MS))
                .await;
            let Ok(entries) = this.update(cx, |this, cx| this.store.read(cx).search_snapshot())
            else {
                return;
            };
            let found = cx
                .background_executor()
                .spawn(async move { search(&entries, &query) })
                .await;
            this.update(cx, |this, cx| {
                this.results = found;
                this.pending = false;
                cx.notify();
            })
            .ok();
        }));
        self.pending = true;
        cx.notify();
    }

    fn open(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query(cx).is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.emit(TreeEvent::Open(id));
    }

    fn open_in_new_tab(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query(cx).is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.emit(TreeEvent::OpenInNewTab(id));
    }

    fn toggle(&mut self, id: NoteId, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        cx.notify();
    }

    fn create_in(&mut self, parent: NoteId, cx: &mut Context<Self>) {
        self.expanded.insert(parent);
        cx.emit(TreeEvent::Create(Some(parent)));
    }

    fn set_drop_target(&mut self, target: Option<DropTarget>, cx: &mut Context<Self>) {
        if self.drop_target == target {
            return;
        }
        self.drop_target = target;
        // Held over a closed note: open it shortly, so you can drop among its sub-pages.
        self._expand_timer = match target {
            Some(DropTarget::Row(id, Placement::Inside(_)))
                if self
                    .layout
                    .iter()
                    .any(|r| r.id == id && r.has_children && !r.expanded) =>
            {
                Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(EXPAND_MS))
                        .await;
                    this.update(cx, |this, cx| {
                        if this.drop_target == target {
                            this.expanded.insert(id);
                            cx.notify();
                        }
                    })
                    .ok();
                }))
            }
            _ => None,
        };
        cx.notify();
    }

    /// The drop target under list-relative `y` while `dragged` (with its subtree) moves.
    fn target_at(&self, y: f32, dragged: &[NoteId]) -> Option<DropTarget> {
        if y < 0. {
            return None;
        }
        let ix = (y / ROW_H) as usize;
        let Some(row) = self.layout.get(ix) else {
            return Some(DropTarget::End);
        };
        if dragged.contains(&row.id) {
            return None;
        }
        let frac = y / ROW_H - ix as f32;
        let placement = if frac < 0.3 {
            Placement::Before(row.id)
        } else if frac > 0.7 {
            // Under an open note sits its first sub-page: going there means "first inside".
            match self.layout.get(ix + 1) {
                Some(next) if row.expanded && next.depth > row.depth => {
                    if dragged.contains(&next.id) {
                        return None;
                    }
                    Placement::Before(next.id)
                }
                _ => Placement::After(row.id),
            }
        } else {
            Placement::Inside(Some(row.id))
        };
        let row = match placement {
            Placement::Before(id) | Placement::After(id) => id,
            Placement::Inside(_) => row.id,
        };
        Some(DropTarget::Row(row, placement))
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.dragging = None;
        self.drop_target = None;
        self._expand_timer = None;
        cx.notify();
    }

    fn drop_note(&mut self, id: NoteId, cx: &mut Context<Self>) {
        let target = self.drop_target;
        self.end_drag(cx);
        let placement = match target {
            Some(DropTarget::Row(_, placement)) => placement,
            Some(DropTarget::End | DropTarget::Header) => Placement::Inside(None),
            None => return,
        };
        if let Placement::Inside(Some(parent)) = placement {
            self.expanded.insert(parent);
        }
        self.store
            .update(cx, |s, cx| s.move_note(id, placement, cx));
        cx.notify();
    }

    /// Visible rows in order, from the index: (id, title, depth, has sub-pages). Only open
    /// notes are walked into.
    fn rows(&self, cx: &Context<Self>) -> Vec<(NoteId, SharedString, usize, bool)> {
        let store = self.store.read(cx);
        let mut out = Vec::new();
        let mut stack: Vec<(NoteId, usize)> = store
            .children(None)
            .into_iter()
            .rev()
            .map(|n| (n, 0))
            .collect();
        while let Some((id, depth)) = stack.pop() {
            let Some(note) = store.note(id) else { continue };
            let has_children = store.has_children(id);
            if has_children && self.expanded.contains(&id) {
                stack.extend(
                    store
                        .children(Some(id))
                        .into_iter()
                        .rev()
                        .map(|n| (n, depth + 1)),
                );
            }
            out.push((id, note.title().into(), depth, has_children));
        }
        out
    }

    fn render_search(&self, theme: &Theme) -> impl IntoElement {
        h_flex()
            .h(px(ROW_H))
            .px_2()
            .gap_2()
            .rounded_md()
            .text_sm()
            .hover(|s| s.bg(theme.secondary))
            .child(
                Icon::new(IconName::Search)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search)
                        .appearance(false)
                        .xsmall()
                        .px_0()
                        .cleanable(true),
                ),
            )
    }

    fn render_header(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.drop_target == Some(DropTarget::Header);
        h_flex()
            .id("notes-header")
            .group("notes-header")
            .h(px(ROW_H))
            .mt_3()
            .pl_2()
            .pr_0p5()
            .rounded_md()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.muted_foreground)
            .when(target, |s| s.bg(theme.primary.opacity(0.16)))
            .on_drag_move::<NoteDrag>(cx.listener(
                |this, event: &DragMoveEvent<NoteDrag>, _, cx| {
                    if event.bounds.contains(&event.event.position) {
                        this.set_drop_target(Some(DropTarget::Header), cx);
                    } else if this.drop_target == Some(DropTarget::Header) {
                        this.set_drop_target(None, cx);
                    }
                },
            ))
            .child(div().flex_1().child("Notes"))
            .child(
                div()
                    .opacity(0.)
                    .group_hover("notes-header", |s| s.opacity(1.))
                    .child(
                        icon_button(
                            "tree-new-note",
                            IconName::Plus,
                            theme.muted_foreground,
                            crate::actions::keys("New note (⌘⇧N)"),
                        )
                        .xsmall()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TreeEvent::Create(None)))),
                    ),
            )
    }

    fn render_row(
        &self,
        id: NoteId,
        title: SharedString,
        depth: usize,
        has_children: bool,
        draggable: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.active && self.selected == Some(id);
        let expanded = self.expanded.contains(&id);
        let group = SharedString::from(format!("tree-row-{id}"));
        let target = match self.drop_target {
            Some(DropTarget::Row(row, placement)) if row == id => Some(placement),
            _ => None,
        };
        let muted = theme.muted_foreground;
        let dragging = self.dragging.is_some();
        let faded = self.dragging.as_ref().is_some_and(|d| d.contains(&id));

        // Chevron for notes with sub-pages, else the page icon.
        let lead = if has_children {
            div()
                .id(("tree-toggle", id))
                .flex_none()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .hover(|s| s.bg(theme.secondary_active))
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall()
                    .text_color(muted),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle(id, cx);
                }))
                .into_any_element()
        } else {
            div()
                .flex_none()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::FileText).small().text_color(muted))
                .into_any_element()
        };

        let store = self.store.clone();
        let tree = cx.entity().downgrade();
        let menu_title = title.clone();
        // Overlaid on the row's right end (taking no width, so titles use the whole row); the
        // sidebar fill under the row's own tint hides the title beneath. Toggling `display` on
        // hover would panic in GPUI, so only opacity changes.
        let row_bg = if selected {
            theme.secondary_active
        } else {
            theme.secondary
        };
        let actions = h_flex()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .rounded_md()
            .bg(theme.sidebar)
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .child(
                h_flex()
                    .h_full()
                    .items_center()
                    .px_0p5()
                    .rounded_md()
                    .bg(row_bg)
                    .child(
                        icon_button(("tree-more", id), IconName::Ellipsis, muted, "More")
                            .xsmall()
                            .dropdown_menu(move |menu, _, cx| {
                                let top_level = store.read(cx).note(id).is_some_and(|n| {
                                    n.parent.is_none_or(|p| store.read(cx).note(p).is_none())
                                });
                                let store_move = store.clone();
                                let store_del = store.clone();
                                let title = menu_title.clone();
                                let tree = tree.clone();
                                let tree_tab = tree.clone();
                                let mut menu = menu
                                    .item(
                                        PopupMenuItem::new("Open in new tab")
                                            .icon(IconName::ExternalLink)
                                            .on_click(move |_, window, cx| {
                                                tree_tab
                                                    .update(cx, |t, cx| {
                                                        t.open_in_new_tab(id, window, cx)
                                                    })
                                                    .ok();
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new("Add sub-page")
                                            .icon(IconName::Plus)
                                            .on_click(move |_, _, cx| {
                                                tree.update(cx, |t, cx| t.create_in(id, cx)).ok();
                                            }),
                                    );
                                if !top_level {
                                    menu = menu.item(
                                        PopupMenuItem::new("Move to top level")
                                            .icon(IconName::ArrowUp)
                                            .on_click(move |_, _, cx| {
                                                store_move.update(cx, |s, cx| {
                                                    s.move_note(id, Placement::Inside(None), cx)
                                                });
                                            }),
                                    );
                                }
                                menu.separator()
                                    .item(
                                        PopupMenuItem::new("Delete")
                                            .icon(IconName::Trash)
                                            .on_click(move |_, window, cx| {
                                                let nested =
                                                    store_del.read(cx).subtree(id).len() - 1;
                                                let store = store_del.clone();
                                                confirm_delete(
                                                    window,
                                                    cx,
                                                    "Delete note?",
                                                    delete_message(&title, nested),
                                                    move |_, cx| {
                                                        store.update(cx, |s, cx| s.delete(id, cx))
                                                    },
                                                );
                                            }),
                                    )
                                    .min_w(px(180.))
                            }),
                    )
                    .child(
                        icon_button(("tree-add", id), IconName::Plus, muted, "Add sub-page")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.create_in(id, cx);
                            })),
                    ),
            );

        let line = |top: bool| {
            div()
                .absolute()
                .left(px(8. + depth as f32 * INDENT))
                .right_1()
                .h(px(2.))
                .rounded_full()
                .bg(theme.primary)
                .when(top, |s| s.top(px(-1.)))
                .when(!top, |s| s.bottom(px(-1.)))
        };

        h_flex()
            .id(("tree-row", id))
            .group(group)
            .relative()
            .h(px(ROW_H))
            .flex_none()
            .pl(px(4. + depth as f32 * INDENT))
            .pr_0p5()
            .gap_1p5()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .when(selected, |s| {
                s.bg(theme.secondary_active)
                    .text_color(theme.foreground)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!selected, |s| s.text_color(theme.sidebar_foreground))
            .when(!selected && !dragging, |s| {
                s.hover(|s| s.bg(theme.secondary))
            })
            .when(faded, |s| s.opacity(0.4))
            .when(target == Some(Placement::Inside(Some(id))), |s| {
                s.bg(theme.primary.opacity(0.18))
                    .border_1()
                    .border_color(theme.primary.opacity(0.6))
            })
            .when(target == Some(Placement::Before(id)), |s| {
                s.child(line(true))
            })
            .when(target == Some(Placement::After(id)), |s| {
                s.child(line(false))
            })
            .child(lead)
            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
            .when(!dragging, |s| s.child(actions))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if e.modifiers().secondary(cx) {
                    this.open_in_new_tab(id, window, cx)
                } else {
                    this.open(id, window, cx)
                }
            }))
            .when(draggable, |s| {
                s.on_drag(NoteDrag { id, title }, |drag: &NoteDrag, _, _, cx| {
                    cx.new(|_| NoteDragPreview {
                        title: drag.title.clone(),
                    })
                })
            })
            .into_any_element()
    }
}

impl EventEmitter<TreeEvent> for NoteTree {}

impl Render for NoteTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // A drag that ended outside the tree (or was cancelled) leaves nothing behind.
        if self.dragging.is_some() && !cx.has_active_drag() {
            self.dragging = None;
            self.drop_target = None;
            self._expand_timer = None;
        }
        let searching = !self.query(cx).is_empty();
        let rows: Vec<AnyElement> = if searching {
            self.layout.clear();
            let found: Vec<(NoteId, SharedString)> = {
                let store = self.store.read(cx);
                self.results
                    .iter()
                    .filter(|id| store.exists(**id))
                    .filter_map(|id| Some((*id, store.note(*id)?.title().into())))
                    .collect()
            };
            found
                .into_iter()
                .map(|(id, title)| self.render_row(id, title, 0, false, false, &theme, cx))
                .collect()
        } else {
            let rows = self.rows(cx);
            self.layout = rows
                .iter()
                .map(|(id, _, depth, kids)| Row {
                    id: *id,
                    depth: *depth,
                    has_children: *kids,
                    expanded: self.expanded.contains(id),
                })
                .collect();
            rows.into_iter()
                .map(|(id, title, depth, kids)| {
                    self.render_row(id, title, depth, kids, true, &theme, cx)
                })
                .collect()
        };
        let empty = rows.is_empty() && !(searching && self.pending);
        let end_line = self.drop_target == Some(DropTarget::End);

        v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_drop(cx.listener(|this, drag: &NoteDrag, _, cx| this.drop_note(drag.id, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.search.update(cx, |s, cx| s.set_value("", window, cx));
                this.focus_handle.focus(window, cx);
            }))
            .child(self.render_search(&theme))
            .when(!searching, |this| {
                this.child(self.render_header(&theme, cx))
            })
            .child(
                div()
                    .id("note-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .pb_2()
                    .on_drag_move::<NoteDrag>(cx.listener(
                        |this, event: &DragMoveEvent<NoteDrag>, _, cx| {
                            let Some(drag) = event.dragged_item().downcast_ref::<NoteDrag>() else {
                                return;
                            };
                            if this.dragging.is_none() {
                                this.dragging = Some(this.store.read(cx).subtree(drag.id));
                                cx.notify();
                            }
                            let pos = event.event.position;
                            if !event.bounds.contains(&pos) {
                                // Left the list: the header may claim it; anything else drops it.
                                if matches!(
                                    this.drop_target,
                                    Some(DropTarget::Row(..) | DropTarget::End)
                                ) {
                                    this.set_drop_target(None, cx);
                                }
                                return;
                            }
                            let y = f32::from(pos.y - event.bounds.top() - this.scroll.offset().y);
                            let dragged = this.dragging.clone().unwrap_or_default();
                            let target = this.target_at(y, &dragged);
                            this.set_drop_target(target, cx);
                        },
                    ))
                    .child(v_flex().children(rows))
                    .when(end_line, |this| {
                        this.child(div().mx_2().h(px(2.)).rounded_full().bg(theme.primary))
                    })
                    .when(empty, |this| {
                        this.child(
                            div()
                                .id("tree-empty")
                                .px_2()
                                .py_1()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .when(!searching, |s| {
                                    s.cursor_pointer()
                                        .hover(|s| s.text_color(theme.foreground))
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.emit(TreeEvent::Create(None))
                                        }))
                                })
                                .child(if searching {
                                    "No matching notes"
                                } else {
                                    "Add a note"
                                }),
                        )
                    }),
            )
    }
}
