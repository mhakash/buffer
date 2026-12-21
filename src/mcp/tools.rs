//! The tool catalog `tools/list` returns. Pure data, so the bridge can answer without the app;
//! `handlers` implements each name. Descriptions are the agent's only docs: keep them exact.

use serde_json::{Value, json};

/// Read-only tools, destructive ones, and the rest (mutating, not destructive).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Write,
    Delete,
}

struct Tool {
    name: &'static str,
    description: &'static str,
    kind: Kind,
    /// Properties of the input object.
    props: Value,
    required: &'static [&'static str],
}

/// What the server tells clients when they connect.
pub const INSTRUCTIONS: &str = "Buffer is the user's personal notes and tasks app; these tools \
act on it live (the app's UI updates as you go). Everything belongs to the active workspace \
(see list_workspaces). Notes are Markdown pages that nest: a sub-page is also a page-link line \
like `[Title](12.md)` (12 = its id) in its parent's content, so keep those lines when rewriting \
a parent. An inline `[@Title](12.md)` (or `12.md#heading-slug`) is a mention, not a sub-page. Note \
tags and task categories are the same list (list_categories). Custom blocks are scripts whose \
Markdown output shows where a note contains a ```block <name> fence. Prefer append over \
rewriting whole notes, and read a note before replacing its content. A link like \
`buffer://note/12?section=setup&workspace=1` names a place in the app (get_note and get_task \
return one as `link`): `note/<id>` or `task/<id>`, a heading slug as `section`, and the \
workspace (switch_workspace first if it isn't the active one); open_link shows it to the user.";

