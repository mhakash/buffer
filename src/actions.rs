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
        ShowLabs,
        NewNote,
        ShowSettings,
        ToggleTimer,
        NewWorkspace,
        ToggleSidebar,
        Search,
        GoBack,
        GoForward,
        NewTab,
        DuplicateTab,
        CloseTab,
        NextTab,
        PreviousTab,
        CopyLink,
        CopySlidesPrompt,
    ]
);

/// Open a note, scrolled to a section (a heading's slug) if given: a mention was clicked.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, Action)]
#[action(namespace = buffer, no_json)]
pub struct OpenNote {
    pub id: u64,
    pub section: Option<String>,
}

/// Present a note as slides: `id`, or the open note (Notes page).
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, Action)]
#[action(namespace = buffer, no_json)]
pub struct Present {
    pub id: Option<u64>,
}

/// Export a note's slides as a file: `id`, or the open note (Notes page); PowerPoint with
/// `pptx`, else PDF. `document`: the note itself as a PDF, not as slides (`pptx` ignored).
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, Action)]
#[action(namespace = buffer, no_json)]
pub struct ExportSlides {
    pub id: Option<u64>,
    pub pptx: bool,
    pub document: bool,
}

/// "Show in Finder", as this OS names its file manager.
pub const SHOW_IN_FOLDER: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in Explorer"
} else {
    "Show in file manager"
};

pub const SHOW_TASK_FOLDER: &str = if cfg!(target_os = "macos") {
    "Show task folder in Finder"
} else if cfg!(windows) {
    "Show task folder in Explorer"
} else {
    "Show task folder"
};

/// A shortcut hint written the Mac way (`New note (⌘⇧N)`), as this OS spells it
/// (`New note (Ctrl+Shift+N)`): `secondary-` bindings are Ctrl off macOS.
pub fn keys(mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        return mac;
    }
    use std::{collections::BTreeMap, sync::Mutex};
    // A handful of fixed labels, each converted (and leaked) once.
    static SPELLED: Mutex<BTreeMap<&'static str, &'static str>> = Mutex::new(BTreeMap::new());
    let mut spelled = SPELLED.lock().unwrap_or_else(|e| e.into_inner());
    spelled
        .entry(mac)
        .or_insert_with(|| Box::leak(spell_keys(mac).into_boxed_str()))
}

fn spell_keys(mac: &str) -> String {
    let mut out = String::with_capacity(mac.len() + 8);
    for c in mac.chars() {
        match c {
            '⌘' => out.push_str("Ctrl+"),
            '⇧' => out.push_str("Shift+"),
            '⌥' => out.push_str("Alt+"),
            '⇥' => out.push_str("Tab"),
            c => out.push(c),
        }
    }
    out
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
        bind("secondary-5", ShowLabs, cx),
        bind("secondary-\\", ToggleSidebar, cx),
        bind("secondary-p", Search, cx),
        bind("secondary-l", CopyLink, cx),
        bind("secondary-alt-p", Present::default(), cx),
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
            MenuItem::action("Copy Link", CopyLink),
            MenuItem::separator(),
            MenuItem::action(
                "Export Note as PDF…",
                ExportSlides {
                    document: true,
                    ..ExportSlides::default()
                },
            ),
            MenuItem::action("Export Slides as PDF…", ExportSlides::default()),
            MenuItem::action(
                "Export Slides as PowerPoint…",
                ExportSlides {
                    pptx: true,
                    ..ExportSlides::default()
                },
            ),
            MenuItem::action("Copy Slides Prompt for AI", CopySlidesPrompt),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("View").items([
            MenuItem::action("Tasks", ShowTasks),
            MenuItem::action("Notes", ShowNotes),
            MenuItem::action("Blocks", ShowBlocks),
            MenuItem::action("Labs", ShowLabs),
            MenuItem::action("Focus", ShowFocus),
            MenuItem::action("Settings", ShowSettings),
            MenuItem::separator(),
            MenuItem::action("Back", GoBack),
            MenuItem::action("Forward", GoForward),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::separator(),
            MenuItem::action("Present Note", Present::default()),
            MenuItem::separator(),
            MenuItem::action("Search", Search),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_mac_shortcuts() {
        assert_eq!(spell_keys("New note (⌘⇧N)"), "New note (Ctrl+Shift+N)");
        assert_eq!(spell_keys("⌘,"), "Ctrl+,");
        assert_eq!(
            spell_keys("↵ mention · ⇧⇥ back"),
            "↵ mention · Shift+Tab back"
        );
        assert_eq!(keys("Bold  ⌘B"), keys("Bold  ⌘B"));
    }
}
