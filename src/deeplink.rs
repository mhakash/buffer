//! `buffer://` links: a place in the app as a URL, to open from outside (a browser, a terminal,
//! an agent) and to copy from inside (⌘L, tab and note menus, a heading's menu).
//!
//! | Link | Opens |
//! |---|---|
//! | `buffer://tasks` · `notes` · `blocks` · `labs` · `focus` | that page (`labs`: the catalog) |
//! | `buffer://note/12?section=setup` | note 12, scrolled to the heading with slug `setup` (`#setup` works too) |
//! | `buffer://task/7` | task 7 |
//! | `buffer://block/jira` | the Blocks page on block type `jira` |
//! | `buffer://labs/diagram` | the Labs tool with that key (`diagram`, `scratch`) |
//! | `buffer://settings/workspaces` | Settings on a section (`settings` alone: as left) |
//! | `buffer://search?q=release` | search (⌘P) with that query |
//!
//! Any link takes `workspace=<id>` (switches first). A link that doesn't parse, or names a
//! workspace, note, task or block that doesn't exist, only brings the window forward. Unknown
//! query parameters are ignored, so routes can grow new ones.
//!
//! Delivery: macOS hands URLs to the app (`CFBundleURLTypes` in the bundle → `on_open_urls`);
//! `buffer open <link>` (the Windows protocol handler, terminals, agents) forwards one over the
//! MCP socket (`open_link`), starting the app if needed.

use futures::{StreamExt, channel::mpsc};
use gpui_kit::component::WindowExt;
use gpui_kit::{App, ClipboardItem, Window};

use crate::{
    history::Place,
    notes::NoteId,
    pages::{LabTool, Page, SettingsSection},
    tasks, workspaces,
};

pub const SCHEME: &str = "buffer";

/// Where a link goes, inside a workspace.
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Page(Page),
    /// A note, at a heading's slug if given.
    Note {
        id: NoteId,
        section: Option<String>,
    },
    Task(tasks::Id),
    /// A block type, by name.
    Block(String),
    /// A Labs tool.
    Lab(LabTool),
    /// Settings, on a section if given.
    Settings(Option<SettingsSection>),
    Search(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub route: Route,
    /// The workspace it belongs to; `None`: the active one.
    pub workspace: Option<workspaces::Id>,
}

impl Link {
    /// `route` in the active workspace (copied links always name it: note and task ids are
    /// per workspace).
    pub fn here(route: Route, cx: &App) -> Self {
        Self {
            route,
            workspace: Some(workspaces::get(cx).active().id),
        }
    }

