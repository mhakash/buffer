#!/bin/bash
# Regenerates the README screenshots in docs/screenshots/ from demo data (scripts/demo/seed.py).
# usage: scripts/demo/screenshots.sh     (macOS; needs Screen Recording for the host terminal)
set -euo pipefail
cd "$(dirname "$0")/../.."

out=docs/screenshots
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
swiftc -O scripts/ui/list.swift -o "$tmp/list"
cargo build --release -q
mkdir -p "$out"

# shot NAME APPEARANCE SESSION_JSON: seeds fresh data, opens the app on that view, captures it.
shot() {
    local name=$1 appearance=$2 session=$3 data="$tmp/data-$1"
    python3 scripts/demo/seed.py "$data" >/dev/null
    python3 - "$data" "$appearance" <<'EOF'
import json, sys
p = f"{sys.argv[1]}/settings.json"
s = json.load(open(p)); s["appearance"] = sys.argv[2]; json.dump(s, open(p, "w"))
EOF
    printf '{"window":{"x":80,"y":60,"width":1320,"height":860},%s}' "$session" > "$data/session.json"
    BUFFER_DATA_DIR="$data" perl -e 'alarm 60; exec @ARGV' ./target/release/buffer &
    local pid=$!
    sleep 4 # launch, block scripts, Mermaid, entrance animations
    local win
    win=$("$tmp/list" | awk -v p="$pid" '$2 == p { print $3; exit }')
    screencapture -x -o -l"$win" "$out/$name.png"
    kill "$pid"
    wait "$pid" 2>/dev/null || true
    echo "$out/$name.png"
}

ws() { printf '"workspaces":{"0":{%s}}' "$1"; }

shot tasks dark '"page":"tasks",'"$(ws '"task":10')"
shot notes dark '"page":"notes",'"$(ws '"note":1,"expanded":[1]')"
shot diagram dark '"page":"notes",'"$(ws '"note":2,"expanded":[1]')"
shot blocks dark '"page":"blocks",'"$(ws '"block":"task-summary"')"
shot focus dark '"page":"focus"'
shot tasks-light light '"page":"tasks",'"$(ws '"task":11')"
