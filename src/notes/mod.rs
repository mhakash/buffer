//! Standalone Markdown notes (not tied to a task). Each body is `notes/<id>.md`; files linked
//! from a note live in `notes/<id>/` (see [`crate::files`]). All mutations go through
//! `NoteStore`, which saves and notifies.
//!
//! `notes.json` is the index: per note its title, tags, properties, `parent` and `children`
//! (sub-pages in order). The sidebar and breadcrumbs read only the index; a body is read from
//! disk when its note opens (only the open note's text is held), or briefly when the store
//! edits a page link in it. Search reads the files on a background thread ([`search`]).
//!
//! A sub-page is also a block in its parent's Markdown (`[Title](<id>.md)`,
//! `editor::model::Kind::Page`). `children` follows those blocks: the store keeps blocks and
//! index in step on renames, moves, creates and deletes, and re-reads the open note's blocks
//! when its body changes (a deleted block trashes the page, a pasted one moves it there).
//! Invariant: a note with `parent: Some(p)` (p present) is listed in `p.children`.
//!
//! Mentions (`@`, [`mentions`]) are inline links to other notes; their labels follow page
//! renames when the note holding them opens.

pub mod mentions;

use std::{collections::HashMap, path::PathBuf, time::Duration};

use chrono::{DateTime, Utc};
use gpui_kit::{Context, EventEmitter, SharedString, Task};
use serde::{Deserialize, Serialize};

use crate::{
    editor::model::{Doc, parse},
    storage, tasks,
};

pub type NoteId = u64;

const FILE: &str = "notes.json";
/// 1 = sub-pages by `parent` only; 2 = every sub-page also has a page block; 3 = titles and
/// sub-page order in the index (bodies no longer read at startup).
const DATA_VERSION: u32 = 3;
/// Typing only moves `updated_at`: the index is written this long after the last edit.
const SAVE_DELAY: Duration = Duration::from_millis(800);

/// An index entry. The body (`notes/<id>.md`) isn't here.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The body's first line as plain text (empty = untitled).
    #[serde(default)]
    pub title: String,
    /// Shared task categories, shown as tags.
    #[serde(default)]
    pub tags: Vec<tasks::Id>,
    /// Free-form properties (Notion-style), in display order.
    #[serde(default)]
    pub props: Vec<Property>,
    /// The note this is a sub-page of; `None` = top level (also when the parent is gone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NoteId>,
    /// Sub-pages, in the order of their page blocks (trashed ones included).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NoteId>,
    /// Its page block was deleted: hidden (with its sub-pages) until the block comes back
    /// (⌘Z, paste); removed for good on the next launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trashed: bool,
}

/// Where [`NoteStore::move_note`] puts a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Last sub-page of this note (`None` = last top-level note).
    Inside(Option<NoteId>),
    /// Sibling just before this note.
    Before(NoteId),
    /// Sibling just after this note.
    After(NoteId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub name: String,
    #[serde(default)]
    pub value: String,
}

/// Titles or the tree changed (the sidebar redraws on this, not on every keystroke).
pub struct IndexChanged;

impl Note {
    fn file(id: NoteId) -> String {
        format!("notes/{id}.md")
    }

    /// Title for lists and dialogs.
    pub fn title(&self) -> String {
        if self.title.is_empty() {
            "Untitled".into()
        } else {
            self.title.clone()
        }
    }
}

/// Plain title of a note's text.
pub fn title_of(text: &str) -> String {
    plain(split(text).title)
}

/// Page blocks of a note's text, in order; skips parsing text without any link to a `.md`.
fn page_ids(text: &str) -> Vec<NoteId> {
    if !text.contains(".md)") {
        return Vec::new();
    }
    parse(split(text).content).page_ids()
}

/// A note's text cut into its title line and the Markdown after it.
#[derive(Debug, PartialEq, Eq)]
pub struct Split<'a> {
    /// Markdown marker in front of the title (`# `, `- `, …), kept when the title is edited.
    pub prefix: &'a str,
    pub title: &'a str,
    /// Everything after the title line, leading blank lines dropped.
    pub content: &'a str,
}

pub fn split(text: &str) -> Split<'_> {
    let start = text
        .lines()
        .take_while(|l| l.trim().is_empty())
        .map(|l| l.len() + 1)
        .sum::<usize>()
        .min(text.len());
    let rest = &text[start..];
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..line_end];
    let title = strip_marker(line);
    Split {
        prefix: &line[..line.len() - title.len()],
        title: title.trim_end(),
        content: rest[line_end..].trim_start_matches(['\n', '\r']),
    }
}

/// Inverse of [`split`]. An empty title keeps a `# ` line so the content doesn't become the title.
pub fn compose(prefix: &str, title: &str, content: &str) -> String {
    if title.trim().is_empty() && content.trim().is_empty() {
        return String::new();
    }
    let prefix = if prefix.is_empty() && title.trim().is_empty() {
        "# "
    } else {
        prefix
    };
    let mut out = format!("{prefix}{title}");
    if !content.is_empty() {
        out.push_str("\n\n");
        out.push_str(content);
    }
    out
}

fn strip_marker(line: &str) -> &str {
    let mut s = line.trim_start();
    loop {
        let t = s.trim_start_matches(['#', '>', '-', '*', '+']).trim_start();
        let t = ["[ ]", "[x]", "[X]"]
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .unwrap_or(t)
            .trim_start();
        if t == s {
            return s;
        }
        s = t;
    }
}

