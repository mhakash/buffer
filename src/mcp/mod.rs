//! MCP server: lets agents (Cursor, Claude Code, …) do what the UI does.
//!
//! `buffer mcp` ([`bridge`]) speaks MCP on stdio and forwards each tool call, one JSON line, to
//! the running app's Unix socket ([`socket_path`]; an AF_UNIX socket on Windows too). The app ([`serve`]) runs it on the UI thread
//! through the same stores the UI uses ([`handlers`]), so views update live and nothing races
//! the app's own saves.
//!
//! | File | Concern |
//! |---|---|
//! | `tools` | the tool catalog (names, descriptions, input schemas) |
//! | `bridge` | stdio JSON-RPC ⇄ socket; starts the app when it isn't running |
//! | `handlers` | each tool, on the UI thread |

mod bridge;
mod handlers;
mod tools;

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    thread,
};

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use gpui_kit::{AnyWindowHandle, App, Global, WeakEntity};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{storage, workspace::Workspace};

pub use bridge::{run as run_bridge, send};
pub(crate) use handlers::target;

/// Longest path a Unix socket address takes on macOS (`sun_path`), with its terminator (Windows
/// allows 107).
const MAX_SOCKET_PATH: usize = 103;

/// One tool call from the bridge.
#[derive(Debug, Serialize, Deserialize)]
struct Request {
    tool: String,
    #[serde(default)]
    args: Value,
}

/// `{"ok": …}` or `{"error": "…"}`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Response {
    Ok(Value),
    Error(String),
}

impl From<anyhow::Result<Value>> for Response {
    fn from(result: anyhow::Result<Value>) -> Self {
        match result {
            Ok(value) => Response::Ok(value),
            Err(err) => Response::Error(format!("{err:#}")),
        }
    }
}

/// The window's root view, set by `Workspace::new`: tool calls reach the stores through it.
pub struct Target {
    pub workspace: WeakEntity<Workspace>,
    pub window: AnyWindowHandle,
}

impl Global for Target {}

/// In the app dir, so a `BUFFER_DATA_DIR` dev instance gets its own.
pub fn socket_path() -> PathBuf {
    storage::app_dir().join("mcp.sock")
}

type Call = (Request, oneshot::Sender<Response>);

/// Listens on [`socket_path`] and runs each call on the UI thread. Skipped (with a message)
/// when another instance already serves the same data.
pub fn serve(cx: &mut App) {
    let path = socket_path();
    let listener = match bind(&path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("MCP server off: {err:#}");
            return;
        }
    };
    let (tx, mut rx) = mpsc::unbounded::<Call>();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            thread::spawn(move || serve_client(stream, tx));
        }
    });
    cx.spawn(async move |cx| {
        while let Some((request, reply)) = rx.next().await {
            match cx.update(|cx| handlers::call(&request.tool, request.args, cx)) {
                handlers::Reply::Ready(result) => {
                    let _ = reply.send(result.into());
                }
                handlers::Reply::Later(pending) => cx
                    .background_executor()
                    .spawn(async move {
                        let _ = reply.send(pending.await.into());
                    })
                    .detach(),
            }
        }
    })
    .detach();
}

fn bind(path: &Path) -> anyhow::Result<UnixListener> {
    anyhow::ensure!(
        path.as_os_str().len() <= MAX_SOCKET_PATH,
        "socket path too long: {}",
        path.display()
    );
    if path.exists() {
        anyhow::ensure!(
            UnixStream::connect(path).is_err(),
            "another Buffer is already serving {}",
            path.display()
        );
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    // Windows: the socket file inherits the app dir's per-user ACL.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}

/// One bridge connection: a request per line, a response per line, in order.
fn serve_client(stream: UnixStream, calls: mpsc::UnboundedSender<Call>) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(request) => {
                let (tx, rx) = oneshot::channel();
                if calls.unbounded_send((request, tx)).is_err() {
                    break;
                }
                futures::executor::block_on(rx)
                    .unwrap_or_else(|_| Response::Error("Buffer is shutting down".into()))
            }
            Err(err) => Response::Error(format!("bad request: {err}")),
        };
        let Ok(mut out) = serde_json::to_string(&response) else {
            break;
        };
        out.push('\n');
        if writer.write_all(out.as_bytes()).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format() {
        let ok = serde_json::to_string(&Response::Ok(serde_json::json!({"id": 1}))).unwrap();
        assert_eq!(ok, r#"{"ok":{"id":1}}"#);
        let err: Response = serde_json::from_str(r#"{"error":"nope"}"#).unwrap();
        assert!(matches!(err, Response::Error(m) if m == "nope"));
        let req: Request = serde_json::from_str(r#"{"tool":"list_tasks"}"#).unwrap();
        assert!(req.args.is_null());
    }

    #[test]
    fn every_tool_has_a_handler() {
        for name in tools::names() {
            assert!(handlers::TOOLS.contains(&name), "no handler for {name}");
        }
        assert_eq!(tools::names().len(), handlers::TOOLS.len());
    }
}
