mod blocks;
mod focus;
mod note_tree;
mod notes;
mod search;
mod settings;
mod task_detail;
mod tasks;

use gpui_kit::assets::IconName;

pub use blocks::BlocksPage;
pub use focus::FocusPage;
pub use note_tree::{NoteTree, ROW_H as TREE_ROW_H, TreeEvent};
pub use notes::{NoteSelected, NotesPage};
pub use search::{SearchEvent, SearchPanel};
pub use settings::{CloseSettings, Section as SettingsSection, SettingsPage};
pub use task_detail::{
    DetailEvent, OpenTask, PANEL_DEFAULT_W, PANEL_MIN_W, ResizeGhost, ResizePanel, TaskDetail,
};
pub use tasks::TasksPage;

/// Every top-level page. Add a variant here (and to `MAIN` or `FOOTER`) to add a page;
/// Notes is reached through the note tree. Settings is a modal, not a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Tasks,
    Notes,
    Blocks,
    Focus,
}

impl Page {
    /// Main pages, at the top of the sidebar.
    pub const MAIN: [Page; 2] = [Page::Tasks, Page::Blocks];
    /// Secondary pages, at the bottom of the sidebar.
    pub const FOOTER: [Page; 1] = [Page::Focus];

    pub fn label(self) -> &'static str {
        match self {
            Page::Tasks => "Tasks",
            Page::Focus => "Focus",
            Page::Notes => "Notes",
            Page::Blocks => "Blocks",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Page::Tasks => IconName::ListTodo,
            Page::Focus => IconName::Timer,
            Page::Notes => IconName::StickyNote,
            Page::Blocks => IconName::Blocks,
        }
    }

    /// Fills the content area with its own panes and scrolling (no max-width wrapper).
    pub fn owns_panes(self) -> bool {
        matches!(self, Page::Notes | Page::Blocks)
    }

    /// The task detail panel can sit beside this page.
    pub fn shows_task_detail(self) -> bool {
        matches!(self, Page::Tasks | Page::Focus)
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Page::Tasks => crate::actions::keys("⌘1"),
            Page::Notes => crate::actions::keys("⌘2"),
            Page::Blocks => crate::actions::keys("⌘3"),
            Page::Focus => crate::actions::keys("⌘4"),
        }
    }
}
