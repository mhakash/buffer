//! Notion-style block editor over Markdown, shared by notes and task notes.
//!
//! The body is a list of blocks (`model`). Every block renders formatted; the one being edited
//! swaps in a borderless textarea holding its inline Markdown (one `TextareaState`, shared).
//! Blocks can be selected (Esc, shift-arrows, a drag across blocks, the handle), then copied,
//! cut, pasted, deleted, duplicated, moved (⌘⇧↑↓ or by dragging the handle) and undone.
//!
//! | File | Concern |
//! |---|---|
//! | `model` | Markdown ⇄ blocks, range operations, sub-page blocks (pure, tested) |
//! | `history` | undo/redo snapshots |
//! | `keymap` | actions and key bindings |
//! | `keys` | routes key actions to editing or selection handlers |
//! | `editing` | keys inside the active block, Markdown shortcuts, inline marks |
//! | `slash` | the `/` block menu (its own search field) |
//! | `mention` | the `@` menu: mention a note or one of its sections |
//! | `link_edit` | ⌘K link editor popover (title + URL fields) |
//! | `table` | table cells: navigation, rows and columns |
//! | `selection` | block selection by keyboard and mouse |
//! | `ops` | structural changes on block ranges |
//! | `clipboard` | copy / cut / paste |
//! | `code` | code blocks: highlighted card, language menu, Copy |
//! | `drag` | drag handle, drop indicator |
//! | `files` | file links: `/` upload, link, new text file; files dropped from Finder |
//! | `images` | pasted / dropped images: saved next to the note, laid out in rows, resized by dragging, opened full-window |
//! | `block_menu` | the handle's menu |
//! | `render` | how blocks look |
//! | `outline` | headings and where they are, for a page's outline |

mod block_menu;
mod clipboard;
mod code;
mod drag;
mod editing;
mod files;
mod history;
mod images;
mod keymap;
mod keys;
mod link_edit;
mod mention;
pub mod model;
mod ops;
mod outline;
mod render;
mod rich;

pub use rich::inline::{labelled_links, link_markdown};

