//! Labs: small standalone tools. The page is a catalog of cards; opening one gives the tool the
//! whole area under a slim header (`Labs / Tool`, the tool's own controls on the right). The open
//! tool is part of the navigation place (`history::Place::lab`). Add a tool = a `Tool` variant
//! (in `ALL`, with its label, icon, description, keywords and file) and a view for it here.
//!
//! Each tool keeps its text in a plain file under `labs/` in the workspace (saved a moment
//! after the last edit, and when the page is left or goes away). Search reads those files.

mod diagram;
mod excalidraw;
mod scratch;

use std::{path::PathBuf, time::Duration};

use gpui_kit::component::{ActiveTheme, Icon, Sizable, Theme, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, Render, Task, Window,
    assets::IconName, div, prelude::*, px,
};

use crate::storage;
use diagram::DiagramView;
use excalidraw::ExcalidrawView;
use scratch::ScratchView;

/// Width of a tool card in the catalog; cards wrap to the room there is.
const CARD_W: f32 = 280.;

/// How long after the last keystroke a tool's file is written.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// One tool of the Labs page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Diagram,
    Excalidraw,
    Scratch,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Diagram, Tool::Excalidraw, Tool::Scratch];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Diagram => "Diagram",
            Tool::Excalidraw => "Excalidraw",
            Tool::Scratch => "Scratch",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Tool::Diagram => IconName::Workflow,
            Tool::Excalidraw => IconName::Shapes,
            Tool::Scratch => IconName::NotepadText,
        }
    }

    /// One line under the name in the catalog.
    pub fn description(self) -> &'static str {
        match self {
            Tool::Diagram => "Draw and preview Mermaid diagrams",
            Tool::Excalidraw => "Browse and view .excalidraw drawings",
            Tool::Scratch => "Plain text to paste, tidy and copy",
        }
    }

    /// Words search matches besides the name.
    pub fn keywords(self) -> &'static str {
        match self {
            Tool::Diagram => "mermaid flowchart chart graph sequence viewer",
            Tool::Excalidraw => "excalidraw whiteboard sketch drawing board viewer explorer",
            Tool::Scratch => "scratchpad notepad plain text paste clipboard",
        }
    }

    /// The tool's text file, relative to the workspace (none: it keeps no text).
    pub fn file(self) -> Option<&'static str> {
        match self {
            Tool::Diagram => Some(diagram::FILE),
            Tool::Excalidraw => None,
            Tool::Scratch => Some(scratch::FILE),
        }
    }

    /// Stable name for the session file and links.
    pub fn key(self) -> &'static str {
        match self {
            Tool::Diagram => "diagram",
            Tool::Excalidraw => "excalidraw",
            Tool::Scratch => "scratch",
        }
    }

    pub fn named(key: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// A tool's text file in the workspace, written a moment after the last edit. The path is
/// resolved when the page is built, so a save that comes as the workspace changes still goes to
/// the workspace the text came from.
struct TextFile {
    path: PathBuf,
    dirty: bool,
    pending: Option<Task<()>>,
}

impl TextFile {
    /// The file at `rel` (relative to the workspace) and its text so far.
    fn open(rel: &str) -> (Self, String) {
        let file = Self {
            path: storage::path(rel),
            dirty: false,
            pending: None,
        };
        (file, storage::load_text(rel))
    }

    /// Something changed: `save` runs after [`SAVE_DELAY`] without further changes.
    fn touch<T: 'static>(&mut self, cx: &mut Context<T>, save: fn(&mut T, &mut Context<T>)) {
        self.dirty = true;
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |this, cx| save(this, cx)).ok();
        }));
    }

    /// Writes `text` now (empty removes the file).
    fn write(&mut self, text: &str) {
        self.dirty = false;
        self.pending = None;
        if let Err(err) = storage::save_text_at(&self.path, text) {
            eprintln!("couldn't save {}: {err:#}", self.path.display());
        }
    }
}

/// A tool was opened, or the catalog came back: the workspace records the place.
pub struct LabOpened;

impl EventEmitter<LabOpened> for LabsPage {}

pub struct LabsPage {
    /// The tool open (none: the catalog).
    tool: Option<Tool>,
    diagram: Entity<DiagramView>,
    excalidraw: Entity<ExcalidrawView>,
    scratch: Entity<ScratchView>,
    focus_handle: FocusHandle,
}

