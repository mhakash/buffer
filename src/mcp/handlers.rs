//! Each MCP tool, run on the UI thread. Mutations go through the same store methods the UI
//! calls, so saving, the sidebar and open editors behave exactly as if the user did it.

use std::{collections::HashMap, path::Path, thread};

use anyhow::{Context as _, Result, anyhow, bail};
use chrono::NaiveDate;
use futures::{FutureExt, channel::oneshot, future::BoxFuture};
use gpui_kit::{App, Entity};
use serde_json::{Value, json};

use super::Target;
use crate::{
    blocks::{
        self,
        model::{BlockType, Config, Param, valid_name},
    },
    deeplink::{Link, Route},
    files,
    notes::{self, NoteId, NoteStore, Placement},
    tasks::{Category, Id, Priority, Status, Task, TaskStore, category_key},
    workspaces,
};

/// Every tool name `run`/`call` handles, checked against the catalog.
#[cfg(test)]
pub const TOOLS: &[&str] = &[
    "list_tasks",
    "get_task",
    "create_task",
    "update_task",
    "move_task",
    "delete_task",
    "list_categories",
    "create_category",
    "delete_category",
    "list_notes",
    "search_notes",
    "get_note",
    "create_note",
    "update_note",
    "move_note",
    "delete_note",
    "list_files",
    "read_file",
    "add_file",
    "list_blocks",
    "get_block",
    "save_block",
    "delete_block",
    "run_block",
    "list_workspaces",
    "switch_workspace",
    "create_workspace",
    "rename_workspace",
    "show",
    "open_link",
];

/// Largest file `read_file` returns.
const MAX_READ: u64 = 1 << 20;

pub enum Reply {
    Ready(Result<Value>),
    /// Finishes off the UI thread (searching files, running a script).
    Later(BoxFuture<'static, Result<Value>>),
}

pub fn call(tool: &str, args: Value, cx: &mut App) -> Reply {
    let args = Args(args);
    let later = match tool {
        "search_notes" => search_notes(&args, cx),
        "run_block" => run_block(&args, cx),
        _ => return Reply::Ready(run(tool, &args, cx)),
    };
    match later {
        Ok(pending) => Reply::Later(pending),
        Err(err) => Reply::Ready(Err(err)),
    }
}

fn run(tool: &str, args: &Args, cx: &mut App) -> Result<Value> {
    match tool {
        "list_tasks" => list_tasks(args, cx),
        "get_task" => get_task(args, cx),
        "create_task" => create_task(args, cx),
        "update_task" => update_task(args, cx),
        "move_task" => move_task(args, cx),
        "delete_task" => delete_task(args, cx),
        "list_categories" => list_categories(cx),
        "create_category" => create_category(args, cx),
        "delete_category" => delete_category(args, cx),
        "list_notes" => list_notes(args, cx),
        "get_note" => get_note(args, cx),
        "create_note" => create_note(args, cx),
        "update_note" => update_note(args, cx),
        "move_note" => move_note(args, cx),
        "delete_note" => delete_note(args, cx),
        "list_files" => list_files(args, cx),
        "read_file" => read_file(args, cx),
        "add_file" => add_file(args, cx),
        "list_blocks" => list_blocks(cx),
        "get_block" => get_block(args, cx),
        "save_block" => save_block(args, cx),
        "delete_block" => delete_block(args, cx),
        "list_workspaces" => Ok(list_workspaces(cx)),
        "switch_workspace" => switch_workspace(args, cx),
        "create_workspace" => create_workspace(args, cx),
        "rename_workspace" => rename_workspace(args, cx),
        "show" => show(args, cx),
        "open_link" => open_link(args, cx),
        _ => bail!("unknown tool {tool:?} (is the Buffer app older than this bridge?)"),
    }
}

// ---- arguments ----

struct Args(Value);

impl Args {
    /// Present and not null.
    fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key).filter(|v| !v.is_null())
    }

    fn has(&self, key: &str) -> bool {
        self.0.get(key).is_some()
    }

    fn id(&self, key: &str) -> Result<u64> {
        self.opt_id(key)?
            .ok_or_else(|| anyhow!("`{key}` is required"))
    }

    /// Integers, also as strings (some clients send ids that way).
    fn opt_id(&self, key: &str) -> Result<Option<u64>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Number(n)) => n
                .as_u64()
                .map(Some)
                .ok_or_else(|| anyhow!("`{key}` must be a positive integer")),
            Some(Value::String(s)) => s
                .trim()
                .parse()
                .map(Some)
                .map_err(|_| anyhow!("`{key}` must be a positive integer")),
            Some(_) => bail!("`{key}` must be a positive integer"),
        }
    }

    fn str(&self, key: &str) -> Result<&str> {
        self.opt_str(key)?
            .ok_or_else(|| anyhow!("`{key}` is required"))
    }

    fn opt_str(&self, key: &str) -> Result<Option<&str>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => bail!("`{key}` must be a string"),
        }
    }

    fn strings(&self, key: &str) -> Result<Option<Vec<String>>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| anyhow!("`{key}` must be a list of strings"))
                })
                .collect::<Result<_>>()
                .map(Some),
            Some(Value::String(s)) => Ok(Some(vec![s.clone()])),
            Some(_) => bail!("`{key}` must be a list of strings"),
        }
    }

    /// `[{name, value}]`; an object (`{name: value}`) is taken too.
    fn properties(&self, key: &str) -> Result<Option<Vec<(String, String)>>> {
        let text = |v: &Value| match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            v => v.to_string(),
        };
        match self.get(key) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("each of `{key}` needs a `name`"))?;
                    let value = item.get("value").map(text).unwrap_or_default();
                    Ok((name.to_string(), value))
                })
                .collect::<Result<_>>()
                .map(Some),
            Some(Value::Object(map)) => Ok(Some(
                map.iter().map(|(k, v)| (k.clone(), text(v))).collect(),
            )),
            Some(_) => bail!("`{key}` must be a list of {{name, value}}"),
        }
    }

    fn parse<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.get(key)
            .map(|v| serde_json::from_value(v.clone()).with_context(|| format!("`{key}`")))
            .transpose()
    }
}

