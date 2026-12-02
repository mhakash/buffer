//! Standalone Markdown notes (not tied to a task). Index in `notes.json`, each body in
//! `notes/<id>.md`; files linked from a note's content live in `notes/<id>/` (see
//! [`crate::files`]). All mutations go through `NoteStore`, which saves and notifies.
//! Notes form a tree (sub-pages) through `parent`; siblings keep the index's order.

use chrono::{DateTime, Utc};
use gpui_kit::{Context, SharedString};
use serde::{Deserialize, Serialize};

use crate::{storage, tasks};

pub type NoteId = u64;

const FILE: &str = "notes.json";
const DATA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The whole Markdown file (`notes/<id>.md`), never in the index. Its first non-empty
    /// line is the title; see [`split`].
    #[serde(skip)]
    pub text: String,
    /// Shared task categories, shown as tags.
    #[serde(default)]
    pub tags: Vec<tasks::Id>,
    /// Free-form properties (Notion-style), in display order.
    #[serde(default)]
    pub props: Vec<Property>,
    /// The note this is a sub-page of; `None` = top level (also when the parent is gone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NoteId>,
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

impl Note {
    fn file(id: NoteId) -> String {
        format!("notes/{id}.md")
    }

    pub fn split(&self) -> Split<'_> {
        split(&self.text)
    }

    /// Title for lists and dialogs.
    pub fn title(&self) -> String {
        let title = plain(self.split().title);
        if title.is_empty() {
            "Untitled".into()
        } else {
            title
        }
    }

    /// Text or a property value contains `query` (case-insensitive).
    pub fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        query.is_empty()
            || std::iter::once(&self.text)
                .chain(self.props.iter().map(|p| &p.value))
                .any(|s| s.to_lowercase().contains(&query))
    }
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

pub struct NoteStore {
    data: NoteData,
    pub save_error: Option<SharedString>,
}

impl NoteStore {
    pub fn load(_cx: &mut Context<Self>) -> Self {
        let mut data: NoteData = storage::load(FILE);
        data.version = DATA_VERSION;
        for note in &mut data.notes {
            note.text = storage::load_text(&Note::file(note.id));
        }
        Self {
            data,
            save_error: None,
        }
    }

    /// Folder holding the note files; relative image paths in notes resolve against it.
    pub fn dir() -> std::path::PathBuf {
        storage::path("notes")
    }

    /// Where files added to note `id` are copied, relative to [`Self::dir`].
    pub fn files_subdir(id: NoteId) -> String {
        id.to_string()
    }

    /// Most recently edited first.
    pub fn notes(&self) -> Vec<Note> {
        let mut notes = self.data.notes.clone();
        notes.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        notes
    }

    pub fn note(&self, id: NoteId) -> Option<&Note> {
        self.data.notes.iter().find(|n| n.id == id)
    }

    /// Parent as shown: a parent that no longer exists counts as top level.
    fn parent_of(&self, note: &Note) -> Option<NoteId> {
        note.parent.filter(|p| self.note(*p).is_some())
    }

    /// Sub-pages of `parent` (`None` = top-level notes), in order.
    pub fn children(&self, parent: Option<NoteId>) -> Vec<Note> {
        self.data
            .notes
            .iter()
            .filter(|n| self.parent_of(n) == parent)
            .cloned()
            .collect()
    }

    pub fn has_children(&self, id: NoteId) -> bool {
        self.data.notes.iter().any(|n| n.parent == Some(id))
    }

    /// The notes above `id`, top level first (not including `id`).
    pub fn ancestors(&self, id: NoteId) -> Vec<Note> {
        let mut out = Vec::new();
        let mut current = self.note(id).and_then(|n| self.parent_of(n));
        while let Some(pid) = current {
            let Some(parent) = self.note(pid) else { break };
            if out.iter().any(|n: &Note| n.id == pid) {
                break;
            }
            out.push(parent.clone());
            current = self.parent_of(parent);
        }
        out.reverse();
        out
    }