impl LabsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let diagram = cx.new(|cx| DiagramView::new(window, cx));
        let excalidraw = cx.new(|cx| ExcalidrawView::new(window, cx));
        let scratch = cx.new(|cx| ScratchView::new(window, cx));
        Self {
            tool: None,
            diagram,
            excalidraw,
            scratch,
            focus_handle: cx.focus_handle(),
        }
    }

    /// The tool open, for the session and the place.
    pub fn selected(&self) -> Option<Tool> {
        self.tool
    }

    /// Shows `tool` (none: the catalog) without moving focus or recording it (restoring the
    /// session).
    pub fn restore(&mut self, tool: Option<Tool>, cx: &mut Context<Self>) {
        if self.tool != tool {
            self.tool = tool;
            self.shown(cx);
            cx.notify();
        }
    }

    /// Tells the Excalidraw explorer whether it is on screen (it watches files only then).
    fn shown(&self, cx: &mut Context<Self>) {
        let shown = self.tool == Some(Tool::Excalidraw);
        self.excalidraw.update(cx, |e, cx| e.set_shown(shown, cx));
    }

    /// Opens `tool` (none: the catalog) and focuses it.
    pub fn open(&mut self, tool: Option<Tool>, window: &mut Window, cx: &mut Context<Self>) {
        self.tool = tool;
        self.shown(cx);
        self.focus(window, cx);
        cx.emit(LabOpened);
        cx.notify();
    }

    /// Focuses the open tool's text area (the page itself on the catalog).
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tool {
            Some(Tool::Diagram) => self.diagram.update(cx, |d, cx| d.focus(window, cx)),
            Some(Tool::Excalidraw) => self.excalidraw.update(cx, |e, cx| e.focus(window, cx)),
            Some(Tool::Scratch) => self.scratch.update(cx, |s, cx| s.focus(window, cx)),
            None => self.focus_handle.focus(window, cx),
        }
    }

    /// Writes anything not saved yet (leaving the page, quitting, switching workspace).
    pub fn flush(&self, cx: &mut gpui_kit::App) {
        self.diagram.update(cx, |d, cx| d.flush(cx));
        self.excalidraw.update(cx, |e, cx| e.set_shown(false, cx));
        self.scratch.update(cx, |s, cx| s.flush(cx));
    }

    fn render_catalog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let cards = Tool::ALL.map(|tool| {
            v_flex()
                .id(("lab-card", tool as u64))
                .w(px(CARD_W))
                .gap_3()
                .p_4()
                .rounded(px(14.))
                .bg(theme.group_box)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(|s| s.bg(theme.secondary))
                .child(
                    Icon::new(tool.icon())
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(tool.label()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tool.description()),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.open(Some(tool), window, cx)))
        });
        div()
            .id("labs-catalog")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(920.))
                    .mx_auto()
                    .px_8()
                    .pt_8()
                    .pb_8()
                    .gap_5()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Labs"),
                    )
                    .child(h_flex().flex_wrap().gap_3().children(cards)),
            )
            .into_any_element()
    }

    /// `Labs / Tool` on the left, the tool's controls on the right, the tool below.
    fn render_tool(&self, tool: Tool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (view, controls) = match tool {
            Tool::Diagram => (
                self.diagram.clone().into_any_element(),
                Some(self.diagram.update(cx, |d, cx| d.controls(cx))),
            ),
            Tool::Excalidraw => (
                self.excalidraw.clone().into_any_element(),
                Some(self.excalidraw.update(cx, |e, cx| e.controls(cx))),
            ),
            Tool::Scratch => (self.scratch.clone().into_any_element(), None),
        };
        let crumbs = h_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id("labs-crumb")
                    .px_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.secondary).text_color(theme.foreground))
                    .child("Labs")
                    .on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))),
            )
            .child(div().flex_none().child("/"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .px_1p5()
                    .text_color(theme.foreground)
                    .child(tool.label()),
            );
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .gap_3()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .child(crumbs)
                    .children(controls),
            )
            .child(div().flex_1().min_h_0().w_full().px_2().child(view))
            .into_any_element()
    }
}

impl Render for LabsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let content = match self.tool {
            Some(tool) => self.render_tool(tool, &theme, cx),
            None => self.render_catalog(&theme, cx),
        };
        div()
            .size_full()
            .track_focus(&self.focus_handle)
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_listed_with_unique_keys() {
        let mut keys: Vec<_> = Tool::ALL.iter().map(|t| t.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), Tool::ALL.len());
        for tool in Tool::ALL {
            assert_eq!(Tool::named(tool.key()), Some(tool));
            assert!(!tool.label().is_empty());
            assert!(!tool.description().is_empty());
            assert!(tool.file().is_none_or(|f| f.starts_with("labs/")));
        }
        assert_eq!(Tool::named("nope"), None);
    }
}