// ---- reaching the stores ----

struct Stores {
    tasks: Entity<TaskStore>,
    notes: Entity<NoteStore>,
}

/// The window's workspace view; reopens the window if it was closed (the app keeps running).
pub(crate) fn target(
    cx: &mut App,
) -> Result<(
    Entity<crate::workspace::Workspace>,
    gpui_kit::AnyWindowHandle,
)> {
    let live = |cx: &App| {
        cx.try_global::<Target>()
            .and_then(|t| Some((t.workspace.upgrade()?, t.window)))
    };
    if let Some(found) = live(cx) {
        return Ok(found);
    }
    crate::open_main_window(cx);
    live(cx).ok_or_else(|| anyhow!("Buffer's window couldn't be opened"))
}

fn stores(cx: &mut App) -> Result<Stores> {
    let (workspace, _) = target(cx)?;
    let (tasks, notes) = workspace.read(cx).stores(cx);
    Ok(Stores { tasks, notes })
}

// ---- tasks ----

fn status_name(status: Status) -> Value {
    serde_json::to_value(status).unwrap_or_default()
}

fn category_names(ids: &[Id], categories: &[Category]) -> Vec<String> {
    ids.iter()
        .filter_map(|id| categories.iter().find(|c| c.id == *id))
        .map(|c| c.name.clone())
        .collect()
}

fn task_json(task: &Task, categories: &[Category]) -> Value {
    let (done, total) = task.todo_progress();
    let mut out = json!({
        "id": task.id,
        "title": task.title,
        "status": status_name(task.status()),
        "priority": serde_json::to_value(task.priority).unwrap_or_default(),
        "categories": category_names(&task.categories, categories),
        "created_at": task.created_at,
    });
    let fields = out.as_object_mut().expect("object");
    if let Some(due) = task.due {
        fields.insert("due".into(), due.to_string().into());
    }
    if total > 0 {
        fields.insert("checklist".into(), format!("{done}/{total}").into());
    }
    if let Some(at) = task.completed_at {
        fields.insert("completed_at".into(), json!(at));
    }
    if let Some(at) = task.follow_up_at {
        fields.insert("follow_up_since".into(), json!(at));
    }
    out
}

fn task_detail_json(task: &Task, categories: &[Category]) -> Value {
    let mut out = task_json(task, categories);
    let dir = TaskStore::task_dir(task.id);
    let fields = out.as_object_mut().expect("object");
    fields.insert("updated_at".into(), json!(task.updated_at));
    fields.insert("notes".into(), task.notes.clone().into());
    fields.insert("links".into(), json!(task.web_links()));
    fields.insert("files".into(), files_json(&task.notes, &dir));
    out
}

fn find_task(tasks: &Entity<TaskStore>, id: Id, cx: &App) -> Result<Task> {
    tasks
        .read(cx)
        .task(id)
        .cloned()
        .ok_or_else(|| anyhow!("no task {id}"))
}

