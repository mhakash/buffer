//! Root view of the main window: title bar, sidebar and the active page.

mod tabs;

use std::{path::PathBuf, time::Duration};

use chrono::Local;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme, TitleBar, WindowExt, h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    sidebar::SidebarHeader,
    v_flex,
};
use gpui_kit::{
    Animation, AnimationExt, AnyView, Context, DragMoveEvent, Entity, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, NavigationDirection, SharedString, SpringAnimation, SpringConfig,
    StyleRefinement, Subscription, Task, Window, assets::IconName, div, ease_out_quint, prelude::*,
    px,
};

use crate::{
    actions::{
        CloseTab, CloseWindow, CopyLink, DuplicateTab, ExportSlides, GoBack, GoForward, NewNote,
        NewTab, NewTask, NewWorkspace, NextTab, OpenNote, Present, PreviousTab, Search, ShowBlocks,
        ShowFocus, ShowLabs, ShowNotes, ShowSettings, ShowTasks, ToggleSidebar, ToggleTimer,
    },
    components::{fx, icon_button, lightbox},
    deeplink::{Link, Route},
    focus::FocusTimer,
    history::{History, Place},
    notes::{IndexChanged, NoteId, NoteStore},
    pages::{
        BlocksPage, CloseSettings, DetailEvent, FocusPage, LabOpened, LabTool, LabsPage,
        NoteSelected, NoteTree, NotesPage, OpenTask, PANEL_MIN_W, Page, ResizeGhost, ResizePanel,
        SearchEvent, SearchPanel, SettingsPage, SettingsSection, TaskDetail, TasksPage, TreeEvent,
    },
    prefs, session,
    slides::view::{PresentEvent, Presenter},
    tasks::TaskStore,
    workspaces,
};

const ROW_H: f32 = crate::pages::TREE_ROW_H;
/// Sidebar width bounds; the user drags the right edge between them.
pub const SIDEBAR_DEFAULT_W: f32 = 224.;
const SIDEBAR_MIN_W: f32 = 180.;
const SIDEBAR_MAX_W: f32 = 420.;
/// Sidebar's left margin (`ml_2`).
const SIDEBAR_MARGIN: f32 = 8.;
/// The list keeps at least this much room before the detail panel floats over it instead.
const MIN_CONTENT_W: f32 = 480.;
/// Right/bottom margin around the detail panel (`mr_3`).
const EDGE: f32 = 12.;
/// Critically damped (no overshoot), ~250 ms: the dim behind dialogs fades in and out.
const SCRIM_SPRING: SpringConfig = SpringConfig::new(300., 34.6, 1.);
/// Settings modal size bounds and the window margin it keeps.
const SETTINGS_MAX_W: f32 = 1040.;
const SETTINGS_MAX_H: f32 = 760.;
const SETTINGS_MARGIN: f32 = 48.;
/// Search panel size bounds; it sits this share of the window height from the top.
const SEARCH_MAX_W: f32 = 960.;
const SEARCH_MAX_H: f32 = 620.;
const SEARCH_TOP: f32 = 0.1;

pub struct Workspace {
    focus_handle: FocusHandle,
    active: Page,
    store: Entity<TaskStore>,
    timer: Entity<FocusTimer>,
    tasks: Entity<TasksPage>,
    focus: Entity<FocusPage>,
    notes: Entity<NotesPage>,
    tree: Entity<NoteTree>,
    blocks: Entity<BlocksPage>,
    labs: Entity<LabsPage>,
    settings: Entity<SettingsPage>,
    /// Settings shows as a modal over the page.
    settings_open: bool,
    /// Search (⌘P) shows as a modal over the page.
    search: Entity<SearchPanel>,
    search_open: bool,
    /// A note being presented as slides, over everything.
    presenter: Option<(Entity<Presenter>, Subscription)>,
    detail: Entity<TaskDetail>,
    /// Root of the workspace the stores were loaded from.
    root: PathBuf,
    /// Its registry id: the key of its saved view in the session.
    workspace_id: workspaces::Id,
    _clock: Task<()>,
    /// Records the window frame and saves the session (bounds, quit, window close).
    _session: Vec<Subscription>,
    _registry: Subscription,
    /// Coming back to the app picks up block types changed on disk meanwhile.
    _activation: Subscription,
    _subscriptions: Vec<Subscription>,
    /// The active tab's places, for back / forward (⌘[ ⌘]).
    history: History<Place>,
    /// Open tabs; the active one's slot is stale (its place and history are live here).
    tabs: Vec<tabs::Tab>,
    active_tab: usize,
    /// The tab strip's horizontal scroll (it scrolls once tabs reach their minimum width).
    tab_scroll: gpui_kit::ScrollHandle,
    /// Tab being dragged to a new position, drawn faded.
    dragging_tab: Option<u64>,
    /// Going back or forward: the changes it makes aren't new places.
    revisiting: bool,
}

/// Everything that belongs to one workspace; rebuilt when the active workspace changes.
struct Content {
    store: Entity<TaskStore>,
    timer: Entity<FocusTimer>,
    tasks: Entity<TasksPage>,
    focus: Entity<FocusPage>,
    notes: Entity<NotesPage>,
    tree: Entity<NoteTree>,
    blocks: Entity<BlocksPage>,
    labs: Entity<LabsPage>,
    settings: Entity<SettingsPage>,
    search: Entity<SearchPanel>,
    detail: Entity<TaskDetail>,
    subscriptions: Vec<Subscription>,
}