/// Inline Markdown as it reads: markers and link targets hidden.
pub fn display_text(inline: &str) -> String {
    rich::inline::Inline::parse(inline).display
}
mod selection;
mod slash;
mod table;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::component::{
    ActiveTheme,
    input::{InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollHandle,
    Subscription, Window, canvas, div, point, prelude::*, px,
};

use crate::notes::NoteStore;
use block_menu::BlockMenu;
use history::History;
use model::{Doc, Kind, Table};
use rich::RichTextState;
use selection::{Press, Selection};
use slash::kind_label;

pub use keymap::{Bold, InlineCode, Italic, Link, Strikethrough, init};
pub use outline::Heading;

pub enum BlockEditorEvent {
    /// The body changed; the Markdown to save.
    Changed(String),
    /// Esc with nothing left to step back from: the page takes focus back.
    Exit,
    /// `/page` on this block: the host makes the note and calls [`BlockEditor::set_page`].
    NewPage(u64),
    /// A page block was clicked (or Enter on it while selected): open that note.
    OpenPage(u64),
    /// Blocks were dropped onto page block `note` and left this body (after `Changed`): the
    /// host adds their Markdown to the end of that note.
    MoveToPage(u64, String),
    /// ⌘Z of a `MoveToPage` (before the `Changed` that puts the blocks back here): the host
    /// removes that Markdown from the end of note `.0`.
    TakeFromPage(u64, String),
}

#[derive(Clone, Copy)]
enum Caret {
    Start,
    End,
    At(usize),
}

pub struct BlockEditor {
    doc: Doc,
    /// Block whose textarea is shown.
    active: Option<usize>,
    /// Text was typed since the active block opened (⌘Z goes to its textarea first).
    typed: bool,
    input: Entity<RichTextState>,
    /// Highlighted row of the open `/` menu.
    slash: Option<usize>,
    slash_scroll: ScrollHandle,
    /// The `/` menu's search field; it has focus while the menu is open.
    slash_input: Entity<InputState>,
    /// Put back before the query when the menu closes unused (`/` when it was typed).
    slash_prefix: &'static str,
    /// Notes `@` can mention (`None`: no `@` menu, as in task notes).
    notes: Option<Entity<NoteStore>>,
    /// The open `@` menu, its search field (focused while it's open) and list scroll.
    mention: Option<mention::MentionMenu>,
    mention_input: Entity<InputState>,
    mention_scroll: ScrollHandle,
    /// The open link editor (⌘K) and its fields.
    link_edit: Option<link_edit::LinkEdit>,
    link_title: Entity<InputState>,
    link_url: Entity<InputState>,
    /// (row, column) being edited when the active block is a table.
    cell: (usize, usize),
    selection: Option<Selection>,
    /// Left button held after pressing on a block (drag-select across blocks).
    press: Option<Press>,
    /// The press became a block selection; the click that ends it must not open a block.
    drag_selecting: bool,
    /// While dragging blocks: the ids dragged and the insertion index under the pointer.
    dragging: Option<Vec<u64>>,
    drop_at: Option<usize>,
    block_menu: Option<BlockMenu>,
    history: History,
    /// Each row's bounds from the last frame (pointer → block).
    row_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// The editor's top in the same frame (row positions → editor-relative).
    root_top: Rc<std::cell::Cell<Pixels>>,
    /// Holds focus while blocks are selected.
    focus_handle: FocusHandle,
    /// Folder relative image paths resolve against (the note's or task's).
    dir: PathBuf,
    /// Smaller type and a grip-only gutter, for the task side panel.
    compact: bool,
    /// The host's scroll area holding the editor (`set_scroll`).
    scroll: Option<ScrollHandle>,
    /// A key was pressed: scroll the caret (or selected block) into view once laid out.
    reveal: std::cell::Cell<bool>,
    /// The block last edited and the caret in it (source offset), for `source_offset` after
    /// editing ended (a click on the page's Markdown button ends it first).
    last_place: Option<(u64, usize)>,
    /// The code block whose Copy just copied (shows "Copied" for a moment).
    copied: Option<u64>,
    _copied: Option<gpui_kit::Task<()>>,
    /// Subfolder of `dir` that added files are copied into (`files::set_files`).
    files: Option<String>,
    /// The host has sub-pages: `/page` is offered (notes, not task notes).
    pages: bool,
    /// Link to the page shown: a heading's menu copies it with the heading's section.
    link: Option<crate::deeplink::Link>,
    /// Image being resized by its edge handle.
    resize: Option<images::Resize>,
    /// Where each image was drawn last frame, by `images::key`.
    image_bounds: Rc<RefCell<std::collections::HashMap<u64, Bounds<Pixels>>>>,
    /// An image being dragged (block id, index in its row).
    dragging_image: Option<(u64, usize)>,
    /// While dragging images: the image row and position (0 = before its first image) they'd
    /// land at.
    side_drop: Option<(u64, usize)>,
    /// While dragging blocks over the middle of a page block: its block id (they'd move into
    /// that page).
    page_drop: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BlockEditorEvent> for BlockEditor {}

impl Focusable for BlockEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BlockEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| RichTextState::new(window, cx));
        let slash_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search blocks"));
        let mention_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search pages"));
        let link_title = cx.new(|cx| InputState::new(window, cx).placeholder("Link text"));
        let link_url = cx.new(|cx| InputState::new(window, cx).placeholder("Paste or type a link"));
        let focus_handle = cx.focus_handle();
        let subscriptions = vec![
            cx.subscribe_in(&input, window, Self::on_input_event),
            cx.subscribe_in(&input, window, Self::on_edit_link),
            cx.subscribe_in(&input, window, Self::on_format),
            cx.subscribe_in(&link_title, window, Self::on_link_input_event),
            cx.subscribe_in(&link_url, window, Self::on_link_input_event),
            // Caret and selection changes repaint the block (the input isn't a view), and keep
            // the caret in view: arrow keys are dispatched as actions, never reaching a raw
            // `capture_key_down`, so this observer is the one place every caret move surfaces.
            cx.observe(&input, |this, _, cx| {
                this.reveal.set(true);
                cx.notify();
            }),
            cx.subscribe_in(&slash_input, window, Self::on_slash_input_event),
            cx.subscribe_in(&mention_input, window, Self::on_mention_input_event),
            // Clicking away clears the selection (not while its menu has focus).
            cx.on_blur(&focus_handle, window, |this, _, cx| {
                if this.block_menu.is_none() && this.selection.take().is_some() {
                    cx.notify();
                }
            }),
        ];
        Self {
            doc: Doc::default(),
            active: None,
            typed: false,
            input,
            slash: None,
            slash_scroll: ScrollHandle::new(),
            slash_input,
            slash_prefix: "",
            notes: None,
            mention: None,
            mention_input,
            mention_scroll: ScrollHandle::new(),
            link_edit: None,
            link_title,
            link_url,
            cell: (0, 0),
            selection: None,
            press: None,
            drag_selecting: false,
            dragging: None,
            drop_at: None,
            block_menu: None,
            history: History::default(),
            row_bounds: Rc::default(),
            root_top: Rc::default(),
            focus_handle,
            dir: PathBuf::new(),
            compact: false,
            scroll: None,
            reveal: std::cell::Cell::new(false),
            last_place: None,
            copied: None,
            _copied: None,
            files: None,
            pages: false,
            link: None,
            resize: None,
            image_bounds: Rc::default(),
            dragging_image: None,
            side_drop: None,
            page_drop: None,
            _subscriptions: subscriptions,
        }
    }

    /// Show `markdown` (another note, or the source was edited elsewhere); relative images
    /// resolve against `dir`. Starts a fresh undo history.
    pub fn load(&mut self, markdown: &str, dir: PathBuf, cx: &mut Context<Self>) {
        self.doc = model::parse(markdown);
        self.dir = dir;
        self.active = None;
        self.slash = None;
        self.mention = None;
        self.selection = None;
        self.block_menu = None;
        self.last_place = None;
        self.history.clear();
        cx.notify();
    }

    /// Where the user is, as a byte offset into the Markdown this editor writes: the caret in
    /// the block being edited (or the one last edited), else the start of the first selected
    /// block. For switching to the Markdown source at the same place.
    pub fn source_offset(&self, cx: &App) -> Option<usize> {
        let (ix, caret) = if let Some(ix) = self.active {
            (ix, self.caret_in(ix, cx))
        } else if let Some(sel) = self.selection {
            (sel.range().start, 0)
        } else {
            let (id, caret) = self.last_place?;
            (self.index_of(id)?, caret)
        };
        self.doc.source_offset(ix, caret)
    }

    /// Edit the block at byte `offset` of the Markdown with the caret there (or select it,
    /// for blocks that don't edit in place), scrolled into view. For switching back from the
    /// Markdown source. Call once the editor has been laid out with this document.
    pub fn focus_source_offset(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((ix, caret)) = self.doc.block_at(offset) else {
            return;
        };
        let kind = &self.doc.blocks[ix].kind;
        if *kind == Kind::Table {
            self.cell = (0, 0);
            self.activate(ix, Caret::Start, window, cx);
        } else if kind.is_text() && !matches!(kind, Kind::Page(_))
            || code::is_code(kind) && !kind.is_diagram()
        {
            self.activate(ix, Caret::At(caret), window, cx);
        } else {
            self.select(Selection::one(ix), window, cx);
        }
    }

    /// The caret's source offset in active block `ix` (a table's cell isn't its text: start).
    fn caret_in(&self, ix: usize, cx: &App) -> usize {
        if self.doc.blocks[ix].kind == Kind::Table {
            0
        } else {
            self.input.read(cx).selected_range().start
        }
    }

    /// The scroll area the editor grows inside; keyboard moves keep the caret visible in it.
    pub fn set_scroll(&mut self, scroll: ScrollHandle) {
        self.scroll = Some(scroll);
    }

    /// Window top and bottom of what the keyboard is on: the caret's line, else the active or
    /// selected block (last frame's layout).
    fn focus_span(&self, cx: &App) -> Option<(Pixels, Pixels)> {
        let ix = self.active.or(self.selection.map(|s| s.head()))?;
        let row = self.row_bounds.borrow().get(ix).copied()?;
        let caret = self
            .active
            .and_then(|_| self.input.read(cx).caret_span())
            .filter(|(top, bottom)| *top >= row.top() && *bottom <= row.bottom());
        Some(caret.unwrap_or((row.top(), row.bottom())))
    }

    /// After layout: scroll just enough to bring the focus span into view (with a margin).
    fn reveal_canvas(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        const MARGIN: f32 = 48.;
        let editor = cx.weak_entity();
        canvas(
            move |_, window, cx| {
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                let editor = editor.read(cx);
                if !editor.reveal.replace(false) {
                    return;
                }
                let (Some(scroll), Some((top, bottom))) =
                    (editor.scroll.clone(), editor.focus_span(cx))
                else {
                    return;
                };
                let view = scroll.bounds();
                let margin = px(MARGIN).min(view.size.height / 4.);
                let above = top - (view.top() + margin);
                let below = bottom - (view.bottom() - margin);
                // Positive = scroll down; a span taller than the view keeps its top in view.
                let delta = if above < px(0.) {
                    above
                } else if below > px(0.) {
                    below.min(above)
                } else {
                    return;
                };
                let offset = scroll.offset();
                let y = (offset.y - delta).max(-scroll.max_offset().y).min(px(0.));
                if y != offset.y {
                    scroll.set_offset(point(offset.x, y));
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    pub fn set_pages(&mut self, pages: bool) {
        self.pages = pages;
    }

    /// The page's link, for "Copy link to section" on headings (notes).
    pub fn set_link(&mut self, link: Option<crate::deeplink::Link>) {
        self.link = link;
    }

    /// Notes `@` offers to mention.
    pub fn set_notes(&mut self, notes: Entity<NoteStore>) {
        self.notes = Some(notes);
    }

    /// Turns block `block` (the one `/page` was picked on) into a link to note `note`; returns
    /// the Markdown to save. `None` if the block is gone.
    pub fn set_page(
        &mut self,
        block: u64,
        note: u64,
        title: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let ix = self.index_of(block)?;
        self.checkpoint();
        self.active = None;
        self.slash = None;
        let block = &mut self.doc.blocks[ix];
        block.set_kind(Kind::Page(note));
        block.set_text(title);
        cx.notify();
        Some(self.doc.to_markdown())
    }

    pub fn set_compact(&mut self, compact: bool, cx: &mut Context<Self>) {
        if self.compact != compact {
            self.compact = compact;
            cx.notify();
        }
    }

    /// Start writing at the top (Enter in the title).
    pub fn focus_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.doc.blocks.first().is_some_and(|b| b.kind.is_text()) {
            self.checkpoint();
            let block = self.doc.block(Kind::Paragraph, "");
            self.doc.blocks.insert(0, block);
        }
        self.activate(0, Caret::Start, window, cx);
    }

    /// Keep focus in the editor if it had it (page navigation). False when it didn't.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.slash.is_some() {
            self.slash_input.update(cx, |i, cx| i.focus(window, cx));
        } else if self.mention.is_some() {
            self.mention_input.update(cx, |i, cx| i.focus(window, cx));
        } else if self.active.is_some() {
            self.input.update(cx, |i, cx| i.focus(window, cx));
        } else if self.selection.is_some() {
            self.focus_handle.focus(window, cx);
        }
        self.active.is_some() || self.selection.is_some()
    }

    // ---- shared helpers ----

    /// Room left of the text for the "+" and drag handles.
    fn gutter(&self) -> f32 {
        if self.compact { 40. } else { 48. }
    }

    /// Size of each gutter handle ("+" and grip); both fit in `gutter() - 4`.
    fn handle_size(&self) -> f32 {
        if self.compact { 18. } else { 22. }
    }

    /// How far the editor reaches into its host's left padding; the rest of the gutter
    /// indents the text (the side panel's padding is too narrow for both handles).
    fn reach(&self) -> f32 {
        if self.compact { 14. } else { 48. }
    }

    /// Save: emit the Markdown and repaint.
    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(BlockEditorEvent::Changed(self.doc.to_markdown()));
        cx.notify();
    }

    /// Remember the current state for ⌘Z; call before a structural change.
    fn checkpoint(&mut self) {
        self.history.record(&self.doc);
    }

    fn restore(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let doc = if redo {
            self.history.redo(&self.doc)
        } else {
            self.history.undo(&self.doc)
        };
        if let Some((doc, moved)) = doc {
            if let Some(m) = moved.as_ref().filter(|_| !redo) {
                cx.emit(BlockEditorEvent::TakeFromPage(m.note, m.markdown.clone()));
            }
            self.doc = doc;
            self.active = None;
            self.slash = None;
            self.mention = None;
            self.selection = None;
            self.focus_handle.focus(window, cx);
            self.changed(cx);
            if let Some(m) = moved.filter(|_| redo) {
                cx.emit(BlockEditorEvent::MoveToPage(m.note, m.markdown));
            }
        }
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.doc.blocks.iter().position(|b| b.id == id)
    }

    /// Edit block `ix`; a table opens its first cell (`Caret::End`: its last).
    fn activate(&mut self, ix: usize, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.doc.blocks.get(ix)
            && b.kind == Kind::Table
        {
            let table = Table::parse(&b.text);
            self.cell = match caret {
                Caret::End => (table.rows.len() - 1, table.cols() - 1),
                _ => (0, 0),
            };
        }
        self.open(ix, caret, window, cx);
    }

    /// Edit cell `(row, col)` of table block `ix`.
    fn activate_cell(
        &mut self,
        ix: usize,
        cell: (usize, usize),
        caret: Caret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cell = cell;
        self.open(ix, caret, window, cx);
    }

    fn open(&mut self, ix: usize, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .doc
            .blocks
            .get(ix)
            .is_none_or(|b| matches!(b.kind, Kind::Divider | Kind::Page(_)))
        {
            return;
        }
        if let Some(prev) = self.active.filter(|prev| *prev != ix) {
            self.label_bare_link(prev, cx);
        }
        // Edits made in the block being left become one undo step.
        self.checkpoint();
        let block = &self.doc.blocks[ix];
        self.active = Some(ix);
        self.typed = false;
        self.slash = None;
        self.mention = None;
        self.selection = None;
        let text = if block.kind == Kind::Table {
            let table = Table::parse(&block.text);
            self.cell = (
                self.cell.0.min(table.rows.len() - 1),
                self.cell.1.min(table.cols() - 1),
            );
            table.cell(self.cell.0, self.cell.1).to_string()
        } else {
            block.text.clone()
        };
        let offset = match caret {
            Caret::Start => 0,
            Caret::End => text.len(),
            Caret::At(n) => n.min(text.len()),
        };
        let placeholder = placeholder(&block.kind);
        let plain = !block.kind.is_text() && block.kind != Kind::Table;
        let code_lang = match &block.kind {
            Kind::Code(lang) if !lang.trim().is_empty() => Some(lang.clone()),
            _ => None,
        };
        let dir = self.dir.clone();
        self.input.update(cx, |input, cx| {
            input.set_link_dir(dir);
            input.set_plain(plain, cx);
            input.set_code_language(code_lang, cx);
            input.set_value(text, window, cx);
            input.set_placeholder(placeholder, window, cx);
            input.set_selected_range(offset..offset, cx);
            input.focus(window, cx);
        });
        self.reveal.set(true);
        cx.notify();
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.link_edit = None;
        if let Some(ix) = self.active {
            self.last_place = Some((self.doc.blocks[ix].id, self.caret_in(ix, cx)));
            self.label_bare_link(ix, cx);
        }
        if self.active.take().is_some() {
            self.slash = None;
            self.mention = None;
            cx.notify();
        }
    }

    /// A text block left holding only a URL (pasted) gets a readable label:
    /// `[PAY-88](https://…/browse/PAY-88)`.
    fn label_bare_link(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(block) = self.doc.blocks.get_mut(ix) else {
            return;
        };
        let url = block.text.trim();
        if block.kind.is_text() && crate::tasks::is_url(url) && !url.contains(char::is_whitespace) {
            let text = crate::tasks::link_markdown(url);
            block.set_text(text);
            self.changed(cx);
        }
    }

    /// A press on a rendered text block, like Notion: edit it at once and hand the press to
    /// the text once it's laid out in the block's place, so the caret lands under the pointer
    /// and dragging on selects text (the release comes from the real mouse).
    fn press_block(
        &mut self,
        ix: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        gpui_kit::base::TextSelection::clear(window, cx);
        let stale = self.input.read(cx).text_bounds();
        self.activate(ix, Caret::End, window, cx);
        replay_click(self.input.clone(), stale, position, false, 5, window);
    }

    /// A click on a rendered code or custom block: edit it and put the caret where the click
    /// was, by replaying the click into the text once it's laid out in the block's place.
    fn click_block(
        &mut self,
        ix: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The input is shared: its last layout is the previous block's until it re-lays out.
        let stale = self.input.read(cx).text_bounds();
        self.activate(ix, Caret::End, window, cx);
        replay_click(self.input.clone(), stale, position, true, 5, window);
    }

    /// Click under the last block: continue writing there.
    fn click_tail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag_selecting {
            return;
        }
        let last_empty = self
            .doc
            .blocks
            .last()
            .is_some_and(|b| b.kind == Kind::Paragraph && b.text.is_empty());
        if !last_empty {
            self.checkpoint();
            let block = self.doc.block(Kind::Paragraph, "");
            self.doc.blocks.push(block);
        }
        self.activate(self.doc.blocks.len() - 1, Caret::Start, window, cx);
    }

    fn on_input_event(
        &mut self,
        _: &Entity<RichTextState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.on_change(window, cx),
            // Clicking another block refocuses the same input; only a real focus loss ends
            // editing.
            InputEvent::Blur => cx.defer_in(window, Self::deactivate_if_unfocused),
            _ => {}
        }
    }
}

