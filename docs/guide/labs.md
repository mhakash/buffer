# Labs

Small standalone tools in one place: **Labs** in the sidebar (⌘5, View menu) shows a catalog of cards, one per tool. Click a card and the tool takes the whole area under a slim header: **Labs / Diagram**, with the tool's own controls on the right. Click **Labs** in the header to go back to the catalog. The open tool is part of where you are: back/forward (⌘[ ⌘]) moves between the catalog and a tool, each tab keeps its own and is named after its tool (icon and name, e.g. **Diagram**), and **Labs** in the sidebar (or ⌘5) always shows the catalog.

Each tool's text is a plain file in the workspace ([data](data.md)), saved a moment after you stop typing and when you leave the page.

Find and open a tool from search (⌘P: type `diag`, `scratch`, or a word you wrote in it) or with a link: `buffer://labs` is the catalog, `buffer://labs/diagram` a tool ([Links](links.md); ⌘L copies the link to what you have open).

## Diagram

A Mermaid viewer: write the source, the diagram draws a moment after you pause. It looks exactly like a ```` ```mermaid ```` block in a note, including the default look from Settings and a `%% theme: <id>` line in the source. Invalid source shows the error; empty source shows a hint.

The header's **Editor · Split · Preview** control picks what shows: the source alone, both side by side, or the diagram alone. In **Split**, drag the divider between them to resize (each side keeps at least 240 px; the proportion is kept when the window resizes). The view and the split are remembered.

The diagram is shown at its natural size, centred when smaller than the pane and scrolling when larger. Click it for the full view. Hover the preview for:

| Action | Does |
|---|---|
| **Theme** | Picks a look; it is written into the source as a `%% theme:` line (**Default** removes it) |
| **Download** | Saves the diagram as SVG, PNG, JPG or WebP |
| **Full view** | Opens the zoomable full-window view |

## Scratch

A plain-text pad, like Notepad: no formatting, nothing rendered. Paste or type anything. Hover the top right for **Copy** (all the text) and **Clear** (asks first, then empties the pad).