impl Content {
    fn load(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        crate::blocks::load(cx);
        let store = cx.new(TaskStore::load);
        let timer = cx.new(FocusTimer::load);
        let tasks = cx.new(|cx| TasksPage::new(store.clone(), window, cx));
        let focus = cx.new(|cx| FocusPage::new(timer.clone(), store.clone(), cx));
        let notes = cx.new(|cx| NotesPage::new(store.clone(), window, cx));
        let tree = cx.new(|cx| NoteTree::new(&notes, cx));
        let blocks = cx.new(|cx| BlocksPage::new(window, cx));
        let labs = cx.new(|cx| LabsPage::new(window, cx));
        let settings = cx.new(|cx| SettingsPage::new(store.clone(), window, cx));
        let note_store = notes.read(cx).store();
        let detail = cx.new(|cx| TaskDetail::new(store.clone(), note_store.clone(), window, cx));
        let search = cx.new(|cx| SearchPanel::new(note_store.clone(), store.clone(), window, cx));
        let subscriptions = vec![
            // Tab titles show note titles.
            cx.subscribe(&note_store, |this, _, _: &IndexChanged, cx| {
                if this.tabs.len() > 1 {
                    cx.notify();
                }
            }),
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&timer, |_, _, cx| cx.notify()),
            cx.subscribe_in(&tasks, window, |this, _, e: &OpenTask, window, cx| {
                this.open_task(e.0, window, cx)
            }),
            cx.subscribe_in(&focus, window, |this, _, e: &OpenTask, window, cx| {
                this.open_task(e.0, window, cx)
            }),
            cx.subscribe_in(&notes, window, |this, _, e: &OpenTask, window, cx| {
                this.open_task(e.0, window, cx)
            }),
            cx.subscribe(&notes, |this, _, _: &NoteSelected, cx| this.track(cx)),
            cx.subscribe(&labs, |this, _, _: &LabOpened, cx| this.track(cx)),
            cx.subscribe_in(
                &tree,
                window,
                |this, _, e: &TreeEvent, window, cx| match e {
                    TreeEvent::Open(id) => {
                        let id = *id;
                        this.navigate(Page::Notes, window, cx);
                        this.notes.update(cx, |n, cx| n.select(id, window, cx));
                    }
                    TreeEvent::OpenInNewTab(id) => {
                        let place = Place {
                            note: Some(*id),
                            ..Place::page(Page::Notes)
                        };
                        this.open_tab(place, History::default(), window, cx);
                    }
                    TreeEvent::Create(parent) => {
                        let parent = *parent;
                        this.navigate(Page::Notes, window, cx);
                        this.notes.update(cx, |n, cx| n.create(parent, window, cx));
                    }
                },
            ),
            cx.subscribe(&detail, |this, _, event: &DetailEvent, cx| match event {
                DetailEvent::Close => {
                    this.tasks.update(cx, |t, cx| t.set_selected(None, cx));
                    this.track(cx);
                    cx.notify();
                }
                DetailEvent::Layout => cx.notify(),
            }),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, _: &CloseSettings, window, cx| this.close_settings(window, cx),
            ),
            cx.subscribe_in(&search, window, |this, _, e: &SearchEvent, window, cx| {
                this.on_search(e, window, cx)
            }),
        ];
        Self {
            store,
            timer,
            tasks,
            focus,
            notes,
            tree,
            blocks,
            labs,
            settings,
            search,
            detail,
            subscriptions,
        }
    }
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let content = Content::load(window, cx);
        let page = session::get(cx).page.unwrap_or(Page::Tasks);
        // Focusing during window construction is dropped; wait until the window exists.
        cx.defer_in(window, move |this, window, cx| {
            this.restore(page, window, cx)
        });
        #[cfg(windows)]
        watch_title_bar(window, cx);
        // Keeps the title-bar clock and greeting current.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let tick = this.update(cx, |this, cx| {
                    crate::blocks::reload_if_changed(cx);
                    this.save_session(cx);
                    cx.notify();
                });
                if tick.is_err() {
                    break;
                }
            }
        });
        cx.set_global(fx::WindowActive(window.is_window_active()));
        cx.set_global(crate::mcp::Target {
            workspace: cx.weak_entity(),
            window: window.window_handle(),
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            cx.set_global(fx::WindowActive(active));
            // Starts or stops ambient motion everywhere, cached views included.
            window.refresh();
            if active {
                crate::blocks::reload_if_changed(cx);
            } else {
                this.save_session(cx);
            }
        });
        let session = vec![
            cx.observe_window_bounds(window, |_, window, cx| {
                if let Some(frame) = session::frame(window, cx) {
                    session::update(cx, |s| s.window = Some(frame));
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.labs.update(cx, |labs, cx| labs.flush(cx));
                this.save_session(cx);
                async {}
            }),
            cx.on_release(|this, cx| this.save_session(cx)),
        ];
        let registry = cx.observe_global_in::<workspaces::Registry>(window, |this, window, cx| {
            this.follow_registry(window, cx)
        });

        Self {
            focus_handle: cx.focus_handle(),
            active: page,
            root: workspaces::get(cx).active().root(),
            workspace_id: workspaces::get(cx).active().id,
            store: content.store,
            timer: content.timer,
            tasks: content.tasks,
            focus: content.focus,
            notes: content.notes,
            tree: content.tree,
            blocks: content.blocks,
            labs: content.labs,
            settings: content.settings,
            settings_open: false,
            search: content.search,
            search_open: false,
            presenter: None,
            detail: content.detail,
            _clock: clock,
            _session: session,
            _registry: registry,
            _activation: activation,
            _subscriptions: content.subscriptions,
            history: History::default(),
            tabs: vec![tabs::Tab::new(Place::page(page))],
            active_tab: 0,
            tab_scroll: gpui_kit::ScrollHandle::new(),
            dragging_tab: None,
            revisiting: false,
        }
    }

    fn set_content(&mut self, content: Content) {
        self.store = content.store;
        self.timer = content.timer;
        self.tasks = content.tasks;
        self.focus = content.focus;
        self.notes = content.notes;
        self.tree = content.tree;
        self.blocks = content.blocks;
        self.labs = content.labs;
        self.settings = content.settings;
        self.search = content.search;
        self.search_open = false;
        self.presenter = None;
        self.detail = content.detail;
        self._subscriptions = content.subscriptions;
        // Its places belong to the old workspace.
        self.history = History::default();
        self.tabs = vec![tabs::Tab::new(Place::page(self.active))];
        self.active_tab = 0;
    }

    /// Loads the active workspace if it isn't the one shown.
    fn follow_registry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = workspaces::get(cx).active().root();
        if root != self.root {
            // Keep where the old workspace was before its pages go.
            self.save_session(cx);
            self.root = root;
            self.workspace_id = workspaces::get(cx).active().id;
            self.reload(window, cx);
        }
    }

    /// The active workspace changed: drop every store and page and load them from the new root.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Switching from Settings keeps it open on the same section.
        let settings = self.settings_open.then(|| self.settings.read(cx).section());
        let content = Content::load(window, cx);
        self.set_content(content);
        self.restore(self.active, window, cx);
        if let Some(section) = settings {
            self.open_settings(Some(section), window, cx);
        }
    }

    /// What this workspace shows now, for the session.
    fn view_state(&self, cx: &gpui_kit::App) -> session::View {
        let (task_tab, task_filter) = self.tasks.read(cx).view_state();
        let detail = self.detail.read(cx);
        session::View {
            task: detail.task_id(),
            task_full_page: detail.is_full_page(),
            task_tab,
            task_filter,
            note: self.notes.read(cx).selected(),
            expanded: self.tree.read(cx).expanded(),
            block: self.blocks.read(cx).selected(),
            lab: self.labs.read(cx).selected().map(|t| t.key().to_string()),
            tabs: self.tab_places(cx),
            active_tab: self.active_tab,
        }
    }

    /// Records the page and this workspace's view, then writes the session if it changed.
    fn save_session(&self, cx: &mut gpui_kit::App) {
        let view = self.view_state(cx);
        let (id, page) = (self.workspace_id, self.active);
        let known: Vec<workspaces::Id> =
            workspaces::get(cx).entries().iter().map(|e| e.id).collect();
        session::update(cx, |s| {
            s.page = Some(page);
            s.workspaces.insert(id, view);
            s.workspaces.retain(|id, _| known.contains(id));
        });
        session::flush(cx);
    }

    /// Puts the pages back where this workspace was left (saved session), then shows `page`.
    fn restore(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let view = session::get(cx)
            .workspaces
            .get(&self.workspace_id)
            .cloned()
            .unwrap_or_default();
        self.tasks
            .update(cx, |t, cx| t.restore(view.task_tab, view.task_filter, cx));
        if let Some(id) = view.note
            && self.notes.read(cx).store().read(cx).exists(id)
        {
            self.notes.update(cx, |n, cx| n.select(id, window, cx));
        }
        self.tree
            .update(cx, |t, cx| t.restore_expanded(&view.expanded, cx));
        if let Some(name) = &view.block {
            self.blocks.update(cx, |b, cx| b.restore(name, window, cx));
        }
        let tool = view.lab.as_deref().and_then(LabTool::named);
        self.labs.update(cx, |l, cx| l.restore(tool, cx));
        // Focuses the page; it also closes a full-page task, so the task opens after.
        self.navigate(page, window, cx);
        if let Some(id) = view.task
            && self.store.read(cx).task(id).is_some()
        {
            self.detail.update(cx, |d, cx| d.open(id, window, cx));
            self.tasks.update(cx, |t, cx| t.set_selected(Some(id), cx));
            if view.task_full_page && page.shows_task_detail() {
                self.detail.update(cx, |d, cx| d.set_full_page(true, cx));
                // The composer is covered: keep focus on something rendered.
                self.focus_handle.focus(window, cx);
            }
        }
        self.restore_tabs(&view.tabs, view.active_tab);
        self.track(cx);
        cx.notify();
    }

    /// The place shown now.
    fn place(&self, cx: &gpui_kit::App) -> Place {
        Place {
            page: self.active,
            note: (self.active == Page::Notes)
                .then(|| self.notes.read(cx).selected())
                .flatten(),
            task: self
                .active
                .shows_task_detail()
                .then(|| self.detail.read(cx).task_id())
                .flatten(),
            lab: (self.active == Page::Labs)
                .then(|| self.labs.read(cx).selected())
                .flatten(),
        }
    }

    /// The place may have changed: record it once the current changes settle (opening a note
    /// from a task switches page, then note), so one jump is one step back.
    fn track(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                if !this.revisiting {
                    let place = this.place(cx);
                    this.history.visit(place);
                    cx.notify();
                }
            })
            .ok();
        });
    }

    /// Back (or forward) to the last place that still exists.
    fn go(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let notes = self.notes.read(cx).store().read(cx);
        let tasks = self.store.read(cx);
        let exists = |p: &Place| {
            p.note.is_none_or(|id| notes.exists(id))
                && p.task.is_none_or(|id| tasks.task(id).is_some())
        };
        let place = if back {
            self.history.back(exists)
        } else {
            self.history.forward(exists)
        };
        if let Some(place) = place {
            self.show_place(place, window, cx);
        }
    }

    /// Shows `place` (back / forward, switching tab) without recording it as a new place.
    fn show_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.revisiting = true;
        self.navigate(place.page, window, cx);
        if let Some(id) = place.note {
            self.notes.update(cx, |n, cx| n.revisit(id, window, cx));
        }
        if place.page == Page::Labs {
            self.labs.update(cx, |l, cx| l.open(place.lab, window, cx));
        }
        match place.task {
            Some(id) => self.open_task(id, window, cx),
            None if place.page.shows_task_detail() && self.detail.read(cx).task_id().is_some() => {
                self.detail.update(cx, |d, cx| d.close(cx))
            }
            None => {}
        }
        // After the changes' own `track`s (queued first).
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                this.revisiting = false;
                let place = this.place(cx);
                this.history.arrive(place);
                cx.notify();
            })
            .ok();
        });
    }

    /// Follows a `buffer://` link (switching workspace first). `false`, changing nothing, when
    /// it names a workspace, note, task or block that doesn't exist.
    pub fn open_link(&mut self, link: Link, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(id) = link.workspace
            && id != self.workspace_id
        {
            if !workspaces::get(cx).entries().iter().any(|w| w.id == id) {
                return false;
            }
            // Check the route against the target workspace only once it's loaded.
            workspaces::switch(id, cx);
            self.follow_registry(window, cx);
        }
        let valid = match &link.route {
            Route::Note { id, .. } => self.notes.read(cx).store().read(cx).exists(*id),
            Route::Task(id) => self.store.read(cx).task(*id).is_some(),
            Route::Block(name) => crate::blocks::find(name, cx).is_some(),
            Route::Page(_) | Route::Lab(_) | Route::Settings(_) | Route::Search(_) => true,
        };
        if !valid {
            return false;
        }
        match link.route {
            Route::Page(page) => self.show_page(page, window, cx),
            Route::Lab(tool) => {
                self.navigate(Page::Labs, window, cx);
                self.labs.update(cx, |l, cx| l.open(Some(tool), window, cx));
            }
            Route::Note { id, section } => {
                self.navigate(Page::Notes, window, cx);
                self.notes
                    .update(cx, |n, cx| n.open_at(id, section, window, cx));
            }
            Route::Task(id) => self.open_task(id, window, cx),
            Route::Block(name) => {
                self.navigate(Page::Blocks, window, cx);
                self.blocks.update(cx, |b, cx| b.restore(&name, window, cx));
                self.track(cx);
            }
            Route::Settings(section) => self.open_settings(section, window, cx),
            Route::Search(query) => {
                self.open_search(window, cx);
                self.search
                    .update(cx, |s, cx| s.set_query(&query, window, cx));
            }
        }
        cx.notify();
        true
    }

    /// A link to what the window shows now (⌘L): Settings or search if open, else the open
    /// note, task or block type, else the page.
    fn link_here(&self, cx: &gpui_kit::App) -> Link {
        let route = if self.settings_open {
            Route::Settings(Some(self.settings.read(cx).section()))
        } else if self.active == Page::Blocks
            && let Some(name) = self.blocks.read(cx).selected()
        {
            Route::Block(name)
        } else {
            Link::of_place(self.place(cx))
        };
        Link::here(route, cx)
    }

    /// The stores pages edit, for MCP tool calls.
    pub fn stores(&self, cx: &gpui_kit::App) -> (Entity<TaskStore>, Entity<NoteStore>) {
        (self.store.clone(), self.notes.read(cx).store())
    }

    pub fn show_note(&mut self, id: NoteId, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Page::Notes, window, cx);
        self.notes.update(cx, |n, cx| n.select(id, window, cx));
    }

    pub fn show_task(&mut self, id: crate::tasks::Id, window: &mut Window, cx: &mut Context<Self>) {
        self.open_task(id, window, cx);
    }

    fn open_task(&mut self, id: crate::tasks::Id, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active.shows_task_detail() {
            self.navigate(Page::Tasks, window, cx);
        }
        self.detail.update(cx, |d, cx| d.open(id, window, cx));
        self.tasks.update(cx, |t, cx| t.set_selected(Some(id), cx));
        self.track(cx);
        cx.notify();
    }

    fn open_settings(
        &mut self,
        section: Option<SettingsSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_open = true;
        if let Some(section) = section {
            self.settings.update(cx, |s, cx| s.show(section, cx));
        }
        // Off the page underneath, so typing doesn't land in it.
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.search_open = true;
        self.search.update(cx, |s, cx| s.open(window, cx));
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_open {
            self.search_open = false;
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    fn on_search(&mut self, event: &SearchEvent, window: &mut Window, cx: &mut Context<Self>) {
        let SearchEvent::Open {
            source,
            section,
            new_tab,
        } = event
        else {
            self.close_search(window, cx);
            return;
        };
        self.search_open = false;
        // Off the search field, which is no longer drawn: opening a task on a page that shows
        // it moves focus nowhere, and with it focused nothing dispatches (⌘P included).
        self.focus_page(window, cx);
        let place = match *source {
            crate::search::Source::Note(id) => Place {
                note: Some(id),
                ..Place::page(Page::Notes)
            },
            crate::search::Source::Task(id) => Place {
                task: Some(id),
                ..Place::page(Page::Tasks)
            },
            crate::search::Source::Lab(tool) => Place {
                lab: Some(tool),
                ..Place::page(Page::Labs)
            },
        };
        if *new_tab {
            self.open_tab(place, History::default(), window, cx);
            return;
        }
        match *source {
            crate::search::Source::Note(id) => {
                self.navigate(Page::Notes, window, cx);
                let section = section.clone();
                self.notes
                    .update(cx, |n, cx| n.open_at(id, section, window, cx));
            }
            crate::search::Source::Task(id) => self.open_task(id, window, cx),
            crate::search::Source::Lab(tool) => {
                self.navigate(Page::Labs, window, cx);
                self.labs.update(cx, |l, cx| l.open(Some(tool), window, cx));
            }
        }
        cx.notify();
    }

    /// A page picked from the sidebar, a shortcut or a link: Labs shows its catalog.
    fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(page, window, cx);
        if page == Page::Labs {
            self.labs.update(cx, |l, cx| l.open(None, window, cx));
        }
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.search_open = false;
        if self.active == Page::Labs && page != Page::Labs {
            self.labs.update(cx, |labs, cx| labs.flush(cx));
        }
        self.active = page;
        self.tree
            .update(cx, |t, cx| t.set_active(page == Page::Notes, cx));
        // A task open as a full page covers the page; leaving it closes the task.
        if self.detail.read(cx).is_full_page() {
            self.detail.update(cx, |d, cx| {
                d.set_full_page(false, cx);
                d.close(cx);
            });
        }
        if page == Page::Notes {
            self.notes
                .update(cx, |notes, cx| notes.refresh_references(cx));
        }
        self.focus_page(window, cx);
        self.track(cx);
        cx.notify();
    }

    /// Exports note `id` (or the open note, on the Notes page) as a PDF document or its slides
    /// as a file.
    fn export_slides(
        &mut self,
        action: &ExportSlides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = match action.id {
            Some(id) => id,
            None if self.active == Page::Notes => match self.notes.read(cx).selected() {
                Some(id) => id,
                None => return,
            },
            None => return,
        };
        let store = self.notes.read(cx).store();
        if !store.read(cx).exists(id) {
            return;
        }
        let format = match (action.document, action.pptx) {
            (true, _) => crate::slides::export::Format::Document,
            (false, true) => crate::slides::export::Format::Pptx,
            (false, false) => crate::slides::export::Format::Pdf,
        };
        crate::slides::export::export(id, &store, format, window, cx);
    }

    /// Presents note `id` (or the open note on the Notes page) as slides.
    fn present(&mut self, id: Option<NoteId>, window: &mut Window, cx: &mut Context<Self>) {
        let id = match id {
            Some(id) => id,
            None if self.active == Page::Notes => match self.notes.read(cx).selected() {
                Some(id) => id,
                None => return,
            },
            None => return,
        };
        let store = self.notes.read(cx).store();
        if !store.read(cx).exists(id) {
            return;
        }
        // The store holds only the open note's text: open it first.
        if self.active != Page::Notes || self.notes.read(cx).selected() != Some(id) {
            self.navigate(Page::Notes, window, cx);
            self.notes
                .update(cx, |n, cx| n.open_at(id, None, window, cx));
        }
        self.settings_open = false;
        self.search_open = false;
        let presenter = cx.new(|cx| Presenter::new(id, store, window, cx));
        let subscription = cx.subscribe_in(
            &presenter,
            window,
            |this, _, event: &PresentEvent, window, cx| match event {
                PresentEvent::Close => {
                    this.presenter = None;
                    this.focus_page(window, cx);
                    cx.notify();
                }
            },
        );
        self.presenter = Some((presenter, subscription));
        cx.notify();
    }

    /// Focuses the active page's main input (or the workspace, so actions keep dispatching).
    fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active {
            Page::Tasks => self
                .tasks
                .update(cx, |tasks, cx| tasks.focus_composer(window, cx)),
            Page::Notes => self.notes.update(cx, |notes, cx| notes.focus(window, cx)),
            Page::Blocks => self
                .blocks
                .update(cx, |blocks, cx| blocks.focus(window, cx)),
            Page::Labs => self.labs.update(cx, |labs, cx| labs.focus(window, cx)),
            Page::Focus => self.focus_handle.focus(window, cx),
        }
    }

    fn active_view(&self) -> AnyView {
        match self.active {
            Page::Tasks => self.tasks.clone().into(),
            Page::Focus => self.focus.clone().into(),
            Page::Notes => self.notes.clone().into(),
            Page::Blocks => self.blocks.clone().into(),
            Page::Labs => self.labs.clone().into(),
        }
    }

    fn render_title_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Local::now();
        let hidden = prefs::get(cx).sidebar_hidden;
        TitleBar::new()
            .bg(theme.transparent)
            .border_b_0()
            .child(
                h_flex()
                    .gap_0p5()
                    .child(title_control(
                        icon_button(
                            "toggle-sidebar",
                            if hidden {
                                IconName::PanelLeftOpen
                            } else {
                                IconName::PanelLeftClose
                            },
                            theme.muted_foreground,
                            if hidden {
                                crate::actions::keys("Show sidebar (⌘\\)")
                            } else {
                                crate::actions::keys("Hide sidebar (⌘\\)")
                            },
                        )
                        .xsmall()
                        .on_click(|_, _, cx| toggle_sidebar(cx)),
                    ))
                    // Zero basis: the kit's bar sizes itself from its content's widths, so without
                    // it the tabs would push the date off the window.
                    .w_0()
                    .flex_1()
                    .min_w_0()
                    .child(title_control(self.history_button(true, theme, cx)))
                    .child(title_control(self.history_button(false, theme, cx)))
                    .child(self.render_tabs(theme, cx)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .pl_4()
                    .pr_4()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(now.format("%A, %B %-d").to_string())
                    .child(div().size_1().rounded_full().bg(theme.muted_foreground))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child(prefs::fmt_time(cx, now)),
                    ),
            )
    }

    /// Back or forward arrow; faint when there's nowhere to go.
    fn history_button(
        &self,
        back: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let enabled = if back {
            self.history.can_go_back()
        } else {
            self.history.can_go_forward()
        };
        let (id, icon, tooltip) = if back {
            (
                "go-back",
                IconName::ChevronLeft,
                crate::actions::keys("Back (⌘[)"),
            )
        } else {
            (
                "go-forward",
                IconName::ChevronRight,
                crate::actions::keys("Forward (⌘])"),
            )
        };
        icon_button(id, icon, theme.muted_foreground, tooltip)
            .xsmall()
            .when(!enabled, |b| b.opacity(0.35))
            .on_click(cx.listener(move |this, _, window, cx| this.go(back, window, cx)))
    }

    /// Notion-style workspace switcher: logo, workspace name, menu on click.
    fn render_switcher(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(20.))
            .child(fx::logo(16., theme.foreground));
        let name = workspaces::get(cx).active().name.clone();
        let mut header = SidebarHeader::new();
        header.interactivity().element_id = Some("workspace-switcher".into());
        header
            .group("workspace-switcher")
            .h(px(ROW_H))
            .gap_2()
            .px_1p5()
            .rounded_md()
            .cursor_pointer()
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .opacity(0.)
                    .group_hover("workspace-switcher", |s| s.opacity(1.))
                    .child(
                        Icon::new(IconName::ChevronsUpDown)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .dropdown_menu(|mut menu, _, cx| {
                let registry = workspaces::get(cx);
                let active = registry.active().id;
                for entry in registry.entries().to_vec() {
                    let id = entry.id;
                    menu = menu.item(
                        PopupMenuItem::new(entry.name)
                            .checked(id == active)
                            .on_click(move |_, _, cx| workspaces::switch(id, cx)),
                    );
                }
                menu.separator()
                    .menu_with_icon("New workspace…", IconName::Plus, Box::new(NewWorkspace))
                    .item(
                        PopupMenuItem::new("Open folder…")
                            .icon(IconName::FolderOpen)
                            .on_click(|_, _, cx| workspaces::prompt_open_folder(cx)),
                    )
                    .min_w(px(220.))
            })
    }

    /// One sidebar row per page: icon, label, then a count, the running timer, or (on hover)
    /// the shortcut.
    fn render_nav_item(
        &self,
        page: Page,
        theme: &Theme,
        ambient: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let active = page == self.active;
        let suffix: Option<gpui_kit::AnyElement> = match page {
            Page::Tasks => {
                let open = self.store.read(cx).open_count();
                (open > 0).then(|| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(open.to_string())
                        .into_any_element()
                })
            }
            Page::Focus => {
                let timer = self.timer.read(cx);
                let running = timer.is_running();
                timer.is_active().then(|| {
                    let dot = div().size_1p5().rounded_full().bg(theme.ring);
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.ring)
                        .child(fx::pulse(dot, "timer-dot", ambient && running, 0.25))
                        .child(timer.clock())
                        .into_any_element()
                })
            }
            _ => None,
        };
        nav_row(
            page.label(),
            page.icon(),
            page.shortcut(),
            active,
            suffix,
            theme,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.show_page(page, window, cx)))
        .into_any_element()
    }

    fn render_sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let ambient = fx::ambient(cx);
        let mut main = vec![
            nav_row(
                "Search",
                IconName::Search,
                crate::actions::keys("⌘P"),
                self.search_open,
                None,
                theme,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)))
            .into_any_element(),
        ];
        for page in Page::MAIN {
            main.push(self.render_nav_item(page, theme, ambient, cx));
        }
        let mut footer = Vec::new();
        for page in Page::FOOTER {
            footer.push(self.render_nav_item(page, theme, ambient, cx));
        }
        footer.push(
            nav_row(
                "Settings",
                IconName::Settings,
                crate::actions::keys("⌘,"),
                self.settings_open,
                None,
                theme,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(None, window, cx)))
            .into_any_element(),
        );

        v_flex()
            .relative()
            .flex_none()
            .w(px(sidebar_width(cx)))
            .ml_2()
            .mb_2()
            .p_1p5()
            .gap_0p5()
            .rounded_xl()
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.border)
            .child(self.render_switcher(theme, cx))
            .child(div().h_2())
            .children(main)
            .child(div().h_3())
            .child(div().flex_1().min_h_0().child(self.tree.clone()))
            .child(div().h_px().mx_1p5().my_1().bg(theme.border))
            .children(footer)
            // Drag the right edge to resize; straddles the border so it doesn't cover the
            // tree's hover actions.
            .child(
                div()
                    .id("sidebar-resize")
                    .group("sidebar-resize")
                    .absolute()
                    .top_3()
                    .bottom_3()
                    .right(px(-5.))
                    .w(px(8.))
                    .flex()
                    .justify_center()
                    .cursor_col_resize()
                    .child(
                        div()
                            .w(px(2.))
                            .h_full()
                            .rounded_full()
                            .bg(theme.ring.opacity(0.35))
                            .opacity(0.)
                            .group_hover("sidebar-resize", |s| s.opacity(1.)),
                    )
                    .on_drag(ResizeSidebar, |_, _, _, cx| cx.new(|_| ResizeGhost)),
            )
    }
}