impl BlockEditor {
    /// After a blur: editing ends unless focus is still in the block, its `/` or `@` menu, or
    /// its right-click menu (which gives focus back when it closes).
    fn deactivate_if_unfocused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.block_menu.is_none()
            && !self.input.focus_handle(cx).is_focused(window)
            && !self.slash_input.focus_handle(cx).is_focused(window)
            && !self.mention_input.focus_handle(cx).is_focused(window)
            && !self.link_edit_focused(window, cx)
        {
            self.deactivate(cx);
        }
    }
}

impl Render for BlockEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A drag that ended outside the editor leaves no indicator behind.
        if !cx.has_active_drag() {
            self.dragging = None;
            self.dragging_image = None;
            self.drop_at = None;
            self.side_drop = None;
            self.page_drop = None;
        }
        let theme = cx.theme().clone();
        let numbers = self.doc.numbers();
        self.row_bounds
            .borrow_mut()
            .resize(self.doc.blocks.len(), Bounds::default());
        let rows: Vec<AnyElement> = (0..self.doc.blocks.len())
            .map(|ix| self.render_block(ix, numbers[ix], &theme, cx))
            .collect();
        let at_end = self.drop_at == Some(self.doc.blocks.len());

        let root = div()
            .id("block-editor")
            .flex()
            .flex_col()
            // Reach into the gutter like the rows do, so the handles are inside the editor
            // (drags over them count as over the editor).
            .ml(px(-self.reach()))
            .pl(px(self.gutter()))
            .track_focus(&self.focus_handle)
            .key_context(if self.active.is_some() {
                keymap::EDITING
            } else {
                keymap::SELECTING
            });
        self.bind_keys(root, cx)
            .capture_any_mouse_down(cx.listener(Self::on_press))
            .capture_any_mouse_up(cx.listener(|this, _: &MouseUpEvent, _, cx| {
                this.press = None;
                this.finish_resize(cx);
            }))
            .on_mouse_move(cx.listener(Self::on_pointer_move))
            .on_drag_move(cx.listener(Self::on_drag_move))
            .on_drop(cx.listener(Self::on_drop_blocks))
            .on_drag_move(cx.listener(Self::on_drag_files))
            .on_drop(cx.listener(Self::on_drop_files))
            .child({
                let top = self.root_top.clone();
                canvas(move |b, _, _| top.set(b.top()), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .size_0()
            })
            .children(rows)
            .child(
                div()
                    .id("blk-tail")
                    .relative()
                    .w_full()
                    .min_h(px(if self.compact { 40. } else { 160. }))
                    .cursor_text()
                    .when(at_end, |d| d.child(self.drop_line(0., &theme)))
                    .when(self.doc.blocks.is_empty(), |d| {
                        d.text_size(px(if self.compact { 14. } else { 16. }))
                            .text_color(theme.muted_foreground)
                            .child("Write something, or type ‘/’ for commands…")
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.click_tail(window, cx))),
            )
            .children(self.render_block_menu())
            .children(self.render_link_edit(&theme, cx))
            .children(self.render_mention(&theme, cx))
            // Last, so the rows and the caret are laid out when it runs.
            .child(self.reveal_canvas(cx))
    }
}