    /// `id` and everything nested under it.
    pub fn subtree(&self, id: NoteId) -> Vec<NoteId> {
        let mut out = vec![id];
        let mut ix = 0;
        while ix < out.len() {
            let current = out[ix];
            let found: Vec<NoteId> = self
                .data
                .notes
                .iter()
                .filter(|n| n.parent == Some(current) && !out.contains(&n.id))
                .map(|n| n.id)
                .collect();
            out.extend(found);
            ix += 1;
        }
        out
    }

    /// Moves `id` (with its sub-pages). Refused when it would nest a note inside itself.
    pub fn move_note(&mut self, id: NoteId, to: Placement, cx: &mut Context<Self>) -> bool {
        let moved = self.place(id, to);
        if moved {
            self.commit(cx);
        }
        moved
    }

    fn place(&mut self, id: NoteId, to: Placement) -> bool {
        let (parent, anchor) = match to {
            Placement::Inside(parent) => (parent, None),
            Placement::Before(other) | Placement::After(other) => {
                let Some(note) = self.note(other) else {
                    return false;
                };
                (self.parent_of(note), Some(other))
            }
        };
        if anchor == Some(id) || parent.is_some_and(|p| self.subtree(id).contains(&p)) {
            return false;
        }
        let Some(from) = self.data.notes.iter().position(|n| n.id == id) else {
            return false;
        };
        let mut note = self.data.notes.remove(from);
        note.parent = parent;
        let at = match to {
            Placement::Inside(_) => self.data.notes.len(),
            Placement::Before(other) | Placement::After(other) => {
                let ix = self
                    .data
                    .notes
                    .iter()
                    .position(|n| n.id == other)
                    .unwrap_or(self.data.notes.len());
                if matches!(to, Placement::After(_)) {
                    ix + 1
                } else {
                    ix
                }
            }
        };
        self.data.notes.insert(at, note);
        true
    }

    pub fn create(&mut self, parent: Option<NoteId>, cx: &mut Context<Self>) -> NoteId {
        self.data.next_id = self.data.next_id.max(1);
        let id = self.data.next_id;
        self.data.next_id += 1;
        let now = Utc::now();
        self.data.notes.push(Note {
            id,
            created_at: now,
            updated_at: now,
            text: String::new(),
            tags: Vec::new(),
            props: Vec::new(),
            parent: parent.filter(|p| self.note(*p).is_some()),
        });
        self.commit(cx);
        id
    }

    pub fn set_title(&mut self, id: NoteId, title: &str, cx: &mut Context<Self>) {
        let title = title.replace('\n', " ");
        self.edit(
            id,
            |text| {
                let parts = split(text);
                // New notes start with a heading.
                let prefix = if text.is_empty() { "# " } else { parts.prefix };
                compose(prefix, &title, parts.content)
            },
            cx,
        );
    }