/// Category ids for names, creating unknown ones.
fn ensure_categories(tasks: &Entity<TaskStore>, names: &[String], cx: &mut App) -> Vec<Id> {
    let mut ids = Vec::new();
    for name in names {
        if let Some(id) = tasks.update(cx, |s, cx| s.ensure_category(name, cx))
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

fn parse_due(args: &Args) -> Result<Option<Option<NaiveDate>>> {
    if !args.has("due") {
        return Ok(None);
    }
    match args.opt_str("due")?.map(str::trim) {
        None | Some("") => Ok(Some(None)),
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .map(|d| Some(Some(d)))
            .map_err(|_| anyhow!("`due` must be YYYY-MM-DD, got {s:?}")),
    }
}

fn list_tasks(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let filter = args.opt_str("status")?.unwrap_or("open");
    let wanted: &[Status] = match filter {
        "open" => &[Status::Todo, Status::FollowUp],
        "todo" => &[Status::Todo],
        "follow_up" => &[Status::FollowUp],
        "done" => &[Status::Done],
        "all" => &Status::ALL,
        other => bail!("unknown status {other:?}"),
    };
    let query = args.opt_str("query")?.map(str::to_lowercase);
    let limit = args.opt_id("limit")?.unwrap_or(100) as usize;
    let store = s.tasks.read(cx);
    let categories = store.categories();
    let category = match args.opt_str("category")? {
        Some(name) => Some(
            find_category(categories, name)
                .ok_or_else(|| anyhow!("no category {name:?}"))?
                .id,
        ),
        None => None,
    };
    let mut tasks: Vec<&Task> = store
        .tasks()
        .iter()
        .filter(|t| wanted.contains(&t.status()))
        .filter(|t| category.is_none_or(|c| t.categories.contains(&c)))
        .filter(|t| {
            query.as_ref().is_none_or(|q| {
                t.title.to_lowercase().contains(q) || t.notes.to_lowercase().contains(q)
            })
        })
        .collect();
    tasks.sort_by(|a, b| {
        a.is_done().cmp(&b.is_done()).then_with(|| {
            if a.is_done() {
                b.completed_at.cmp(&a.completed_at)
            } else {
                (a.priority, a.sort_order, a.created_at).cmp(&(
                    b.priority,
                    b.sort_order,
                    b.created_at,
                ))
            }
        })
    });
    let total = tasks.len();
    let items: Vec<Value> = tasks
        .into_iter()
        .take(limit)
        .map(|t| task_json(t, categories))
        .collect();
    Ok(json!({ "total": total, "tasks": items }))
}

fn get_task(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let task = find_task(&s.tasks, args.id("id")?, cx)?;
    let mut out = task_detail_json(&task, s.tasks.read(cx).categories());
    out["link"] = link(Route::Task(task.id), cx);
    Ok(out)
}

fn create_task(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let title = args.str("title")?.trim().to_string();
    anyhow::ensure!(!title.is_empty(), "`title` is empty");
    let priority: Priority = args.parse("priority")?.unwrap_or_default();
    let status: Option<Status> = args.parse("status")?;
    let due = parse_due(args)?;
    let notes = args.opt_str("notes")?.map(str::to_string);
    let categories = ensure_categories(
        &s.tasks,
        &args.strings("categories")?.unwrap_or_default(),
        cx,
    );
    let id = s.tasks.update(cx, |store, cx| {
        let id = store.add_task(title, priority, categories, Vec::new(), cx);
        if let Some(due) = due {
            store.set_due(id, due, cx);
        }
        if let Some(status) = status {
            store.set_status(id, status, cx);
        }
        if let Some(notes) = notes {
            store.set_notes(id, &notes, cx);
        }
        id
    });
    let task = find_task(&s.tasks, id, cx)?;
    Ok(task_json(&task, s.tasks.read(cx).categories()))
}

fn update_task(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    let task = find_task(&s.tasks, id, cx)?;
    anyhow::ensure!(
        !(args.get("notes").is_some() && args.get("append_notes").is_some()),
        "give `notes` or `append_notes`, not both"
    );
    let title = match args.opt_str("title")? {
        Some(t) if t.trim().is_empty() => bail!("`title` is empty"),
        Some(t) => t.trim().to_string(),
        None => task.title.clone(),
    };
    let priority: Priority = args.parse("priority")?.unwrap_or(task.priority);
    let status: Option<Status> = args.parse("status")?;
    let due = parse_due(args)?;
    let categories = match args.strings("categories")? {
        Some(names) => ensure_categories(&s.tasks, &names, cx),
        None => task.categories.clone(),
    };
    let notes = match (args.opt_str("notes")?, args.opt_str("append_notes")?) {
        (Some(notes), _) => Some(notes.to_string()),
        (None, Some(more)) => Some(append_markdown(&task.notes, more)),
        (None, None) => None,
    };
    s.tasks.update(cx, |store, cx| {
        if title != task.title || priority != task.priority || categories != task.categories {
            store.update_task(id, title, priority, categories, cx);
        }
        if let Some(status) = status {
            store.set_status(id, status, cx);
        }
        if let Some(due) = due {
            store.set_due(id, due, cx);
        }
        if let Some(notes) = notes {
            store.set_notes(id, &notes, cx);
        }
    });
    let task = find_task(&s.tasks, id, cx)?;
    Ok(task_json(&task, s.tasks.read(cx).categories()))
}

fn move_task(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    let (over, before) = match (args.opt_id("before")?, args.opt_id("after")?) {
        (Some(other), None) => (other, true),
        (None, Some(other)) => (other, false),
        _ => bail!("give exactly one of `before` or `after`"),
    };
    let (task, other) = (find_task(&s.tasks, id, cx)?, find_task(&s.tasks, over, cx)?);
    anyhow::ensure!(
        !task.is_done() && !other.is_done() && task.priority == other.priority,
        "only open tasks of the same priority can be reordered"
    );
    s.tasks
        .update(cx, |store, cx| store.reorder_task(id, over, before, cx));
    Ok(json!({ "moved": id }))
}

fn delete_task(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    let task = find_task(&s.tasks, id, cx)?;
    s.tasks.update(cx, |store, cx| store.delete_task(id, cx));
    Ok(json!({ "deleted": id, "title": task.title }))
}

// ---- categories ----

fn find_category<'a>(categories: &'a [Category], name: &str) -> Option<&'a Category> {
    let id: Option<Id> = name.trim().parse().ok();
    let key = category_key(name);
    categories
        .iter()
        .find(|c| Some(c.id) == id || category_key(&c.name) == key)
}

