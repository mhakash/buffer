# Notes

Standalone Markdown notes for anything that isn't a task (⌘2; ⌘⇧N creates one from anywhere),
laid out like Notion. Every note is a one-line row in the sidebar's **Notes** section; the open
note fills the content area as a document. The title is always editable (Enter jumps to the
body). The body is a Notion-style [block editor](#block-editor); the Markdown / Rich text button
switches to editing the raw source ([Markdown mode](#markdown-mode)). Esc closes a property field, then the block being edited.
In the file the title is the first line (`# Title`). A note left empty (no text, tags,
properties or sub-pages) is discarded when you leave it; the trash button deletes (with
confirmation).

## Sub-pages and the sidebar

Like Notion, a sub-page is a block in its parent: `/page` turns the line into a new sub-page and
opens it with the title focused. The block shows the page's title (kept up to date when you
rename it); click it, or select it and press Enter, to open it. Arrow keys stop on a page
block (it highlights) and move on with the next press. Move page blocks like any block
(drag the handle, ⌘⇧↑↓) and the sidebar follows: sub-pages are listed in the order of their
blocks. The breadcrumb above a note links its parents. In the sidebar a note with sub-pages shows
a chevron (click to expand).

| Action | How |
|---|---|
| New sub-page | `/page` in the parent, or **+** on its row in the sidebar (hover; adds the block at the end) |
| New top-level note | **+** on the Notes header (hover), ⌘⇧N |
| Reorder or nest | Drag a row: top or bottom of a row = before / after it (a line shows where), middle = inside it (the row lights up; a closed one opens if you hold); below the rows or onto **Notes** = top level. The page blocks move with it |
| Move into another page | Cut the page block and paste it into the other page |
| Row menu | **⋯** (hover): Open in new tab, Copy link, Present, Copy slides prompt for AI, Export as PDF, export slides, Add sub-page, Move to top level, Delete (deletes its sub-pages too, with confirmation) |

Deleting a page block deletes the page and its sub-pages, like Notion: they leave the sidebar at
once. ⌘Z (or pasting the block back) restores them until Buffer quits; they're removed for good
the next time it starts. The **⋯** menu and the trash button delete with a confirmation instead.

| Search | **Search** in the sidebar or ⌘P searches notes and tasks together ([Search](shortcuts.md#search)) |

## Export as PDF

**Export as PDF** prints the note as a document: from the **⋯** menu at the top of the note, the sidebar row's **⋯** menu, or **File → Export Note as PDF…**. A4 pages, dark
text on white in the app's fonts whatever its theme, the title on top, page numbers, clickable
web links, text selectable, and a bookmark per heading (nested by level). A heading stays with
what follows it; long paragraphs, code and tables continue on the next page (tables repeat
their header row). Images and Mermaid diagrams are included; custom blocks show their source,
properties and syntax colors are left out. To export the note as slides instead, see
[Slides → Export](slides.md#export).

## Mentions

Type `@` in a note's text, or in a task's notes, to mention a page, like Notion. A menu with its
own search field lists your notes (recent first, with their parent path); type to filter, ↑↓
Enter to insert. To point at a section, Tab, `#` or the chevron on a row lists that page's
headings (⇧Tab or Backspace on an empty search goes back); pick **Whole page** or a heading.
Esc, a leading space or a space with no match puts `@…` back as text; Backspace on an empty
search drops the `@`.

A mention shows the page's title (and `› Section`) in the accent colour; click it (⌘-click while
editing that block) to open the page, scrolled to the section. A mention is inline text, never a
sub-page: mentioning a page doesn't move it. Labels are refreshed when you open the note or task
holding them, so renaming a page or a heading doesn't leave stale names.

Sections are found by their heading text. When the heading is renamed or removed, the mention
falls back to the whole page: it shows just the page title and opens the page at the top. It
keeps pointing at the old heading, so it finds the section again if the heading comes back.

The mentioned page lists its backlinks under the content, **Mentioned in N pages and N tasks**:
each page or task that mentions it (click to open), the line with the mention, and a `#` chip
for the section it points at (click to scroll there).

Properties under the title: Created, Edited, Tags (the task categories; + toggles), and any
number of your own text properties ("Add a property" → name, Enter → value). Click a value to
edit it; URL values get an open button; hover a row to remove it.

A note with headings shows an outline at the document's top right: a dash per heading (longer
for higher levels), the section being read highlighted. Hover it to list the titles; click one
to scroll there.

## Block editor

Notes and task notes share one editor. Every paragraph, heading, list item, to-do, quote, code
fence, table and divider is a block. Blocks show formatted; click one to edit it in place,
formatting and all: Markdown markers stay hidden. With the caret in a link a card shows its URL
(click to open) with edit, copy and remove. Edit (or ⌘K) opens a popover with the link's title
and URL (Tab switches, Enter saves, Esc cancels); ⌘K on selected text makes it a link. Bare
`https://` URLs are links too. Pressing on text puts the caret there and dragging selects it,
like Notion; ⌘C copies plain text (formatting kept when pasted back into a note). A click on a
link opens it (⌘-click while editing that block). Untouched blocks are saved byte for byte, so
the file stays yours.

| Input | Effect |
|---|---|
| `/` in an empty block | Block menu with its own search field (type to filter, ↑↓/Tab Enter; Esc, a space or no match puts `/…` back as text; Backspace on an empty search drops the `/`); also the + handle on hover |
| `@` after a space or at the start | Mention a page or one of its sections ([Mentions](#mentions)) |
| `# ` `## ` `### ` · `- ` · `1. ` · `[] ` · `> ` · ```` ``` ```` · `---` | Turn the block into heading · bullet · numbered · to-do · quote · code · divider |
| Enter / ⇧Enter | New block (lists continue; Enter on an empty item leaves the list) / line break |
| Extra blank lines | Blank lines beyond the one Markdown needs between blocks show as empty text blocks in Rich text (Enter on an empty line adds one) and are saved as extra blank lines |
| Backspace at start | Turn into text, then join with the block above |
| ↑ ↓ ← → at an edge · Tab / ⇧Tab | Move between blocks (a sub-page, diagram or image row is selected, not opened: Enter opens the page, or the diagram/image full-window; hover Edit for a diagram's source) · nest / un-nest list items (markers change with depth: • ◦ ▪, 1. a. i.) |
| ⌘B ⌘I ⌘E ⌘⇧X ⌘K | Bold, italic, code, strikethrough, link (⌘K on a link edits its title and URL; pasting a URL over selected text links it). Selecting text also shows a toolbar with the same actions. A format applies to the whole selection (removed only if all of it has it already); overlaps merge and spaces stay outside the markers. Typing at the end of formatted text or a link continues it: → there first steps out (the caret stays put, what you type next is plain), and ⌘B ⌘I ⌘E ⌘⇧X with no selection inside that format type on without it |
| ⌘Enter in code | Leave the code block |
| Enter · Tab / ⇧Tab · `}` `)` `]` in code | New line at the same indent (one deeper after `{` `(` `[` `:`) · indent / un-indent the lines under the caret or selection (Tab with no selection inserts four spaces) · on a blank indented line, steps back one level |
| Esc while editing · ⇧↑/⇧↓ at a block's edge | Select the block (then ↑↓ move, ⇧↑↓ extend, Enter edits, Esc leaves) |
| Drag inside a block (not being edited) | Select its text as shown, ⌘C copies it; a plain click edits the block |
| Drag from one block onto another · shift-click · ⌘A twice | Select a run of blocks |
| ⌘C ⌘X ⌘V on selected blocks | Copy / cut as Markdown, paste after; pasted into a line, Markdown that is a block of its own (several blocks, a diagram, code, table or divider; a heading, list item, quote or image into an empty line) splits it and goes in as blocks |
| Backspace · ⌘D · ⌘⇧↑/↓ · Tab | Delete · duplicate · move up/down · nest (selected blocks, or the block being edited) |
| ⌘Z / ⌘⇧Z | Undo / redo (typing in the open block first, then block changes) |
| Drag ⋮⋮ | Move the block (or the whole selection); a line shows where it lands. Onto the middle of a page block (it lights up): moves them to the end of that page (its top or bottom edge still means before / after it); ⌘Z takes them back out of it, ⌘⇧Z moves them again |
| Click ⋮⋮ or right-click a block | Turn into, copy, duplicate, move up/down, delete. Right-click on a link instead offers Open, Copy, Edit and Remove link; on text selected in the block being edited, Cut, Copy and Paste |
| Code (`/code`, or ```` ``` ````) | Syntax colors as you type, the same as when it's shown. The language sits top left: click it (hover shows ▾) for the menu of languages (the fence's info string, ```` ```python ````; anything after the language, like `title=x`, is kept); **Mermaid diagram** turns it into a diagram. **Copy** (top right, on hover) copies the code |
| Table (`/table`, or any GFM table) | Click a cell to edit it; Tab / ⇧Tab and ←→ at an edge walk cells (Tab past the last adds a row); ↑↓ change rows; Enter goes down (adds a row at the bottom); ⌘Enter leaves. Hover + bars add a row / column; right-click a cell (only it is marked) to insert or delete rows and columns or copy it; on a link or selected text in a cell, the same menus as elsewhere. Saved as a padded GFM table, column alignment kept |

## Markdown mode

**Markdown** (top right of a note, or on task notes) edits the note's source as text, in color:
headings, bold and italic, inline code, links and fenced code in its own language's colors,
with markers (`#`, `**`, `-`, ```` ``` ````) and comments muted. It sits in a card like a code block; its
copy button (top right, on hover) copies the whole source.

Switching keeps your place: **Markdown** puts the caret where it was in the block you're editing
(or last edited, or the first selected block) and scrolls there; **Rich text** (or Esc) opens the
block the caret is in, at the same spot (blocks that don't edit in place, like diagrams and
images, are selected).

| Input | Effect |
|---|---|
| Enter in a list item, to-do or quote | Next line starts with the same marker (numbers count up, to-dos unchecked); Enter on an empty item ends the list. Not inside code fences |
| ⌘B ⌘I ⌘E ⌘⇧X | Wrap the selection in `**` `_` `` ` `` `~~` (again to unwrap; spaces stay outside) |
| ⌘K | `[selection]()` with the caret in the URL; a selected URL becomes `[](url)` |

## Files

Files are plain links in the content. In the block editor:

| Input | Effect |
|---|---|
| `/upload` (Upload file) | Pick files; each is copied next to the note and linked on its own line |
| `/link` (Link file) | Pick files; linked where they are (nothing copied) |
| `/log` (Log entry) | Bullet starting with the current time (`**Nov 20, 14:05** — `), for a work log |
| A line holding only a URL | Labelled when you leave it: Jira → `[PAY-88](…)`, GitLab MR → `!412`, issues → `#7`, GitHub PRs, Confluence pages |
| `/txt` (Text file) | Makes `untitled.txt`, links it and opens it with the name selected: type a name (`body.json`), Enter, paste the content |
| Drag files from Finder | Copied and linked where they're dropped (a line shows where) |

Copies go in `notes/<id>/` (task notes: `tasks/<id>/files/`) and are linked relatively,
`[spec.pdf](<3/spec.pdf>)`; images are embedded (`![…](…)`). Click a link to open it: text
files (≤ 4 MB) open in an editor dialog (line numbers, saved as you type, copy contents, show in
Finder); anything else opens in its default app. Any local link works the same, written by hand
too (relative to the note's folder, `~/…`, absolute, `file://`).

The end of a note lists every file it links to (size, **Linked**, or **Missing** if gone); click
to open, hover to show in Finder. Renaming a new text file in its dialog rewrites its link.
Deleting a link leaves the copied file on disk; deleting a note deletes its folder.

## Markdown extras

Task notes and notes render the same Markdown, plus:

| Syntax | Renders as |
|---|---|
| ```` ```mermaid ```` fence | Every Mermaid diagram type (flowchart, sequence, class, state, ER, gantt, pie, tree view, C4, sankey, …), rendered natively with Mermaid's own layouts (ELK: right-angle edges), in neutral app colors (color only on nodes styled with `classDef`/`style`) or a built-in theme (below), edge labels as chips, sequence actors as avatars with dashed lifelines and long messages/notes wrapped; invalid syntax shows the error and source |
| ```` ```block <name> ```` fence | A [custom block](custom-blocks.md): your script's output |
| Leading `---` YAML block | Property rows (lists as pills) |
| `![](https://…)` | Remote image (fetched by the app) |
| `![](file.png)`, `~/…`, `/abs/…`, `file://…` | Local image; relative paths resolve against the note's folder (`notes/` or `tasks/<id>/`) |

Click a diagram, or an image on its own line, to open it full-window; a click beside it, ✕ or Esc closes. Zoom with a trackpad pinch, ⌘/Ctrl + scroll, ⌘+ / ⌘− / ⌘0 (or + − 0), the zoom buttons top right (click the % to fit again), or double-click the image (again to fit); zoomed past the window, drag or scroll to move around. Diagrams re-render as you zoom, so they stay sharp. Images side by side open together: ←/→ (or the side arrows) step through them, and thumbnails along the bottom jump to one. A diagram's top corner (on hover) has **Theme** and **Edit** (its source). **Theme** gives the diagram its own look: **Default** (Settings → Preferences → Diagrams), **Match app**, or a built-in theme. The choice is a `%% theme: <id>` line at the top of the source (after any frontmatter), a comment other Mermaid renderers ignore. A diagram that sets a Mermaid `theme` in its own config keeps the app look.

Images and diagrams download from the full view (⤓ next to ✕), from their hover ⤓ (**Download** on a diagram), or from **Download as** in the block's ⋮⋮ menu (a row of one image, or a diagram). Pick PNG, JPG or WebP — plus SVG when the image is one (an `.svg` file or a diagram) — then where to save. A bitmap kept in its own format is saved as is; SVGs become bitmaps at 2×, and transparency turns white in a JPG. Diagrams are drawn in the current theme on their card background. The full view's copy button (⧉, a ✓ once done) puts the image on the clipboard as a PNG.

**Pasting images**: ⌘V with an image on the clipboard (screenshot, copied picture) saves it into the note's files folder and embeds it. Images in one paragraph (`![a](<x.png>) ![b](<y.png>)`, which is what several uploaded or dropped images become) sit side by side, up to three per line. To put images side by side, drag one over another: a line shows the left or right side of the image it will land beside. Dragging an image out of a row to between blocks gives it its own line. The ⋮⋮ menu does the same: *Images side by side* (joins it with the image line above; with several image lines selected, joins them all) and *One image per line*. Drag an image's right edge to resize it; the width is kept in the name, `![name|300](<x.png>)`.
