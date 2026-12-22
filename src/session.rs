//! Where the user left off (`session.json` in the app dir), held as a GPUI global: window frame,
//! active page, and per workspace the open task, note, block type and task list tab/filter.
//! `Workspace` records it as things change and [`flush`]es it on its clock tick, when the window
//! loses focus or closes, and on quit; `main.rs` reopens the window from it and `Workspace`
//! restores the pages from it at launch and on switching workspace.

use std::collections::BTreeMap;

use gpui_kit::{App, Bounds, DisplayId, Global, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::{history::Place, notes::NoteId, pages::Page, storage, tasks, workspaces};

const FILE: &str = "session.json";
/// A restored window keeps at least this much of itself on its display.
const MIN_VISIBLE: f32 = 120.;

/// On-disk shape of `session.json`. New fields need `#[serde(default)]` so old files load.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub window: Option<WindowFrame>,
    /// A page this version doesn't have (Settings before it became a modal) loads as none.
    #[serde(default, deserialize_with = "known_page")]
    pub page: Option<Page>,
    /// Keyed by workspace id.
    #[serde(default)]
    pub workspaces: BTreeMap<workspaces::Id, View>,
}

fn known_page<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Page>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// The window's frame as the platform reports it (origin relative to its display).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub fullscreen: bool,
    /// Maximized (zoomed on macOS); the frame is then the size it restores to.
    #[serde(default)]
    pub maximized: bool,
    /// Display UUID (ids change across reboots and reconnects).
    #[serde(default)]
    pub display: Option<String>,
}

/// What one workspace showed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// Task open in the detail panel.
    #[serde(default)]
    pub task: Option<tasks::Id>,
    #[serde(default)]
    pub task_full_page: bool,
    #[serde(default)]
    pub task_tab: tasks::Status,
    /// Category filter on the task list.
    #[serde(default)]
    pub task_filter: Option<tasks::Id>,
    #[serde(default)]
    pub note: Option<NoteId>,
    /// Expanded rows in the note tree.
    #[serde(default)]
    pub expanded: Vec<NoteId>,
    /// Block type open on the Blocks page.
    #[serde(default)]
    pub block: Option<String>,
    /// Tool open on the Labs page (`pages::LabTool::key`; none: the catalog).
    #[serde(default)]
    pub lab: Option<String>,
    /// Open tabs, when there's more than one (a tab on a page this version lacks is dropped).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "known_places"
    )]
    pub tabs: Vec<Place>,
    /// Index of the active tab in `tabs`.
    #[serde(default)]
    pub active_tab: usize,
}

fn known_places<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Place>, D::Error> {
    let values = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

struct State {
    current: Session,
    /// What the file holds; [`flush`] writes only when `current` differs.
    written: Session,
}

impl Global for State {}

pub fn init(cx: &mut App) {
    let session: Session = storage::load_app(FILE);
    cx.set_global(State {
        current: session.clone(),
        written: session,
    });
}

pub fn get(cx: &App) -> &Session {
    &cx.global::<State>().current
}

/// Changes the in-memory session; [`flush`] persists it.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Session)) {
    f(&mut cx.global_mut::<State>().current);
}

pub fn flush(cx: &mut App) {
    let state = cx.global_mut::<State>();
    if state.current == state.written {
        return;
    }
    match storage::save_app(FILE, &state.current) {
        Ok(()) => state.written = state.current.clone(),
        Err(err) => eprintln!("failed to save session: {err:#}"),
    }
}

/// The window's current frame, for [`update`]; `None` when it has no real size, as Windows
/// reports while the window is being destroyed (which would otherwise overwrite the last good
/// frame on close).
pub fn frame(window: &Window, cx: &App) -> Option<WindowFrame> {
    let (bounds, fullscreen, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false, false),
        WindowBounds::Maximized(b) => (b, false, true),
        WindowBounds::Fullscreen(b) => (b, true, false),
    };
    if bounds.size.width < px(1.) || bounds.size.height < px(1.) {
        return None;
    }
    Some(WindowFrame {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
        fullscreen,
        maximized,
        display: window
            .display(cx)
            .and_then(|d| d.uuid().ok())
            .map(|u| u.to_string()),
    })
}

/// Where to open the main window: the saved frame on its display, if that display is still
/// connected and the frame still fits on it; else `None` (caller centers a default).
pub fn window_bounds(cx: &App) -> Option<(WindowBounds, Option<DisplayId>)> {
    let frame = get(cx).window.clone()?;
    let display = match &frame.display {
        Some(uuid) => cx
            .displays()
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|u| u.to_string() == *uuid))?,
        None => cx.primary_display()?,
    };
    let area = display.bounds().size;
    let (w, h) = (
        frame.width.min(f32::from(area.width)),
        frame.height.min(f32::from(area.height)),
    );
    let fits = |pos: f32, len: f32, room: f32| pos > MIN_VISIBLE - len && pos < room - MIN_VISIBLE;
    if w < 1. || h < 1. || !fits(frame.x, w, f32::from(area.width)) {
        return None;
    }
    let bounds = Bounds::new(point(px(frame.x), px(frame.y)), size(px(w), px(h)));
    let bounds = if frame.fullscreen {
        WindowBounds::Fullscreen(bounds)
    } else if frame.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    Some((bounds, Some(display.id())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_load_as_defaults() {
        let s: Session = serde_json::from_str(r#"{"workspaces":{"1":{"note":7}}}"#).unwrap();
        assert_eq!(s.window, None);
        assert_eq!(s.page, None);
        let view = &s.workspaces[&1];
        assert_eq!(view.note, Some(7));
        assert_eq!(view.task_tab, tasks::Status::Todo);
        assert!(view.expanded.is_empty());
    }

    #[test]
    fn unknown_page_loads_as_none() {
        let s: Session = serde_json::from_str(r#"{"page":"settings"}"#).unwrap();
        assert_eq!(s.page, None);
    }

    #[test]
    fn tabs_on_unknown_pages_are_dropped() {
        let s: Session = serde_json::from_str(
            r#"{"workspaces":{"1":{"tabs":[{"page":"settings"},{"page":"notes","note":3}]}}}"#,
        )
        .unwrap();
        let tabs = &s.workspaces[&1].tabs;
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].note, Some(3));
    }

    #[test]
    fn round_trips() {
        let mut s = Session {
            window: Some(WindowFrame {
                x: 10.,
                y: 20.,
                width: 1200.,
                height: 800.,
                fullscreen: true,
                maximized: false,
                display: Some("abc".into()),
            }),
            page: Some(Page::Notes),
            workspaces: BTreeMap::new(),
        };
        s.workspaces.insert(
            3,
            View {
                task: Some(5),
                task_full_page: true,
                task_tab: tasks::Status::FollowUp,
                task_filter: Some(2),
                note: Some(9),
                expanded: vec![1, 4],
                block: Some("jira".into()),
                lab: Some("scratch".into()),
                tabs: vec![
                    Place::page(Page::Tasks),
                    Place {
                        page: Page::Notes,
                        note: Some(9),
                        task: None,
                        lab: None,
                    },
                    Place {
                        lab: Some(crate::pages::LabTool::Scratch),
                        ..Place::page(Page::Labs)
                    },
                ],
                active_tab: 1,
            },
        );
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&json).unwrap(), s);
    }
}
