# AGENTS.md — Buffer

Personal desktop app in Rust on [GPUI Kit](https://gpui-kit.com) `=0.12.0` (which re-exports its pinned GPUI fork `gpui-pre 0.3.15`). macOS first, also builds on Windows. This file: the rules for changing the code; details live in [docs/](docs/README.md).

## Commands

| Task | Command |
|---|---|
| Build / test / format | `cargo build` · `cargo test` · `cargo fmt` |
| Run against throwaway data | `BUFFER_DATA_DIR=/tmp/wd cargo run` |
| Dev loop (macOS) | `make dev` — rebuilds and relaunches on save |
| Install for the user | `make install` (macOS) · `pwsh scripts\install.ps1` (Windows) — quits and relaunches their app |

More (icons, Windows setup) → [docs/development.md](docs/development.md).

Done = `cargo fmt` + `cargo build` with **zero warnings** + `cargo test` green. Ignore the `block`/`proc-macro-error2` future-incompat note (upstream).

## Delivering a change

1. Bump `version` in `Cargo.toml` (minor = a new capability worth a README feature line; patch = fixes and polish, even if committed as `feat:`). The user checks it in Settings to confirm an update.
2. Update the docs if behaviour, shortcuts, data format or build steps changed — where each goes: [docs/README.md](docs/README.md#where-a-change-goes).
3. Install only when the user wants the installed app updated.
4. Commit only after the user confirms; on `main`, conventional style (`feat:`, `fix:`, `chore:`, `docs:`). Repo is local-only (no remote).

## Before you change

| Touching | Read first |
|---|---|
| Structure, data formats, UI conventions | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| GPUI/kit code (focus, input, layout, title bar, drag/drop, SVG, animation) | [docs/gpui.md](docs/gpui.md) — check APIs against the pinned sources it names, not online docs |
| Platform code (`cfg(unix)`/`cfg(windows)`) | [docs/development.md](docs/development.md#windows), [docs/gpui.md → Windows](docs/gpui.md#windows) |
| Seeing a change in the real app | [docs/ui-checks.md](docs/ui-checks.md) |

## Don't

- Don't touch the user's real data dir in tests or manual checks — always set `BUFFER_DATA_DIR`.
- Don't add other UI libraries alongside gpui-kit, a direct `gpui` dependency, or git dependencies without asking — they must match the kit's pinned GPUI.
- Don't edit `Cargo.lock` by hand; don't commit `target/`.
- Don't add clutter: the user wants a minimal UI. Secondary actions go on hover, not always-visible.
- Don't build features for one service or vendor (Jira, GitLab, …) when the user names one as an example: build the general mechanism (e.g. custom blocks) and leave specific integrations to user content.