fn list_categories(cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let notes = s.notes.read(cx);
    let tagged: Vec<&[Id]> = notes
        .recent()
        .into_iter()
        .filter_map(|id| notes.note(id).map(|n| n.tags.as_slice()))
        .collect();
    let store = s.tasks.read(cx);
    let items: Vec<Value> = store
        .categories()
        .iter()
        .map(|c| {
            let with = |done: bool| {
                store
                    .tasks()
                    .iter()
                    .filter(|t| t.is_done() == done && t.categories.contains(&c.id))
                    .count()
            };
            json!({
                "id": c.id,
                "name": c.name,
                "color": format!("#{:06x}", c.color),
                "open_tasks": with(false),
                "done_tasks": with(true),
                "notes": tagged.iter().filter(|tags| tags.contains(&c.id)).count(),
            })
        })
        .collect();
    Ok(json!(items))
}

fn create_category(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let name = args.str("name")?;
    let id = s
        .tasks
        .update(cx, |store, cx| store.ensure_category(name, cx))
        .ok_or_else(|| anyhow!("`name` is empty"))?;
    let store = s.tasks.read(cx);
    let category = store.categories().iter().find(|c| c.id == id);
    Ok(json!({ "id": id, "name": category.map(|c| c.name.clone()) }))
}

fn delete_category(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let name = args.str("name")?;
    let category = find_category(s.tasks.read(cx).categories(), name)
        .cloned()
        .ok_or_else(|| anyhow!("no category {name:?}"))?;
    s.tasks
        .update(cx, |store, cx| store.delete_category(category.id, cx));
    Ok(json!({ "deleted": category.name }))
}

// ---- notes ----

fn tag_names(store: &NoteStore, id: NoteId, categories: &[Category]) -> Vec<String> {
    store
        .note(id)
        .map(|n| category_names(&n.tags, categories))
        .unwrap_or_default()
}

fn note_ref(store: &NoteStore, id: NoteId) -> Value {
    json!({ "id": id, "title": store.note(id).map(|n| n.title()) })
}

fn breadcrumb(store: &NoteStore, id: NoteId) -> String {
    store
        .ancestors(id)
        .into_iter()
        .chain([id])
        .filter_map(|a| store.note(a).map(|n| n.title()))
        .collect::<Vec<_>>()
        .join(" / ")
}

fn check_note(store: &Entity<NoteStore>, id: NoteId, cx: &App) -> Result<()> {
    anyhow::ensure!(store.read(cx).exists(id), "no note {id}");
    Ok(())
}

fn list_notes(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let parent = args.opt_id("parent")?;
    if let Some(p) = parent {
        check_note(&s.notes, p, cx)?;
    }
    let depth = args.opt_id("depth")?.unwrap_or(u64::MAX);
    let categories = s.tasks.read(cx).categories().to_vec();
    let store = s.notes.read(cx);
    fn node(store: &NoteStore, id: NoteId, depth: u64, categories: &[Category]) -> Value {
        let note = store.note(id);
        let kids = store.children(Some(id));
        let mut out = json!({
            "id": id,
            "title": note.map(|n| n.title()),
            "tags": tag_names(store, id, categories),
            "updated_at": note.map(|n| n.updated_at),
        });
        let fields = out.as_object_mut().expect("object");
        if depth > 1 {
            let sub: Vec<Value> = kids
                .iter()
                .map(|k| node(store, *k, depth - 1, categories))
                .collect();
            if !sub.is_empty() {
                fields.insert("sub_pages".into(), sub.into());
            }
        } else if !kids.is_empty() {
            fields.insert("sub_page_count".into(), kids.len().into());
        }
        out
    }
    let items: Vec<Value> = store
        .children(parent)
        .into_iter()
        .map(|id| node(store, id, depth, &categories))
        .collect();
    Ok(json!(items))
}

