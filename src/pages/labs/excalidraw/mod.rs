//! Excalidraw: an explorer for `.excalidraw` files. A list of the drawings in the folders the
//! user added (and single files dropped in) beside a canvas that draws the selected one natively
//! (`crate::excalidraw`), panned and zoomed like Excalidraw. A drawing saved again on disk is
//! redrawn in place.
//!
//! The canvas paints a low-resolution base of the whole drawing and sharp tiles over it, each
//! moved and scaled to the current camera; `tiles.rs` decides what to render next (on
//! background threads, several at once), so panning and zooming never show blank space.

mod tiles;

use std::{
    cell::RefCell,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use chrono::{DateTime, Datelike, Local};
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Corners, CursorStyle, Entity, ExternalPaths,
    FocusHandle, Focusable, Hsla, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, PinchEvent, Pixels, Render, ScrollDelta, ScrollEvent, ScrollStrategy,
    Subscription, Task, UniformListScrollHandle, Window, assets::IconName, canvas, div, fill,
    point, prelude::*, px, rgb, size, uniform_list,
};

use crate::{
    actions::SHOW_IN_FOLDER,
    components::{AnchoredMenu, CONTROL, Download, download_items, icon_button},
    excalidraw::{self, Drawing},
    prefs::{self, ExcalidrawTheme},
};

const LIST_W: f32 = 260.;
const ROW_H: f32 = 30.;
/// The canvas card's inner corner radius (its border is 1 px inside the 16 px card).
const CANVAS_RADIUS: f32 = 15.;
const MIN_ZOOM: f64 = 0.02;
const MAX_ZOOM: f64 = 30.;
const ZOOM_STEP: f64 = 1.25;
/// Room kept around a drawing when it's fitted to the view (px).
const FIT_PAD: f32 = 32.;
/// How often the open file is checked for a new save, and how many checks between rescans of
/// the folders.
const POLL: Duration = Duration::from_millis(1500);
const RESCAN_EVERY: u32 = 10;
/// Folders are searched this deep, and listing stops after this many drawings.
const MAX_DEPTH: usize = 4;
const MAX_FILES: usize = 4000;

/// Where the canvas looks: scene point at its top-left corner, and pixels per scene unit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    x: f64,
    y: f64,
    zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            zoom: 1.,
        }
    }
}

impl Camera {
    /// Zooms to `zoom` keeping the scene point under `at` (px from the canvas's top-left) put.
    fn zoom_at(&mut self, zoom: f64, at: (f64, f64)) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let (sx, sy) = (self.x + at.0 / self.zoom, self.y + at.1 / self.zoom);
        self.x = sx - at.0 / zoom;
        self.y = sy - at.1 / zoom;
        self.zoom = zoom;
    }

    /// Frames `content` in a `w`×`h` view, no larger than 100 %.
    fn fit(content: excalidraw::Rect, w: f64, h: f64) -> Self {
        let pad = FIT_PAD as f64;
        let zoom = ((w - 2. * pad) / content.w.max(1.))
            .min((h - 2. * pad) / content.h.max(1.))
            .clamp(MIN_ZOOM, 1.);
        Self {
            x: content.x + content.w / 2. - w / 2. / zoom,
            y: content.y + content.h / 2. - h / 2. / zoom,
            zoom,
        }
    }
}

/// The canvas's state, shared with its paint callbacks.
#[derive(Default)]
struct Canvas {
    drawing: Option<Arc<Drawing>>,
    camera: Camera,
    /// Last layout of the canvas, and the display's scale.
    bounds: Bounds<Pixels>,
    scale_factor: f32,
    /// Fit the drawing once the canvas has a size.
    fit_pending: bool,
    /// What's rendered and what to render next.
    tiles: tiles::Tiles,
    /// A repaint is already scheduled for when the zoom settles.
    wake_scheduled: bool,
}

impl Canvas {
    fn size(&self) -> (f64, f64) {
        (
            f32::from(self.bounds.size.width) as f64,
            f32::from(self.bounds.size.height) as f64,
        )
    }

    /// Takes the canvas's new layout, keeping the scene point at its center put (full width,
    /// sidebars and window resizes shouldn't push the drawing aside).
    fn resize(&mut self, bounds: Bounds<Pixels>) {
        let (w0, h0) = self.size();
        self.bounds = bounds;
        let (w, h) = self.size();
        if w0 > 0. && h0 > 0. {
            self.camera.x += (w0 - w) / 2. / self.camera.zoom;
            self.camera.y += (h0 - h) / 2. / self.camera.zoom;
        }
    }

    fn fit(&mut self) {
        let (w, h) = self.size();
        if let Some(d) = &self.drawing
            && w > 0.
            && h > 0.
        {
            self.camera = Camera::fit(d.content, w, h);
            self.fit_pending = false;
        }
    }

    /// The scene in view and the device scale it's seen at.
    fn view(&self) -> Option<tiles::View> {
        let (w, h) = self.size();
        if w <= 0. || h <= 0. {
            return None;
        }
        let cam = self.camera;
        Some(tiles::View {
            x: cam.x,
            y: cam.y,
            w: w / cam.zoom,
            h: h / cam.zoom,
            scale: cam.zoom * self.scale_factor.max(1.) as f64,
        })
    }