/// A sidebar row: icon, label, then `suffix` or (on hover) the shortcut.
fn nav_row(
    label: &'static str,
    icon: IconName,
    shortcut: &'static str,
    active: bool,
    suffix: Option<gpui_kit::AnyElement>,
    theme: &Theme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let group = SharedString::from(format!("nav-{label}"));
    let shortcut = suffix.is_none().then(|| {
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .child(shortcut)
    });
    h_flex()
        .id(group.clone())
        .group(group)
        .h(px(ROW_H))
        .flex_none()
        .gap_2()
        .px_1p5()
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .when(!active, |this| {
            this.text_color(theme.sidebar_foreground)
                .hover(|s| s.bg(theme.secondary))
        })
        .when(active, |this| {
            this.bg(theme.secondary_active)
                .text_color(theme.foreground)
                .font_weight(FontWeight::MEDIUM)
        })
        .child(
            div()
                .flex_none()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).small().text_color(if active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })),
        )
        .child(div().flex_1().child(label))
        .children(suffix)
        .children(shortcut)
}

/// Drag payload of the sidebar's resize edge; `Workspace` tracks the move.
#[derive(Clone)]
struct ResizeSidebar;

/// Windows: pauses ambient motion while the pointer is over the title bar
/// ([`fx::TitleBarHovered`]). GPUI answers the OS caption hit test only between frames, so a
/// looping redraw makes the window buttons, drag and double-click miss. Reads the OS cursor
/// rather than GPUI hover: when the hit test starts succeeding, the pointer moves from the client
/// area to the caption and GPUI reports it as leaving the window, which would flip-flop.
#[cfg(windows)]
fn watch_title_bar(window: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(window, async move |this, cx| {
        // Until the window closes. An update can also fail while the window is mid-frame (GPUI
        // runs tasks from a nested message loop then): that's just a skipped tick.
        while this.upgrade().is_some() {
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            let _ = cx.update(|window, cx| {
                let over = window.is_window_active() && pointer_over_title_bar(window);
                if cx.try_global::<fx::TitleBarHovered>().map(|h| h.0) != Some(over) {
                    cx.set_global(fx::TitleBarHovered(over));
                    // Starts or stops ambient motion everywhere, cached views included.
                    window.refresh();
                }
            });
        }
    })
    .detach();
}

