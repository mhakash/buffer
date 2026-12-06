//! Standalone Markdown notes, Notion-style: the open note as a document filling the content
//! area (the note tree lives in the sidebar, `note_tree.rs`). The title is always editable; the
//! body is a Notion-style block editor (`editor`), or its Markdown source. Files are links in
//! the content (`/file`, drag and drop); the ones it references are listed at the end.
//! Sub-pages are page blocks in the body (`/page`); clicking one opens it.

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Size, Theme,
    button::{Button, ButtonRounded, ButtonVariants},
    h_flex,
    input::{Escape, Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight, SharedString,
    Subscription, Window, assets::IconName, div, prelude::*, px, rgb,
};

use super::task_detail::when;
use crate::{
    components::{
        DragScroll, Outline, category_tag, confirm::confirm_delete, file_list, icon_button,
        property_row,
    },
    editor::{BlockEditor, BlockEditorEvent},
    notes::{Note, NoteId, NoteStore, split},
    tasks::{TaskStore, is_url},
};

/// Reading width of the document.
const DOC_W: f32 = 760.;

/// The open note changed (`None` = no notes); the sidebar tree highlights it.
pub struct NoteSelected(pub Option<NoteId>);

pub struct NotesPage {
    store: Entity<NoteStore>,
    /// Source of the tag list (shared task categories).
    tasks: Entity<TaskStore>,
    selected: Option<NoteId>,
    /// Body shows the Markdown source instead of the block editor.
    source: bool,
    blocks: Entity<BlockEditor>,
    title: Entity<InputState>,
    editor: Entity<TextareaState>,
    /// Property whose value is being edited in `prop_input`.
    editing_prop: Option<usize>,
    prop_input: Entity<InputState>,
    /// "Add a property" name field is open.
    adding_prop: bool,
    new_prop: Entity<InputState>,
    /// The document follows a selection dragged past its edges.
    drag_scroll: DragScroll,
    /// Heading outline at the document's top right.
    outline: Outline,
    /// The open note's text as this page last loaded or saved it; the store changing it
    /// otherwise (a sub-page moved in the sidebar, renamed) reloads the editor.
    known_text: String,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl NotesPage {
    pub fn new(tasks: Entity<TaskStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = cx.new(NoteStore::load);
        let prop_input = cx.new(|cx| InputState::new(window, cx).placeholder("Empty"));
        let new_prop = cx.new(|cx| InputState::new(window, cx).placeholder("Property name"));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Untitled"));
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(12, 5000)
                .placeholder("Write in Markdown: # headings, - [ ] checklists, `code`, links…")
        });
        let blocks = cx.new(|cx| {
            let mut editor = BlockEditor::new(window, cx);
            editor.set_pages(true);
            editor
        });
        let subscriptions = vec![
            // Keep a selection whenever there's a note (first launch, after a delete).
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.ensure_selection(window, cx);
                this.reload_if_changed(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &blocks,
                window,
                |this, _, event: &BlockEditorEvent, window, cx| match event {
                    BlockEditorEvent::Changed(markdown) => {
                        if let Some(id) = this.selected {
                            this.save_content(id, markdown, cx);
                        }
                    }
                    BlockEditorEvent::Exit => this.focus_handle.focus(window, cx),
                    BlockEditorEvent::NewPage(block) => this.new_page(*block, window, cx),
                    BlockEditorEvent::OpenPage(id) => {
                        if this.store.read(cx).exists(*id) {
                            this.select(*id, window, cx);
                        }
                    }
                },
            ),
            cx.observe(&tasks, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &prop_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    let (Some(id), Some(ix)) = (this.selected, this.editing_prop) else {
                        return;
                    };
                    match event {
                        InputEvent::Change => {
                            let value = input.read(cx).value();
                            this.store
                                .update(cx, |s, cx| s.set_prop_value(id, ix, &value, cx));
                        }
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            this.editing_prop = None;
                            cx.notify();
                        }
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(
                &new_prop,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let name = input.read(cx).value().to_string();
                        let Some(id) = this.selected else { return };
                        this.adding_prop = false;
                        if name.trim().is_empty() {
                            cx.notify();
                            return;
                        }
                        this.store.update(cx, |s, cx| s.add_prop(id, &name, cx));
                        let ix = this
                            .store
                            .read(cx)
                            .note(id)
                            .map_or(0, |n| n.props.len().saturating_sub(1));
                        this.edit_prop(ix, window, cx);
                    }
                    InputEvent::Blur => {
                        this.adding_prop = false;
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &title,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    let Some(id) = this.selected else { return };
                    match event {
                        InputEvent::Change => {
                            let value = input.read(cx).value();
                            this.store.update(cx, |s, cx| s.set_title(id, &value, cx));
                            this.remember(cx);
                        }
                        InputEvent::PressEnter { .. } if this.source => {
                            this.editor.update(cx, |e, cx| e.focus(window, cx));
                        }
                        InputEvent::PressEnter { .. } => {
                            this.blocks.update(cx, |b, cx| b.focus_start(window, cx));
                        }
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(&editor, window, |this, input, event: &InputEvent, _, cx| {
                if let (InputEvent::Change, Some(id), true) = (event, this.selected, this.source) {
                    let value = input.read(cx).value().to_string();
                    this.save_content(id, &value, cx);
                }
            }),
        ];
        let mut this = Self {
            store,
            tasks,
            editing_prop: None,
            prop_input,
            adding_prop: false,
            new_prop,
            selected: None,
            source: false,
            blocks,
            title,
            editor,
            focus_handle: cx.focus_handle(),
            drag_scroll: DragScroll::default(),
            outline: Outline::default(),
            known_text: String::new(),
            _subscriptions: subscriptions,
        };
        this.ensure_selection(window, cx);
        this
    }

    /// Called by `Workspace::navigate`: something rendered must hold focus.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source {
            self.editor.update(cx, |e, cx| e.focus(window, cx));
        } else if !self.blocks.update(cx, |b, cx| b.focus(window, cx)) {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn store(&self) -> Entity<NoteStore> {
        self.store.clone()
    }

    pub fn selected(&self) -> Option<NoteId> {
        self.selected
    }

    /// New note (a sub-page of `parent`, if given, added at the end of it), opened with the
    /// title focused.
    pub fn create(&mut self, parent: Option<NoteId>, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_if_empty(cx);
        let id = self.store.update(cx, |s, cx| s.create(parent, true, cx));
        self.show(id, window, cx);
        self.title.update(cx, |t, cx| t.focus(window, cx));
    }

    /// `/page` on `block`: a sub-page linked there, then opened like a new note.
    fn new_page(&mut self, block: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.selected else { return };
        let id = self
            .store
            .update(cx, |s, cx| s.create(Some(parent), false, cx));
        if let Some(markdown) = self
            .blocks
            .update(cx, |b, cx| b.set_page(block, id, "", cx))
        {
            self.save_content(parent, &markdown, cx);
        }
        self.show(id, window, cx);
        self.title.update(cx, |t, cx| t.focus(window, cx));
    }

    fn save_content(&mut self, id: NoteId, markdown: &str, cx: &mut Context<Self>) {
        self.store
            .update(cx, |s, cx| s.set_content(id, markdown, cx));
        self.remember(cx);
    }

    /// The open note's whole text (the store holds only that one).
    fn open_text(&self, cx: &App) -> Option<String> {
        let id = self.selected?;
        self.store.read(cx).text(id).map(str::to_string)
    }

    /// The open note's Markdown after the title line.
    fn open_content(&self, cx: &App) -> Option<String> {
        self.open_text(cx).map(|t| split(&t).content.to_string())
    }

    /// The open note's text is what this page has: no reload for it.
    fn remember(&mut self, cx: &Context<Self>) {
        if let Some(text) = self.open_text(cx) {
            self.known_text = text;
        }
    }

    /// The store changed the open note behind the editor's back: show its text.
    fn reload_if_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.open_text(cx) else {
            return;
        };
        if text == self.known_text || self.source {
            return;
        }
        let (old, new) = (split(&self.known_text), split(&text));
        if old.title != new.title {
            let title = new.title.to_string();
            self.title
                .update(cx, |t, cx| t.set_value(title, window, cx));
        }
        let content = new.content.to_string();
        self.known_text = text;
        self.blocks
            .update(cx, |b, cx| b.load(&content, NoteStore::dir(), cx));
    }

    pub fn select(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.drop_if_empty(cx);
            self.show(id, window, cx);
            self.focus_handle.focus(window, cx);
        }
    }

