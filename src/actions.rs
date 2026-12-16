//! App-wide actions, key bindings and the native menu bar.

use gpui_kit::{Action, App, KeyBinding, Menu, MenuItem, SystemMenuType, actions};

use crate::{APP_NAME, theme};

actions!(
    buffer,
    [
        Quit,
        CloseWindow,
        ToggleTheme,
        NewTask,
        ShowTasks,
        ShowFocus,
        ShowNotes,
        ShowBlocks,
        NewNote,
        ShowSettings,
        ToggleTimer,
        NewWorkspace,
        ToggleSidebar,
        SearchNotes,
        GoBack,
        GoForward,
        NewTab,
        DuplicateTab,
        CloseTab,
        NextTab,
        PreviousTab,
    ]
);

/// Open a note, scrolled to a section (a heading's slug) if given: a mention was clicked.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, Action)]
#[action(namespace = buffer, no_json)]
pub struct OpenNote {
    pub id: u64,
    pub section: Option<String>,
}

pub fn init(cx: &mut App) {
    let bindings = [
        bind("secondary-q", Quit, cx),
        bind("secondary-w", CloseTab, cx),
        bind("secondary-shift-w", CloseWindow, cx),
        bind("secondary-t", NewTab, cx),
        bind("secondary-shift-d", DuplicateTab, cx),
        bind("ctrl-tab", NextTab, cx),
        bind("ctrl-shift-tab", PreviousTab, cx),
        // ⌘⇧] / ⌘⇧[ arrive as the shifted characters.
        bind("secondary-}", NextTab, cx),
        bind("secondary-{", PreviousTab, cx),
        bind("secondary-shift-t", ToggleTheme, cx),
        bind("secondary-n", NewTask, cx),
        bind("secondary-1", ShowTasks, cx),
        bind("secondary-2", ShowNotes, cx),
        bind("secondary-3", ShowBlocks, cx),
        bind("secondary-4", ShowFocus, cx),
        bind("secondary-\\", ToggleSidebar, cx),
        bind("secondary-p", SearchNotes, cx),
        bind("secondary-shift-n", NewNote, cx),
        bind("secondary-shift-f", ToggleTimer, cx),
        bind("secondary-,", ShowSettings, cx),
        bind("secondary-[", GoBack, cx),
        bind("secondary-]", GoForward, cx),
        // Over the kit's outdent / indent in text inputs (registered later, so these win).
        bind_in("secondary-[", GoBack, "Input", cx),
        bind_in("secondary-]", GoForward, "Input", cx),
    ];
    cx.bind_keys(bindings);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &ToggleTheme, cx| theme::toggle(cx));

    cx.set_menus(vec![
        Menu::new(APP_NAME).items([
            MenuItem::action("Settings…", ShowSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {APP_NAME}"), Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Task", NewTask),
            MenuItem::action("New Note", NewNote),
            MenuItem::action("Start/Pause Focus Timer", ToggleTimer),
            MenuItem::separator(),
            MenuItem::action("New Tab", NewTab),
            MenuItem::action("Duplicate Tab", DuplicateTab),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("View").items([
            MenuItem::action("Tasks", ShowTasks),
            MenuItem::action("Notes", ShowNotes),
            MenuItem::action("Blocks", ShowBlocks),
            MenuItem::action("Focus", ShowFocus),
            MenuItem::action("Settings", ShowSettings),
            MenuItem::separator(),
            MenuItem::action("Back", GoBack),
            MenuItem::action("Forward", GoForward),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::separator(),
            MenuItem::action("Search Notes", SearchNotes),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Light/Dark", ToggleTheme),
        ]),
    ]);
}

/// Global binding; `secondary` is cmd on macOS and ctrl elsewhere, which only `load` resolves.
fn bind(keys: &str, action: impl Action, cx: &App) -> KeyBinding {
    KeyBinding::load(keys, Box::new(action), None, false, None, cx)
        .unwrap_or_else(|err| panic!("invalid key binding {keys}: {err:?}"))
}

/// [`bind`] in key context `context`.
fn bind_in(keys: &str, action: impl Action, context: &str, cx: &App) -> KeyBinding {
    let predicate = gpui_kit::KeyBindingContextPredicate::parse(context)
        .unwrap_or_else(|err| panic!("invalid key context {context}: {err:?}"));
    KeyBinding::load(
        keys,
        Box::new(action),
        Some(predicate.into()),
        false,
        None,
        cx,
    )
    .unwrap_or_else(|err| panic!("invalid key binding {keys}: {err:?}"))
}
