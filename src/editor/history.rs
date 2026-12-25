//! Undo/redo of whole-document snapshots. Text typed inside a block is undone by its textarea;
//! this covers everything structural (split, join, move, paste, delete, convert) and edits to
//! blocks you have since left. A step can also carry blocks sent to another page
//! ([`Moved`]), which the host takes back on undo and sends again on redo.

use super::model::Doc;

const LIMIT: usize = 200;

/// Blocks (as Markdown) that left this body for the end of page `note`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub note: u64,
    pub markdown: String,
}

/// A state to come back to, and what left for another page on the way from it to the next.
struct Entry {
    doc: Doc,
    moved: Option<Moved>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl History {
    /// Remember `doc` as a state to come back to (call before changing it).
    pub fn record(&mut self, doc: &Doc) {
        if self.undo.last().is_some_and(|e| e.doc == *doc) {
            return;
        }
        self.undo.push(Entry {
            doc: doc.clone(),
            moved: None,
        });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// The change since the last `record` sent blocks to another page.
    pub fn mark_moved(&mut self, moved: Moved) {
        if let Some(entry) = self.undo.last_mut() {
            entry.moved = Some(moved);
        }
    }

    /// The state before `current`, if any, and the blocks to take back from another page.
    pub fn undo(&mut self, current: &Doc) -> Option<(Doc, Option<Moved>)> {
        let prev = Self::step(&mut self.undo, current)?;
        self.redo.push(Entry {
            doc: current.clone(),
            moved: prev.moved.clone(),
        });
        Some((prev.doc, prev.moved))
    }

    /// The state after `current`, if any, and the blocks to send to another page again.
    pub fn redo(&mut self, current: &Doc) -> Option<(Doc, Option<Moved>)> {
        let next = Self::step(&mut self.redo, current)?;
        self.undo.push(Entry {
            doc: current.clone(),
            moved: next.moved.clone(),
        });
        Some((next.doc, next.moved))
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Pop the newest state that differs from `current`.
    fn step(stack: &mut Vec<Entry>, current: &Doc) -> Option<Entry> {
        while let Some(entry) = stack.pop() {
            if entry.doc != *current {
                return Some(entry);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::model::parse;

    fn doc(step: Option<(Doc, Option<Moved>)>) -> Option<Doc> {
        step.map(|(doc, _)| doc)
    }

    #[test]
    fn undoes_and_redoes() {
        let (a, b, c) = (parse("a"), parse("b"), parse("c"));
        let mut h = History::default();
        h.record(&a);
        h.record(&a); // duplicate snapshots collapse
        h.record(&b);
        assert_eq!(doc(h.undo(&c)), Some(b.clone()));
        assert_eq!(doc(h.undo(&b)), Some(a.clone()));
        assert_eq!(doc(h.undo(&a)), None);
        assert_eq!(doc(h.redo(&a)), Some(b.clone()));
        assert_eq!(doc(h.redo(&b)), Some(c.clone()));
        h.record(&a);
        assert_eq!(doc(h.redo(&a)), None, "a new edit drops the redo branch");
    }

    #[test]
    fn skips_states_equal_to_current() {
        let (a, b) = (parse("a"), parse("b"));
        let mut h = History::default();
        h.record(&a);
        h.record(&b);
        // Nothing changed since the last record: undo goes past it.
        assert_eq!(doc(h.undo(&b)), Some(a));
    }

    #[test]
    fn a_move_to_a_page_comes_back_with_its_step() {
        let (a, b, c) = (parse("x\n\ny"), parse("y"), parse("y\n\nz"));
        let moved = Moved {
            note: 4,
            markdown: "x".into(),
        };
        let mut h = History::default();
        h.record(&a);
        h.mark_moved(moved.clone());
        h.record(&b);
        // Typing after the move: its undo carries nothing.
        assert_eq!(h.undo(&c), Some((b.clone(), None)));
        assert_eq!(h.undo(&b), Some((a.clone(), Some(moved.clone()))));
        assert_eq!(h.redo(&a), Some((b.clone(), Some(moved))));
        assert_eq!(h.redo(&b), Some((c, None)));
    }
}
