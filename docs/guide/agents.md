# Agents (MCP)

Buffer includes an [MCP](https://modelcontextprotocol.io) server, so coding agents like Cursor
and Claude Code can read and change your tasks, notes and custom blocks the way you do in the
app. Changes show up in the window as they happen: a note the agent edits reloads in the editor,
and a new sub-page appears in the sidebar.

## Set up

The server is the app's own binary started with `mcp` (stdio). After `make install` it is
`~/Applications/Buffer.app/Contents/MacOS/buffer`.

**Cursor**: add to `~/.cursor/mcp.json` (use your full home path; `~` isn't expanded):

```json
{
  "mcpServers": {
    "buffer": {
      "command": "/Users/you/Applications/Buffer.app/Contents/MacOS/buffer",
      "args": ["mcp"]
    }
  }
}
```

**Claude Code**:

```sh
claude mcp add buffer --scope user -- ~/Applications/Buffer.app/Contents/MacOS/buffer mcp
```

If Buffer isn't running when the agent calls a tool, it opens in the background. To try it on
throwaway data, add `"env": { "BUFFER_DATA_DIR": "/tmp/wd" }` (Cursor) or
`-e BUFFER_DATA_DIR=/tmp/wd` (Claude Code): the server then talks to the Buffer started with
that folder.

## What agents can do

| Area | Tools |
|---|---|
| Tasks | `list_tasks` (by status, category, text), `get_task`, `create_task`, `update_task` (title, priority, status, due, categories, notes or appended notes), `move_task`, `delete_task` |
| Categories / tags | `list_categories`, `create_category`, `delete_category` |
| Notes | `list_notes` (the sidebar tree), `search_notes`, `get_note`, `create_note` (also as a sub-page), `update_note` (title, content or appended content, tags, properties), `move_note`, `delete_note` |
| Files | `list_files`, `read_file` (text), `add_file` (copy a file or write a new text file, linked at the end of the note or task) |
| Custom blocks | `list_blocks`, `get_block`, `save_block`, `delete_block`, `run_block` |
| Workspaces | `list_workspaces`, `switch_workspace`, `create_workspace`, `rename_workspace` |
| Window | `show` opens a note or task in the app; `open_link` opens a [`buffer://` link](links.md) (`get_note` and `get_task` return each item's `link`) |

Everything acts on the active workspace. The focus timer, settings and Secrets & config are not
exposed.

## Things to know

- **Deletes don't ask.** The app's confirmation is for clicks; an agent's `delete_task`,
  `delete_note` (with its sub-pages and files), `delete_category` and `delete_block` happen at
  once and are permanent. Clients mark these tools as destructive, so most ask you before running
  one.
- **Rewriting a note moves its sub-pages.** A sub-page is a page-link line in its parent's
  content, as with `/page`. If an agent replaces a note's content without those lines, the
  sub-pages go to the trash, the same as deleting their blocks in the editor. Tools that add
  text append it instead. Agents can write [mentions](notes.md#mentions) (`[@Title](12.md)`);
  they don't move pages.
- **Block scripts run only where you allowed them** (**Allow** on a block card): `run_block`
  fails in other workspaces. Saving a block type works anywhere.
- **Unsaved edits on the Blocks page win:** if the agent saves the block type you're editing, the
  form updates only when it has no unsaved changes.