    /// Replaces everything after the title line.
    pub fn set_content(&mut self, id: NoteId, content: &str, cx: &mut Context<Self>) {
        self.edit(
            id,
            |text| {
                let parts = split(text);
                compose(parts.prefix, parts.title, content)
            },
            cx,
        );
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

    /// Index-only change (tags, properties): saves `notes.json`.
    fn edit_meta(&mut self, id: NoteId, cx: &mut Context<Self>, f: impl FnOnce(&mut Note)) {
        if let Some(note) = self.note_mut(id) {
            let before = (note.tags.clone(), note.props.clone());
            f(note);
            if (&note.tags, &note.props) != (&before.0, &before.1) {
                note.updated_at = Utc::now();
                self.commit(cx);
            }
        }
    }

    fn edit(&mut self, id: NoteId, f: impl FnOnce(&str) -> String, cx: &mut Context<Self>) {
        if let Some(note) = self.note_mut(id) {
            let text = f(&note.text);
            if note.text != text {
                note.text = text;
                self.commit_text(id, cx);
            }
        }
    }

    /// Deletes the note and its sub-pages.
    pub fn delete(&mut self, id: NoteId, cx: &mut Context<Self>) {
        let doomed = self.subtree(id);
        self.data.notes.retain(|n| !doomed.contains(&n.id));
        for id in doomed {
            if let Err(err) = storage::save_text(&Note::file(id), "")
                .and_then(|()| storage::remove_dir(&format!("notes/{id}")))
            {
                self.save_error = Some(format!("Couldn't delete note: {err:#}").into());
            }
        }
        self.commit(cx);
    }

    fn note_mut(&mut self, id: NoteId) -> Option<&mut Note> {
        self.data.notes.iter_mut().find(|n| n.id == id)
    }

    /// Saves the file and the index (its `updated_at` changed; the index is tiny).
    fn commit_text(&mut self, id: NoteId, cx: &mut Context<Self>) {
        let Some(note) = self.note_mut(id) else {
            return;
        };
        note.updated_at = Utc::now();
        let text = note.text.clone();
        self.save_error = storage::save_text(&Note::file(id), &text)
            .err()
            .map(|err| format!("Couldn't save note: {err:#}").into());
        self.commit(cx);
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        if let Err(err) = storage::save(FILE, &self.data) {
            self.save_error = Some(format!("Couldn't save notes: {err:#}").into());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(text: &str) -> Note {
        Note {
            id: 1,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            text: text.into(),
            tags: Vec::new(),
            props: Vec::new(),
            parent: None,
        }
    }

    fn store(parents: &[(NoteId, Option<NoteId>)]) -> NoteStore {
        let notes = parents
            .iter()
            .map(|&(id, parent)| Note {
                id,
                parent,
                ..note("")
            })
            .collect();
        NoteStore {
            data: NoteData {
                version: DATA_VERSION,
                next_id: 10,
                notes,
            },
            save_error: None,
        }
    }

    fn ids(notes: Vec<Note>) -> Vec<NoteId> {
        notes.into_iter().map(|n| n.id).collect()
    }

    #[test]
    fn tree_queries() {
        // 1 ─ 2 ─ 3, 4 at the top, 5's parent is gone.
        let s = store(&[
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, None),
            (5, Some(99)),
        ]);
        assert_eq!(ids(s.children(None)), vec![1, 4, 5]);
        assert_eq!(ids(s.children(Some(1))), vec![2]);
        assert_eq!(ids(s.ancestors(3)), vec![1, 2]);
        assert!(s.ancestors(5).is_empty());
        assert_eq!(s.subtree(1), vec![1, 2, 3]);
        assert!(s.has_children(2) && !s.has_children(3));
    }

    #[test]
    fn moving_keeps_the_tree_valid() {
        let mut s = store(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)]);
        // Never into itself or its own sub-pages.
        assert!(!s.place(1, Placement::Inside(Some(3))));
        assert!(!s.place(1, Placement::Inside(Some(1))));
        assert!(!s.place(1, Placement::Before(1)));
        assert!(!s.place(2, Placement::Before(3)));
        // Into another note, carrying its sub-pages.
        assert!(s.place(2, Placement::Inside(Some(4))));
        assert_eq!(ids(s.children(Some(4))), vec![2]);
        assert_eq!(ids(s.children(Some(2))), vec![3]);
        // Reorder among siblings, and out to the top level.
        assert!(s.place(4, Placement::Before(1)));
        assert_eq!(ids(s.children(None)), vec![4, 1]);
        assert!(s.place(3, Placement::After(4)));
        assert_eq!(ids(s.children(None)), vec![4, 3, 1]);
        assert!(s.place(3, Placement::Inside(None)));
        assert_eq!(ids(s.children(None)), vec![4, 1, 3]);
    }

    #[test]
    fn old_index_without_parent_loads() {
        let data: NoteData = serde_json::from_str(
            r#"{"version":1,"next_id":2,"notes":[{"id":1,"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}]}"#,
        )
        .unwrap();
        assert_eq!(data.notes[0].parent, None);
        assert!(!serde_json::to_string(&data).unwrap().contains("parent"));
    }

    #[test]
    fn title_skips_markdown() {
        let n = note("\n# Standup **notes**\n\n- [ ] ping `SRE`\n");
        assert_eq!(n.title(), "Standup notes");
        assert_eq!(note("").title(), "Untitled");
        assert_eq!(note("> - quoted").title(), "quoted");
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
    fn search_is_case_insensitive() {
        assert!(note("Novartis intake").matches("novartis"));
        assert!(!note("Novartis intake").matches("pfizer"));
        let mut n = note("x");
        n.props.push(Property {
            name: "Owner".into(),
            value: "Girish".into(),
        });
        assert!(n.matches("girish"));
    }
}
