# Labs

Small standalone tools in one place: **Labs** in the sidebar (⌘5, View menu) shows a catalog of cards, one per tool. Click a card and the tool takes the whole area under a slim header: **Labs / Diagram**, with the tool's own controls on the right. Click **Labs** in the header to go back to the catalog. The open tool is part of where you are: back/forward (⌘[ ⌘]) moves between the catalog and a tool, each tab keeps its own and is named after its tool (icon and name, e.g. **Diagram**), and **Labs** in the sidebar (or ⌘5) always shows the catalog.

Diagram and Scratch keep their text in a plain file in the workspace ([data](data.md)), saved a moment after you stop typing and when you leave the page.

Find and open a tool from search (⌘P: type `diag`, `excalidraw`, `scratch`, or a word you wrote in one) or with a link: `buffer://labs` is the catalog, `buffer://labs/diagram` a tool ([Links](links.md); ⌘L copies the link to what you have open).

## Diagram

A Mermaid viewer: write the source, the diagram draws a moment after you pause. It looks exactly like a ```` ```mermaid ```` block in a note, including the default look from Settings and a `%% theme: <id>` line in the source. Invalid source shows the error; empty source shows a hint.

The header's **Editor · Split · Preview** control picks what shows: the source alone, both side by side, or the diagram alone. In **Split**, drag the divider between them to resize (each side keeps at least 240 px; the proportion is kept when the window resizes). The view and the split are remembered.

The diagram is shown at its natural size, centred when smaller than the pane and scrolling when larger. Click it for the full view. Hover the preview for:

| Action | Does |
|---|---|
| **Theme** | Picks a look; it is written into the source as a `%% theme:` line (**Default** removes it) |
| **Download** | Saves the diagram as SVG, PNG, JPG or WebP |
| **Full view** | Opens the zoomable full-window view |

## Excalidraw

An explorer for [Excalidraw](https://excalidraw.com) drawings saved as `.excalidraw` files: the list of drawings on the left, the selected one drawn on the right. Drawings are drawn by Buffer itself (no browser): the hand-drawn strokes, fills, arrows, text, images and frames look as in Excalidraw. Text uses Excalidraw's own fonts (Excalifont, Virgil, Comic Shanns, Cascadia, Nunito, Lilita One), which come with Buffer, so it has the same shapes and line breaks; an arrow's line breaks around its label, as in Excalidraw.

**Add** (top right) picks folders or single drawings (other files are greyed out in the dialog); you can also drop them onto the tool. A folder lists every `.excalidraw` file in it and in its subfolders (four levels deep; hidden folders and `node_modules` are skipped), newest first. With nothing added yet, **Use Downloads** adds your Downloads folder. Hover a folder for **Show in Finder** and **Remove from list** (the files are never touched; the open drawing closes if it was in it). Type in **Filter drawings** to narrow the list.

The open drawing is redrawn when its file is saved again (e.g. from excalidraw.com's **Save** to the same file), keeping your view; the list refreshes when you come back to the app and every few seconds while the tool shows.

| To | Do |
|---|---|
| Pan | Drag, or scroll (trackpad) |
| Zoom | Pinch, or ⌘-scroll, at the pointer; `+` / `-`; the **−** / **+** buttons |
| Fit the drawing | Double-click, `F` or ⇧1, or **Fit** |
| 100 % | `0`, or click the zoom percentage |
| Previous / next drawing | ↑ / ↓ (also in full width) |
| Full width | `\`, or **Full width** on hover: hides the drawing list and the sidebar; again to bring back what it hid |

A drawing opens fitted to the view (never above 100 %). Hover the drawing for:

| Action | Does |
|---|---|
| **Full width** | Hides the drawing list and the sidebar (**Exit full width** brings them back) |
| **Theme** | **Match app** (default), **Light**, or **Dark** (Excalidraw's dark mode) |
| **Download** | Saves the drawing as SVG, PNG, JPG or WebP |
| **Show in Finder** | Reveals the file |

The viewer only reads files: editing stays in Excalidraw.

## Scratch

A plain-text pad, like Notepad: no formatting, nothing rendered. Paste or type anything. Hover the top right for **Copy** (all the text) and **Clear** (asks first, then empties the pad).
