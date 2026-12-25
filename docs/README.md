# Docs

| File | Audience | Holds |
|---|---|---|
| [`../README.md`](../README.md) | Visitors on GitHub | What Buffer is, feature list, install, quick dev commands, links here |
| [`guide/`](guide/) | Users | How each feature behaves: inputs, keys, settings, files on disk |
| [`development.md`](development.md) | Builders | Commands, installing, themes, references |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Contributors | Module map, conventions, persistence rules, recipes (Add a page) |
| [`gpui.md`](gpui.md) | Contributors | GPUI/kit pitfalls and their fixes, Windows ones included |
| [`ui-checks.md`](ui-checks.md) | Contributors, agents | Driving a test copy of the app to check UI changes (macOS, Windows) |
| [`../AGENTS.md`](../AGENTS.md) | Coding agents | The essentials: commands, done criteria, delivery rules, what to read first |

## Where a change goes

| You changed | Update |
|---|---|
| A new feature or a big change to one | Details in the matching `guide/` page; a short README **Features** bullet only if it's a headline capability |
| Behaviour, a menu, a setting, a slash command | The matching `guide/` page only |
| Slide syntax (anything `slides::parse` reads) | `guide/slides.md` + the AI prompt `src/slides/prompt.md` (its example deck is checked by `prompt_example_parses`) |
| A keyboard shortcut | `guide/shortcuts.md` (app-wide) or the page's own key table (editor keys → `guide/notes.md`) |
| A data file or its format | `guide/data.md` (what it holds) + `ARCHITECTURE.md` → Persistence (rules for code) |
| A build/install step or a `make` target | `development.md`; README **Install** / **Development** only if the everyday commands change |
| A module, folder or convention | `ARCHITECTURE.md` |
| A GPUI/kit pitfall | `gpui.md` |
| A UI-check tool or step | `ui-checks.md` |
| A whole new area (a page) | New `guide/<area>.md` + a row in README **Documentation** and in this file's table |

## Writing rules

- **README stays short.** Intro, features as one-line bullets, install, a few commands, links. No
  tables of keys, file formats or edge cases there: those go in `guide/`. A feature bullet names
  the capability in a few words (≈8): no option lists, counts, parentheticals or how-to; extend
  an existing bullet before adding one.
- **Each fact lives once.** Link to it (`[Notes](guide/notes.md#block-editor)`) instead of
  repeating it. When something changes, fix it where it lives and delete stale copies.
- **Guide pages describe behaviour, not code.** Say what the user sees and does; module and
  type names belong in `ARCHITECTURE.md`.
- **Lead with the common case.** A short paragraph, then a table for keys, inputs or options
  (two or three columns), then edge cases and migrations last.
- **Name UI exactly as it appears**, in bold (**Allow…**, Settings → Workspaces); keys as
  symbols (⌘⇧F); files, fields and code in backticks.
- **Relative links only**, so they work on GitHub and in an editor. Anchors are the heading in
  lowercase with spaces as `-` (`#secrets--config` for "Secrets & config").
- Check links after moving text: every `](…md…)` target must exist.