/// A Markdown line as plain text: no block marker, no emphasis or code ticks.
fn plain(line: &str) -> String {
    strip_marker(line).trim().replace(['*', '`'], "")
}

#[derive(Default, Serialize, Deserialize)]
struct NoteData {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    next_id: NoteId,
    #[serde(default)]
    notes: Vec<Note>,
}

/// Where bodies live: the workspace's `notes/` folder, or memory in tests.
enum Bodies {
    Disk,
    #[cfg(test)]
    Memory(HashMap<NoteId, String>),
}

impl Bodies {
    fn read(&self, id: NoteId) -> String {
        match self {
            Bodies::Disk => storage::load_text(&Note::file(id)),
            #[cfg(test)]
            Bodies::Memory(map) => map.get(&id).cloned().unwrap_or_default(),
        }
    }

    fn write(&mut self, id: NoteId, text: &str) -> anyhow::Result<()> {
        match self {
            Bodies::Disk => storage::save_text(&Note::file(id), text),
            #[cfg(test)]
            Bodies::Memory(map) => {
                map.insert(id, text.to_string());
                Ok(())
            }
        }
    }

    fn remove(&mut self, id: NoteId) -> anyhow::Result<()> {
        match self {
            Bodies::Disk => storage::save_text(&Note::file(id), "")
                .and_then(|()| storage::remove_dir(&format!("notes/{id}"))),
            #[cfg(test)]
            Bodies::Memory(map) => {
                map.remove(&id);
                Ok(())
            }
        }
    }
}

pub struct NoteStore {
    data: NoteData,
    /// Position of each note in `data.notes`.
    ix: HashMap<NoteId, usize>,
    bodies: Bodies,
    /// The open note's text (the only body kept in memory).
    open: Option<(NoteId, String)>,
    /// The index has changes not written yet ([`SAVE_DELAY`]).
    dirty: bool,
    _save: Option<Task<()>>,
    pub save_error: Option<SharedString>,
}

impl EventEmitter<IndexChanged> for NoteStore {}

impl Drop for NoteStore {
    fn drop(&mut self) {
        if self.dirty {
            self.write_index();
        }
    }
}

impl NoteStore {
    pub fn load(_cx: &mut Context<Self>) -> Self {
        let data: NoteData = storage::load(FILE);
        let mut store = Self::with(data, Bodies::Disk);
        store.empty_trash();
        store.migrate();
        store
    }

    fn with(data: NoteData, bodies: Bodies) -> Self {
        let mut store = Self {
            data,
            ix: HashMap::new(),
            bodies,
            open: None,
            dirty: false,
            _save: None,
            save_error: None,
        };
        store.reindex();
        store
    }

    fn reindex(&mut self) {
        self.ix = self
            .data
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
    }

    /// Older indexes lack titles and sub-page order (and before 2, sub-pages had no block):
    /// read every body once to fill them in.
    fn migrate(&mut self) {
        let old = self.data.version;
        self.data.version = DATA_VERSION;
        if old >= DATA_VERSION || self.data.notes.is_empty() {
            return;
        }
        let ids: Vec<NoteId> = self.data.notes.iter().map(|n| n.id).collect();
        for id in &ids {
            let title = title_of(&self.bodies.read(*id));
            if let Some(n) = self.note_mut(*id) {
                n.title = title;
                n.children.clear();
            }
        }
        // Children in index order first, then sorted by their parent's blocks.
        for id in &ids {
            if let Some(p) = self.note(*id).and_then(|n| self.parent_of(n))
                && let Some(parent) = self.note_mut(p)
            {
                parent.children.push(*id);
            }
        }
        if old < 2 {
            for id in &ids {
                let Some(parent) = self.note(*id).and_then(|n| self.parent_of(n)) else {
                    continue;
                };
                if !page_ids(&self.body(parent)).contains(id) {
                    self.link(parent, *id, None);
                }
            }
        }
        for id in &ids {
            if self.note(*id).is_some_and(|n| !n.children.is_empty()) {
                let order = page_ids(&self.body(*id));
                self.order_children(*id, &order);
            }
        }
        self.write_index();
    }

    /// Removes trashed notes (and what's under them) for good.
    fn empty_trash(&mut self) {
        let gone: Vec<NoteId> = self
            .data
            .notes
            .iter()
            .filter(|n| self.is_gone(n.id))
            .map(|n| n.id)
            .collect();
        if gone.is_empty() {
            return;
        }
        self.forget(&gone);
        self.write_index();
    }

    /// Drops these notes from the index and disk.
    fn forget(&mut self, ids: &[NoteId]) {
        self.data.notes.retain(|n| !ids.contains(&n.id));
        for n in &mut self.data.notes {
            n.children.retain(|c| !ids.contains(c));
        }
        self.reindex();
        if self.open.as_ref().is_some_and(|(id, _)| ids.contains(id)) {
            self.open = None;
        }
        for id in ids {
            if let Err(err) = self.bodies.remove(*id) {
                self.save_error = Some(format!("Couldn't delete note: {err:#}").into());
            }
        }
    }

    /// Folder holding the note files; relative image paths in notes resolve against it.
    pub fn dir() -> PathBuf {
        storage::path("notes")
    }

