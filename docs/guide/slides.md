# Slides

Any note can be presented as slides, as in Obsidian: ⌘⌥P (View → **Present Note**), the
presentation button at the top of a note, or **Present** in a note's **⋯** menu in the sidebar.
The window goes full screen and shows one 16:9 slide at a time, scaled to the screen; Esc ends
the presentation and leaves full screen.

## Writing slides

| In the note | On the slides |
|---|---|
| A `---` line (a divider block) | Starts the next slide. `---` inside a code fence doesn't count |
| No `---` lines at all | A slide per `#` and `##` heading, so any note presents as is |
| A first slide that doesn't start with a `#` heading | A title slide with the note's title goes first |
| `Note:` at the start of a line | Everything after it on that slide is a speaker note, hidden from the slide |
| Only headings, or a `#` heading with a line or two | Laid out centered, like a title slide |

Everything the note shows works on slides: lists, tables, code, quotes, images, Mermaid diagrams
and custom blocks. A slide too full for the screen shrinks its text until it fits.

## While presenting

| Keys | Action |
|---|---|
| → ↓ Space PageDown Enter, L J N | Next slide |
| ← ↑ ⇧Space PageUp Backspace, H K P | Previous slide |
| Home / End | First / last slide |
| O | Overview: every slide as a grid; click one (or arrows + Enter) to go there |
| S | Speaker notes: the slide's notes, elapsed time (click to restart) and the next slide's title, below the slide |
| T | Next theme |
| F | Full screen on/off |
| B or . | Black screen (any step brings the slide back) |
| Esc | Close the theme picker or overview, then end the presentation |

Moving the mouse shows a small bar at the bottom (previous/next, slide number, overview, speaker
notes, themes, full screen, end); it hides again when the mouse rests. A thin progress line runs
along the bottom edge.

## Themes

**App** (the app's light or dark colors), **White**, **Black**, **Paper** (serif), **Night**,
**Moon**, **Solarized**, **Sky** and **High contrast**. Pick one from the bar's theme button or
with T while presenting, or in Settings → Preferences → **Slides**: that is the default for every
note. A note can choose its own with a `theme` property (or `theme:` in frontmatter at the top of
the body), by id or name (`night`, `high contrast`); a theme picked while presenting such a note
lasts for that presentation only.

How slides change: `transition` property (or frontmatter) `slide` (default), `fade` or `none`.

```markdown
---
theme: paper
transition: fade
---
```