    fn show(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.emit(NoteSelected(Some(id)));
        self.source = false;
        self.editing_prop = None;
        self.adding_prop = false;
        let text = self.store.update(cx, |s, _| s.open(id));
        let parts = split(&text);
        let (title, content) = (parts.title.to_string(), parts.content.to_string());
        self.title
            .update(cx, |t, cx| t.set_value(title, window, cx));
        self.remember(cx);
        self.blocks.update(cx, |b, cx| {
            b.load(&content, NoteStore::dir(), cx);
            b.set_files(Some(NoteStore::files_subdir(id)));
        });
        cx.notify();
    }

    fn ensure_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if self.selected.is_some_and(|id| store.exists(id)) {
            return;
        }
        match store.recent().first().copied() {
            Some(id) => self.show(id, window, cx),
            None => {
                self.selected = None;
                self.source = false;
                cx.emit(NoteSelected(None));
            }
        }
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(content) = self.open_content(cx) else {
            return;
        };
        // The store is the source of truth while the block editor shows.
        self.source = true;
        self.editor.update(cx, |e, cx| {
            e.set_value(content, window, cx);
            e.focus(window, cx);
        });
        cx.notify();
    }

    /// Back from the source to the block editor.
    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source = false;
        let content = self.open_content(cx).unwrap_or_default();
        self.blocks
            .update(cx, |b, cx| b.load(&content, NoteStore::dir(), cx));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn edit_prop(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(value) = self
            .selected
            .and_then(|id| self.store.read(cx).note(id)?.props.get(ix).cloned())
            .map(|p| p.value)
        else {
            return;
        };
        self.editing_prop = Some(ix);
        self.prop_input.update(cx, |i, cx| {
            i.set_value(value, window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn add_prop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_prop = true;
        self.new_prop.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    /// Esc: close a property field, then leave the source.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_prop.is_some() || self.adding_prop {
            self.editing_prop = None;
            self.adding_prop = false;
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else if self.source {
            self.preview(window, cx);
        }
    }

    /// A note left blank isn't worth keeping: leaving it removes it (unless it has sub-pages).
    fn drop_if_empty(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if let Some(id) = self.selected
            && !store.has_children(id)
            && store.text(id).is_some_and(|t| t.trim().is_empty())
            && store
                .note(id)
                .is_some_and(|n| n.tags.is_empty() && n.props.is_empty())
        {
            self.selected = None;
            self.source = false;
            self.store.update(cx, |s, cx| s.delete(id, cx));
        }
    }

    fn render_toolbar(
        &self,
        note: Option<&Note>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let source = self.source;
        let ancestors = note
            .map(|n| self.store.read(cx).ancestors(n.id))
            .unwrap_or_default();
        // Breadcrumb: the notes above this one (click to open), then this one.
        let crumbs = h_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .text_sm()
            .text_color(theme.muted_foreground)
            .children(ancestors.into_iter().map(|id| {
                let title = self
                    .store
                    .read(cx)
                    .note(id)
                    .map(|n| n.title())
                    .unwrap_or_default();
                h_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .id(("note-crumb", id))
                            .min_w_0()
                            .max_w(px(180.))
                            .truncate()
                            .px_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.secondary).text_color(theme.foreground))
                            .child(title)
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.select(id, window, cx)),
                            ),
                    )
                    .child(div().flex_none().child("/"))
            }))
            .when_some(note, |this, note| {
                this.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .px_1p5()
                        .text_color(theme.foreground)
                        .child(note.title()),
                )
            });
        h_flex()
            .gap_1()
            .px_3()
            .pt_3()
            .child(crumbs)
            .when_some(note, |this, note| {
                let id = note.id;
                let title = note.title();
                this.child(
                    Button::new("note-mode")
                        .ghost()
                        .small()
                        .rounded(ButtonRounded::Size(px(999.)))
                        .icon(
                            Icon::new(if source {
                                IconName::Type
                            } else {
                                IconName::SquareCode
                            })
                            .text_color(theme.muted_foreground),
                        )
                        .label(if source { "Rich text" } else { "Markdown" })
                        .tooltip(if source {
                            "Back to the block editor"
                        } else {
                            "Edit the Markdown source"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.source {
                                this.preview(window, cx);
                            } else {
                                this.edit(window, cx);
                            }
                        })),
                )
                .child(
                    icon_button(
                        "note-delete",
                        IconName::Trash,
                        theme.muted_foreground,
                        "Delete note",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let store = this.store.clone();
                        let message = delete_message(&title, store.read(cx).subtree(id).len() - 1);
                        confirm_delete(window, cx, "Delete note?", message, move |_, cx| {
                            store.update(cx, |s, cx| s.delete(id, cx))
                        });
                    })),
                )
            })
    }

    /// Notion-style properties under the title: dates, tags (shared task categories) and
    /// free-form text properties. Click a value to edit; hover a row to remove it.
    fn render_properties(
        &self,
        note: &Note,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = note.id;
        let categories = self.tasks.read(cx).categories().to_vec();
        let tags: Vec<_> = categories
            .iter()
            .filter(|c| note.tags.contains(&c.id))
            .cloned()
            .collect();

        let store = self.store.clone();
        let tasks = self.tasks.clone();
        let picker = Button::new("note-tags")
            .ghost()
            .xsmall()
            .rounded(ButtonRounded::Size(px(999.)))
            .icon(Icon::new(IconName::Plus).text_color(theme.muted_foreground))
            .when(tags.is_empty(), |b| b.label("Add"))
            .tooltip("Tags")
            .dropdown_menu(move |mut menu, _, cx| {
                let current = store
                    .read(cx)
                    .note(id)
                    .map(|n| n.tags.clone())
                    .unwrap_or_default();
                let all = tasks.read(cx).categories().to_vec();
                if all.is_empty() {
                    return menu.label("No categories yet — add some in Settings");
                }
                for category in all {
                    let cid = category.id;
                    let store = store.clone();
                    menu = menu.item(
                        PopupMenuItem::new(category.name)
                            .checked(current.contains(&cid))
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.toggle_tag(id, cid, cx));
                            }),
                    );
                }
                menu.min_w(px(180.))
            });

        let props =
            note.props.iter().enumerate().map(|(ix, prop)| {
                let group = SharedString::from(format!("note-prop-{ix}"));
                let value = if self.editing_prop == Some(ix) {
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(Input::new(&self.prop_input).appearance(false).px_0())
                        .into_any_element()
                } else {
                    let url = is_url(prop.value.trim()).then(|| prop.value.trim().to_string());
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .id(("note-prop-value", ix))
                                .flex_1()
                                .min_w_0()
                                .py_1()
                                .cursor_text()
                                .text_sm()
                                .truncate()
                                .when(prop.value.is_empty(), |d| {
                                    d.text_color(theme.muted_foreground).child("Empty")
                                })
                                .when(url.is_some(), |d| d.text_color(theme.primary))
                                .when(!prop.value.is_empty(), |d| d.child(prop.value.clone()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_prop(ix, window, cx)
                                })),
                        )
                        .when_some(url, |this, url| {
                            this.child(
                                icon_button(
                                    ("note-prop-open", ix),
                                    IconName::ExternalLink,
                                    theme.muted_foreground,
                                    "Open link",
                                )
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                        })
                        .into_any_element()
                };
                let name = prop.name.clone();
                property_row(IconName::FileText, prop.name.clone(), theme)
                    .group(group.clone())
                    .child(value)
                    .child(
                        div()
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .child(
                                icon_button(
                                    ("note-prop-del", ix),
                                    IconName::X,
                                    theme.muted_foreground,
                                    "Remove property",
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let store = this.store.clone();
                                    confirm_delete(
                                        window,
                                        cx,
                                        "Remove property?",
                                        format!(
                                            "“{name}” and its value will be removed from this note."
                                        ),
                                        move |_, cx| {
                                            store.update(cx, |s, cx| s.remove_prop(id, ix, cx))
                                        },
                                    );
                                })),
                            ),
                    )
            });

        let add = if self.adding_prop {
            property_row(IconName::Plus, "", theme)
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .child(Input::new(&self.new_prop).appearance(false).px_0()),
                )
                .into_any_element()
        } else {
            h_flex()
                .id("note-add-prop")
                .h(px(32.))
                .gap_2()
                .cursor_pointer()
                .text_sm()
                .text_color(theme.muted_foreground)
                .opacity(0.7)
                .hover(|s| s.opacity(1.))
                .child(
                    Icon::new(IconName::Plus)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child("Add a property")
                .on_click(cx.listener(|this, _, window, cx| this.add_prop(window, cx)))
                .into_any_element()
        };

        v_flex()
            .pb_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                property_row(IconName::Clock, "Created", theme)
                    .child(div().text_sm().child(when(note.created_at))),
            )
            .child(
                property_row(IconName::Pencil, "Edited", theme)
                    .child(div().text_sm().child(when(note.updated_at))),
            )
            .child(
                property_row(IconName::Tags, "Tags", theme).child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(
                            tags.iter()
                                .map(|c| category_tag(c.name.clone(), rgb(c.color).into())),
                        )
                        .child(picker),
                ),
            )
            .children(props)
            .child(add)
    }

    fn render_body(&self) -> AnyElement {
        if self.source {
            // XSmall = the kit's smallest editor padding (4px, no vertical); text size and a
            // -4px margin put the source where the rendered text was.
            return div()
                .ml(px(-4.))
                .child(
                    Textarea::new(&self.editor)
                        .appearance(false)
                        .with_size(Size::XSmall)
                        .text_size(px(16.)),
                )
                .into_any_element();
        }
        self.outline
            .wrap_editor(self.blocks.clone())
            .into_any_element()
    }

    fn render_outline(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.source {
            return None;
        }
        let title = self.title.read(cx).value().trim().to_string();
        let title = if title.is_empty() {
            "Untitled".to_string()
        } else {
            title
        };
        self.outline.render(
            "note-outline",
            title.into(),
            self.blocks.read(cx).headings(),
            &self.drag_scroll.handle(),
            theme,
        )
    }

    fn render_empty(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("notes-empty")
            .m_auto()
            .items_center()
            .gap_2()
            .px_10()
            .py_10()
            .rounded_2xl()
            .cursor_pointer()
            .hover(|s| s.bg(theme.secondary))
            .child(
                Icon::new(IconName::StickyNote)
                    .large()
                    .text_color(theme.chart_1),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("No notes yet"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Meeting notes, snippets, ideas — click or press ⌘⇧N."),
            )
            .on_click(cx.listener(|this, _, window, cx| this.create(None, window, cx)))
    }
}