    /// The route of a tab's or history's place.
    pub fn of_place(place: Place) -> Route {
        match (place.note, place.task, place.lab) {
            (Some(id), _, _) => Route::Note { id, section: None },
            (_, Some(id), _) => Route::Task(id),
            (_, _, Some(tool)) => Route::Lab(tool),
            _ => Route::Page(place.page),
        }
    }

    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let (scheme, rest) = url.split_once(':')?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let rest = rest.trim_start_matches('/');
        let (rest, fragment) = match rest.split_once('#') {
            Some((rest, fragment)) => (rest, Some(decode(fragment))),
            None => (rest, None),
        };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let segments: Vec<String> = path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(decode)
            .collect();
        let params: Vec<(String, String)> = query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (decode(k), decode(v))
            })
            .collect();
        let param = |key: &str| {
            params
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        let segments: Vec<&str> = segments.iter().map(String::as_str).collect();
        let id = |s: &str| s.parse::<u64>().ok();
        let route = match segments.as_slice() {
            [page] if page_named(page).is_some() => Route::Page(page_named(page)?),
            ["note" | "notes", n] => Route::Note {
                id: id(n)?,
                section: param("section").or(fragment).filter(|s| !s.is_empty()),
            },
            ["task" | "tasks", n] => Route::Task(id(n)?),
            ["block" | "blocks", name] => Route::Block(name.to_string()),
            ["lab" | "labs", key] => Route::Lab(LabTool::named(key)?),
            ["settings"] => Route::Settings(None),
            ["settings", section] => Route::Settings(Some(SettingsSection::from_key(section)?)),
            ["search"] => Route::Search(param("q").unwrap_or_default()),
            _ => return None,
        };
        let workspace = match param("workspace") {
            Some(w) => Some(id(&w)?),
            None => None,
        };
        Some(Self { route, workspace })
    }

    pub fn url(&self) -> String {
        let mut path = String::new();
        let mut query: Vec<(&str, String)> = Vec::new();
        match &self.route {
            Route::Page(page) => path.push_str(page_key(*page)),
            Route::Note { id, section } => {
                path = format!("note/{id}");
                if let Some(section) = section {
                    query.push(("section", section.clone()));
                }
            }
            Route::Task(id) => path = format!("task/{id}"),
            Route::Block(name) => path = format!("block/{}", encode(name)),
            Route::Lab(tool) => path = format!("labs/{}", tool.key()),
            Route::Settings(None) => path.push_str("settings"),
            Route::Settings(Some(section)) => path = format!("settings/{}", section.key()),
            Route::Search(q) => {
                path.push_str("search");
                query.push(("q", q.clone()));
            }
        }
        if let Some(w) = self.workspace {
            query.push(("workspace", w.to_string()));
        }
        let mut url = format!("{SCHEME}://{path}");
        for (i, (k, v)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(k);
            url.push('=');
            url.push_str(&encode(v));
        }
        url
    }
}

fn page_key(page: Page) -> &'static str {
    match page {
        Page::Tasks => "tasks",
        Page::Notes => "notes",
        Page::Blocks => "blocks",
        Page::Labs => "labs",
        Page::Focus => "focus",
    }
}

fn page_named(name: &str) -> Option<Page> {
    [
        Page::Tasks,
        Page::Notes,
        Page::Blocks,
        Page::Labs,
        Page::Focus,
    ]
    .into_iter()
    .find(|p| page_key(*p).eq_ignore_ascii_case(name))
}

/// Percent-encodes all but unreserved characters (RFC 3986).
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `%XX` and `+` (a space, as forms write it) decoded; malformed escapes kept as written.
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = bytes
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Shows `url` in the window (reopening it if closed) and brings the app forward. `false`
/// when the link isn't valid: then only the window comes forward.
pub fn open(url: &str, cx: &mut App) -> anyhow::Result<bool> {
    let link = Link::parse(url);
    let (workspace, window) = crate::mcp::target(cx)?;
    let shown = window
        .update(cx, |_, window, cx| {
            let shown = workspace.update(cx, |w, cx| match link {
                Some(link) => w.open_link(link, window, cx),
                None => false,
            });
            window.activate_window();
            shown
        })
        .map_err(|_| anyhow::anyhow!("Buffer's window is gone"))?;
    cx.activate(true);
    if !shown {
        eprintln!("not a link to anything here: {url}");
    }
    Ok(shown)
}

/// Opens links the OS hands the app (macOS: clicked `buffer://` links, `open buffer://…`).
pub fn listen(app: &gpui_kit::Application) -> mpsc::UnboundedReceiver<String> {
    let (tx, rx) = mpsc::unbounded();
    app.on_open_urls(move |urls| {
        for url in urls {
            let _ = tx.unbounded_send(url);
        }
    });
    rx
}

/// Opens each link from [`listen`] once the app runs.
pub fn serve(mut urls: mpsc::UnboundedReceiver<String>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Some(url) = urls.next().await {
            cx.update(|cx| {
                if let Err(err) = open(&url, cx) {
                    eprintln!("couldn't open {url}: {err:#}");
                }
            });
        }
    })
    .detach();
}

/// Puts `link` on the clipboard and says so.
pub fn copy(link: &Link, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(link.url()));
    window.push_notification("Link copied", cx);
}