    /// Shows `drawing` (none: nothing). With `keep`, what shows now stays beneath until the new
    /// drawing covers the view (the same file reloaded or redrawn in another theme).
    fn set_drawing(&mut self, drawing: Option<Arc<Drawing>>, keep: bool) {
        self.drawing = drawing;
        self.tiles.reset(keep && self.drawing.is_some());
    }
}

/// A drawing in the list.
struct Entry {
    path: PathBuf,
    name: String,
    /// Its folder inside the added one ("" at the top), for the row's second line.
    sub: String,
    /// Index into the added folders; none for a single added file.
    folder: Option<usize>,
    modified: Option<SystemTime>,
}

/// A line of the list.
#[derive(Clone, Copy)]
enum Row {
    Folder(usize),
    Files,
    Entry(usize),
}

/// The drawing open.
struct Doc {
    path: PathBuf,
    file: Option<Arc<excalidraw::File>>,
    modified: Option<SystemTime>,
    error: Option<String>,
    /// Dark mode the current drawing was made in.
    dark: bool,
    loading: Option<Task<()>>,
}

pub struct ExcalidrawView {
    focus_handle: FocusHandle,
    filter: Entity<InputState>,
    entries: Vec<Entry>,
    rows: Vec<Row>,
    list_scroll: UniformListScrollHandle,
    doc: Option<Doc>,
    canvas: Rc<RefCell<Canvas>>,
    /// Pointer position and camera when a drag started.
    drag: Option<(gpui_kit::Point<Pixels>, Camera)>,
    menu: Option<AnchoredMenu>,
    /// The tool is on screen: folders are rescanned and the file watched only then.
    shown: bool,
    /// Full width hid the app's sidebar, so leaving it shows the sidebar again.
    hid_sidebar: bool,
    ticks: u32,
    _scan: Option<Task<()>>,
    _poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl ExcalidrawView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter drawings"));
        let subscriptions = vec![
            cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    this.rebuild_rows(cx);
                }
            }),
            // Coming back from the browser after saving: look for the new version now.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.shown {
                    this.check_open_file(cx);
                    this.scan(cx);
                }
            }),
        ];
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.shown {
                            this.check_open_file(cx);
                            this.ticks += 1;
                            if this.ticks.is_multiple_of(RESCAN_EVERY) {
                                this.scan(cx);
                            }
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            filter,
            entries: Vec::new(),
            rows: Vec::new(),
            list_scroll: UniformListScrollHandle::new(),
            doc: None,
            canvas: Rc::default(),
            drag: None,
            menu: None,
            shown: false,
            hid_sidebar: false,
            ticks: 0,
            _scan: None,
            _poll: poll,
            _subscriptions: subscriptions,
        };
        if let Some(path) = prefs::get(cx).excalidraw_open.clone() {
            view.open(path, false, cx);
        }
        view
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    /// The tool came on screen or left it.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown && !self.shown {
            self.scan(cx);
            self.check_open_file(cx);
        }
        self.shown = shown;
    }

    // ---- Files -------------------------------------------------------------------------

    /// Lists the drawings in the added folders and files, off the UI thread.
    fn scan(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get(cx);
        let (folders, files) = (p.excalidraw_folders.clone(), p.excalidraw_files.clone());
        self._scan = Some(cx.spawn(async move |this, cx| {
            let entries = cx
                .background_executor()
                .spawn(async move { scan(&folders, &files) })
                .await;
            this.update(cx, |this, cx| {
                this.entries = entries;
                this.rebuild_rows(cx);
            })
            .ok();
        }));
    }

    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let matches = |e: &Entry| {
            query.is_empty()
                || e.name.to_lowercase().contains(&query)
                || e.sub.to_lowercase().contains(&query)
        };
        let folders = prefs::get(cx).excalidraw_folders.len();
        let mut rows = Vec::new();
        for f in 0..folders {
            let files: Vec<usize> = (0..self.entries.len())
                .filter(|&i| self.entries[i].folder == Some(f) && matches(&self.entries[i]))
                .collect();
            if query.is_empty() || !files.is_empty() {
                rows.push(Row::Folder(f));
                rows.extend(files.into_iter().map(Row::Entry));
            }
        }
        let loose: Vec<usize> = (0..self.entries.len())
            .filter(|&i| self.entries[i].folder.is_none() && matches(&self.entries[i]))
            .collect();
        if !loose.is_empty() {
            rows.push(Row::Files);
            rows.extend(loose.into_iter().map(Row::Entry));
        }
        self.rows = rows;
        cx.notify();
    }

    /// Adds folders and drawings (picked or dropped); opens the first drawing added.
    fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut first = None;
        prefs::update(cx, |p| {
            for path in paths {
                if path.is_dir() {
                    if !p.excalidraw_folders.contains(&path) {
                        p.excalidraw_folders.push(path);
                    }
                } else if excalidraw::is_drawing(&path) {
                    let listed = p.excalidraw_folders.iter().any(|f| path.starts_with(f));
                    if !listed && !p.excalidraw_files.contains(&path) {
                        p.excalidraw_files.push(path.clone());
                    }
                    first.get_or_insert(path);
                }
            }
        });
        self.scan(cx);
        if let Some(path) = first {
            self.open(path, false, cx);
        }
    }

    /// Asks for folders and `.excalidraw` files (other files can't be picked).
    fn pick(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let pick = crate::pick::Pick {
                extensions: &["excalidraw"],
                folders: true,
                multiple: true,
                prompt: "Add".into(),
            };
            if let Some(paths) = crate::pick::paths(pick, cx).await {
                this.update(cx, |this, cx| this.add_paths(paths, cx)).ok();
            }
        })
        .detach();
    }

    fn remove_folder(&mut self, ix: usize, cx: &mut Context<Self>) {
        prefs::update(cx, |p| {
            if ix < p.excalidraw_folders.len() {
                p.excalidraw_folders.remove(ix);
            }
        });
        self.close_unlisted(cx);
        self.scan(cx);
    }

    fn remove_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        prefs::update(cx, |p| p.excalidraw_files.retain(|f| f != path));
        self.close_unlisted(cx);
        self.scan(cx);
    }

    /// Closes the open drawing if it left the list (its folder or file was removed).
    fn close_unlisted(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get(cx);
        let gone = self
            .doc
            .as_ref()
            .is_some_and(|d| !listed(&p.excalidraw_folders, &p.excalidraw_files, &d.path));
        if !gone {
            return;
        }
        self.doc = None;
        self.drag = None;
        self.canvas.borrow_mut().set_drawing(None, false);
        prefs::update(cx, |p| p.excalidraw_open = None);
        cx.notify();
    }

    // ---- The open drawing ---------------------------------------------------------------

    fn dark(&self, cx: &App) -> bool {
        match prefs::get(cx).excalidraw_theme {
            ExcalidrawTheme::App => cx.theme().is_dark(),
            ExcalidrawTheme::Light => false,
            ExcalidrawTheme::Dark => true,
        }
    }

    /// Opens `path` (`reload`: the same file saved again, keep the view on it).
    fn open(&mut self, path: PathBuf, reload: bool, cx: &mut Context<Self>) {
        let dark = self.dark(cx);
        if !reload {
            if prefs::get(cx).excalidraw_open.as_ref() != Some(&path) {
                prefs::update(cx, |p| p.excalidraw_open = Some(path.clone()));
            }
            let mut c = self.canvas.borrow_mut();
            c.set_drawing(None, false);
            c.fit_pending = true;
        }
        let modified = modified(&path);
        let task = {
            let path = path.clone();
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        let file = Arc::new(excalidraw::read(&path)?);
                        let drawing = Drawing::new(&file, dark)?;
                        anyhow::Ok((file, drawing))
                    })
                    .await;
                this.update(cx, |this, cx| this.loaded(loaded, dark, cx))
                    .ok();
            })
        };
        let keep = reload.then(|| self.doc.take()).flatten();
        self.doc = Some(Doc {
            path,
            file: keep.as_ref().and_then(|d| d.file.clone()),
            modified,
            error: None,
            dark,
            loading: Some(task),
        });
        cx.notify();
    }

    fn loaded(
        &mut self,
        loaded: anyhow::Result<(Arc<excalidraw::File>, Drawing)>,
        dark: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        doc.loading = None;
        match loaded {
            Ok((file, drawing)) => {
                doc.file = Some(file);
                doc.error = None;
                doc.dark = dark;
                let mut c = self.canvas.borrow_mut();
                c.set_drawing(Some(Arc::new(drawing)), true);
                if c.fit_pending {
                    c.fit();
                }
            }
            Err(err) => {
                doc.error = Some(format!("{err:#}"));
                doc.file = None;
                self.canvas.borrow_mut().set_drawing(None, false);
            }
        }
        cx.notify();
    }

    /// The open file was saved again (or removed): redraw it.
    fn check_open_file(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else {
            return;
        };
        if doc.loading.is_some() {
            return;
        }
        let now = modified(&doc.path);
        if now != doc.modified {
            let path = doc.path.clone();
            self.open(path, true, cx);
        }
    }

    /// The theme changed: draw the same file again in the other mode.
    fn redraw_for_theme(&mut self, cx: &mut Context<Self>) {
        let dark = self.dark(cx);
        let Some(doc) = &mut self.doc else {
            return;
        };
        if doc.dark == dark || doc.loading.is_some() {
            return;
        }
        let Some(file) = doc.file.clone() else {
            return;
        };
        doc.dark = dark;
        doc.loading = Some(cx.spawn(async move |this, cx| {
            let drawing = cx
                .background_executor()
                .spawn(async move { Drawing::new(&file, dark) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(doc) = &mut this.doc {
                    doc.loading = None;
                }
                if let Ok(drawing) = drawing {
                    this.canvas
                        .borrow_mut()
                        .set_drawing(Some(Arc::new(drawing)), true);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Opens the drawing `delta` rows away from the open one in the list.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let entries: Vec<usize> = self
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Entry(i) => Some(*i),
                _ => None,
            })
            .collect();
        if entries.is_empty() {
            return;
        }
        let open = self.doc.as_ref().map(|d| d.path.as_path());
        let at = entries
            .iter()
            .position(|&i| Some(self.entries[i].path.as_path()) == open);
        let next = match at {
            Some(at) => (at as isize + delta).clamp(0, entries.len() as isize - 1) as usize,
            None => 0,
        };
        let path = self.entries[entries[next]].path.clone();
        if let Some(row) = self
            .rows
            .iter()
            .position(|r| matches!(r, Row::Entry(i) if *i == entries[next]))
        {
            self.list_scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        self.open(path, false, cx);
    }

    // ---- Camera -------------------------------------------------------------------------

    fn update_camera(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Camera, (f64, f64))) {
        let mut c = self.canvas.borrow_mut();
        if c.drawing.is_none() {
            return;
        }
        let size = c.size();
        f(&mut c.camera, size);
        drop(c);
        cx.notify();
    }

    /// Zooms by `factor` around `at` (px in the canvas), or its center.
    fn zoom_by(&mut self, factor: f64, at: Option<(f64, f64)>, cx: &mut Context<Self>) {
        self.update_camera(cx, |cam, (w, h)| {
            cam.zoom_at(cam.zoom * factor, at.unwrap_or((w / 2., h / 2.)))
        });
    }

    fn zoom_to(&mut self, zoom: f64, cx: &mut Context<Self>) {
        self.update_camera(cx, |cam, (w, h)| cam.zoom_at(zoom, (w / 2., h / 2.)));
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        self.canvas.borrow_mut().fit();
        cx.notify();
    }

    /// A window position relative to the canvas.
    fn local(&self, at: gpui_kit::Point<Pixels>) -> (f64, f64) {
        let b = self.canvas.borrow().bounds;
        (
            f32::from(at.x - b.origin.x) as f64,
            f32::from(at.y - b.origin.y) as f64,
        )
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(event.position);
        if event.modifiers.platform || event.modifiers.control {
            let steps = match event.delta {
                ScrollDelta::Pixels(d) => f32::from(d.y) as f64 / 100.,
                ScrollDelta::Lines(d) => d.y as f64 / 4.,
            };
            self.zoom_by(ZOOM_STEP.powf(steps * 2.), Some(at), cx);
        } else {
            let d = event.delta.pixel_delta(px(24.));
            let (dx, dy) = (f32::from(d.x) as f64, f32::from(d.y) as f64);
            self.update_camera(cx, |cam, _| {
                cam.x -= dx / cam.zoom;
                cam.y -= dy / cam.zoom;
            });
        }
    }

    fn on_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(event.position);
        self.zoom_by((1. + event.delta as f64).max(0.1), Some(at), cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        if event.click_count >= 2 {
            self.drag = None;
            self.fit(cx);
            return;
        }
        let camera = self.canvas.borrow().camera;
        self.drag = Some((event.position, camera));
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((start, camera)) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.notify();
            return;
        }
        let (dx, dy) = (
            f32::from(event.position.x - start.x) as f64,
            f32::from(event.position.y - start.y) as f64,
        );
        self.update_camera(cx, |cam, _| {
            cam.x = camera.x - dx / camera.zoom;
            cam.y = camera.y - dy / camera.zoom;
        });
    }

    /// Full width: hides the drawing list and the app's sidebar; leaving it shows them again
    /// (the sidebar only if full width hid it).
    fn toggle_full(&mut self, cx: &mut Context<Self>) {
        let full = !prefs::get(cx).excalidraw_full;
        let hide_sidebar = full && !prefs::get(cx).sidebar_hidden;
        let show_sidebar = !full && self.hid_sidebar;
        prefs::update(cx, |p| {
            p.excalidraw_full = full;
            if hide_sidebar {
                p.sidebar_hidden = true;
            } else if show_sidebar {
                p.sidebar_hidden = false;
            }
        });
        self.hid_sidebar = hide_sidebar;
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
            return;
        }
        match k.key.as_str() {
            "up" => self.step(-1, cx),
            "down" => self.step(1, cx),
            // The rest are text while the filter has focus.
            _ if self.filter.focus_handle(cx).is_focused(window) => return,
            "=" | "+" => self.zoom_by(ZOOM_STEP, None, cx),
            "-" => self.zoom_by(1. / ZOOM_STEP, None, cx),
            "0" => self.zoom_to(1., cx),
            "1" if k.modifiers.shift => self.fit(cx),
            "!" | "f" => self.fit(cx),
            "\\" => self.toggle_full(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- Menus --------------------------------------------------------------------------

    fn open_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = Some(AnchoredMenu::open(
            menu,
            event.position(),
            window,
            cx,
            |this, window, cx| {
                this.menu = None;
                this.focus(window, cx);
                cx.notify();
            },
        ));
    }

    fn open_theme_menu(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let current = prefs::get(cx).excalidraw_theme;
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            [
                (ExcalidrawTheme::App, "Match app"),
                (ExcalidrawTheme::Light, "Light"),
                (ExcalidrawTheme::Dark, "Dark"),
            ]
            .into_iter()
            .fold(menu, |menu, (theme, label)| {
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new(label)
                        .checked(theme == current)
                        .on_click(move |_, _, cx| {
                            prefs::update(cx, |p| p.excalidraw_theme = theme);
                            this.update(cx, |view, cx| view.redraw_for_theme(cx)).ok();
                        }),
                )
            })
            .min_w(px(140.))
        });
        self.open_menu(menu, event, window, cx);
    }

    fn open_download_menu(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(doc), Some(drawing)) = (&self.doc, self.canvas.borrow().drawing.clone()) else {
            return;
        };
        let stem = doc
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "drawing".into());
        let download = Download::svg(drawing.svg.clone(), &stem);
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            download_items(menu, &download).min_w(px(120.))
        });
        self.open_menu(menu, event, window, cx);
    }

    /// The header's control.
    pub fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("excalidraw-add")
            .ghost()
            .small()
            .rounded(CONTROL)
            .icon(Icon::new(IconName::FolderPlus))
            .label("Add")
            .tooltip("Add a folder or drawings")
            .on_click(cx.listener(|this, _, _, cx| this.pick(cx)))
            .into_any_element()
    }

    // ---- Rendering ----------------------------------------------------------------------

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme().clone();
        let folders = prefs::get(cx).excalidraw_folders.clone();
        let open = self.doc.as_ref().map(|d| d.path.clone());
        range
            .filter_map(|ix| self.rows.get(ix).map(|r| (ix, *r)))
            .map(|(ix, row)| match row {
                Row::Folder(f) => {
                    let path = folders.get(f).cloned().unwrap_or_default();
                    let name = folder_name(&path);
                    let group = format!("ex-folder-{f}");
                    let reveal = path.clone();
                    h_flex()
                        .id(("ex-folder", f as u64))
                        .group(group.clone())
                        .relative()
                        .w_full()
                        .h(px(ROW_H))
                        .px_2()
                        .gap_1p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::FolderOpen).xsmall())
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(
                            h_flex()
                                .absolute()
                                .right(px(2.))
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .child(
                                    icon_button(
                                        ("ex-folder-reveal", f as u64),
                                        IconName::FolderOpen,
                                        theme.muted_foreground,
                                        SHOW_IN_FOLDER,
                                    )
                                    .xsmall()
                                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                                )
                                .child(
                                    icon_button(
                                        ("ex-folder-remove", f as u64),
                                        IconName::X,
                                        theme.muted_foreground,
                                        "Remove from list",
                                    )
                                    .xsmall()
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.remove_folder(f, cx)
                                        }),
                                    ),
                                ),
                        )
                        .into_any_element()
                }
                Row::Files => h_flex()
                    .id("ex-files")
                    .h(px(ROW_H))
                    .px_2()
                    .gap_1p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(IconName::File).xsmall())
                    .child("Files")
                    .into_any_element(),
                Row::Entry(i) => {
                    let e = &self.entries[i];
                    let selected = open.as_ref() == Some(&e.path);
                    let path = e.path.clone();
                    let group = format!("ex-row-{ix}");
                    let removable = e.folder.is_none();
                    let remove = removable.then(|| {
                        let path = e.path.clone();
                        h_flex()
                            .absolute()
                            .right(px(2.))
                            .opacity(0.)
                            .group_hover(group.clone(), |s| s.opacity(1.))
                            .child(
                                icon_button(
                                    ("ex-file-remove", ix as u64),
                                    IconName::X,
                                    theme.muted_foreground,
                                    "Remove from list",
                                )
                                .xsmall()
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.remove_file(&path, cx)
                                    },
                                )),
                            )
                    });
                    h_flex()
                        .id(("ex-row", ix as u64))
                        .group(group.clone())
                        .relative()
                        .w_full()
                        .overflow_hidden()
                        .h(px(ROW_H))
                        .pl(px(26.))
                        .pr_2()
                        .gap_2()
                        .rounded_lg()
                        .cursor_pointer()
                        .text_sm()
                        .when(selected, |s| s.bg(theme.secondary_active))
                        .when(!selected, |s| s.hover(|s| s.bg(theme.secondary)))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .gap_1()
                                .when(!e.sub.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .max_w(px(90.))
                                            .truncate()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{} /", e.sub)),
                                    )
                                })
                                .child(div().min_w_0().truncate().child(e.name.clone())),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                // The remove button takes the date's place on hover.
                                .when(removable, |d| {
                                    d.group_hover(group.clone(), |s| s.opacity(0.))
                                })
                                .child(e.modified.map(short_date).unwrap_or_default()),
                        )
                        .children(remove)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.focus(window, cx);
                            if this.doc.as_ref().map(|d| &d.path) != Some(&path) {
                                this.open(path.clone(), false, cx);
                            }
                        }))
                        .into_any_element()
                }
            })
            .collect()
    }

    fn render_list(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let list = if self.rows.is_empty() {
            div()
                .p_3()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.filter.read(cx).value().is_empty() {
                    "No drawings yet"
                } else {
                    "No matches"
                })
                .into_any_element()
        } else {
            uniform_list(
                "ex-list",
                self.rows.len(),
                cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.list_scroll)
            .flex_1()
            .px_1()
            .into_any_element()
        };
        v_flex()
            .flex_none()
            .w(px(LIST_W))
            .h_full()
            .rounded_2xl()
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(
                div().p_2().child(
                    Input::new(&self.filter)
                        .small()
                        .prefix(
                            Icon::new(IconName::Search)
                                .xsmall()
                                .text_color(theme.muted_foreground),
                        )
                        .cleanable(true),
                ),
            )
            .child(list)
    }

    fn render_canvas(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = self.canvas.clone();
        let paint_state = self.canvas.clone();
        let weak = cx.entity().downgrade();
        let fallback: Hsla = theme.group_box;
        canvas(
            move |bounds, window, cx| {
                let mut c = state.borrow_mut();
                c.resize(bounds);
                c.scale_factor = window.scale_factor();
                if c.fit_pending && c.drawing.is_some() {
                    c.fit();
                    // The zoom readout was drawn with the old camera.
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        weak.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
                weak.clone()
            },
            move |bounds, weak, window, cx| {
                let mut c = paint_state.borrow_mut();
                for image in c.tiles.stale.drain(..) {
                    window.drop_image(image).ok();
                }
                let radius = Corners::all(px(CANVAS_RADIUS));
                let bg = c
                    .drawing
                    .as_ref()
                    .map(|d| {
                        let [r, g, b, _] = d.background.bytes();
                        Hsla::from(rgb(u32::from_be_bytes([0, r, g, b])))
                    })
                    .unwrap_or(fallback);
                window.paint_quad(fill(bounds, bg).corner_radii(radius));
                let cam = c.camera;
                for f in c.tiles.layers() {
                    let to_screen = cam.zoom / f.scale;
                    let x = bounds.origin.x + px(((f.origin.0 - cam.x) * cam.zoom) as f32);
                    let y = bounds.origin.y + px(((f.origin.1 - cam.y) * cam.zoom) as f32);
                    let image_bounds = Bounds::new(
                        point(x, y),
                        size(
                            px((f.size.0 as f64 * to_screen) as f32),
                            px((f.size.1 as f64 * to_screen) as f32),
                        ),
                    );
                    // Off the canvas: GPUI skips it, but don't upload it either.
                    if image_bounds.intersects(&bounds) {
                        window
                            .paint_image(bounds, image_bounds, radius, f.image.clone(), 0, false)
                            .ok();
                    }
                }
                let (Some(content), Some(view)) = (c.drawing.as_ref().map(|d| d.content), c.view())
                else {
                    return;
                };
                let (jobs, wake) = c.tiles.plan(view, content, Instant::now());
                if !jobs.is_empty() {
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        weak.update(cx, |this, cx| this.run(jobs, cx)).ok();
                    });
                }
                if let Some(after) = wake
                    && !c.wake_scheduled
                {
                    c.wake_scheduled = true;
                    cx.defer(move |cx| {
                        weak.update(cx, |this, cx| this.wake_after(after, cx)).ok();
                    });
                }
            },
        )
        .size_full()
        .into_any_element()
    }

    /// Runs renders on background threads; each result is shown as it lands.
    fn run(&mut self, jobs: Vec<tiles::Job>, cx: &mut Context<Self>) {
        let Some(drawing) = self.canvas.borrow().drawing.clone() else {
            return;
        };
        for job in jobs {
            let drawing = drawing.clone();
            cx.spawn(async move |this, cx| {
                let rendered = cx
                    .background_executor()
                    .spawn(async move { job.run(&drawing) })
                    .await;
                this.update(cx, |this, cx| {
                    this.canvas.borrow_mut().tiles.done(job, rendered);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Repaints once the zoom has had time to settle, so the new level gets rendered.
    fn wake_after(&mut self, after: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |this, cx| {
                this.canvas.borrow_mut().wake_scheduled = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_empty(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let downloads = dirs::download_dir().filter(|d| d.is_dir());
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                Icon::new(IconName::Shapes)
                    .large()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child("Open Excalidraw drawings"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Add a folder of .excalidraw files, or drop files here"),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("ex-empty-add")
                            .outline()
                            .small()
                            .rounded(CONTROL)
                            .icon(Icon::new(IconName::FolderPlus))
                            .label("Add folder")
                            .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                    )
                    .children(downloads.map(|dir| {
                        Button::new("ex-empty-downloads")
                            .ghost()
                            .small()
                            .rounded(CONTROL)
                            .label("Use Downloads")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.add_paths(vec![dir.clone()], cx)
                            }))
                    })),
            )
            .into_any_element()
    }

    fn render_viewer(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        const GROUP: &str = "ex-canvas";
        let has_drawing = self.canvas.borrow().drawing.is_some();
        let blank = self
            .canvas
            .borrow()
            .drawing
            .as_ref()
            .is_some_and(|d| d.elements == 0);
        let zoom = self.canvas.borrow().camera.zoom;
        let doc = self.doc.as_ref();
        let status = match doc {
            None => Some("Pick a drawing".to_string()),
            Some(d) if d.error.is_some() => d.error.clone(),
            Some(d) if !has_drawing && d.loading.is_some() => Some("Opening…".into()),
            Some(d) if !d.path.exists() => Some("This file is gone".into()),
            Some(_) if blank => Some("This drawing is empty".into()),
            _ => None,
        };
        let action = |id: &'static str, icon: IconName, label: &'static str| {
            h_flex()
                .id(id)
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(Icon::new(icon).xsmall())
                .child(label)
        };
        let bar = || {
            h_flex()
                .absolute()
                .gap_3()
                .px_2p5()
                .py_1()
                .rounded(px(8.))
                .bg(theme.background.opacity(0.92))
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .opacity(0.)
                .group_hover(GROUP, |s| s.opacity(1.))
        };
        let top = has_drawing.then(|| {
            let reveal = doc.map(|d| d.path.clone()).unwrap_or_default();
            let full = prefs::get(cx).excalidraw_full;
            bar()
                .top(px(10.))
                .right(px(12.))
                .child(
                    action(
                        "ex-full",
                        if full {
                            IconName::Minimize2
                        } else {
                            IconName::Maximize2
                        },
                        if full {
                            "Exit full width"
                        } else {
                            "Full width"
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_full(cx))),
                )
                .child(
                    action("ex-theme", IconName::SunMoon, "Theme").on_click(cx.listener(
                        |this, e: &ClickEvent, window, cx| this.open_theme_menu(e, window, cx),
                    )),
                )
                .child(
                    action("ex-download", IconName::Download, "Download").on_click(cx.listener(
                        |this, e: &ClickEvent, window, cx| this.open_download_menu(e, window, cx),
                    )),
                )
                .child(
                    action("ex-reveal", IconName::FolderOpen, SHOW_IN_FOLDER)
                        .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
        });
        let bottom = has_drawing.then(|| {
            bar()
                .bottom(px(10.))
                .right(px(12.))
                .child(
                    action("ex-zoom-out", IconName::Minus, "").on_click(
                        cx.listener(|this, _, _, cx| this.zoom_by(1. / ZOOM_STEP, None, cx)),
                    ),
                )
                .child(
                    div()
                        .id("ex-zoom-reset")
                        .min_w(px(36.))
                        .text_center()
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme.foreground))
                        .child(format!("{}%", (zoom * 100.).round()))
                        .on_click(cx.listener(|this, _, _, cx| this.zoom_to(1., cx))),
                )
                .child(
                    action("ex-zoom-in", IconName::Plus, "")
                        .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, None, cx))),
                )
                .child(
                    action("ex-fit", IconName::Scan, "Fit")
                        .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
                )
        });
        div()
            .id("ex-canvas")
            .group(GROUP)
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_2xl()
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .when(self.drag.is_some(), |d| d.cursor(CursorStyle::ClosedHand))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = None;
                    cx.notify();
                }),
            )
            .child(self.render_canvas(theme, cx))
            .children(status.map(|text| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_8()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(text)
            }))
            .children(top)
            .children(bottom)
            .children(self.menu.as_ref().map(|m| m.render()))
            .into_any_element()
    }
}

