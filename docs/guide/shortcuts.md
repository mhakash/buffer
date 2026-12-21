# Shortcuts & appearance

## Shortcuts

| Keys | Action |
|---|---|
| ⌘N / ⌘⇧N | New task (focus composer) / new note |
| ⌘1 / ⌘2 / ⌘3 / ⌘4 / ⌘, | Tasks / Notes / Blocks / Focus / Settings |
| ⌘[ / ⌘] | Back / forward through the pages, notes and tasks you visited, like a browser (also the arrows next to the sidebar button, a mouse's back/forward buttons, View menu). A note comes back scrolled where you left it; places deleted since are skipped. Works while editing text too (it replaces the kit's outdent/indent there) |
| ⌘T / ⌘⇧D / ⌘W | New tab (opens on Tasks) / duplicate the tab / close the tab (closes the window on the last tab). Also the title bar's **+**, a tab's ✕ or middle-click, and its right-click menu (**Duplicate tab**, **Close tab**, **Close other tabs**) |
| ⌃Tab / ⌃⇧Tab, ⌘⇧] / ⌘⇧[ | Next / previous tab. Click a tab to switch |
| ⌘-click a note in the sidebar | Open it in a new tab (also its **⋯** menu → **Open in new tab**) |
| ⌘P | Search notes (sidebar search field) |
| ⌘\ | Hide/show the sidebar (also the button left of the title bar; drag its right edge to resize, width is remembered) |
| ⌘⇧F | Start/pause focus timer |
| Enter / Esc | Add or save / cancel edit |
| ⌘⇧T | Toggle light/dark |
| ⌘⇧W / ⌘Q | Close window (app stays in Dock) / Quit |

Tabs show in the title bar once there's more than one; each shows its note's or task's title (or
its page) and keeps its own back/forward history. Drag a tab to reorder. Tabs shrink as you open
more; past that the strip scrolls sideways (the active tab is scrolled into view). They are per workspace and come back at launch.

Editor keys: [Notes → Block editor](notes.md#block-editor).

## Appearance

Settings (⌘, or the sidebar's **Settings**) opens as a window-sized panel over the page, with
its sections listed on the left; Esc, ✕ or a click outside closes it. Settings → Preferences
switches light and dark. **Time format** switches every displayed time (title-bar clock, task
and note timestamps, work-log lines) between 12-hour (`02:05 PM`) and 24-hour (`14:05`, the
default); file names and backups always stay 24-hour. **Live indicators** turns off the pulse on the
running timer and running blocks (saves battery); they also pause while the window is in the background.
**Diagrams** picks how Mermaid diagrams look by default, from a preview of each: **Match app** (the
app's own colors) or one of merman's built-in themes, in the app's light/dark mode when the theme has
both ([per diagram](notes.md)).
macOS "Reduce motion" is honoured by every animation.

The palette lives in `themes/buffer.json` ([development](../development.md#themes)).