fn search_notes(args: &Args, cx: &mut App) -> Result<BoxFuture<'static, Result<Value>>> {
    let s = stores(cx)?;
    let query = args.str("query")?.trim().to_string();
    anyhow::ensure!(!query.is_empty(), "`query` is empty");
    let limit = args.opt_id("limit")?.unwrap_or(20) as usize;
    let store = s.notes.read(cx);
    let entries = store.search_snapshot();
    let crumbs: HashMap<NoteId, String> = store
        .recent()
        .into_iter()
        .map(|id| (id, breadcrumb(store, id)))
        .collect();
    let dir = NoteStore::dir();
    let (tx, rx) = oneshot::channel();
    thread::spawn(move || {
        let needle = query.to_lowercase();
        let hits: Vec<Value> = notes::search(&entries, &query)
            .into_iter()
            .take(limit)
            .map(|id| {
                let text =
                    std::fs::read_to_string(dir.join(format!("{id}.md"))).unwrap_or_default();
                let snippet = notes::split(&text)
                    .content
                    .lines()
                    .find(|l| l.to_lowercase().contains(&needle))
                    .map(|l| l.trim().chars().take(200).collect::<String>());
                json!({ "id": id, "path": crumbs.get(&id), "match": snippet })
            })
            .collect();
        let _ = tx.send(Ok(json!(hits)));
    });
    Ok(rx
        .map(|r| r.unwrap_or_else(|_| Err(anyhow!("search stopped"))))
        .boxed())
}

fn get_note(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    check_note(&s.notes, id, cx)?;
    let categories = s.tasks.read(cx).categories().to_vec();
    let store = s.notes.read(cx);
    let note = store.note(id).expect("checked");
    let text = store.read(id);
    let content = notes::split(&text).content;
    Ok(json!({
        "id": id,
        "title": note.title(),
        "path": breadcrumb(store, id),
        "parent": store.parent(id).map(|p| note_ref(store, p)),
        "tags": tag_names(store, id, &categories),
        "properties": note.props.iter().map(|p| json!({ "name": p.name, "value": p.value })).collect::<Vec<_>>(),
        "content": content,
        "sub_pages": store.children(Some(id)).into_iter().map(|c| note_ref(store, c)).collect::<Vec<_>>(),
        "files": files_json(content, &NoteStore::dir()),
        "created_at": note.created_at,
        "updated_at": note.updated_at,
        "link": link(Route::Note { id, section: None }, cx),
    }))
}

/// A `buffer://` link to `route` in the active workspace.
fn link(route: Route, cx: &App) -> Value {
    Value::String(Link::here(route, cx).url())
}

fn note_summary(s: &Stores, id: NoteId, cx: &App) -> Value {
    let store = s.notes.read(cx);
    json!({
        "id": id,
        "title": store.note(id).map(|n| n.title()),
        "path": breadcrumb(store, id),
    })
}

/// Makes the note's tags exactly `names` (unknown ones are created).
fn set_tags(s: &Stores, id: NoteId, names: &[String], cx: &mut App) {
    let wanted = ensure_categories(&s.tasks, names, cx);
    let current = s
        .notes
        .read(cx)
        .note(id)
        .map(|n| n.tags.clone())
        .unwrap_or_default();
    s.notes.update(cx, |store, cx| {
        for tag in current.iter().filter(|t| !wanted.contains(t)) {
            store.toggle_tag(id, *tag, cx);
        }
        for tag in wanted.iter().filter(|t| !current.contains(t)) {
            store.toggle_tag(id, *tag, cx);
        }
    });
}

fn set_properties(s: &Stores, id: NoteId, props: &[(String, String)], cx: &mut App) {
    s.notes.update(cx, |store, cx| {
        let count = store.note(id).map_or(0, |n| n.props.len());
        for _ in 0..count {
            store.remove_prop(id, 0, cx);
        }
        for (name, value) in props {
            store.add_prop(id, name, cx);
            let ix = store
                .note(id)
                .map_or(0, |n| n.props.len().saturating_sub(1));
            store.set_prop_value(id, ix, value, cx);
        }
    });
}

fn append_markdown(existing: &str, more: &str) -> String {
    let existing = existing.trim_end();
    if existing.is_empty() {
        more.to_string()
    } else {
        format!("{existing}\n\n{more}")
    }
}

fn create_note(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let title = args.str("title")?.to_string();
    let parent = args.opt_id("parent")?;
    if let Some(p) = parent {
        check_note(&s.notes, p, cx)?;
    }
    let content = args.opt_str("content")?.map(str::to_string);
    let tags = args.strings("tags")?;
    let props = args.properties("properties")?;
    let id = s.notes.update(cx, |store, cx| {
        let id = store.create(parent, true, cx);
        store.set_title(id, &title, cx);
        if let Some(content) = content {
            store.set_content(id, &content, cx);
        }
        id
    });
    if let Some(tags) = tags {
        set_tags(&s, id, &tags, cx);
    }
    if let Some(props) = props {
        set_properties(&s, id, &props, cx);
    }
    Ok(note_summary(&s, id, cx))
}