fn tools() -> Vec<Tool> {
    let id = |what: &str| json!({ "type": "integer", "description": what });
    let names =
        |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
    let priority = json!({ "type": "string", "enum": ["urgent", "high", "medium", "low"] });
    let status = json!({ "type": "string", "enum": ["todo", "follow_up", "done"],
        "description": "todo = on the To do list; follow_up = waiting on someone; done" });
    let properties = json!({ "type": "array", "description": "Notion-style properties, in order (replaces the list)",
        "items": { "type": "object", "properties": {
            "name": { "type": "string" }, "value": { "type": "string" } }, "required": ["name"] } });
    let owner = json!({
        "note_id": id("Note the files belong to (give this or task_id)"),
        "task_id": id("Task the files belong to (give this or note_id)"),
    });
    let with_owner = |extra: Value| {
        let mut props = owner.clone();
        if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        props
    };
    vec![
        // ---- tasks ----
        Tool {
            name: "list_tasks",
            description: "List tasks. Open tasks come in To do list order (priority, then the \
                user's manual order); done tasks newest first.",
            kind: Kind::Read,
            props: json!({
                "status": { "type": "string", "enum": ["open", "todo", "follow_up", "done", "all"],
                    "description": "Default open (= todo + follow_up)" },
                "category": { "type": "string", "description": "Only tasks in this category" },
                "query": { "type": "string", "description": "Case-insensitive text in the title or notes" },
                "limit": { "type": "integer", "description": "Default 100" },
            }),
            required: &[],
        },
        Tool {
            name: "get_task",
            description: "One task with its Markdown notes, links and attached files.",
            kind: Kind::Read,
            props: json!({ "id": id("Task id") }),
            required: &["id"],
        },
        Tool {
            name: "create_task",
            description: "Add a task. Unknown categories are created.",
            kind: Kind::Write,
            props: json!({
                "title": { "type": "string" },
                "priority": priority,
                "status": status,
                "categories": names("Category names"),
                "due": { "type": "string", "description": "YYYY-MM-DD" },
                "notes": { "type": "string", "description": "Markdown (checklists `- [ ]`, links, …)" },
            }),
            required: &["title"],
        },
        Tool {
            name: "update_task",
            description: "Change a task; only the fields given change. `notes` replaces the notes, \
                `append_notes` adds Markdown at the end. `categories` replaces the list (unknown \
                ones are created). `due: null` clears the due date.",
            kind: Kind::Write,
            props: json!({
                "id": id("Task id"),
                "title": { "type": "string" },
                "priority": priority,
                "status": status,
                "categories": names("Category names (replaces the list)"),
                "due": { "type": ["string", "null"], "description": "YYYY-MM-DD, or null to clear" },
                "notes": { "type": "string" },
                "append_notes": { "type": "string" },
            }),
            required: &["id"],
        },
        Tool {
            name: "move_task",
            description: "Reorder an open task before or after another open task of the same \
                priority (the To do list's manual order).",
            kind: Kind::Write,
            props: json!({
                "id": id("Task to move"),
                "before": id("Put it just before this task"),
                "after": id("Put it just after this task"),
            }),
            required: &["id"],
        },
        Tool {
            name: "delete_task",
            description: "Delete a task with its notes and files. Permanent.",
            kind: Kind::Delete,
            props: json!({ "id": id("Task id") }),
            required: &["id"],
        },
        // ---- categories ----
        Tool {
            name: "list_categories",
            description: "Categories (= note tags) with how many open/done tasks and notes use each.",
            kind: Kind::Read,
            props: json!({}),
            required: &[],
        },
        Tool {
            name: "create_category",
            description: "Add a category (returns the existing one if the name matches loosely).",
            kind: Kind::Write,
            props: json!({ "name": { "type": "string" } }),
            required: &["name"],
        },
        Tool {
            name: "delete_category",
            description: "Delete a category; its tasks and notes stay, just without it.",
            kind: Kind::Delete,
            props: json!({ "name": { "type": "string", "description": "Category name or id" } }),
            required: &["name"],
        },
        // ---- notes ----
        Tool {
            name: "list_notes",
            description: "The note tree as the sidebar shows it (sub-pages in order).",
            kind: Kind::Read,
            props: json!({
                "parent": id("Only under this note (default: from the top level)"),
                "depth": { "type": "integer", "description": "Levels to include; default all" },
            }),
            required: &[],
        },
        Tool {
            name: "search_notes",
            description: "Notes whose title, properties or text contain the query \
                (case-insensitive), most recently edited first, with a matching line.",
            kind: Kind::Read,
            props: json!({
                "query": { "type": "string" },
                "limit": { "type": "integer", "description": "Default 20" },
            }),
            required: &["query"],
        },
        Tool {
            name: "get_note",
            description: "A note: title, Markdown content (everything after the title line), \
                tags, properties, breadcrumb, sub-pages and attached files. Sub-pages appear in \
                the content as page-link lines like `[Title](12.md)`.",
            kind: Kind::Read,
            props: json!({ "id": id("Note id") }),
            required: &["id"],
        },
        Tool {
            name: "create_note",
            description: "Create a note, or a sub-page when `parent` is given (its page link is \
                added at the end of the parent). Unknown tags are created.",
            kind: Kind::Write,
            props: json!({
                "title": { "type": "string" },
                "content": { "type": "string", "description": "Markdown body (without the title)" },
                "parent": id("Make it a sub-page of this note"),
                "tags": names("Tag (category) names"),
                "properties": properties.clone(),
            }),
            required: &["title"],
        },
        Tool {
            name: "update_note",
            description: "Change a note; only the fields given change. `content` replaces the \
                whole body: removing a page-link line (`[Title](12.md)`) moves that sub-page (and its \
                sub-pages) to the trash, and a page-link line to another note moves that note \
                here. `append` adds Markdown at the end instead. `tags` and `properties` replace \
                the lists.",
            kind: Kind::Write,
            props: json!({
                "id": id("Note id"),
                "title": { "type": "string" },
                "content": { "type": "string" },
                "append": { "type": "string" },
                "tags": names("Tag (category) names"),
                "properties": properties,
            }),
            required: &["id"],
        },
        Tool {
            name: "move_note",
            description: "Move a note with its sub-pages. Give exactly one of: `parent` (a note \
                id to nest it at the end of, or null for the top level), `before` or `after` (a \
                sibling to sit next to).",
            kind: Kind::Write,
            props: json!({
                "id": id("Note to move"),
                "parent": { "type": ["integer", "null"] },
                "before": id("Sibling it goes before"),
                "after": id("Sibling it goes after"),
            }),
            required: &["id"],
        },
        Tool {
            name: "delete_note",
            description: "Delete a note and all its sub-pages, with their files. Permanent.",
            kind: Kind::Delete,
            props: json!({ "id": id("Note id") }),
            required: &["id"],
        },
        // ---- files ----
        Tool {
            name: "list_files",
            description: "Files linked from a note's or task's Markdown (attached or linked).",
            kind: Kind::Read,
            props: owner.clone(),
            required: &[],
        },
        Tool {
            name: "read_file",
            description: "Text of a file linked from a note or task (text files only, up to 1 MB).",
            kind: Kind::Read,
            props: with_owner(json!({
                "name": { "type": "string", "description": "File name or link target, as list_files shows" },
            })),
            required: &["name"],
        },
        Tool {
            name: "add_file",
            description: "Attach a file to a note or task: copy `source_path` (a local file) or \
                write `text` as a new file, then add a link to it at the end of the Markdown \
                (images are embedded).",
            kind: Kind::Write,
            props: with_owner(json!({
                "source_path": { "type": "string", "description": "Absolute path of a file to copy" },
                "text": { "type": "string", "description": "Contents of a new text file" },
                "name": { "type": "string", "description": "File name (required with text)" },
            })),
            required: &[],
        },
        // ---- custom blocks ----
        Tool {
            name: "list_blocks",
            description: "Custom block types of the workspace, and whether it allows their \
                scripts to run. A note uses one with a fence: ```block <name> then `key: value` \
                lines (params), then ```.",
            kind: Kind::Read,
            props: json!({}),
            required: &[],
        },
        Tool {
            name: "get_block",
            description: "A block type's settings and script source.",
            kind: Kind::Read,
            props: json!({ "name": { "type": "string" } }),
            required: &["name"],
        },
        Tool {
            name: "save_block",
            description: "Create or update a block type (only the fields given change). The \
                script reads its params as a JSON object on stdin and prints Markdown on \
                stdout; it runs in the block's folder through the user's login shell.",
            kind: Kind::Write,
            props: json!({
                "name": { "type": "string", "description": "[a-z0-9_-]+, used in fences" },
                "label": { "type": "string" },
                "icon": { "type": "string", "description": "Lucide icon name, e.g. list-checks" },
                "interpreter": { "type": "string", "description": "python3 (default), node, bash, … or empty to run the script itself" },
                "script_file": { "type": "string", "description": "Script file name (default run.py)" },
                "script": { "type": "string", "description": "Script source (required when creating)" },
                "ttl": { "type": "integer", "description": "Seconds a result stays fresh; 0 = refresh by hand" },
                "timeout": { "type": "integer", "description": "Seconds before a run is killed" },
                "params": { "type": "array", "items": { "type": "object", "properties": {
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": ["text", "number", "bool"] },
                    "default": { "type": "string" } }, "required": ["name"] } },
                "env": { "type": "object", "additionalProperties": { "type": "string" },
                    "description": "Extra environment; `secret:NAME` / `config:NAME` read the user's vault" },
            }),
            required: &["name"],
        },
        Tool {
            name: "delete_block",
            description: "Delete a block type and its script. Permanent.",
            kind: Kind::Delete,
            props: json!({ "name": { "type": "string" } }),
            required: &["name"],
        },
        Tool {
            name: "run_block",
            description: "Run a block type once and return its Markdown output (only in a \
                workspace that allows block scripts).",
            kind: Kind::Write,
            props: json!({
                "name": { "type": "string" },
                "params": { "type": "object", "additionalProperties": { "type": "string" },
                    "description": "Fence values; missing params use their defaults" },
            }),
            required: &["name"],
        },
        // ---- workspaces & app ----
        Tool {
            name: "list_workspaces",
            description: "Workspaces (each a folder with its own tasks, notes and blocks) and \
                which one is active.",
            kind: Kind::Read,
            props: json!({}),
            required: &[],
        },
        Tool {
            name: "switch_workspace",
            description: "Make another workspace active (the app switches to it too).",
            kind: Kind::Write,
            props: json!({ "id": id("Workspace id") }),
            required: &["id"],
        },
        Tool {
            name: "create_workspace",
            description: "Create a workspace in a new folder and switch to it.",
            kind: Kind::Write,
            props: json!({ "name": { "type": "string" } }),
            required: &["name"],
        },
        Tool {
            name: "rename_workspace",
            description: "Rename a workspace.",
            kind: Kind::Write,
            props: json!({ "id": id("Workspace id"), "name": { "type": "string" } }),
            required: &["id", "name"],
        },
        Tool {
            name: "show",
            description: "Open a note or task in the app's window for the user.",
            kind: Kind::Write,
            props: owner,
            required: &[],
        },
        Tool {
            name: "open_link",
            description: "Show a `buffer://` link (a note, a note's section, a task, a page) in \
the app's window for the user. `opened` is false when it names nothing that exists.",
            kind: Kind::Write,
            props: json!({ "url": { "type": "string", "description": "A buffer:// link" } }),
            required: &["url"],
        },
    ]
}

/// The `tools` array of a `tools/list` result.
pub fn list() -> Value {
    tools()
        .into_iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description.split_whitespace().collect::<Vec<_>>().join(" "),
                "inputSchema": {
                    "type": "object",
                    "properties": t.props,
                    "required": t.required,
                },
                "annotations": {
                    "readOnlyHint": t.kind == Kind::Read,
                    "destructiveHint": t.kind == Kind::Delete,
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}

#[cfg(test)]
pub fn names() -> Vec<&'static str> {
    tools().into_iter().map(|t| t.name).collect()
}