/// Hint in an empty block of `kind` being edited.
fn placeholder(kind: &Kind) -> &'static str {
    match kind {
        Kind::Paragraph => "Type ‘/’ for commands",
        Kind::Table => "",
        kind => kind_label(kind),
    }
}

/// Click into the active textarea at `position` once it has been laid out in the block's
/// place (its text bounds differ from `stale`), so the caret lands where the rendered text
/// was clicked. The click is clamped into the textarea so it can't hit another block.
/// Without `release` only the press is replayed (the button is still down).
fn replay_click(
    input: Entity<RichTextState>,
    stale: Option<Bounds<Pixels>>,
    position: Point<Pixels>,
    release: bool,
    tries: u8,
    window: &mut Window,
) {
    window.refresh();
    window.on_next_frame(move |window, cx| {
        let Some(b) = input.read(cx).text_bounds().filter(|b| Some(*b) != stale) else {
            if tries > 0 {
                replay_click(input, stale, position, release, tries - 1, window);
            }
            return;
        };
        let position = point(
            position.x.clamp(b.left() + px(1.), b.right() - px(1.)),
            position.y.clamp(b.top() + px(1.), b.bottom() - px(1.)),
        );
        let modifiers = Modifiers::default();
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        if !release {
            return;
        }
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    });
}
