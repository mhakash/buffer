//! The Notes section of the sidebar, Notion-style: a search field, then every note as a tree
//! of one-line rows (sub-pages nested under a disclosure chevron). Rows drag to reorder or
//! nest; hover shows add-sub-page and a menu. Opening and creating notes goes through
//! [`TreeEvent`] (Workspace switches to the Notes page); the tree only moves and deletes.

use std::collections::HashSet;

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme, h_flex,
    input::{Escape, Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, DragMoveEvent, Entity, EventEmitter, FocusHandle, FontWeight,
    SharedString, Subscription, Window, assets::IconName, div, prelude::*, px,
};

use super::notes::{NoteSelected, NotesPage, delete_message};
use crate::{
    components::{confirm::confirm_delete, icon_button},
    notes::{Note, NoteId, NoteStore, Placement},
};

pub const ROW_H: f32 = 28.;
/// Extra left padding per nesting level.
const INDENT: f32 = 12.;

pub enum TreeEvent {
    Open(NoteId),
    /// New note; a sub-page of the given note, if any.
    Create(Option<NoteId>),
}

/// What a dragged row would do if dropped now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DropTarget {
    Row(NoteId, Placement),
    /// The "Notes" header: back to the end of the top level.
    Root,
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
    drop_target: Option<DropTarget>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl NoteTree {
    pub fn new(notes: &Entity<NotesPage>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = notes.read(cx).store();
        let selected = notes.read(cx).selected();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes"));
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(notes, |this, _, event: &NoteSelected, cx| {
                this.selected = event.0;
                this.reveal(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        if let Some(first) = this.matches(cx).first() {
                            this.open(first.id, window, cx);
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
            drop_target: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.reveal(cx);
        this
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
            self.expanded
                .extend(store.ancestors(id).into_iter().map(|n| n.id));
        }
    }

    fn query(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    /// Search results, most recently edited first.
    fn matches(&self, cx: &Context<Self>) -> Vec<Note> {
        let query = self.query(cx);
        self.store
            .read(cx)
            .notes()
            .into_iter()
            .filter(|n| n.matches(&query))
            .collect()
    }

    fn open(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query(cx).is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.emit(TreeEvent::Open(id));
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
        if self.drop_target != target {
            self.drop_target = target;
            cx.notify();
        }
    }

    fn drop_note(&mut self, id: NoteId, cx: &mut Context<Self>) {
        let placement = match self.drop_target.take() {
            Some(DropTarget::Row(_, placement)) => placement,
            Some(DropTarget::Root) => Placement::Inside(None),
            None => return,
        };
        if let Placement::Inside(Some(parent)) = placement {
            self.expanded.insert(parent);
        }
        self.store
            .update(cx, |s, cx| s.move_note(id, placement, cx));
        cx.notify();
    }

    /// Visible rows in order, with their depth.
    fn rows(&self, cx: &Context<Self>) -> Vec<(Note, usize, bool)> {
        let store = self.store.read(cx);
        let mut out = Vec::new();
        let mut stack: Vec<(Note, usize)> = store
            .children(None)
            .into_iter()
            .rev()
            .map(|n| (n, 0))
            .collect();
        while let Some((note, depth)) = stack.pop() {
            let children = store.children(Some(note.id));
            let has_children = !children.is_empty();
            if has_children && self.expanded.contains(&note.id) {
                stack.extend(children.into_iter().rev().map(|n| (n, depth + 1)));
            }
            out.push((note, depth, has_children));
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
        let target = self.drop_target == Some(DropTarget::Root);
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
                        this.set_drop_target(Some(DropTarget::Root), cx);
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
                            "New note (⌘⇧N)",
                        )
                        .xsmall()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TreeEvent::Create(None)))),
                    ),
            )
    }

    fn render_row(
        &self,
        note: &Note,
        depth: usize,
        has_children: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = note.id;
        let title: SharedString = note.title().into();
        let selected = self.active && self.selected == Some(id);
        let expanded = self.expanded.contains(&id);
        let group = SharedString::from(format!("tree-row-{id}"));
        let target = match self.drop_target {
            Some(DropTarget::Row(row, placement)) if row == id => Some(placement),
            _ => None,
        };
        let muted = theme.muted_foreground;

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
                                let mut menu = menu.item(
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
            .when(!selected, |s| {
                s.text_color(theme.sidebar_foreground)
                    .hover(|s| s.bg(theme.secondary))
            })
            .when(target == Some(Placement::Inside(Some(id))), |s| {
                s.bg(theme.primary.opacity(0.16))
            })
            .when(target == Some(Placement::Before(id)), |s| {
                s.child(line(true))
            })
            .when(target == Some(Placement::After(id)), |s| {
                s.child(line(false))
            })
            .child(lead)
            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
            .child(actions)
            .on_click(cx.listener(move |this, _, window, cx| this.open(id, window, cx)))
            .on_drag(NoteDrag { id, title }, |drag: &NoteDrag, _, _, cx| {
                cx.new(|_| NoteDragPreview {
                    title: drag.title.clone(),
                })
            })
            .on_drag_move::<NoteDrag>(cx.listener(
                move |this, event: &DragMoveEvent<NoteDrag>, _, cx| {
                    let pos = event.event.position;
                    let bounds = event.bounds;
                    if !bounds.contains(&pos) {
                        return;
                    }
                    let Some(drag) = event.dragged_item().downcast_ref::<NoteDrag>() else {
                        return;
                    };
                    if drag.id == id {
                        this.set_drop_target(None, cx);
                        return;
                    }
                    // Top quarter: before; bottom quarter: after; middle: inside.
                    let y = f32::from(pos.y - bounds.top()) / f32::from(bounds.size.height);
                    let placement = if y < 0.25 {
                        Placement::Before(id)
                    } else if y > 0.75 {
                        Placement::After(id)
                    } else {
                        Placement::Inside(Some(id))
                    };
                    this.set_drop_target(Some(DropTarget::Row(id, placement)), cx);
                },
            ))
            .into_any_element()
    }
}

impl EventEmitter<TreeEvent> for NoteTree {}

impl Render for NoteTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // A drag that ended outside the tree leaves no target behind.
        if self.drop_target.is_some() && !cx.has_active_drag() {
            self.drop_target = None;
        }
        let searching = !self.query(cx).is_empty();
        let rows: Vec<AnyElement> = if searching {
            self.matches(cx)
                .iter()
                .map(|n| self.render_row(n, 0, false, &theme, cx))
                .collect()
        } else {
            self.rows(cx)
                .iter()
                .map(|(n, depth, kids)| self.render_row(n, *depth, *kids, &theme, cx))
                .collect()
        };
        let empty = rows.is_empty();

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
                    .pb_2()
                    .child(v_flex().children(rows))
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
