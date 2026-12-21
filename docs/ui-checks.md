# Checking the UI

How to see a change working in the real app. Always run a test copy against a throwaway data folder (`BUFFER_DATA_DIR`), never the user's real one, and stop it when done.

## macOS

Screen recording + Accessibility are granted to the host app, so verify visual changes yourself. Helpers in `scripts/ui/` (compile once: `swiftc -O scripts/ui/X.swift -o <scratch>/X`):

| Tool | Use |
|---|---|
| `list` | on-screen windows front→back: owner, PID, window id, bounds |
| `top X Y` | owner of the topmost window at a point — check before **every** click |
| `move PID X Y` | move that app's window (AX) |
| `raise PID` | bring that app's window to the front (AX), e.g. when another app covers it |
| `mouse move\|click\|dclick\|rclick X Y`, `mouse drag X Y X2 Y2` | post mouse events (global points; `dclick` sets the click count) |
| `key text "abc"`, `key code N [cmd] [shift] [alt]` | type into the focused app (36 return, 48 tab, 51 delete, 53 esc, 24 `=`); `text` doesn't reach key handlers matching `keystroke.key`: use `code` |
| `frames IN.mov DIR t…` / `sheet OUT.png COLS imgs…` | pull frames from a recording / contact sheet |

1. Launch: `(BUFFER_DATA_DIR=<scratch>/wd perl -e 'alarm 600; exec @ARGV' ./target/debug/buffer &)` — the alarm guarantees it quits.
2. The user's installed Buffer opens at the **same position**; `move` the test window clear of it (activation alone won't raise an unbundled binary) and confirm with `top` before clicking — never click into the real app. `make dev` (bacon) may also be running a `buffer` that relaunches on every build: pick your window by the PID you launched (`$!`, perl `exec` keeps it), never by owner name, and check `list`'s first row is that PID before each click/key. Restore any window you moved.
3. Click the title bar to activate (hover states need an active window), then drive with `mouse`.
Screenshots are in pixels (2× on Retina): global point = window origin + pixel / 2.
4. Stills: `screencapture -x -o -l<window id> out.png` (works while occluded). Animations: `screencapture -x -v -V 3 -R x,y,w,h rec.mov` in the background, act, then `frames` + `sheet` (stills are too slow to catch <300 ms motion).
   If `screencapture` says "could not create image" (agent host lacks Screen Recording), check diagrams without it: temporarily write the final SVG from `render_diagram` to a file and rasterize it with `download::encode` in a throwaway test (real font metrics; the test renderer's measurer is off).
5. `osascript` has no assistive access: use it only to read the frontmost process. Kill the test app and clean up afterwards.

A test app started in the background dies when the agent's shell call ends: launch and drive it in the same call. MCP tools need no clicking: start the app with `BUFFER_DATA_DIR`, then pipe JSON-RPC lines (`initialize`, `tools/call`) into `BUFFER_DATA_DIR=… ./target/debug/buffer mcp`. A bridge that finds no app starts one itself in its own process group, so kill that one by PID (check its `BUFFER_DATA_DIR` with `ps eww`).

## Windows

`scripts/ui/win.ps1` drives the app: state, top, move, front, show, click/dclick/rclick/drag with a hand-like glide, key, text, shot; it refuses a click whose window isn't the given PID. Launch with `$env:BUFFER_DATA_DIR` set to a throwaway folder, keep the PID from `Start-Process -PassThru`, stop it when done. `SendMessage(hwnd, WM_NCHITTEST, …)` tells what a point is to Windows (1 client, 2 caption, 8/9/20 min/max/close).
