// Windows release builds: no console window behind the app. `buffer mcp` / `buffer get` still
// talk over the pipes their caller hands them.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod blocks;
mod components;
mod deeplink;
mod editor;
mod excalidraw;
mod files;
mod focus;
mod history;
mod mcp;
mod net;
mod notes;
mod pages;
mod pick;
mod prefs;
mod search;
mod session;
mod slides;
mod storage;
mod tasks;
mod theme;
mod vault;
mod workspace;
mod workspaces;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

use crate::workspace::Shell;

pub const APP_NAME: &str = "Buffer";

fn main() {
    // `buffer get NAME`: headless lookup for block scripts (the `buffer-get` helper).
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("get") => std::process::exit(vault::cli_get(&args[1..])),
        // `buffer mcp`: MCP server on stdio for agents, forwarding to the running app.
        Some("mcp") => std::process::exit(mcp::run_bridge()),
        // `buffer open buffer://…` (the Windows protocol handler; terminals, agents).
        Some("open") => std::process::exit(deeplink::cli_open(&args[1..])),
        Some(url) if deeplink::Link::parse(url).is_some() => {
            std::process::exit(deeplink::cli_open(&args))
        }
        _ => {}
    }
    let app = gpui_kit::application().with_assets(components::Assets);
    // macOS convention: closing the window keeps the app in the Dock; clicking the Dock icon reopens it.
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_main_window(cx);
        }
    });

    // macOS: `buffer://` links clicked anywhere (the bundle registers the scheme).
    let links = deeplink::listen(&app);

    storage::migrate_legacy_dir();
    app.run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.set_http_client(net::Client::new());
        workspaces::init(cx);
        vault::init(cx);
        prefs::init(cx);
        session::init(cx);
        theme::init(cx);
        actions::init(cx);
        editor::init(cx);

        if !cfg!(target_os = "macos") {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
        }

        open_main_window(cx);
        cx.activate(true);
        mcp::serve(cx);
        deeplink::serve(links, cx);
    });
}

pub fn open_main_window(cx: &mut App) {
    // Back where it was left; a default size centered on the main display otherwise.
    let (bounds, display_id) = session::window_bounds(cx).unwrap_or_else(|| {
        let bounds = Bounds::centered(None, size(px(1180.), px(800.)), cx);
        (WindowBounds::Windowed(bounds), None)
    });
    let mut titlebar = TitleBar::title_bar_options();
    titlebar.title = Some(APP_NAME.into());
    let result = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            display_id,
            window_min_size: Some(size(px(860.), px(560.))),
            // Transparent title bar: the workspace draws edge-to-edge and owns dragging.
            titlebar: Some(titlebar),
            ..TitleBar::window_options()
        },
        cx,
        |window, cx| cx.new(|cx| Shell::new(window, cx)),
    );
    if let Err(err) = result {
        eprintln!("failed to open main window: {err:?}");
        cx.quit();
    }
}