    /// Where files added to note `id` are copied, relative to [`Self::dir`].
    pub fn files_subdir(id: NoteId) -> String {
        id.to_string()
    }

    pub fn note(&self, id: NoteId) -> Option<&Note> {
        self.ix.get(&id).and_then(|i| self.data.notes.get(*i))
    }

    fn note_mut(&mut self, id: NoteId) -> Option<&mut Note> {
        let i = *self.ix.get(&id)?;
        self.data.notes.get_mut(i)
    }

    /// Visible notes, most recently edited first.
    pub fn recent(&self) -> Vec<NoteId> {
        let mut notes: Vec<&Note> = self
            .data
            .notes
            .iter()
            .filter(|n| !self.is_gone(n.id))
            .collect();
        notes.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        notes.into_iter().map(|n| n.id).collect()
    }

    /// Trashed, or under a trashed note.
    fn is_gone(&self, id: NoteId) -> bool {
        let mut current = Some(id);
        for _ in 0..=self.data.notes.len() {
            let Some(note) = current.and_then(|c| self.note(c)) else {
                return false;
            };
            if note.trashed {
                return true;
            }
            current = note.parent;
        }
        false
    }

    /// The note exists and isn't in the trash.
    pub fn exists(&self, id: NoteId) -> bool {
        self.note(id).is_some() && !self.is_gone(id)
    }

    /// Parent as shown: a parent that no longer exists counts as top level.
    fn parent_of(&self, note: &Note) -> Option<NoteId> {
        note.parent.filter(|p| self.note(*p).is_some())
    }

    pub fn parent(&self, id: NoteId) -> Option<NoteId> {
        self.note(id).and_then(|n| self.parent_of(n))
    }

    /// Visible sub-pages of `parent` (`None` = top-level notes, in index order), in order.
    pub fn children(&self, parent: Option<NoteId>) -> Vec<NoteId> {
        match parent {
            Some(p) => self.note(p).map_or_else(Vec::new, |n| {
                n.children
                    .iter()
                    .copied()
                    .filter(|c| self.note(*c).is_some_and(|c| !c.trashed))
                    .collect()
            }),
            None => self
                .data
                .notes
                .iter()
                .filter(|n| !n.trashed && self.parent_of(n).is_none())
                .map(|n| n.id)
                .collect(),
        }
    }

    pub fn has_children(&self, id: NoteId) -> bool {
        self.note(id).is_some_and(|n| {
            n.children
                .iter()
                .any(|c| self.note(*c).is_some_and(|c| !c.trashed))
        })
    }

    /// The notes above `id`, top level first (not including `id`).
    pub fn ancestors(&self, id: NoteId) -> Vec<NoteId> {
        let mut out = Vec::new();
        let mut current = self.parent(id);
        while let Some(pid) = current {
            if out.contains(&pid) || pid == id {
                break;
            }
            out.push(pid);
            current = self.parent(pid);
        }
        out.reverse();
        out
    }