impl EventEmitter<NoteSelected> for NotesPage {}

/// Confirmation text for deleting a note with `nested` sub-pages under it.
pub fn delete_message(title: &str, nested: usize) -> String {
    match nested {
        0 => format!("“{title}” will be deleted."),
        1 => format!("“{title}” and its sub-page will be deleted."),
        n => format!("“{title}” and {n} sub-pages under it will be deleted."),
    }
}

impl Render for NotesPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = self
            .selected
            .and_then(|id| self.store.read(cx).note(id).cloned());
        let content = self.open_content(cx).unwrap_or_default();
        let error: Option<SharedString> = self.store.read(cx).save_error.clone();

        let document = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_2xl()
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(self.render_toolbar(current.as_ref(), &theme, cx))
            .when_some(error, |this, err| {
                this.child(div().px_4().text_sm().text_color(theme.danger).child(err))
            })
            .child(match &current {
                Some(note) => div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        self.drag_scroll
                            .attach(div().id("note-scroll").size_full().overflow_y_scroll())
                            .child(
                                v_flex()
                                    .w_full()
                                    .max_w(px(DOC_W))
                                    .mx_auto()
                                    .px_12()
                                    .pt_6()
                                    .pb_16()
                                    .gap_4()
                                    .child(self.outline.probe_content())
                                    .child(
                                        // Kit inputs pin their own height/text size; override for a
                                        // document title flush with the body.
                                        Input::new(&self.title)
                                            .appearance(false)
                                            .px_0()
                                            .h(px(46.))
                                            .text_size(px(32.))
                                            .line_height(px(42.))
                                            .font_weight(FontWeight::BOLD),
                                    )
                                    .child(self.render_properties(note, &theme, cx))
                                    .child(self.render_body())
                                    .children(file_list(
                                        "note-file",
                                        &content,
                                        &NoteStore::dir(),
                                        &theme,
                                    )),
                            ),
                    )
                    .children(self.render_outline(&theme, cx))
                    .into_any_element(),
                None => v_flex()
                    .flex_1()
                    .child(self.render_empty(&theme, cx))
                    .into_any_element(),
            });

        h_flex()
            .size_full()
            .items_stretch()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .child(document)
    }
}