fn update_note(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    check_note(&s.notes, id, cx)?;
    let content = args.opt_str("content")?;
    let append = args.opt_str("append")?;
    anyhow::ensure!(
        !(content.is_some() && append.is_some()),
        "give `content` or `append`, not both"
    );
    if let Some(title) = args.opt_str("title")? {
        s.notes
            .update(cx, |store, cx| store.set_title(id, title, cx));
    }
    let content = match (content, append) {
        (Some(content), _) => Some(content.to_string()),
        (None, Some(more)) => {
            let text = s.notes.read(cx).read(id);
            Some(append_markdown(notes::split(&text).content, more))
        }
        (None, None) => None,
    };
    if let Some(content) = content {
        s.notes
            .update(cx, |store, cx| store.set_content(id, &content, cx));
    }
    if let Some(tags) = args.strings("tags")? {
        set_tags(&s, id, &tags, cx);
    }
    if let Some(props) = args.properties("properties")? {
        set_properties(&s, id, &props, cx);
    }
    Ok(note_summary(&s, id, cx))
}

fn move_note(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    check_note(&s.notes, id, cx)?;
    let before = args.opt_id("before")?;
    let after = args.opt_id("after")?;
    let to = match (args.has("parent"), before, after) {
        (true, None, None) => Placement::Inside(args.opt_id("parent")?),
        (false, Some(other), None) => Placement::Before(other),
        (false, None, Some(other)) => Placement::After(other),
        _ => bail!("give exactly one of `parent`, `before` or `after`"),
    };
    if let Placement::Inside(Some(other)) | Placement::Before(other) | Placement::After(other) = to
    {
        check_note(&s.notes, other, cx)?;
    }
    let moved = s.notes.update(cx, |store, cx| store.move_note(id, to, cx));
    anyhow::ensure!(moved, "a note can't go inside itself or its own sub-pages");
    Ok(note_summary(&s, id, cx))
}

fn delete_note(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let id = args.id("id")?;
    check_note(&s.notes, id, cx)?;
    let (title, count) = {
        let store = s.notes.read(cx);
        (store.note(id).map(|n| n.title()), store.subtree(id).len())
    };
    s.notes.update(cx, |store, cx| store.delete(id, cx));
    Ok(json!({ "deleted": id, "title": title, "notes_removed": count }))
}

// ---- files ----

#[derive(Clone, Copy)]
enum Owner {
    Note(NoteId),
    Task(Id),
}

impl Owner {
    fn from(args: &Args, s: &Stores, cx: &App) -> Result<Self> {
        match (args.opt_id("note_id")?, args.opt_id("task_id")?) {
            (Some(id), None) => {
                check_note(&s.notes, id, cx)?;
                Ok(Owner::Note(id))
            }
            (None, Some(id)) => {
                find_task(&s.tasks, id, cx)?;
                Ok(Owner::Task(id))
            }
            _ => bail!("give exactly one of `note_id` or `task_id`"),
        }
    }

    fn markdown(self, s: &Stores, cx: &App) -> String {
        match self {
            Owner::Note(id) => notes::split(&s.notes.read(cx).read(id)).content.to_string(),
            Owner::Task(id) => s
                .tasks
                .read(cx)
                .task(id)
                .map(|t| t.notes.clone())
                .unwrap_or_default(),
        }
    }

    /// Folder relative links resolve against.
    fn base(self) -> std::path::PathBuf {
        match self {
            Owner::Note(_) => NoteStore::dir(),
            Owner::Task(id) => TaskStore::task_dir(id),
        }
    }

    /// Folder added files are copied into, relative to [`Self::base`] (as the editor does).
    fn files_sub(self) -> String {
        match self {
            Owner::Note(id) => NoteStore::files_subdir(id),
            Owner::Task(_) => "files".into(),
        }
    }

    fn set_markdown(self, s: &Stores, markdown: &str, cx: &mut App) {
        match self {
            Owner::Note(id) => s
                .notes
                .update(cx, |store, cx| store.set_content(id, markdown, cx)),
            Owner::Task(id) => s
                .tasks
                .update(cx, |store, cx| store.set_notes(id, markdown, cx)),
        }
    }
}

fn files_json(markdown: &str, base: &Path) -> Value {
    let items: Vec<Value> = files::local_links(markdown)
        .into_iter()
        .map(|link| {
            let path = files::resolve(&link.target, base);
            let meta = std::fs::metadata(&path).ok();
            json!({
                "name": link.label,
                "target": link.target,
                "path": path,
                "exists": meta.is_some(),
                "size": meta.map(|m| m.len()),
            })
        })
        .collect();
    json!(items)
}

fn list_files(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let owner = Owner::from(args, &s, cx)?;
    Ok(files_json(&owner.markdown(&s, cx), &owner.base()))
}