    /// `id` and everything nested under it.
    pub fn subtree(&self, id: NoteId) -> Vec<NoteId> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            if let Some(n) = self.note(out[i]) {
                let kids: Vec<NoteId> = n
                    .children
                    .iter()
                    .copied()
                    .filter(|c| !out.contains(c))
                    .collect();
                out.extend(kids);
            }
            i += 1;
        }
        out
    }

    // ---- bodies ----

    /// Reads note `id`'s text and keeps it as the open note's; returns it. Mentions of pages
    /// renamed since are relabelled (and saved).
    pub fn open(&mut self, id: NoteId) -> String {
        let mut text = self.body(id);
        let parts = split(&text);
        if let Some(content) = self.relabel_mentions(parts.content) {
            text = compose(parts.prefix, parts.title, &content);
            self.write_body(id, text.clone());
        }
        self.open = Some((id, text.clone()));
        text
    }

    /// `content` with its mentions showing the notes' current titles and headings; `None` if
    /// none changed.
    pub fn relabel_mentions(&self, content: &str) -> Option<String> {
        let mut read: HashMap<NoteId, Vec<mentions::Section>> = HashMap::new();
        mentions::relabel(
            content,
            |id| self.exists(id).then(|| self.note(id).map(Note::title))?,
            |id| {
                read.entry(id)
                    .or_insert_with(|| mentions::sections(split(&self.body(id)).content))
                    .clone()
            },
        )
    }

    /// The open note's text, if `id` is open.
    pub fn text(&self, id: NoteId) -> Option<&str> {
        self.open
            .as_ref()
            .filter(|(open, _)| *open == id)
            .map(|(_, text)| text.as_str())
    }

    /// Note `id`'s whole text, without making it the open note.
    pub fn read(&self, id: NoteId) -> String {
        self.body(id)
    }

    fn body(&self, id: NoteId) -> String {
        match self.text(id) {
            Some(text) => text.to_string(),
            None => self.bodies.read(id),
        }
    }

    fn write_body(&mut self, id: NoteId, text: String) {
        if let Err(err) = self.bodies.write(id, &text) {
            self.save_error = Some(format!("Couldn't save note: {err:#}").into());
        } else {
            self.save_error = None;
        }
        if let Some((open, cached)) = &mut self.open
            && *open == id
        {
            *cached = text;
        }
    }

    /// Applies `f` to the body of note `id` as blocks and writes it back if it changed.
    fn edit_body(&mut self, id: NoteId, f: impl FnOnce(&mut Doc) -> bool) -> bool {
        if self.note(id).is_none() {
            return false;
        }
        let text = self.body(id);
        let parts = split(&text);
        let mut doc = parse(parts.content);
        if !f(&mut doc) {
            return false;
        }
        let new = compose(parts.prefix, parts.title, &doc.to_markdown());
        self.write_body(id, new);
        true
    }

    // ---- tree ----

    /// Sorts `parent.children` by `order` (its page blocks); ones without a block keep their
    /// place after those.
    fn order_children(&mut self, parent: NoteId, order: &[NoteId]) {
        if let Some(n) = self.note_mut(parent) {
            let pos = |id: &NoteId| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
            n.children.sort_by_key(pos);
        }
    }

    /// Moves `id` under `parent` in the index (end of its children; blocks untouched).
    fn set_parent(&mut self, id: NoteId, parent: Option<NoteId>) {
        if let Some(old) = self.parent(id)
            && let Some(n) = self.note_mut(old)
        {
            n.children.retain(|c| *c != id);
        }
        if let Some(n) = self.note_mut(id) {
            n.parent = parent;
        }
        if let Some(p) = parent
            && let Some(n) = self.note_mut(p)
            && !n.children.contains(&id)
        {
            n.children.push(id);
        }
    }

    /// Removes note `id`'s block from `parent`.
    fn unlink(&mut self, parent: Option<NoteId>, id: NoteId) {
        if let Some(p) = parent {
            self.edit_body(p, |doc| doc.remove_page(id));
        }
    }

    /// Adds note `id`'s block to `parent`: before or after `anchor`'s block, else at the end;
    /// `parent.children` follows.
    fn link(&mut self, parent: NoteId, id: NoteId, anchor: Option<(NoteId, bool)>) {
        let Some(title) = self.note(id).map(|n| n.title.clone()) else {
            return;
        };
        let mut order = Vec::new();
        self.edit_body(parent, |doc| {
            let at = anchor
                .and_then(|(other, after)| doc.page_index(other).map(|ix| ix + usize::from(after)))
                .unwrap_or(doc.blocks.len());
            doc.insert_page(at, id, &title);
            order = doc.page_ids();
            true
        });
        self.order_children(parent, &order);
    }

    /// Moves `id` (with its sub-pages). Refused when it would nest a note inside itself.
    pub fn move_note(&mut self, id: NoteId, to: Placement, cx: &mut Context<Self>) -> bool {
        let moved = self.place(id, to);
        if moved {
            self.changed_index(cx);
        }
        moved
    }

    fn place(&mut self, id: NoteId, to: Placement) -> bool {
        let (parent, anchor) = match to {
            Placement::Inside(parent) => (parent, None),
            Placement::Before(other) | Placement::After(other) => {
                if self.note(other).is_none() {
                    return false;
                }
                (self.parent(other), Some(other))
            }
        };
        if self.note(id).is_none()
            || anchor == Some(id)
            || parent.is_some_and(|p| self.subtree(id).contains(&p))
        {
            return false;
        }
        let old = self.parent(id);
        self.unlink(old, id);
        self.set_parent(id, parent);
        match parent {
            Some(p) => {
                let anchor = match to {
                    Placement::Before(other) => Some((other, false)),
                    Placement::After(other) => Some((other, true)),
                    Placement::Inside(_) => None,
                };
                self.link(p, id, anchor);
            }
            // Top level: the index order is the order.
            None => {
                let from = self.ix[&id];
                let note = self.data.notes.remove(from);
                self.reindex();
                let at = match to {
                    Placement::Before(other) => self.ix[&other],
                    Placement::After(other) => self.ix[&other] + 1,
                    Placement::Inside(_) => self.data.notes.len(),
                };
                self.data.notes.insert(at, note);
                self.reindex();
            }
        }
        true
    }

    /// Note `id`'s page blocks went from `before` to `after`: sub-pages whose block went are
    /// trashed, ones whose block is back restored, blocks of notes living elsewhere move them
    /// here (pasted), and the order follows. True when the index changed.
    fn follow_blocks(&mut self, id: NoteId, before: &[NoteId], after: &[NoteId]) -> bool {
        let mut changed = false;
        // Moved in: a block for a note that isn't a sub-page here (and isn't above it).
        let mut above = self.ancestors(id);
        above.push(id);
        for &other in after {
            if above.contains(&other) || self.note(other).is_none_or(|n| n.parent == Some(id)) {
                continue;
            }
            let old = self.parent(other);
            self.unlink(old, other);
            self.set_parent(other, Some(id));
            changed = true;
        }
        let kids = self
            .note(id)
            .map(|n| n.children.clone())
            .unwrap_or_default();
        for kid in kids {
            let Some(n) = self.note_mut(kid) else {
                continue;
            };
            let trashed = if after.contains(&kid) {
                false
            } else if before.contains(&kid) {
                true
            } else {
                n.trashed
            };
            if n.trashed != trashed {
                n.trashed = trashed;
                changed = true;
            }
        }
        let old_order = self.note(id).map(|n| n.children.clone());
        self.order_children(id, after);
        changed || self.note(id).map(|n| &n.children) != old_order.as_ref()
    }

    // ---- edits ----

    /// A new note; with `link`, its page block is added at the end of `parent`.
    pub fn create(&mut self, parent: Option<NoteId>, link: bool, cx: &mut Context<Self>) -> NoteId {
        self.data.next_id = self.data.next_id.max(1);
        let id = self.data.next_id;
        self.data.next_id += 1;
        let now = Utc::now();
        let parent = parent.filter(|p| self.note(*p).is_some());
        self.data.notes.push(Note {
            id,
            created_at: now,
            updated_at: now,
            title: String::new(),
            tags: Vec::new(),
            props: Vec::new(),
            parent: None,
            children: Vec::new(),
            trashed: false,
        });
        self.reindex();
        self.set_parent(id, parent);
        if let Some(p) = parent
            && link
        {
            self.link(p, id, None);
        }
        self.changed_index(cx);
        id
    }

    pub fn set_title(&mut self, id: NoteId, title: &str, cx: &mut Context<Self>) {
        let title = title.replace('\n', " ");
        let text = self.body(id);
        let parts = split(&text);
        // New notes start with a heading.
        let prefix = if text.is_empty() { "# " } else { parts.prefix };
        let new = compose(prefix, &title, parts.content);
        if new == text {
            return;
        }
        self.write_body(id, new);
        let plain = plain(&title);
        if let Some(n) = self.note_mut(id) {
            n.title = plain.clone();
            n.updated_at = Utc::now();
        }
        // The parent's block shows the title.
        if let Some(p) = self.parent(id) {
            self.edit_body(p, |doc| doc.retitle_page(id, &plain));
        }
        self.changed_index(cx);
    }

    /// Replaces everything after the title line; page blocks added or removed here move,
    /// trash or restore sub-pages.
    pub fn set_content(&mut self, id: NoteId, content: &str, cx: &mut Context<Self>) {
        let text = self.body(id);
        let parts = split(&text);
        let new = compose(parts.prefix, parts.title, content);
        if new == text {
            return;
        }
        let before = page_ids(&text);
        let after = page_ids(&new);
        self.write_body(id, new);
        if let Some(n) = self.note_mut(id) {
            n.updated_at = Utc::now();
        }
        if (before.is_empty() && after.is_empty()) || !self.follow_blocks(id, &before, &after) {
            self.save_soon(cx);
            cx.notify();
            return;
        }
        self.changed_index(cx);
    }

    /// Adds `markdown`'s blocks at the end of note `id` (blocks dragged onto its page block);
    /// sub-pages among them move here.
    pub fn append_blocks(&mut self, id: NoteId, markdown: &str, cx: &mut Context<Self>) {
        match self.append(id, markdown) {
            Some(true) => self.changed_index(cx),
            Some(false) => {
                self.save_soon(cx);
                cx.notify();
            }
            None => {}
        }
    }

    /// `append_blocks` without a window: `None` when nothing was added, else whether the
    /// index changed.
    fn append(&mut self, id: NoteId, markdown: &str) -> Option<bool> {
        let mut pages = (Vec::new(), Vec::new());
        let appended = self.edit_body(id, |doc| {
            pages.0 = doc.page_ids();
            let blocks = doc.adopt(parse(markdown).blocks);
            if blocks.is_empty() {
                return false;
            }
            doc.blocks.extend(blocks);
            doc.tidy();
            pages.1 = doc.page_ids();
            true
        });
        if !appended {
            return None;
        }
        if let Some(n) = self.note_mut(id) {
            n.updated_at = Utc::now();
        }
        Some(self.follow_blocks(id, &pages.0, &pages.1))
    }

    /// Undoes `append_blocks`: removes the last run of `markdown`'s blocks from note `id`
    /// (left alone if they were edited there since). A sub-page among them is trashed here
    /// until its block is saved back where it came from, which restores it there.
    pub fn take_blocks(&mut self, id: NoteId, markdown: &str, cx: &mut Context<Self>) {
        match self.take(id, markdown) {
            Some(true) => self.changed_index(cx),
            Some(false) => {
                self.save_soon(cx);
                cx.notify();
            }
            None => {}
        }
    }

    /// `take_blocks` without a window, answered like `append`.
    fn take(&mut self, id: NoteId, markdown: &str) -> Option<bool> {
        let mut pages = (Vec::new(), Vec::new());
        let taken = self.edit_body(id, |doc| {
            pages.0 = doc.page_ids();
            let taken = doc.remove_run(&parse(markdown).blocks);
            pages.1 = doc.page_ids();
            taken
        });
        if !taken {
            return None;
        }
        if let Some(n) = self.note_mut(id) {
            n.updated_at = Utc::now();
        }
        Some(self.follow_blocks(id, &pages.0, &pages.1))
    }

    pub fn toggle_tag(&mut self, id: NoteId, tag: tasks::Id, cx: &mut Context<Self>) {
        self.edit_meta(id, cx, |n| {
            if let Some(ix) = n.tags.iter().position(|t| *t == tag) {
                n.tags.remove(ix);
            } else {
                n.tags.push(tag);
            }
        });
    }

    pub fn add_prop(&mut self, id: NoteId, name: &str, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if !name.is_empty() {
            self.edit_meta(id, cx, |n| {
                n.props.push(Property {
                    name,
                    value: String::new(),
                })
            });
        }
    }

    pub fn set_prop_value(&mut self, id: NoteId, ix: usize, value: &str, cx: &mut Context<Self>) {
        self.edit_meta(id, cx, |n| {
            if let Some(p) = n.props.get_mut(ix) {
                p.value = value.to_string();
            }
        });
    }

    pub fn remove_prop(&mut self, id: NoteId, ix: usize, cx: &mut Context<Self>) {
        self.edit_meta(id, cx, |n| {
            if ix < n.props.len() {
                n.props.remove(ix);
            }
        });
    }

    /// Index-only change (tags, properties).
    fn edit_meta(&mut self, id: NoteId, cx: &mut Context<Self>, f: impl FnOnce(&mut Note)) {
        if let Some(note) = self.note_mut(id) {
            let before = (note.tags.clone(), note.props.clone());
            f(note);
            if (&note.tags, &note.props) != (&before.0, &before.1) {
                note.updated_at = Utc::now();
                self.write_index();
                cx.notify();
            }
        }
    }

    /// Deletes the note and its sub-pages.
    pub fn delete(&mut self, id: NoteId, cx: &mut Context<Self>) {
        let parent = self.parent(id);
        self.unlink(parent, id);
        if let Some(p) = parent
            && let Some(n) = self.note_mut(p)
        {
            n.children.retain(|c| *c != id);
        }
        let doomed = self.subtree(id);
        self.forget(&doomed);
        self.changed_index(cx);
    }

    // ---- saving ----

    /// Titles or structure changed: save the index now and tell the sidebar.
    fn changed_index(&mut self, cx: &mut Context<Self>) {
        self.write_index();
        cx.emit(IndexChanged);
        cx.notify();
    }

    /// Only `updated_at` changed (typing): write the index after a pause.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self._save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |this, _| {
                if this.dirty {
                    this.write_index();
                }
            })
            .ok();
        }));
    }

    fn write_index(&mut self) {
        self.dirty = false;
        if matches!(self.bodies, Bodies::Disk)
            && let Err(err) = storage::save(FILE, &self.data)
        {
            self.save_error = Some(format!("Couldn't save notes: {err:#}").into());
        }
    }

    /// What [`search`] needs, taken on the UI thread: each visible note's file and what's
    /// already in memory (title, property values), most recently edited first.
    pub fn search_snapshot(&self) -> Vec<SearchEntry> {
        self.recent()
            .into_iter()
            .filter_map(|id| {
                let n = self.note(id)?;
                Some(SearchEntry {
                    id,
                    meta: n.matches_meta_text(),
                    path: storage::path(&Note::file(id)),
                })
            })
            .collect()
    }

    /// Every visible note for the unified search ([`crate::search`]), most recently edited
    /// first; trails are the titles of the pages above.
    pub fn search_docs(&self) -> Vec<crate::search::Doc> {
        self.recent()
            .into_iter()
            .filter_map(|id| {
                let n = self.note(id)?;
                let trail = self
                    .ancestors(id)
                    .iter()
                    .filter_map(|a| Some(self.note(*a)?.title()))
                    .collect::<Vec<_>>()
                    .join(" / ");
                Some(crate::search::Doc {
                    source: crate::search::Source::Note(id),
                    title: n.title(),
                    trail,
                    edited: n.updated_at,
                    meta: n
                        .props
                        .iter()
                        .map(|p| p.value.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    body: crate::search::Body::File(storage::path(&Note::file(id))),
                })
            })
            .collect()
    }
}

