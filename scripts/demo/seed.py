#!/usr/bin/env python3
"""Fill an empty Buffer data dir with demo content for screenshots.

usage: scripts/demo/seed.py DIR      then: BUFFER_DATA_DIR=DIR ./target/debug/buffer

Dates are relative to today, so the Tasks header and due labels always look current.
"""

import json
import os
import sys
from datetime import date, datetime, timedelta, timezone

if len(sys.argv) != 2:
    sys.exit(__doc__)
root = sys.argv[1]
if os.path.exists(root) and os.listdir(root):
    sys.exit(f"{root} is not empty")

now = datetime.now(timezone.utc).replace(microsecond=0)
today = date.today()


def ts(**delta):
    return (now - timedelta(**delta)).isoformat().replace("+00:00", "Z")


def day(n):
    return (today + timedelta(days=n)).isoformat()


def write(rel, content):
    path = os.path.join(root, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(content if isinstance(content, str) else json.dumps(content, indent=2))


# ---------------------------------------------------------------- app-level

write("workspaces.json", {"active": 0, "workspaces": [{"id": 0, "name": "Studio", "blocks_trusted": True}]})
write("settings.json", {"appearance": "dark", "ambient": True, "detail_width": 460, "sidebar_hidden": False})

# ---------------------------------------------------------------- tasks

DESIGN, ENG, MEETING, ADMIN, PERSONAL = 1, 2, 3, 4, 5
categories = [
    {"id": DESIGN, "name": "Design", "color": 0xEC4899},
    {"id": ENG, "name": "Engineering", "color": 0x8B5CF6},
    {"id": MEETING, "name": "Meeting", "color": 0x06B6D4},
    {"id": ADMIN, "name": "Admin", "color": 0xF97316},
    {"id": PERSONAL, "name": "Personal", "color": 0x10B981},
]

tasks = []
notes_md = {}
next_id = 10


def task(title, priority, cats=(), due=None, created=None, done=None, follow_up=None, notes=None):
    global next_id
    tid = next_id
    next_id += 1
    t = {
        "id": tid,
        "title": title,
        "priority": priority,
        "sort_order": len(tasks),
        "categories": list(cats),
        "created_at": created or ts(days=2, hours=tid - 10),
        "completed_at": done,
        "due": due,
        "updated_at": done or ts(minutes=7 * (tid - 9)),
    }
    if follow_up:
        t["follow_up_at"] = follow_up
    tasks.append(t)
    notes_md[tid] = notes or ""
    return tid


task("Ship onboarding v2", "urgent", [ENG, DESIGN], due=day(0), notes="""\
## Scope

Replace the three-step wizard with a single page that saves as you go.

- [x] Audit drop-off in the current flow
- [x] Wireframes signed off
- [ ] Wire up autosave
- [ ] Empty states for every section
- [ ] QA pass on small windows

## Links

- [Design spec](https://example.com/specs/onboarding-v2)
- [Tracking issue](https://example.com/issues/482)

> Keep the copy short: one sentence per step, no jargon.
""")
task("Fix flaky sync test on CI", "high", [ENG], due=day(1), notes="""\
Fails about 1 in 20 runs, always on the second retry.

- [x] Reproduce locally with `--test-threads=1`
- [ ] Add a timeout around the fake clock
""")
task("Review pricing page copy", "high", [DESIGN], due=day(2))
task("Prepare Thursday demo", "medium", [MEETING], due=day(3), notes="""\
- [ ] Record a 2 minute walkthrough
- [ ] Seed demo data
- [ ] Dry run with Sam
""")
task("Update icon set to 2px stroke", "medium", [DESIGN])
task("Write release notes for 1.4", "medium", [ENG], due=day(4))
task("Renew domain and SSL", "low", [ADMIN], due=day(9))
task("Book flights for offsite", "low", [PERSONAL])
task("Plan Q3 roadmap review", "medium", [MEETING], due=day(-1))

task("Wait for legal on new ToS", "medium", [ADMIN], follow_up=ts(days=1))
task("Vendor quote for new laptops", "low", [ADMIN], follow_up=ts(days=3))

task("Migrate analytics to new schema", "high", [ENG], done=ts(hours=3))
task("1:1 with Priya", "medium", [MEETING], done=ts(hours=5))
task("Export Figma components", "medium", [DESIGN], done=ts(hours=6))
task("Expense report", "low", [ADMIN], done=ts(days=1))
task("Refactor settings store", "medium", [ENG], done=ts(days=2))

write("tasks.json", {"version": 2, "next_id": next_id, "categories": categories, "tasks": tasks})
for tid, md in notes_md.items():
    write(f"tasks/{tid}/task.json", {})
    write(f"tasks/{tid}/notes.md", md)

# ---------------------------------------------------------------- notes

index = []


def note(nid, title, body, parent=None, children=(), tags=(), props=(), age=1):
    index.append({
        "id": nid,
        "created_at": ts(days=age + 3),
        "updated_at": ts(hours=age),
        "title": title,
        "tags": list(tags),
        "props": [{"name": n, "value": v} for n, v in props],
        **({"parent": parent} if parent else {}),
        **({"children": list(children)} if children else {}),
    })
    write(f"notes/{nid}.md", f"# {title}\n\n{body}")


note(1, "Product launch", """\
Everything for the 1.4 launch in one place. Sub-pages hold the details.

[Launch plan](2.md)

[Meeting notes](3.md)

[Research](4.md)

## Status

| Area | Owner | State |
|---|---|---|
| Onboarding | Alex | In review |
| Pricing | Sam | Drafting |
| Docs | Priya | Done |

## Open tasks by category

```block task-summary
```
""", children=(2, 3, 4), tags=(ENG, DESIGN), props=(("Status", "In progress"), ("Target", "End of month")), age=1)

note(2, "Launch plan", """\
## Timeline

```mermaid
flowchart LR
  A[Spec] --> B[Design]
  B --> C[Build]
  C --> D[Beta]
  D --> E[Launch]
  C --> F[Docs]
  F --> E
```

## Checklist

- [x] Freeze scope
- [x] Beta invite list
- [ ] Press kit
- [ ] Announcement post
  - [ ] Draft
  - [ ] Screenshots
  - [ ] Review with Sam

## Risks

1. Sync migration takes longer than planned
2. App review delays
   1. Submit a week early
   2. Keep the web build ready
""", parent=1, tags=(ENG,), props=(("Owner", "Alex"),), age=2)

note(3, "Meeting notes", """\
## Weekly sync

**Attendees:** Alex, Priya, Sam

- Beta feedback is mostly about *speed*, which is good news
- Pricing page needs one more pass on the **annual plan** wording
- Ship the docs site before the announcement

> Decision: launch on Tuesday, not Monday.

### Follow-ups

- [ ] Sam: final pricing copy
- [ ] Priya: docs redirects
""", parent=1, tags=(MEETING,), age=3)

note(4, "Research", """\
Notes from twelve user interviews.

- People keep tasks and notes in *different* apps and lose context switching
- Most want plain files they can sync and grep
- Keyboard first, but drag and drop for ordering

`grep -r "TODO" notes/` was mentioned twice, unprompted.
""", parent=1, age=5)

note(5, "Reading list", """\
- [x] *Shape Up*, Ryan Singer
- [ ] *The Design of Everyday Things*, Don Norman
- [ ] *A Philosophy of Software Design*, John Ousterhout
- [ ] *Working in Public*, Nadia Eghbal
""", tags=(PERSONAL,), age=4)

note(6, "Snippets", """\
```bash
# Release build and install
make install
```

```rust
fn main() {
    println!("Hello, Buffer");
}
```
""", tags=(ENG,), age=6)

write("notes.json", {"version": 3, "next_id": 7, "notes": index})

# ---------------------------------------------------------------- custom block

write("blocks/task-summary/block.json", {
    "label": "Task summary",
    "icon": "chart-bar",
    "interpreter": "python3",
    "script": "run.py",
    "ttl": 60,
    "timeout": 10,
    "params": [{"name": "status", "kind": "text", "default": "open"}],
    "env": {},
    "revision": 1,
})
write("blocks/task-summary/run.py", '''\
"""Open tasks per category, read from the workspace's tasks.json."""
import json
from collections import Counter
from pathlib import Path


def run(params):
    data = json.loads((Path(__file__).resolve().parents[2] / "tasks.json").read_text())
    names = {c["id"]: c["name"] for c in data["categories"]}
    open_tasks = [t for t in data["tasks"] if not t.get("completed_at")]
    counts = Counter(names.get(c, "Other") for t in open_tasks for c in t["categories"])
    rows = "\\n".join(f"| {n} | {k} |" for n, k in counts.most_common())
    return f"| Category | Open |\\n|---|---|\\n{rows}\\n\\n**{len(open_tasks)}** open in total."
''')

# ---------------------------------------------------------------- focus

sessions = []
for d in range(0, 6):
    for k in range(4 - d % 3):
        sessions.append({"ended_at": ts(days=d, hours=2 + 2 * k), "minutes": 25})
write("focus.json", {"focus_minutes": 25, "sessions": sorted(sessions, key=lambda s: s["ended_at"])})

print(f"seeded {root}")
