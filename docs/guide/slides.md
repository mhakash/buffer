# Slides

Any note presents as slides: ⌘⌥P (View → **Present Note**), the presentation button at the top of
a note, or **Present** in a note's **⋯** menu in the sidebar. On one screen the window goes full
screen; with a second display the slides go full screen there and this window becomes the
[presenter view](#presenter-view). Esc ends the presentation.

The syntax borrows from reveal.js, Obsidian Advanced Slides, Slidev, Marp and Deckset, so decks
written for those mostly work.

## Writing slides

**Let an AI write it**: **Copy slides prompt for AI** (the **⋯** menu at the top of a note, a
note's **⋯** menu in the sidebar, or **File**) copies instructions covering everything below.
Paste them into Claude, ChatGPT, Cursor or any LLM with what the talk is about (or your notes),
then paste the Markdown it returns into a note's **Markdown** mode. An agent with Buffer's
[MCP tools](agents.md) can create the note itself. **Settings → Prompts** shows the built-in
prompt (**Show**, **Copy**) and keeps **Your instructions** (theme, tone, length, audience…),
added after it every time it's copied; they win where they differ from its guidance.

| In the note | On the slides |
|---|---|
| A `---` line | Starts the next slide (not inside a code fence) |
| No `---` lines at all | A slide per `#` and `##` heading, so any note presents as is |
| `Note:` at the start of a line | The rest of the slide is speaker notes |
| `^ ` at the start of a line | That line is a speaker note |
| A first slide without a `#` heading | A title slide goes first: the note's title, `subtitle`, `author · date` |
| Only headings, or a `#` heading with a line or two | Centered, like a title slide |

Everything a note shows works on slides: lists, tables, code (with the same syntax colors, in
the slide theme's light or dark set), quotes, images, Mermaid diagrams, custom blocks. A slide too full for the screen shrinks its text until it fits.

### Builds

| Write | Effect |
|---|---|
| `+ item` instead of `- item` | Each item appears on its own press |
| `incremental: true` (deck) or `<!-- incremental -->` (slide) | Every list builds that way |
| `. . .` or `<!-- pause -->` on its own line | Everything below waits for the next press |
| `<!-- fragment -->` after a paragraph, or alone above it | That block appears on its own press |
| ` ```rust {1-2\|4\|6-8} ` | Code highlights each range in turn, one press each (`[1-2\|4]` works too) |

The block just revealed fades up; blocks still to come keep their space, so nothing jumps.

### Columns

`<!-- column -->` (or `[.column]`, `::left::` / `::right::`) starts a column; what comes before the
first one spans the slide. `<!-- column: 2 -->` makes that column twice as wide.

```markdown
## Before and after
<!-- column -->
- Slides in another app
<!-- column -->
- The note is the deck
```

### Images

| Write | Effect |
|---|---|
| `![bg](img.png)` | Fills the slide behind the text |
| `![bg right 40%](img.png)`, `![bg left](…)` | Beside the text, taking that share (default 50%) |
| `… contain` / `… dim` | Fit without cropping / darken behind white text |
| `![w:400](img.png)`, `![h:50%](…)` | Inline image sized in points (on a 1280-wide slide) or % |

### Per-slide directives

An HTML comment anywhere on a slide: `<!-- layout: section -->`, several at once as
`<!-- bg: #1e3a5f transition: fade -->` or `<!-- slide bg="navy" -->`.

| Directive | Values |
|---|---|
| `layout` (or `class`) | `default`, `center`, `cover`, `section` (accent bar, larger), `statement` (one big line), `quote` (a large quote, the line under it as attribution) |
| `bg` | A color (`#hex`, `rgb()`, a CSS name) or an image path |
| `theme`, `transition` | As for the deck, this slide only |
| `hide` | Skipped while presenting; dimmed in the overview |
| `numbers: false`, `footer: …` | Slide number / footer for this slide |

### Deck settings

Frontmatter at the top of the body, or note properties:

| Key | Values |
|---|---|
| `theme` | A [theme](#themes) id or name |
| `transition` | `slide` (default), `fade`, `zoom`, `none` |
| `subtitle`, `author`, `date` | Lines on the generated title slide |
| `title-slide` | `false`: no generated title slide |
| `footer` | Text at the bottom left of every slide but the cover |
| `numbers` | `false` hides slide numbers |
| `incremental` | `true`: every list builds |
| `duration` | Talk length in minutes: the presenter view counts down |
| `aspect` | `16:9` (default), `4:3`, `16:10`, … |

```markdown
---
theme: night
subtitle: Planning for Q3
author: Sam Lee
duration: 20
footer: Q3 kickoff
---
```

## While presenting

| Keys | Action |
|---|---|
| → ↓ Space N PageDown Enter | Next build, then next slide |
| ← ↑ ⇧Space P PageUp Backspace | Previous (the previous slide comes back fully built) |
| ⇧→ ⇧← | Next / previous slide, skipping builds |
| Home / End | First / last slide |
| a number, then Enter | Go to that slide |
| O | Overview grid: click a slide, or arrows + Enter |
| S | [Presenter view](#presenter-view) on/off |
| A | Audience window on/off |
| F | Full screen on/off |
| T | Next theme |
| B or . / W or , | Black / white screen |
| L | Laser pointer: a red dot follows the mouse |
| D, C | Draw on the slide (drag); clear this slide's drawing |
| R | Restart the timer |
| ? | All of these |
| Esc | Pen or laser off, screen back, then end the presentation |

Moving the mouse shows a bar at the bottom with the same actions; it hides when the mouse rests.
A thin progress line runs along the bottom edge.

## Presenter view

The current slide (pointer and pen work on it and show on the audience's screen), the next slide or
next build, the speaker notes (+ / − resize them), elapsed time (click to restart), time left
against `duration` (amber under two minutes, red when over) and the clock.

**Audience window** (A): a second window showing only the slides. With another display it opens
there full screen; on one screen it is a plain window to share in a video call while you keep the
presenter view. Keys typed in it drive the show too; F there makes it full screen.

## Export

**File → Export Slides as PDF…** / **as PowerPoint…**, the **⋯** menu at the top of an open
note, or the same items in a note's **⋯** menu in the sidebar (the note needn't be
open). Each slide is exported fully built, in its own theme; hidden slides are left out. (The
same menus' **Export as PDF** prints the note as a document instead:
[Notes → Export as PDF](notes.md#export-as-pdf).)

| | PDF | PowerPoint (.pptx) |
|---|---|---|
| Text | Vector, fonts embedded | Editable text boxes in the same fonts |
| Links | Clickable | Clickable |
| Tables | Drawn | Real tables |
| Speaker notes | — | Notes pages |
| Navigation | A bookmark per slide | — |

Builds, transitions, code-walkthrough highlights and syntax colors are not exported. Mermaid diagrams export as
pictures, custom blocks as their source, SVG images not at all. A PowerPoint file shows the
fonts installed on the machine that opens it, so line breaks can differ slightly from the app.

## Themes

**App** (the app's light or dark colors), **White**, **Black**, **Paper** (serif), **Night**,
**Moon**, **Solarized**, **Sky** and **High contrast**. Pick one from the bar or with T while
presenting, or in Settings → Preferences → **Slides**: that is the default for every note. A
`theme` setting in a note wins; a theme picked while presenting such a note lasts for that
presentation only.