/// The OS cursor is within the title bar strip (plus a little slack) of this window.
#[cfg(windows)]
fn pointer_over_title_bar(window: &Window) -> bool {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out pointer.
    if unsafe { GetCursorPos(&mut cursor) } == 0 {
        return false;
    }
    // GPUI's bounds are the client area (the whole window here) in logical screen pixels.
    let scale = window.scale_factor();
    let bounds = window.bounds();
    let (x, y) = (cursor.x as f32 / scale, cursor.y as f32 / scale);
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    let band = f32::from(gpui_kit::component::TITLE_BAR_HEIGHT) + 6.;
    x >= left && x < left + f32::from(bounds.size.width) && y >= top - 6. && y < top + band
}

/// Wraps a control placed in the title bar so presses on it are its own. The kit's bar is a
/// window drag area, and on Windows GPUI reports the whole bar as caption to the OS, controls
/// on it included: a press would start moving the window and its release never arrive, so the
/// control's click is lost. An occluding wrapper hides the drag area beneath it.
pub(crate) fn title_control(control: impl IntoElement) -> gpui_kit::Div {
    div().flex_none().occlude().child(control)
}

fn toggle_sidebar(cx: &mut gpui_kit::App) {
    prefs::update(cx, |p| p.sidebar_hidden = !p.sidebar_hidden);
}

