# Links

Every place in Buffer has a `buffer://` link. Opening one (click it in a browser, chat or doc;
`open buffer://…` in a terminal) brings Buffer forward on that place, starting it if needed.
Share them with yourself, or hand one to an agent so it knows which note or task to change.

## Copying a link

| Where | Copies |
|---|---|
| ⌘L (File → **Copy Link**) | What the window shows: the open note, task or block type, the Settings section if Settings is open, else the page |
| A tab's right-click menu → **Copy link** | That tab's note, task or page |
| A note's **⋯** menu in the sidebar → **Copy link** | That note |
| A heading's block menu (its ⋮⋮ handle or right-click) → **Copy link to section** | The note, opening scrolled to that heading |

A **Link copied** notice confirms it.

## Link format

| Link | Opens |
|---|---|
| `buffer://tasks` · `notes` · `blocks` · `labs` · `focus` | That page (`labs`: the catalog) |
| `buffer://labs/diagram` · `labs/excalidraw` · `labs/scratch` | That Labs tool |
| `buffer://note/12` | Note 12 |
| `buffer://note/12?section=setup` (or `#setup`) | Note 12 at the heading whose slug is `setup`, as in [mentions](notes.md#mentions); the top if the heading is gone |
| `buffer://task/7` | Task 7, in the detail panel |
| `buffer://block/jira` | The Blocks page on block type `jira` |
| `buffer://settings` · `settings/<section>` | Settings, on `preferences`, `workspaces`, `secrets`, `general` or `categories` |
| `buffer://search?q=release` | Search (⌘P) with that query |

Every link takes `workspace=<id>` (copied links always include it, since note and task ids are per
workspace): Buffer switches to that workspace first. Other query parameters are ignored.

**A link that doesn't fit** (misspelled, or a workspace, note, task or block type that no longer
exists) only brings the window forward, where it was.

## Opening from elsewhere

| From | How |
|---|---|
| macOS | Any `buffer://` link, once the installed app has run (`make install` registers it) |
| Windows | Any `buffer://` link, after `scripts\install.ps1` (registers `buffer.exe open "%1"`) |
| A terminal or script | `buffer open 'buffer://note/12'` (the app's binary; exits 1 if Buffer can't be reached). With `BUFFER_DATA_DIR` set it goes to the Buffer using that folder |
| An agent | The MCP tool `open_link`; `get_note` and `get_task` return each item's `link` ([Agents](agents.md)) |