impl Render for ExcalidrawView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // The app's appearance may have changed under a "Match app" drawing.
        if self.doc.as_ref().is_some_and(|d| d.dark != self.dark(cx)) {
            self.redraw_for_theme(cx);
        }
        let p = prefs::get(cx);
        let empty = p.excalidraw_folders.is_empty() && p.excalidraw_files.is_empty();
        let body = if empty && self.doc.is_none() {
            div()
                .size_full()
                .rounded_2xl()
                .bg(theme.group_box)
                .border_1()
                .border_color(theme.border)
                .child(self.render_empty(&theme, cx))
                .into_any_element()
        } else {
            h_flex()
                .size_full()
                .gap_2()
                .items_stretch()
                .when(!p.excalidraw_full, |d| {
                    d.child(self.render_list(&theme, cx))
                })
                .child(self.render_viewer(&theme, cx))
                .into_any_element()
        };
        div()
            .id("excalidraw")
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_paths(paths.paths().to_vec(), cx)
            }))
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style.opacity(0.85).bg(cx.theme().secondary)
            })
            .child(body)
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn folder_name(path: &Path) -> String {
    if dirs::home_dir().as_deref() == Some(path) {
        return "~".into();
    }
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// `14:05` today, `Nov 8` this year, `Nov 8, 2025` before.
fn short_date(at: SystemTime) -> String {
    let at: DateTime<Local> = at.into();
    let now = Local::now();
    if at.date_naive() == now.date_naive() {
        at.format("%H:%M").to_string()
    } else if at.year() == now.year() {
        at.format("%b %-d").to_string()
    } else {
        at.format("%b %-d, %Y").to_string()
    }
}

/// Drawings in `folders` (searched [`MAX_DEPTH`] deep, hidden and build folders skipped) and
/// the single `files`, newest first within each.
fn scan(folders: &[PathBuf], files: &[PathBuf]) -> Vec<Entry> {
    fn walk(dir: &Path, root: &Path, depth: usize, folder: usize, out: &mut Vec<Entry>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut dirs = Vec::new();
        for item in read.flatten() {
            if out.len() >= MAX_FILES {
                return;
            }
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = item.file_type() else {
                continue;
            };
            let path = item.path();
            if kind.is_dir() {
                if depth < MAX_DEPTH
                    && !matches!(name.as_ref(), "node_modules" | "target" | "Library")
                {
                    dirs.push(path);
                }
            } else if excalidraw::is_drawing(&path) {
                out.push(entry(path, Some(folder), root));
            }
        }
        for d in dirs {
            walk(&d, root, depth + 1, folder, out);
        }
    }
    let mut out = Vec::new();
    for (i, folder) in folders.iter().enumerate() {
        let start = out.len();
        walk(folder, folder, 0, i, &mut out);
        out[start..].sort_by(|a, b| b.modified.cmp(&a.modified));
    }
    let start = out.len();
    for file in files {
        if file.is_file() {
            out.push(entry(file.clone(), None, file.parent().unwrap_or(file)));
        }
    }
    out[start..].sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

fn entry(path: PathBuf, folder: Option<usize>, root: &Path) -> Entry {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sub = match folder {
        Some(_) => path
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        None => root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    Entry {
        modified: modified(&path),
        path,
        name,
        sub,
        folder,
    }
}

/// `path` is in the list: added itself, or inside an added folder.
fn listed(folders: &[PathBuf], files: &[PathBuf], path: &Path) -> bool {
    files.iter().any(|f| f == path) || folders.iter().any(|f| path.starts_with(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let mut cam = Camera {
            x: 100.,
            y: 50.,
            zoom: 1.,
        };
        cam.zoom_at(2., (200., 100.));
        // Scene (300, 150) stays at (200, 100).
        assert_eq!(
            (cam.x + 200. / cam.zoom, cam.y + 100. / cam.zoom),
            (300., 150.)
        );
        cam.zoom_at(1000., (0., 0.));
        assert_eq!(cam.zoom, MAX_ZOOM);
    }

    #[test]
    fn fit_centres_and_caps_at_full_size() {
        let small = excalidraw::Rect {
            x: 0.,
            y: 0.,
            w: 100.,
            h: 50.,
        };
        let cam = Camera::fit(small, 1000., 500.);
        assert_eq!(cam.zoom, 1.);
        assert_eq!((cam.x, cam.y), (-450., -225.));
        let wide = excalidraw::Rect {
            x: 0.,
            y: 0.,
            w: 4000.,
            h: 100.,
        };
        let cam = Camera::fit(wide, 1064., 500.);
        assert!((cam.zoom - 0.25).abs() < 1e-9);
    }

    #[test]
    fn the_view_follows_the_camera_and_display() {
        let mut c = Canvas {
            scale_factor: 2.,
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.))),
            camera: Camera {
                x: 10.,
                y: 20.,
                zoom: 2.,
            },
            ..Canvas::default()
        };
        let v = c.view().unwrap();
        assert_eq!((v.x, v.y, v.w, v.h, v.scale), (10., 20., 200., 150., 4.));
        c.bounds.size.width = px(0.);
        assert!(c.view().is_none());
    }

    #[test]
    fn a_drawing_is_listed_by_its_folder_or_itself() {
        let folders = [PathBuf::from("/d/Downloads")];
        let files = [PathBuf::from("/x/one.excalidraw")];
        assert!(listed(
            &folders,
            &files,
            Path::new("/d/Downloads/sub/a.excalidraw")
        ));
        assert!(listed(&folders, &files, Path::new("/x/one.excalidraw")));
        assert!(!listed(
            &folders,
            &files,
            Path::new("/d/Downloads2/a.excalidraw")
        ));
        assert!(!listed(&[], &[], Path::new("/d/Downloads/a.excalidraw")));
    }

    #[test]
    fn resizing_keeps_the_center_put() {
        let mut c = Canvas {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.))),
            camera: Camera {
                x: 0.,
                y: 0.,
                zoom: 2.,
            },
            ..Canvas::default()
        };
        // Center at scene (100, 75); the canvas widens by 200 px.
        c.resize(Bounds::new(point(px(0.), px(0.)), size(px(600.), px(300.))));
        assert_eq!((c.camera.x, c.camera.y), (-50., 0.));
        assert_eq!(c.camera.x + 300. / 2., 100.);
    }

    #[test]
    fn scans_folders_for_drawings() {
        let dir = std::env::temp_dir().join(format!("buffer-ex-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub/.hidden")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        for f in [
            "a.excalidraw",
            "sub/b.excalidraw",
            "sub/.hidden/c.excalidraw",
            "node_modules/d.excalidraw",
            "e.txt",
        ] {
            std::fs::write(dir.join(f), "{}").unwrap();
        }
        let loose = dir.join("e.txt");
        let entries = scan(std::slice::from_ref(&dir), &[loose]);
        let mut names: Vec<_> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.sub.as_str(), e.folder))
            .collect();
        names.sort();
        let parent = dir.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            names,
            [
                ("a", "", Some(0)),
                ("b", "sub", Some(0)),
                ("e", parent, None)
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