/// One note for [`search`].
pub struct SearchEntry {
    id: NoteId,
    /// Title and property values, lowercase.
    meta: String,
    path: PathBuf,
}

impl Note {
    fn matches_meta_text(&self) -> String {
        std::iter::once(self.title.as_str())
            .chain(self.props.iter().map(|p| p.value.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase()
    }
}

/// Notes whose title, a property or the body contains `query` (case-insensitive), in the
/// snapshot's order. Reads one file at a time; meant for a background thread.
pub fn search(entries: &[SearchEntry], query: &str) -> Vec<NoteId> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    entries
        .iter()
        .filter(|e| {
            e.meta.contains(&query)
                || std::fs::read_to_string(&e.path)
                    .is_ok_and(|text| text.to_lowercase().contains(&query))
        })
        .map(|e| e.id)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A store from index entries `(id, parent)` and bodies, as an older index (`version`)
    /// would load: migration fills titles and sub-page order from the bodies.
    fn store_v(version: u32, notes: &[(NoteId, Option<NoteId>, &str)]) -> NoteStore {
        let now = Utc::now();
        let data = NoteData {
            version,
            next_id: 100,
            notes: notes
                .iter()
                .map(|&(id, parent, _)| Note {
                    id,
                    created_at: now,
                    updated_at: now,
                    title: String::new(),
                    tags: Vec::new(),
                    props: Vec::new(),
                    parent,
                    children: Vec::new(),
                    trashed: false,
                })
                .collect(),
        };
        let bodies = notes
            .iter()
            .map(|&(id, _, body)| (id, body.to_string()))
            .collect();
        let mut s = NoteStore::with(data, Bodies::Memory(bodies));
        s.migrate();
        s
    }

    fn store(notes: &[(NoteId, Option<NoteId>, &str)]) -> NoteStore {
        store_v(2, notes)
    }

    fn body(s: &NoteStore, id: NoteId) -> String {
        s.body(id)
    }

    fn blocks(s: &NoteStore, id: NoteId) -> Vec<NoteId> {
        page_ids(&s.body(id))
    }

    /// What `set_content` does, without a window: write, then follow the blocks.
    fn edit(s: &mut NoteStore, id: NoteId, text: &str) {
        let before = blocks(s, id);
        s.write_body(id, text.to_string());
        let after = blocks(s, id);
        s.follow_blocks(id, &before, &after);
    }

    #[test]
    fn title_skips_markdown() {
        assert_eq!(
            title_of("\n# Standup **notes**\n\n- [ ] ping `SRE`\n"),
            "Standup notes"
        );
        assert_eq!(title_of(""), "");
        assert_eq!(title_of("> - quoted"), "quoted");
    }

    #[test]
    fn split_and_compose_round_trip() {
        let text = "# Plan\n\n- one\n- two\n";
        let parts = split(text);
        assert_eq!(
            parts,
            Split {
                prefix: "# ",
                title: "Plan",
                content: "- one\n- two\n"
            }
        );
        assert!(text.ends_with(parts.content));
        assert_eq!(compose(parts.prefix, parts.title, parts.content), text);
        // A plain first line stays plain.
        assert_eq!(compose("", "Ideas", "x"), "Ideas\n\nx");
        assert_eq!(compose("", "", "x"), "# \n\nx");
        assert_eq!(split("# \n\nx").content, "x");
        assert_eq!(compose("# ", "", ""), "");
    }

    #[test]
    fn the_index_holds_titles_and_order() {
        // 3's block comes first; 4 has none (it goes last); 5's parent is gone.
        let s = store(&[
            (1, None, "# One\n\n[Three](3.md)\n\ntext\n\n[Two](2.md)"),
            (2, Some(1), "# Two"),
            (3, Some(1), "# Three\n\n[Six](6.md)"),
            (4, Some(1), "# Four"),
            (5, Some(99), "# Five"),
            (6, Some(3), "# Six"),
        ]);
        assert_eq!(s.note(3).unwrap().title(), "Three");
        assert_eq!(s.children(Some(1)), vec![3, 2, 4]);
        assert_eq!(s.children(None), vec![1, 5]);
        assert_eq!(s.ancestors(6), vec![1, 3]);
        assert_eq!(s.subtree(1), vec![1, 3, 2, 4, 6]);
        assert!(s.has_children(3) && !s.has_children(2));
        // Nothing but the open note's body stays in memory.
        assert!(s.open.is_none());
    }

    #[test]
    fn version_1_sub_pages_get_their_blocks() {
        let s = store_v(
            1,
            &[
                (1, None, "# One\n\nBody\n\n[Three](3.md)"),
                (2, Some(1), "# Two"),
                (3, Some(1), "# Three"),
            ],
        );
        assert_eq!(body(&s, 1), "# One\n\nBody\n\n[Three](3.md)\n\n[Two](2.md)");
        assert_eq!(s.children(Some(1)), vec![3, 2]);
    }

    #[test]
    fn moving_keeps_blocks_and_index_in_step() {
        let mut s = store(&[
            (1, None, "# One\n\n[Two](2.md)"),
            (2, Some(1), "# Two\n\n[Three](3.md)"),
            (3, Some(2), "# Three"),
            (4, None, "# Four"),
        ]);
        // Never into itself or its own sub-pages.
        assert!(!s.place(1, Placement::Inside(Some(3))));
        assert!(!s.place(1, Placement::Inside(Some(1))));
        assert!(!s.place(1, Placement::Before(1)));
        assert!(!s.place(2, Placement::Before(3)));
        // Into another note, carrying its sub-pages: the block moves with it.
        assert!(s.place(2, Placement::Inside(Some(4))));
        assert_eq!(s.children(Some(4)), vec![2]);
        assert_eq!(s.children(Some(2)), vec![3]);
        assert!(blocks(&s, 1).is_empty() && s.children(Some(1)).is_empty());
        assert_eq!(body(&s, 4), "# Four\n\n[Two](2.md)");
        // Beside a sibling: the block lands next to its block.
        assert!(s.place(3, Placement::Before(2)));
        assert_eq!(
            (blocks(&s, 4), s.children(Some(4))),
            (vec![3, 2], vec![3, 2])
        );
        assert!(s.place(3, Placement::After(2)));
        assert_eq!(
            (blocks(&s, 4), s.children(Some(4))),
            (vec![2, 3], vec![2, 3])
        );
        // Top level: index order, no blocks anywhere.
        assert!(s.place(4, Placement::Before(1)));
        assert_eq!(s.children(None), vec![4, 1]);
        assert!(s.place(3, Placement::Inside(None)));
        assert_eq!(s.children(None), vec![4, 1, 3]);
        assert_eq!(blocks(&s, 4), vec![2]);
        assert_eq!(s.parent(3), None);
    }

    #[test]
    fn deleting_a_page_block_trashes_the_page() {
        let mut s = store(&[
            (1, None, "# One\n\n[Two](2.md)\n\n[Four](4.md)"),
            (2, Some(1), "# Two\n\n[Three](3.md)"),
            (3, Some(2), "# Three"),
            (4, Some(1), "# Four"),
        ]);
        edit(&mut s, 1, "# One\n\n[Four](4.md)");
        assert_eq!(s.children(Some(1)), vec![4]);
        assert!(!s.exists(2) && !s.exists(3) && s.exists(4));
        assert_eq!(s.recent().len(), 2);
        // The block comes back (⌘Z): so does the page, in its new place.
        edit(&mut s, 1, "# One\n\n[Four](4.md)\n\n[Two](2.md)");
        assert!(s.exists(2) && s.exists(3));
        assert_eq!(s.children(Some(1)), vec![4, 2]);
        // Cut from here, pasted into Four: it moves there.
        edit(&mut s, 1, "# One\n\n[Four](4.md)");
        edit(&mut s, 4, "# Four\n\n[Two](2.md)");
        assert!(s.exists(2));
        assert_eq!(s.parent(2), Some(4));
        assert_eq!(s.children(Some(4)), vec![2]);
        assert!(!s.note(1).unwrap().children.contains(&2));
        // A block pointing above the note doesn't move anything.
        edit(&mut s, 2, "# Two\n\n[Three](3.md)\n\n[One](1.md)");
        assert_eq!(s.parent(1), None);
        // Trashed notes go for good on the next launch.
        edit(&mut s, 4, "# Four");
        s.empty_trash();
        assert!(s.note(2).is_none() && s.note(3).is_none());
        assert!(s.children(Some(4)).is_empty());
    }

    #[test]
    fn blocks_dropped_on_a_page_go_to_its_end() {
        let mut s = store(&[
            (1, None, "# One\n\nkeep\n\n[Two](2.md)\n\n[Three](3.md)"),
            (2, Some(1), "# Two\n\nfirst"),
            (3, Some(1), "# Three"),
        ]);
        // Text and the page Three's block leave One (the editor's save), then land in Two.
        edit(&mut s, 1, "# One\n\nkeep\n\n[Two](2.md)");
        assert_eq!(s.append(2, "- moved\n\n[Three](3.md)"), Some(true));
        assert_eq!(body(&s, 2), "# Two\n\nfirst\n\n- moved\n\n[Three](3.md)");
        assert!(s.exists(3));
        assert_eq!(s.parent(3), Some(2));
        assert_eq!(s.children(Some(1)), vec![2]);
        assert_eq!(s.children(Some(2)), vec![3]);
        // Plain text: no index change; nothing to add: nothing written.
        assert_eq!(s.append(3, "more"), Some(false));
        assert_eq!(body(&s, 3), "# Three\n\nmore");
        assert_eq!(s.append(3, ""), None);
    }

    #[test]
    fn undoing_a_drop_on_a_page_takes_the_blocks_back() {
        let mut s = store(&[
            (1, None, "# One\n\nkeep\n\n[Two](2.md)\n\n[Three](3.md)"),
            (2, Some(1), "# Two\n\nfirst"),
            (3, Some(1), "# Three"),
        ]);
        let moved = "- moved\n\n[Three](3.md)";
        edit(&mut s, 1, "# One\n\nkeep\n\n[Two](2.md)");
        s.append(2, moved);
        // ⌘Z: out of Two first, then One's blocks come back (its save).
        assert_eq!(s.take(2, moved), Some(true));
        assert_eq!(body(&s, 2), "# Two\n\nfirst");
        edit(
            &mut s,
            1,
            "# One\n\nkeep\n\n[Two](2.md)\n\n- moved\n\n[Three](3.md)",
        );
        assert!(s.exists(3));
        assert_eq!(s.parent(3), Some(1));
        assert_eq!(s.children(Some(1)), vec![2, 3]);
        assert!(s.children(Some(2)).is_empty());
        // Edited in Two since: left there.
        assert_eq!(s.take(2, "- gone"), None);
    }

    #[test]
    fn opening_a_note_relabels_its_mentions() {
        let mut s = store(&[
            (
                1,
                None,
                "# One\n\nSee [@Old](2.md) and [@Old › Goals](2.md#goals)",
            ),
            (2, None, "# Two\n\n## Goals"),
        ]);
        assert_eq!(
            s.open(1),
            "# One\n\nSee [@Two](2.md) and [@Two › Goals](2.md#goals)"
        );
        assert_eq!(body(&s, 1), s.open(1));
        assert!(s.children(Some(1)).is_empty());
    }

    #[test]
    fn search_reads_files_and_the_index() {
        let dir = std::env::temp_dir().join(format!("buffer-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.md"), "# Plan\n\nNovartis intake").unwrap();
        std::fs::write(dir.join("2.md"), "# Other").unwrap();
        let entry = |id: NoteId, meta: &str| SearchEntry {
            id,
            meta: meta.into(),
            path: dir.join(format!("{id}.md")),
        };
        let entries = [entry(1, "plan"), entry(2, "other\ngirish")];
        assert_eq!(search(&entries, "NOVARTIS"), vec![1]);
        assert_eq!(search(&entries, "girish"), vec![2]);
        assert!(search(&entries, "pfizer").is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn old_index_loads() {
        let data: NoteData = serde_json::from_str(
            r#"{"version":2,"next_id":2,"notes":[{"id":1,"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}]}"#,
        )
        .unwrap();
        assert_eq!(data.notes[0].parent, None);
        assert!(data.notes[0].title.is_empty() && data.notes[0].children.is_empty());
        let json = serde_json::to_string(&data).unwrap();
        assert!(!json.contains("parent") && !json.contains("children"));
    }
}
