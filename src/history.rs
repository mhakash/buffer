//! Back / forward through the places a window showed, like a browser.

use crate::{
    notes::NoteId,
    pages::{LabTool, Page},
    tasks,
};

/// Where a tab is, as back / forward and switching tabs return to it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub page: Page,
    /// The open note, on the Notes page.
    #[serde(default)]
    pub note: Option<NoteId>,
    /// The open task, on pages that show one.
    #[serde(default)]
    pub task: Option<tasks::Id>,
    /// The tool open on the Labs page (none: the catalog).
    #[serde(default)]
    pub lab: Option<LabTool>,
}

impl Place {
    pub fn page(page: Page) -> Self {
        Self {
            page,
            note: None,
            task: None,
            lab: None,
        }
    }
}

/// Oldest places are dropped past this many.
const MAX: usize = 100;

#[derive(Clone)]
pub struct History<T> {
    back: Vec<T>,
    current: Option<T>,
    forward: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            back: Vec::new(),
            current: None,
            forward: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// `place` is shown now. Going somewhere new (not back or forward) drops the forward list.
    pub fn visit(&mut self, place: T) {
        if self.current.as_ref() == Some(&place) {
            return;
        }
        if let Some(current) = self.current.replace(place) {
            self.back.push(current);
            if self.back.len() > MAX {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    /// What going back or forward actually showed (a place can come back changed): no history
    /// change.
    pub fn arrive(&mut self, place: T) {
        self.current = Some(place);
    }

    /// The previous place still `valid` (ones that aren't are dropped), now current.
    pub fn back(&mut self, valid: impl Fn(&T) -> bool) -> Option<T> {
        Self::step(&mut self.back, &mut self.current, &mut self.forward, valid)
    }

    /// The next place still `valid`, now current.
    pub fn forward(&mut self, valid: impl Fn(&T) -> bool) -> Option<T> {
        Self::step(&mut self.forward, &mut self.current, &mut self.back, valid)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    fn step(
        from: &mut Vec<T>,
        current: &mut Option<T>,
        to: &mut Vec<T>,
        valid: impl Fn(&T) -> bool,
    ) -> Option<T> {
        while let Some(place) = from.pop() {
            if valid(&place) && current.as_ref() != Some(&place) {
                if let Some(left) = current.replace(place.clone()) {
                    to.push(left);
                }
                return Some(place);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labs_tool_is_part_of_the_place() {
        let catalog = Place::page(Page::Labs);
        let tool = Place {
            lab: Some(LabTool::Diagram),
            ..catalog
        };
        assert_ne!(catalog, tool);
        let mut h = History::default();
        h.visit(catalog);
        h.visit(tool);
        assert_eq!(h.back(|_| true), Some(catalog));
        assert_eq!(h.forward(|_| true), Some(tool));
        // A place saved before tools existed has none.
        let old: Place = serde_json::from_str(r#"{"page":"labs"}"#).unwrap();
        assert_eq!(old, catalog);
        let json = serde_json::to_string(&tool).unwrap();
        assert_eq!(serde_json::from_str::<Place>(&json).unwrap(), tool);
    }

    #[test]
    fn back_and_forward_like_a_browser() {
        let mut h = History::default();
        assert!(!h.can_go_back());
        for p in [1, 2, 3] {
            h.visit(p);
        }
        h.visit(3);
        assert_eq!(h.back(|_| true), Some(2));
        assert_eq!(h.back(|_| true), Some(1));
        assert_eq!(h.back(|_| true), None);
        assert_eq!(h.forward(|_| true), Some(2));
        // Somewhere new drops what was ahead.
        h.visit(4);
        assert!(!h.can_go_forward());
        assert_eq!(h.back(|_| true), Some(2));
    }

    #[test]
    fn places_gone_are_skipped() {
        let mut h = History::default();
        for p in [1, 2, 3] {
            h.visit(p);
        }
        assert_eq!(h.back(|p| *p != 2), Some(1));
        assert_eq!(h.forward(|_| true), Some(3));
    }

    #[test]
    fn arriving_changes_only_the_current_place() {
        let mut h = History::default();
        h.visit(1);
        h.visit(2);
        assert_eq!(h.back(|_| true), Some(1));
        h.arrive(5);
        assert_eq!(h.forward(|_| true), Some(2));
        assert_eq!(h.back(|_| true), Some(5));
    }
}
