//! User preferences (`settings.json`), held as a GPUI global. App-level (in `storage::app_dir`),
//! so they stay the same across workspaces.

use std::path::PathBuf;

use chrono::{DateTime, Local};
use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::{storage, theme::Appearance};

const FILE: &str = "settings.json";

/// On-disk shape of `settings.json`. New fields need `#[serde(default)]` so old files load.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub appearance: Appearance,
    /// Drifting background glow + idle animations. Off saves CPU.
    #[serde(default = "yes")]
    pub ambient: bool,
    /// Task detail side-panel width (px), set by dragging its left edge.
    #[serde(default = "detail_width")]
    pub detail_width: f32,
    /// Sidebar hidden (⌘\); the page takes the whole window.
    #[serde(default)]
    pub sidebar_hidden: bool,
    /// Sidebar width (px), set by dragging its right edge.
    #[serde(default = "sidebar_width")]
    pub sidebar_width: f32,
    /// How times are displayed (clocks, logs, timestamps). Filenames and backups stay 24-hour.
    #[serde(default)]
    pub time_format: TimeFormat,
    /// Default look of Mermaid diagrams: a merman built-in theme id, or none to match the app.
    /// A diagram can override it (`components::diagram::Look`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram_theme: Option<String>,
    /// Default slide theme id (`slides::theme`), or none for **App**. A note can pick its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_theme: Option<String>,
    /// The user's own instructions added to the slides prompt for AI (Settings → Prompts).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slides_prompt: String,
    /// Labs → Diagram: source only, preview only, or both side by side.
    #[serde(default)]
    pub diagram_lab_mode: DiagramLabMode,
    /// Labs → Diagram: share of the width the source takes when both show, set by dragging the
    /// handle between them.
    #[serde(default = "diagram_lab_split")]
    pub diagram_lab_split: f32,
    /// Labs → Excalidraw: folders whose drawings are listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excalidraw_folders: Vec<PathBuf>,
    /// Labs → Excalidraw: single drawings added (dropped or picked) outside those folders.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excalidraw_files: Vec<PathBuf>,
    /// Labs → Excalidraw: the drawing open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excalidraw_open: Option<PathBuf>,
    /// Labs → Excalidraw: light, dark, or as the app.
    #[serde(default)]
    pub excalidraw_theme: ExcalidrawTheme,
    /// Labs → Excalidraw: full width, the drawing list hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub excalidraw_full: bool,
}

/// How Labs → Excalidraw draws: as the app (light or dark), or always one of them. Dark is
/// Excalidraw's own dark mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExcalidrawTheme {
    #[default]
    App,
    Light,
    Dark,
}

/// What Labs → Diagram shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagramLabMode {
    Editor,
    #[default]
    Split,
    Preview,
}

/// Time display format. File names and backup stamps always use 24-hour (sortable, unique).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    H24,
    H12,
}

impl TimeFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::H24 => "24-hour",
            Self::H12 => "12-hour",
        }
    }

    /// Time of day only: `14:05` / `02:05 PM`.
    pub fn clock(self, at: DateTime<Local>) -> String {
        let fmt = match self {
            Self::H12 => "%I:%M %p",
            Self::H24 => "%H:%M",
        };
        at.format(fmt).to_string()
    }

    /// Full timestamp as used by logs and property rows: `Nov 20, 14:05` / `Nov 20, 02:05 PM`.
    pub fn timestamp(self, at: DateTime<Local>) -> String {
        let fmt = match self {
            Self::H12 => "%b %-d, %I:%M %p",
            Self::H24 => "%b %-d, %H:%M",
        };
        at.format(fmt).to_string()
    }
}

/// Formats `at` per the **Time format** setting.
pub fn fmt_time(cx: &App, at: DateTime<Local>) -> String {
    get(cx).time_format.clock(at)
}

/// Formats `at` per the **Time format** setting, date included.
pub fn fmt_timestamp(cx: &App, at: DateTime<Local>) -> String {
    get(cx).time_format.timestamp(at)
}

fn detail_width() -> f32 {
    crate::pages::PANEL_DEFAULT_W
}

fn sidebar_width() -> f32 {
    crate::workspace::SIDEBAR_DEFAULT_W
}

fn diagram_lab_split() -> f32 {
    0.5
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            ambient: true,
            detail_width: detail_width(),
            sidebar_hidden: false,
            sidebar_width: sidebar_width(),
            time_format: TimeFormat::default(),
            diagram_theme: None,
            slide_theme: None,
            slides_prompt: String::new(),
            diagram_lab_mode: DiagramLabMode::default(),
            diagram_lab_split: diagram_lab_split(),
            excalidraw_folders: Vec::new(),
            excalidraw_files: Vec::new(),
            excalidraw_open: None,
            excalidraw_theme: ExcalidrawTheme::default(),
            excalidraw_full: false,
        }
    }
}

impl Global for Prefs {}

pub fn init(cx: &mut App) {
    let prefs: Prefs = storage::load_app(FILE);
    cx.set_global(prefs);
}

pub fn get(cx: &App) -> &Prefs {
    cx.global::<Prefs>()
}

/// Live-updates the panel width while dragging; [`save`] persists it on drop.
pub fn set_detail_width(cx: &mut App, width: f32) {
    cx.global_mut::<Prefs>().detail_width = width;
}

/// Live-updates the sidebar width while dragging; [`save`] persists it on drop.
pub fn set_sidebar_width(cx: &mut App, width: f32) {
    cx.global_mut::<Prefs>().sidebar_width = width;
}

/// Live-updates the Diagram lab's split while dragging; [`save`] persists it on drop.
pub fn set_diagram_lab_split(cx: &mut App, split: f32) {
    cx.global_mut::<Prefs>().diagram_lab_split = split;
}

pub fn save(cx: &App) {
    if let Err(err) = storage::save_app(FILE, cx.global::<Prefs>()) {
        eprintln!("failed to save settings: {err:#}");
    }
}

/// Mutates, persists and repaints every window.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Prefs)) {
    f(cx.global_mut::<Prefs>());
    save(cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_file_still_loads() {
        let prefs: Prefs = serde_json::from_str(r#"{"appearance":"light"}"#).unwrap();
        assert_eq!(prefs.appearance, Appearance::Light);
        assert!(prefs.ambient);
        assert!(!prefs.sidebar_hidden);
        assert_eq!(prefs.sidebar_width, crate::workspace::SIDEBAR_DEFAULT_W);
        assert_eq!(prefs.time_format, TimeFormat::H24);
        assert_eq!(prefs.diagram_lab_mode, DiagramLabMode::Split);
        assert_eq!(prefs.diagram_lab_split, 0.5);
        assert!(prefs.excalidraw_folders.is_empty());
        assert_eq!(prefs.excalidraw_theme, ExcalidrawTheme::App);
        assert!(!prefs.excalidraw_full);
    }

    #[test]
    fn time_formats() {
        use chrono::TimeZone;
        let at = chrono::Local
            .with_ymd_and_hms(2025, 11, 20, 14, 5, 0)
            .single()
            .unwrap();
        assert_eq!(TimeFormat::H24.clock(at), "14:05");
        assert_eq!(TimeFormat::H12.clock(at), "02:05 PM");
        assert_eq!(TimeFormat::H24.timestamp(at), "Nov 20, 14:05");
        assert_eq!(TimeFormat::H12.timestamp(at), "Nov 20, 02:05 PM");
    }
}