fn sidebar_width(cx: &gpui_kit::App) -> f32 {
    prefs::get(cx)
        .sidebar_width
        .clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W)
}

/// Room the sidebar takes from the content (margin + width; 0 when hidden).
fn sidebar_space(cx: &gpui_kit::App) -> f32 {
    if prefs::get(cx).sidebar_hidden {
        0.
    } else {
        SIDEBAR_MARGIN + sidebar_width(cx)
    }
}

/// Window root: the background, the cached `Workspace` view and the dialog scrim.
pub struct Shell {
    workspace: Entity<Workspace>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            workspace: cx.new(|cx| Workspace::new(window, cx)),
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // Kit dialog state isn't a view `Workspace` observes, so the dim layer lives here (the
        // kit `Root` re-renders this view when a dialog opens or closes).
        let dialog_open = window.has_active_dialog(cx);
        let layer = || StyleRefinement::default().absolute().inset_0().size_full();
        div()
            .relative()
            .size_full()
            .bg(theme.background)
            .child(self.workspace.clone().cached(layer()))
            // Our own dim layer under kit dialogs: the kit's backdrop can't fade (it paints in a
            // deferred pass), so theme `overlay` is transparent and this fades instead.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(if theme.is_dark() {
                        theme.background.opacity(0.72)
                    } else {
                        theme.foreground.opacity(0.28)
                    })
                    .with_spring(
                        "dialog-scrim",
                        SpringAnimation::new(SCRIM_SPRING).to(if dialog_open { 1. } else { 0. }),
                        |el, v| el.opacity(v.clamp(0., 1.)),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page_id = self.active as u64;
        // Hide the panel on pages without tasks, and drop it if its task was deleted.
        let open = self.detail.read(cx).task_id();
        if open.is_some_and(|id| self.store.read(cx).task(id).is_none()) {
            self.detail.update(cx, |d, cx| d.close(cx));
        }
        let show_detail =
            self.active.shows_task_detail() && self.detail.read(cx).task_id().is_some();
        let full_page = show_detail && self.detail.read(cx).is_full_page();
        let own_panes = self.active.owns_panes();
        let viewport_w = f32::from(window.viewport_size().width);
        let sidebar = !prefs::get(cx).sidebar_hidden;
        let sidebar_w = sidebar_space(cx);
        let panel_w = clamp_panel_width(prefs::get(cx).detail_width, viewport_w, sidebar_w);
        // Dock the panel beside the page only if the page keeps room to breathe.
        let docked = viewport_w >= sidebar_w + MIN_CONTENT_W + panel_w + EDGE;

        let page = div()
            .w_full()
            .max_w(px(920.))
            .mx_auto()
            .when(show_detail && docked, |this| this.px_6())
            .when(!(show_detail && docked), |this| this.px_10())
            .pt_4()
            .pb_12()
            .child(self.active_view());

        div()
            .id("workspace")
            .track_focus(&self.focus_handle)
            .capture_key_down(lightbox::capture_key)
            // Presenting: every key drives the slides (⌘Q still quits).
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let Some(presenter) = this.presenter.as_ref().map(|(p, _)| p.clone()) else {
                    return;
                };
                let k = &event.keystroke;
                if k.modifiers.secondary(cx) && k.key == "q" {
                    return;
                }
                cx.stop_propagation();
                presenter.update(cx, |p, cx| p.key(event, window, cx));
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.settings_open && event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_settings(window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &ShowTasks, window, cx| {
                    this.navigate(Page::Tasks, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &NewTask, window, cx| this.navigate(Page::Tasks, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowFocus, window, cx| {
                    this.navigate(Page::Focus, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &ShowNotes, window, cx| {
                    this.navigate(Page::Notes, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowBlocks, window, cx| {
                this.navigate(Page::Blocks, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ShowLabs, window, cx| {
                    this.show_page(Page::Labs, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CopyLink, window, cx| {
                crate::deeplink::copy(&this.link_here(cx), window, cx)
            }))
            .on_action(cx.listener(|this, action: &OpenNote, window, cx| {
                if this.notes.read(cx).store().read(cx).exists(action.id) {
                    this.navigate(Page::Notes, window, cx);
                    let section = action.section.clone();
                    this.notes
                        .update(cx, |n, cx| n.open_at(action.id, section, window, cx));
                }
            }))
            .on_action(
                cx.listener(|this, action: &Present, window, cx| {
                    this.present(action.id, window, cx)
                }),
            )
            .on_action(|_: &crate::actions::CopySlidesPrompt, window, cx| {
                crate::slides::copy_prompt(window, cx)
            })
            .on_action(cx.listener(|this, action: &ExportSlides, window, cx| {
                this.export_slides(action, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                this.navigate(Page::Notes, window, cx);
                this.notes
                    .update(cx, |notes, cx| notes.create(None, window, cx));
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                if this.settings_open {
                    this.close_settings(window, cx)
                } else {
                    this.open_settings(None, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NewWorkspace, window, cx| {
                this.open_settings(Some(SettingsSection::Workspaces), window, cx);
                this.settings
                    .update(cx, |s, cx| s.focus_new_workspace(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleTimer, _, cx| {
                this.timer.update(cx, |timer, cx| timer.toggle(cx));
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go(true, window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go(false, window, cx)))
            // A mouse's back / forward buttons.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go(true, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.go(false, window, cx)),
            )
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &DuplicateTab, window, cx| {
                this.duplicate_tab(this.active_tab, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if this.tabs.len() > 1 {
                    this.close_tab(this.active_tab, window, cx)
                } else {
                    window.remove_window()
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle_tab(1, window, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousTab, window, cx| this.cycle_tab(-1, window, cx)),
            )
            .on_action(|_: &ToggleSidebar, _, cx| toggle_sidebar(cx))
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                if this.search_open {
                    this.close_search(window, cx)
                } else {
                    this.open_search(window, cx)
                }
            }))
            // Dragging the detail panel's left edge: width follows the pointer; saved on drop.
            .on_drag_move::<ResizePanel>(cx.listener(
                |_, event: &DragMoveEvent<ResizePanel>, window, cx| {
                    let viewport_w = f32::from(window.viewport_size().width);
                    let width = viewport_w - f32::from(event.event.position.x) - EDGE;
                    let width = clamp_panel_width(width, viewport_w, sidebar_space(cx));
                    if (prefs::get(cx).detail_width - width).abs() >= 1. {
                        prefs::set_detail_width(cx, width);
                        cx.notify();
                    }
                },
            ))
            .on_drop::<ResizePanel>(|_, _, cx| prefs::save(cx))
            // Dragging the sidebar's right edge: same, from the left.
            .on_drag_move::<ResizeSidebar>(cx.listener(
                |_, event: &DragMoveEvent<ResizeSidebar>, _, cx| {
                    let width = (f32::from(event.event.position.x) - SIDEBAR_MARGIN)
                        .clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
                    if (prefs::get(cx).sidebar_width - width).abs() >= 1. {
                        prefs::set_sidebar_width(cx, width);
                        cx.notify();
                    }
                },
            ))
            .on_drop::<ResizeSidebar>(|_, _, cx| prefs::save(cx))
            // A tab dropped anywhere: it already moved while dragging.
            .on_drop::<tabs::TabDrag>(cx.listener(|this, _, _, cx| this.end_tab_drag(cx)))
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .child(self.render_title_bar(&theme, cx))
                    .child(
                        h_flex()
                            .relative()
                            .items_stretch()
                            .flex_1()
                            .min_h_0()
                            .when(sidebar, |this| this.child(self.render_sidebar(&theme, cx)))
                            // Notes and Blocks manage their own panes and scrolling.
                            .when(own_panes, |this| {
                                this.child(div().flex_1().min_w_0().ml_2().mr_2().mb_2().child(
                                    fx::enter(
                                        div().size_full().child(self.active_view()),
                                        ("page", page_id),
                                        0,
                                    ),
                                ))
                            })
                            .when(!full_page && !own_panes, |this| {
                                this.child(
                                    div()
                                        .id("content")
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_y_scroll()
                                        .child(fx::enter(page, ("page", page_id), 0)),
                                )
                            })
                            .when(full_page, |this| {
                                this.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .ml_3()
                                        .mr_3()
                                        .mb_3()
                                        .child(self.detail.clone()),
                                )
                            })
                            .when(show_detail && !full_page && docked, |this| {
                                this.child(
                                    div()
                                        .flex_none()
                                        .w(px(panel_w))
                                        .mr_3()
                                        .mb_3()
                                        .child(self.detail.clone()),
                                )
                            })
                            // Too narrow to share: float the panel over the content instead.
                            .when(show_detail && !full_page && !docked, |this| {
                                this.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_3()
                                        .right_3()
                                        .w(px(panel_w))
                                        .rounded_2xl()
                                        .bg(theme.background)
                                        .shadow(vec![gpui_kit::BoxShadow {
                                            color: gpui_kit::black().opacity(0.25),
                                            offset: gpui_kit::point(px(0.), px(12.)),
                                            blur_radius: px(48.),
                                            spread_radius: px(0.),
                                            inset: false,
                                        }])
                                        .child(self.detail.clone()),
                                )
                            }),
                    ),
            )
            .when(self.settings_open, |this| {
                this.child(self.render_settings(window, &theme, cx))
            })
            .when(self.search_open, |this| {
                this.child(self.render_search(window, &theme, cx))
            })
            .children(self.presenter.as_ref().map(|(p, _)| p.clone()))
            .children(lightbox::render(window, cx))
    }
}

impl Workspace {
    /// Settings as a modal over everything (title bar and sidebar included); a click on the dim
    /// area around it closes it.
    fn render_settings(
        &self,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * SETTINGS_MARGIN).min(SETTINGS_MAX_W);
        let height = (f32::from(viewport.height) - 2. * SETTINGS_MARGIN).min(SETTINGS_MAX_H);
        let ease = || Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint());
        div()
            .id("settings-scrim")
            .absolute()
            .inset_0()
            // The page underneath neither scrolls nor highlights under the pointer.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(if theme.is_dark() {
                theme.background.opacity(0.72)
            } else {
                theme.foreground.opacity(0.28)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
            )
            .child(
                div()
                    .id("settings-modal")
                    .w(px(width))
                    .h(px(height))
                    .rounded_xl()
                    .overflow_hidden()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .shadow(vec![gpui_kit::BoxShadow {
                        color: gpui_kit::black().opacity(0.25),
                        offset: gpui_kit::point(px(0.), px(16.)),
                        blur_radius: px(56.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.settings.clone())
                    .with_animation("settings-modal", ease(), |el, t| {
                        el.opacity(t).relative().top(px((1. - t) * 12.))
                    }),
            )
            .with_animation("settings-scrim", ease(), |el, t| el.opacity(t))
    }
}

impl Workspace {
    /// The search panel, near the top of the window over everything; a click on the dim area
    /// around it closes it.
    fn render_search(
        &self,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport = window.viewport_size();
        let vh = f32::from(viewport.height);
        let width = (f32::from(viewport.width) - 2. * SETTINGS_MARGIN).min(SEARCH_MAX_W);
        let top = (vh * SEARCH_TOP).max(EDGE);
        let height = (vh - top - SETTINGS_MARGIN).min(SEARCH_MAX_H);
        let ease = || Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint());
        div()
            .id("search-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(top))
            .bg(if theme.is_dark() {
                theme.background.opacity(0.72)
            } else {
                theme.foreground.opacity(0.28)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_search(window, cx)),
            )
            .child(
                div()
                    .id("search-modal")
                    .w(px(width))
                    .h(px(height))
                    .rounded_xl()
                    .overflow_hidden()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .shadow(vec![gpui_kit::BoxShadow {
                        color: gpui_kit::black().opacity(0.25),
                        offset: gpui_kit::point(px(0.), px(16.)),
                        blur_radius: px(56.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.search.clone())
                    .with_animation("search-modal", ease(), |el, t| {
                        el.opacity(t).relative().top(px((1. - t) * 8.))
                    }),
            )
            .with_animation("search-scrim", ease(), |el, t| el.opacity(t))
    }
}

/// Keeps the side panel between its minimum and what leaves the list usable (or, when the
/// window is too narrow to dock, what still fits beside the sidebar).
fn clamp_panel_width(width: f32, viewport_w: f32, sidebar_w: f32) -> f32 {
    let docked_max = viewport_w - sidebar_w - MIN_CONTENT_W - EDGE;
    let max = if docked_max >= PANEL_MIN_W {
        docked_max
    } else {
        viewport_w - sidebar_w - 2. * EDGE
    };
    width.min(max).max(PANEL_MIN_W)
}
