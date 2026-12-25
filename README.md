<p align="center">
  <img src="assets/AppIcon.png" width="112" alt="Buffer icon">
</p>

<h1 align="center">Buffer</h1>

<p align="center">
  A calm, native macOS workspace for tasks, notes and focus, with Markdown blocks your own scripts fill.
</p>

---

Buffer is a personal desktop app for day-to-day work: a quick task list, Notion-style Markdown
notes, a pomodoro timer and custom blocks that run your scripts and show their output right in
a note. Everything is stored as plain JSON and Markdown in a folder you choose, so your data
stays readable and yours.

It is written in Rust on [GPUI](https://gpui.rs/) (the UI framework behind the Zed editor) via
[GPUI Kit](https://gpui-kit.com), so it starts instantly and stays light.

<p align="center">
  <img src="docs/screenshots/tasks.png" alt="Tasks with the detail panel open">
</p>

<table>
  <tr>
    <td><img src="docs/screenshots/notes.png" alt="A note with sub-pages, a table and a custom block"></td>
    <td><img src="docs/screenshots/diagram.png" alt="A note with a Mermaid diagram and nested checklists"></td>
  </tr>
  <tr>
    <td align="center">Notes with sub-pages, tables and a custom block</td>
    <td align="center">Mermaid diagrams and nested checklists</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/blocks.png" alt="Custom block editor"></td>
    <td><img src="docs/screenshots/focus.png" alt="Focus timer"></td>
  </tr>
  <tr>
    <td align="center">Custom blocks run your own scripts</td>
    <td align="center">Pomodoro focus timer</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/tasks-light.png" alt="Tasks in the light theme"></td>
  </tr>
  <tr>
    <td colspan="2" align="center">Light theme</td>
  </tr>
</table>

## Features

**Tasks**
- Quick add with inline tokens: `#category`, `!high`, pasted links become labelled notes
- To do, Follow up and Done tabs; drag to reorder; due dates and priorities
- One-line header with today's progress and urgent count
- Task details in a resizable side panel or as a full page, with rich notes

**Notes**
- Notion-style block editor over plain Markdown: edit in place, drag blocks, slash menu, tables
- Markdown mode in color, with list continuation and ⌘B/⌘I/⌘E/⌘K formatting keys; switching between it and rich text keeps your place
- Code blocks with syntax colors (also while typing and on slides), a language menu, Copy, and code-editor keys (auto-indent, Tab / ⇧Tab on lines)
- Mermaid diagrams in the app's colors or any of 21 built-in themes (a default in Settings, or per diagram), images (both zoomable full-window and downloadable as PNG, JPG, WebP or SVG), YAML properties and a heading outline
- Files live in the content: upload, link or create text files, or drop them from Finder
- Notion-style sub-pages: `/page` makes a page block, mirrored as a tree in the sidebar (drag to reorder or nest); drag blocks onto a page block to move them into it
- `@` mentions of pages or their sections (in notes and task notes), with a "Mentioned in" backlinks list on the mentioned page
- Export a note as a PDF document: A4 pages, selectable text, clickable links, a bookmark per heading
- One search over notes and tasks (⌘P) that shows each matching line under its heading; tags shared with tasks
- Present any note as slides (⌘⌥P): `---` or headings split slides; builds, columns, code walkthroughs, layouts and background images; presenter view with notes, next slide and timer; audience window for a second display or a call; laser and pen; 9 themes; export to PDF or PowerPoint
- Copy a ready-made prompt that teaches any AI (Claude, ChatGPT, Cursor…) to write decks in this slide syntax

**Custom blocks**
- A ```` ```block name ```` fence runs your script (any language) and renders the Markdown it prints or returns
- Interactive output: scripts can print inputs (text, number, toggle, dropdown, button) that re-run the block
- Cached results, refresh intervals, timeouts and per-workspace trust
- Secrets & config vault and keychain references for API tokens

**Labs**
- A catalog of small standalone tools, each opening over the whole area: **Diagram** (a live Mermaid viewer with themes, download and full view; editor, split or preview, drag the divider) **Excalidraw** (an explorer for `.excalidraw` files: add folders, view drawings natively in Excalidraw's own fonts with pan and zoom, full width, light or dark, live reload on save, download as SVG or PNG) and **Scratch** (a plain-text pad), each remembered per workspace; reachable from search and `buffer://labs/<tool>` links

**Focus**
- Pomodoro timer with breaks, chime and a session log; start it from anywhere with ⌘⇧F

**Links**
- A `buffer://` link for every note, section, task and page: copy one with ⌘L or from a menu, open it from anywhere

**Agents**
- MCP server (`buffer mcp`): Cursor, Claude Code and other agents manage tasks, notes, files and custom blocks, live in the app

**Workspaces & look**
- Several workspaces, each a plain folder (a synced folder works too)
- Picks up where you left off: window position and size, page, open task, note and tabs
- Back and forward through pages, notes and tasks you visited (⌘[ ⌘], title-bar arrows, mouse buttons)
- Tabs in the title bar: new (⌘T), duplicate (⌘⇧D), drag to reorder, ⌘-click a note to open it in a new tab; each tab keeps its own back/forward
- Light and dark themes from a JSON palette, Reduce Motion respected
- 12- or 24-hour time display everywhere times appear

## Requirements

- macOS with the Xcode Command Line Tools (`xcode-select --install`); the full Xcode is not needed,
  or Windows 10 (1803+) / 11 with the Visual Studio 2022 Build Tools ("Desktop development with
  C++"); see [docs/development.md](docs/development.md#windows)
- [Rust](https://rustup.rs/) (stable, 2024 edition)

## Install

```sh
git clone <repo-url> buffer && cd buffer
make install    # builds a release and installs ~/Applications/Buffer.app
```

Run `make install` again to update. Your data and Dock pin survive updates. On Windows:
`pwsh scripts\install.ps1` (per-user, no admin; adds Buffer to the Start menu).

## Development

```sh
make dev        # rebuild and relaunch on every save, throwaway data (needs `brew install bacon`)
make test       # unit tests
BUFFER_DATA_DIR=/tmp/wd cargo run   # run against a throwaway data folder
```

More in [docs/development.md](docs/development.md).

## Documentation

| Guide | Covers |
|---|---|
| [Tasks](docs/guide/tasks.md) | Quick add, tabs, task details, Focus timer |
| [Notes](docs/guide/notes.md) | Notes, the block editor, files, Markdown extras |
| [Slides](docs/guide/slides.md) | Presenting a note: slide syntax (builds, columns, images, directives), keys, presenter view, export, themes |
| [Custom blocks](docs/guide/custom-blocks.md) | Writing block scripts, inputs, secrets & config |
| [Labs](docs/guide/labs.md) | A catalog of small tools: Diagram, Excalidraw, Scratch |
| [Links](docs/guide/links.md) | `buffer://` links: copying, format, opening from elsewhere |
| [Agents (MCP)](docs/guide/agents.md) | Connecting Cursor or Claude Code, what agents can do |
| [Workspaces & data](docs/guide/data.md) | Workspaces, where files live, their formats |
| [Shortcuts & appearance](docs/guide/shortcuts.md) | Keyboard shortcuts, themes, motion settings |
| [Development](docs/development.md) | Building, installing, themes, references |
| [Architecture](docs/ARCHITECTURE.md) | Code layout and conventions for contributors |

How to keep these up to date: [docs/README.md](docs/README.md).

## Built with

[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) ·
[GPUI Kit](https://gpui-kit.com) ·
[Lucide icons](https://lucide.dev/icons) ·
[merman](https://crates.io/crates/merman) (Mermaid diagrams)