fn read_file(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let owner = Owner::from(args, &s, cx)?;
    let name = args.str("name")?;
    let link = files::local_links(&owner.markdown(&s, cx))
        .into_iter()
        .find(|l| {
            l.label == name
                || l.target == name
                || Path::new(&l.target).file_name().is_some_and(|f| f == name)
        })
        .ok_or_else(|| anyhow!("no file {name:?} linked there (see list_files)"))?;
    let path = files::resolve(&link.target, &owner.base());
    let size = std::fs::metadata(&path)
        .with_context(|| format!("{}", path.display()))?
        .len();
    anyhow::ensure!(
        size <= MAX_READ,
        "{} is too big ({size} bytes)",
        path.display()
    );
    anyhow::ensure!(
        files::is_text(&path),
        "{} isn't a text file",
        path.display()
    );
    let text = std::fs::read_to_string(&path).with_context(|| format!("{}", path.display()))?;
    Ok(Value::String(text))
}

fn add_file(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let owner = Owner::from(args, &s, cx)?;
    let sub = owner.files_sub();
    let dir = owner.base().join(&sub);
    let name = match (args.opt_str("source_path")?, args.opt_str("text")?) {
        (Some(source), None) => {
            let source = Path::new(source);
            anyhow::ensure!(source.is_file(), "{} isn't a file", source.display());
            files::copy_into(source, &dir)?
        }
        (None, Some(text)) => {
            let name = args
                .opt_str("name")?
                .ok_or_else(|| anyhow!("`name` is required with `text`"))?;
            files::save_bytes(&dir, name, text.as_bytes())?
        }
        _ => bail!("give exactly one of `source_path` or `text`"),
    };
    let link = files::markdown_link(&name, &format!("{sub}/{name}"));
    let markdown = append_markdown(&owner.markdown(&s, cx), &link);
    owner.set_markdown(&s, &markdown, cx);
    Ok(json!({ "name": name, "path": dir.join(&name), "link": link }))
}

// ---- custom blocks ----

fn block_json(ty: &BlockType) -> Value {
    let fence = format!("```block {}\n{}\n```", ty.name, ty.starter());
    json!({
        "name": ty.name,
        "label": ty.label(),
        "icon": ty.icon,
        "interpreter": ty.interpreter,
        "script_file": ty.script,
        "ttl": ty.ttl,
        "timeout": ty.timeout,
        "params": ty.params,
        "usage": fence,
    })
}

fn find_block(name: &str, cx: &App) -> Result<BlockType> {
    blocks::find(name, cx)
        .cloned()
        .ok_or_else(|| anyhow!("no block type {name:?}"))
}

fn list_blocks(cx: &mut App) -> Result<Value> {
    target(cx)?;
    let items: Vec<Value> = blocks::types(cx).iter().map(block_json).collect();
    Ok(json!({ "scripts_allowed": workspaces::blocks_trusted(cx), "blocks": items }))
}

fn get_block(args: &Args, cx: &mut App) -> Result<Value> {
    target(cx)?;
    let ty = find_block(args.str("name")?, cx)?;
    let mut out = block_json(&ty);
    let fields = out.as_object_mut().expect("object");
    fields.insert("env".into(), json!(ty.env));
    fields.insert("script".into(), blocks::store::script(&ty).into());
    Ok(out)
}

fn save_block(args: &Args, cx: &mut App) -> Result<Value> {
    target(cx)?;
    let name = args.str("name")?;
    anyhow::ensure!(valid_name(name), "`name` must be [a-z0-9_-]+, got {name:?}");
    let existing = blocks::find(name, cx).cloned();
    let old_script = existing.as_ref().map(blocks::store::script);
    let mut ty = existing.unwrap_or_else(|| BlockType {
        name: name.to_string(),
        ..BlockType::default()
    });
    if let Some(label) = args.opt_str("label")? {
        ty.label = label.to_string();
    }
    if let Some(icon) = args.opt_str("icon")? {
        ty.icon = icon.to_string();
    }
    if let Some(interpreter) = args.opt_str("interpreter")? {
        ty.interpreter = interpreter.to_string();
    }
    if let Some(file) = args.opt_str("script_file")? {
        ty.script = file.to_string();
    }
    if let Some(ttl) = args.opt_id("ttl")? {
        ty.ttl = ttl;
    }
    if let Some(timeout) = args.opt_id("timeout")? {
        ty.timeout = timeout;
    }
    if let Some(params) = args.parse::<Vec<Param>>("params")? {
        ty.params = params;
    }
    if let Some(env) = args.parse("env")? {
        ty.env = env;
    }
    let script = match (args.opt_str("script")?, old_script) {
        (Some(script), _) => script.to_string(),
        (None, Some(old)) => old,
        (None, None) => bail!("`script` is required for a new block type"),
    };
    blocks::store::save(&mut ty, &script)?;
    blocks::reload_types(cx);
    Ok(block_json(&ty))
}

fn delete_block(args: &Args, cx: &mut App) -> Result<Value> {
    target(cx)?;
    let ty = find_block(args.str("name")?, cx)?;
    blocks::store::remove(&ty.name)?;
    blocks::reload_types(cx);
    Ok(json!({ "deleted": ty.name }))
}

