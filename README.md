<p align="center">
  <img src="assets/AppIcon.png" width="112" alt="Buffer icon">
</p>

<h1 align="center">Buffer</h1>

<p align="center">
  A calm, native workspace for tasks, notes and slides, with Markdown blocks your own scripts fill.
</p>

---

Buffer is a personal desktop app for day-to-day work on macOS and Windows: a quick task list,
Notion-style Markdown notes you can present as slides or export to PDF, custom blocks that run
your scripts and show their output right in a note, and Labs tools such as a Mermaid editor and
an Excalidraw viewer. AI agents (Claude Code, Cursor, …) can work in it too, through its MCP
server. Everything is stored as plain JSON and Markdown in a folder you choose, so your data
stays readable and yours.

It is written in Rust on [GPUI](https://gpui.rs/) (the UI framework behind the Zed editor) via
[GPUI Kit](https://gpui-kit.com), so it starts instantly and stays light.

<p align="center">
  <img src="docs/screenshots/tasks.png" alt="Tasks with the detail panel open">
</p>

## Features

**Tasks**
- Quick add with `#category` and `!priority`
- To do, Follow up and Done; due dates; drag to reorder
- Details in a side panel or full page

**Notes**
- Notion-style block editor over plain Markdown
- Sub-pages, `@` mentions and backlinks
- Code, tables, Mermaid diagrams, images and files
- Present as slides; export to PDF or PowerPoint

**Custom blocks**
- Your scripts render live Markdown inside notes
- Interactive inputs, caching and a secrets vault

**Labs**
- Diagram, Excalidraw and Scratch tools

**Everywhere**
- Search everything (⌘P)
- Pomodoro focus timer
- `buffer://` links to any note, task or section
- MCP server for Cursor, Claude Code and other agents
- Workspaces as plain folders, tabs, back/forward
- Light and dark themes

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