/// `buffer open <link>` (also `buffer <link>`): hands the link to the running app, starting it
/// if needed. The exit code says whether it was delivered.
pub fn cli_open(args: &[String]) -> i32 {
    let Some(url) = args.first() else {
        eprintln!("usage: buffer open <buffer://…>");
        return 2;
    };
    match crate::mcp::send("open_link", serde_json::json!({ "url": url })) {
        Ok(_) => 0,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str) -> Option<Route> {
        Link::parse(url).map(|l| l.route)
    }

    #[test]
    fn parses_routes() {
        assert_eq!(parse("buffer://tasks"), Some(Route::Page(Page::Tasks)));
        assert_eq!(parse("BUFFER://Focus/"), Some(Route::Page(Page::Focus)));
        assert_eq!(parse("buffer://labs"), Some(Route::Page(Page::Labs)));
        assert_eq!(
            parse("buffer://labs/diagram"),
            Some(Route::Lab(LabTool::Diagram))
        );
        assert_eq!(
            parse("buffer://Labs/Scratch/"),
            None,
            "tool keys are lowercase"
        );
        assert_eq!(parse("buffer:notes"), Some(Route::Page(Page::Notes)));
        assert_eq!(
            parse("buffer://note/12?section=set-up"),
            Some(Route::Note {
                id: 12,
                section: Some("set-up".into())
            })
        );
        assert_eq!(
            parse("buffer://note/12#caf%C3%A9"),
            Some(Route::Note {
                id: 12,
                section: Some("café".into())
            })
        );
        assert_eq!(parse("buffer://task/7?x=1"), Some(Route::Task(7)));
        assert_eq!(
            parse("buffer://block/my%20block"),
            Some(Route::Block("my block".into()))
        );
        assert_eq!(parse("buffer://settings"), Some(Route::Settings(None)));
        assert_eq!(
            parse("buffer://settings/secrets"),
            Some(Route::Settings(Some(SettingsSection::Secrets)))
        );
        assert_eq!(
            parse("buffer://search?q=a+b%26c"),
            Some(Route::Search("a b&c".into()))
        );
        assert_eq!(
            Link::parse("buffer://task/7?workspace=3")
                .unwrap()
                .workspace,
            Some(3)
        );
    }

    #[test]
    fn rejects_what_it_cannot_follow() {
        for url in [
            "",
            "buffer://",
            "https://tasks",
            "buffer://note/abc",
            "buffer://note",
            "buffer://nowhere",
            "buffer://settings/nope",
            "buffer://labs/nope",
            "buffer://task/7?workspace=x",
        ] {
            assert_eq!(Link::parse(url), None, "{url}");
        }
    }

    #[test]
    fn urls_round_trip() {
        let links = [
            Link {
                route: Route::Note {
                    id: 4,
                    section: Some("a b/c".into()),
                },
                workspace: Some(2),
            },
            Link {
                route: Route::Page(Page::Blocks),
                workspace: None,
            },
            Link {
                route: Route::Block("jira issues".into()),
                workspace: Some(0),
            },
            Link {
                route: Route::Settings(Some(SettingsSection::Categories)),
                workspace: None,
            },
            Link {
                route: Route::Lab(LabTool::Scratch),
                workspace: Some(1),
            },
            Link {
                route: Route::Search("100% done".into()),
                workspace: None,
            },
        ];
        for link in links {
            assert_eq!(
                Link::parse(&link.url()),
                Some(link.clone()),
                "{}",
                link.url()
            );
        }
        assert_eq!(
            Link {
                route: Route::Lab(LabTool::Diagram),
                workspace: None
            }
            .url(),
            "buffer://labs/diagram"
        );
        assert_eq!(
            Link {
                route: Route::Note {
                    id: 4,
                    section: Some("intro".into())
                },
                workspace: Some(2)
            }
            .url(),
            "buffer://note/4?section=intro&workspace=2"
        );
    }

    #[test]
    fn decodes_leniently() {
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%41"), "%zzA");
        assert_eq!(decode("%4"), "%4");
    }
}
