# Development

## Commands

| Command | Does |
|---|---|
| `make install` | Builds a release, installs `~/Applications/Buffer.app`, relaunches it |
| `make dev` | Rebuilds and relaunches on every save, throwaway data in `/tmp/buffer-dev` (`brew install bacon`; job in `bacon.toml`) |
| `make run` | `cargo run` (debug build, **your real data**) |
| `make test` | Unit tests, plus UI tests in headless windows (`#[gpui_kit::test]`, kit `test-support` enabled for tests only; see `editor/rich/tests.rs`) |
| `make icon` | Regenerates `assets/AppIcon.icns` from `scripts/make_icon.swift` |
| `BUFFER_DATA_DIR=/tmp/wd cargo run` | Debug build against a throwaway data folder |
| `scripts/demo/seed.py DIR` | Fills an empty folder with demo tasks, notes, a custom block and focus history (dates relative to today) |
| `scripts/demo/screenshots.sh` | Regenerates the README screenshots in `docs/screenshots/` from that demo data (needs Screen Recording for your terminal) |

macOS needs only the Xcode Command Line Tools: gpui-kit enables GPUI's `runtime_shaders`, which
compiles Metal shaders at startup instead of requiring the full Xcode `metal` compiler.

Rust 1.100.1 is pinned in `rust-toolchain.toml`. gpui-kit 0.12 uses `str::trim_prefix`, stable
since Rust 1.100. That pin is honored by rustup's `cargo` (`~/.cargo/bin` ahead of Homebrew).

## Windows

Needs Windows 10 1803+ (AF_UNIX sockets, for MCP) or 11 and the **Visual Studio 2022 Build Tools**
with the "Desktop development with C++" workload (MSVC linker + Windows SDK; admin needed once):

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--passive --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

`make` and the `bacon` job are macOS-only; use cargo and the PowerShell scripts:

| Command | Does |
|---|---|
| `cargo build` / `cargo test` | Debug build (first ~25 min, incremental ~30 s) / unit tests |
| `$env:BUFFER_DATA_DIR="$env:TEMP\wd"; cargo run` | Debug build against a throwaway data folder |
| `pwsh scripts\install.ps1` | Builds a release, installs `%LOCALAPPDATA%\Programs\Buffer\buffer.exe` + a Start menu shortcut, relaunches it (`-NoBuild`, `-NoLaunch`) |
| `pwsh scripts\make_ico.ps1` | Regenerates `assets\AppIcon.ico` from `assets/AppIcon.png` (after `make icon`) |

Data lives in `%APPDATA%\Buffer`. Differences from macOS: shortcut hints read `Ctrl+…`; block
scripts run directly (no login shell; the app already has the user's `PATH`), `python3` runs as
`python`, a timeout kills the process tree; `keychain:` values come from Credential Manager; the
`buffer-get` helper is `buffer-get.cmd`. `build.rs` embeds the icon (resource 1, which GPUI
loads for the window and taskbar) and the version into the exe; release builds have no console
window. Pin the app from the Start menu (right-click → Pin to taskbar); the pin survives updates.

Windows-only pitfalls → [gpui.md](gpui.md#windows); driving the app in checks → [ui-checks.md](ui-checks.md#windows).

## Installing

`make install` always installs to `~/Applications` (no admin needed) and removes any old
`/Applications/Buffer.app` and pre-rename `Workdesk.app`, so there's only ever one copy (two
copies = two Dock icons). Re-run it after any code change. The Dock pin and your data survive
updates; pin once with right-click on the Dock icon → Options → Keep in Dock. The rename from
Workdesk is the exception: the old app is removed, so pin Buffer once.

Both installers register the `buffer://` scheme ([Links](guide/links.md)): on macOS through
`CFBundleURLTypes` in the bundle's Info.plist (Launch Services picks it up on `lsregister`); on
Windows under `HKCU\Software\Classes\buffer`. A plain `cargo run` binary isn't registered: test
links against it with `BUFFER_DATA_DIR=… ./target/debug/buffer open 'buffer://…'`.

Bump `version` in `Cargo.toml` with each change (rule in [AGENTS.md](../AGENTS.md)); it shows
at the bottom of the Settings nav and in the app's Info.plist.

## Themes

Colors, radius and fonts live in `themes/buffer.json` (gpui-kit theme format); `ring` is the one
accent; `chart.1`–`chart.5` are the Mermaid diagram palette. In debug builds the running app
reloads the file on save, no rebuild needed; release builds embed it.

## Code

Module map and conventions: [ARCHITECTURE.md](ARCHITECTURE.md). GPUI/kit pitfalls:
[gpui.md](gpui.md). Checking UI changes in a test copy: [ui-checks.md](ui-checks.md). Rules for
coding agents (and a good checklist for humans): [AGENTS.md](../AGENTS.md).

## References

- [GPUI Kit docs](https://gpui-kit.com) · [repo](https://github.com/longbridge/gpui-kit)
- [GPUI README](https://github.com/zed-industries/zed/tree/main/crates/gpui) · [examples](https://github.com/zed-industries/zed/tree/main/crates/gpui/examples)
- [Lucide icons](https://lucide.dev/icons) (names map to `gpui_kit::assets::IconName`)