fn run_block(args: &Args, cx: &mut App) -> Result<BoxFuture<'static, Result<Value>>> {
    target(cx)?;
    anyhow::ensure!(
        workspaces::blocks_trusted(cx),
        "this workspace doesn't allow block scripts yet; the user can allow them on any block \
         card or in Settings"
    );
    let ty = find_block(args.str("name")?, cx)?;
    let config: Config = match args.get("params") {
        None => Config::new(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| {
                let v = v.as_str().map_or_else(|| v.to_string(), str::to_string);
                (k.clone(), v)
            })
            .collect(),
        Some(_) => bail!("`params` must be an object"),
    };
    let rx = blocks::run_once(&ty, &config, cx);
    Ok(rx
        .map(|output| {
            let output = output.map_err(|_| anyhow!("the run was cancelled"))?;
            Ok(json!({
                "ok": output.ok,
                "markdown": output.markdown,
                "stderr": output.stderr,
                "duration_ms": output.duration_ms,
            }))
        })
        .boxed())
}

// ---- workspaces ----

fn list_workspaces(cx: &App) -> Value {
    let registry = workspaces::get(cx);
    let active = registry.active().id;
    let items: Vec<Value> = registry
        .entries()
        .iter()
        .map(|w| {
            json!({
                "id": w.id,
                "name": w.name,
                "folder": w.root(),
                "active": w.id == active,
                "block_scripts_allowed": w.blocks_trusted,
            })
        })
        .collect();
    json!(items)
}

fn workspace_exists(id: workspaces::Id, cx: &App) -> Result<()> {
    anyhow::ensure!(
        workspaces::get(cx).entries().iter().any(|w| w.id == id),
        "no workspace {id}"
    );
    Ok(())
}

fn switch_workspace(args: &Args, cx: &mut App) -> Result<Value> {
    let id = args.id("id")?;
    workspace_exists(id, cx)?;
    workspaces::switch(id, cx);
    Ok(list_workspaces(cx))
}

fn create_workspace(args: &Args, cx: &mut App) -> Result<Value> {
    workspaces::create(args.str("name")?, cx)?;
    Ok(list_workspaces(cx))
}

fn rename_workspace(args: &Args, cx: &mut App) -> Result<Value> {
    let id = args.id("id")?;
    workspace_exists(id, cx)?;
    let name = args.str("name")?;
    anyhow::ensure!(!name.trim().is_empty(), "`name` is empty");
    workspaces::rename(id, name, cx);
    Ok(list_workspaces(cx))
}

// ---- app ----

fn show(args: &Args, cx: &mut App) -> Result<Value> {
    let s = stores(cx)?;
    let owner = Owner::from(args, &s, cx)?;
    let (workspace, window) = target(cx)?;
    window
        .update(cx, |_, window, cx| {
            workspace.update(cx, |w, cx| match owner {
                Owner::Note(id) => w.show_note(id, window, cx),
                Owner::Task(id) => w.show_task(id, window, cx),
            });
            window.activate_window();
        })
        .map_err(|_| anyhow!("Buffer's window is gone"))?;
    cx.activate(true);
    Ok(json!({ "shown": true }))
}

fn open_link(args: &Args, cx: &mut App) -> Result<Value> {
    let url = args.str("url")?;
    let opened = crate::deeplink::open(url, cx)?;
    Ok(json!({ "opened": opened }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let args = Args(json!({ "id": "7", "n": 3, "due": null, "tags": "x",
            "props": [{ "name": "Owner", "value": "Ann" }, { "name": "Empty" }] }));
        assert_eq!(args.id("id").unwrap(), 7);
        assert_eq!(args.id("n").unwrap(), 3);
        assert!(args.id("missing").is_err());
        assert!(args.has("due") && args.get("due").is_none());
        assert_eq!(args.strings("tags").unwrap(), Some(vec!["x".to_string()]));
        assert_eq!(
            args.properties("props").unwrap().unwrap(),
            vec![
                ("Owner".into(), "Ann".into()),
                ("Empty".into(), String::new())
            ]
        );
        assert_eq!(parse_due(&args).unwrap(), Some(None));
        let due = Args(json!({ "due": "2026-12-31" }));
        assert_eq!(
            parse_due(&due).unwrap(),
            Some(NaiveDate::from_ymd_opt(2026, 12, 31))
        );
        assert!(parse_due(&Args(json!({ "due": "tomorrow" }))).is_err());
        assert_eq!(parse_due(&Args(json!({}))).unwrap(), None);
    }

    #[test]
    fn appending_keeps_one_blank_line() {
        assert_eq!(append_markdown("a\n\n", "b"), "a\n\nb");
        assert_eq!(append_markdown("  ", "b"), "b");
    }

    #[test]
    fn categories_match_by_id_or_loose_name() {
        let cats = vec![Category {
            id: 4,
            name: "Follow-up".into(),
            color: 0,
        }];
        assert_eq!(find_category(&cats, "4").map(|c| c.id), Some(4));
        assert_eq!(find_category(&cats, "follow up").map(|c| c.id), Some(4));
        assert!(find_category(&cats, "work").is_none());
    }
}
