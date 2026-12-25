# Workspaces & data

## Workspaces

A workspace is a root folder holding all content (tasks, notes, focus history, images). Switch
with the workspace name at the top of the sidebar (click → pick one, **New workspace…**, **Open
folder…**) or in Settings → Workspaces (click a row to switch; hover a row to reveal it in
Finder or remove it from the list — its files stay on disk). Rename the active one in Settings →
General.
Switching reloads every page; a running focus timer is dropped.

| Location | Contents |
|---|---|
| App dir: `~/Library/Application Support/Buffer/` (or `$BUFFER_DATA_DIR`) | `settings.json` + `workspaces.json` + `session.json` + `vault.json` (secrets & config, mode 0600) + `bin/buffer-get` + `mcp.sock` (the [MCP server](agents.md)'s socket, mode 0600, while the app runs) (app-level, shared by all workspaces); also the root of the default workspace (**Personal**), so pre-0.16 data loads unchanged. A pre-rename `Workdesk` folder is moved here on first launch. |
| `<app dir>/Workspaces/<name>/` | Root of a workspace made with **New workspace** |
| any folder | Root of a workspace added with **Open folder…** (e.g. a synced folder) |

`workspaces.json`: `{"active": <id>, "workspaces": [{"id", "name", "path", "blocks_trusted"}]}`;
no `path` = the app dir; `blocks_trusted` (omitted = false) lets custom blocks run their scripts.
A missing file means just the default workspace.

App-level `settings.json` = theme, live indicators on/off (`ambient`), detail-panel width, sidebar width, sidebar hidden, default diagram theme (`diagram_theme`: a merman theme id; absent = match app), default slide theme (`slide_theme`: a [slide theme](slides.md#themes) id; absent = App), your instructions for the slides prompt (`slides_prompt`; absent = none), the Diagram lab's view (`diagram_lab_mode`: `editor`, `split` or `preview`) and split (`diagram_lab_split`: the source's share of the width), and the Excalidraw lab's folders (`excalidraw_folders`), single drawings (`excalidraw_files`), open drawing (`excalidraw_open`) look (`excalidraw_theme`: `app`, `light` or `dark`) and full width (`excalidraw_full`, absent = off). The drawings themselves stay where they are; Buffer only reads them.

`session.json` = where you left off, restored at launch: window frame (position, size, full screen, maximized, display UUID; dropped if that display is gone or the frame no longer fits), active page, and per workspace id the open task (+ full page), task tab and category filter, open note, expanded note-tree rows, open block type, open tabs (page + note + task each) and the active one. Saved on window blur/close, quit and every 15 s; deleting it just resets the layout.

## Files in a workspace root

Settings → General → **Show in Finder** opens the active one.

| File | Contents |
|---|---|
| `tasks.json` | Index: task titles, priority, order, categories, dates (`follow_up_at` while waiting for a follow-up) + the category list |
| `tasks/<id>/task.json` | Reserved for task details (empty since 0.27; subtasks, links and log live in `notes.md`) |
| `tasks/<id>/notes.md` | That task's notes (plain Markdown; edit it in any editor while the app is closed) |
| `tasks/<id>/files/` | Files uploaded to that task's notes or made in them |
| `notes.json` | Notes index, all the sidebar needs (top-level notes in sidebar order): ids, created/edited times, `title`, tags, properties, `parent`, `children` (sub-pages in page-block order), `trashed` (page block deleted; removed on next launch). Before 0.36 it had no titles or order: the first launch reads every note once to add them |
| `notes/<id>.md` | A note: title line, then Markdown. A line holding only `[Title](<id>.md)` is a sub-page block; sub-pages are ordered by these (sub-pages made before 0.35 get one at the end of their parent on first launch). A mention is `[@Title](<id>.md)` or `[@Title › Section](<id>.md#slug)` (slug = GitHub-style heading anchor, `-1`, `-2` for repeats; task notes use the same form); its label is rewritten to the current title and heading when the note or task opens, `[@Title](<id>.md#slug)` while that heading is missing |
| `notes/<id>/` | Files uploaded to that note or made in it (linked from its content) |
| `focus.json` | Focus length + log of finished focus sessions |
| `labs/scratch.txt`, `labs/diagram.mmd` | The [Labs](labs.md) tools' text: the Scratch pad and the Diagram source (plain text; a file is removed when its text is emptied) |
| `blocks/<name>/block.json` + script | A [custom block](custom-blocks.md) type |
| `.cache/blocks/<key>.json` | Last output of each custom block (safe to delete) |

## Safety and migrations

Every file is written atomically; editing a task rewrites only its own folder (notes: only
`notes.md`). An unreadable file is renamed `*.corrupt-<timestamp>.json`, never overwritten.

Pre-0.7 data (everything inline in `tasks.json`) is split into folders on first launch, after
copying the original to `tasks.v1-backup.json`. The app was called **Workdesk** before 0.11; its
data folder and install migrate automatically.
