//! `buffer mcp`: an MCP server on stdio (newline-delimited JSON-RPC). It answers `initialize`
//! and `tools/list` itself and forwards each `tools/call` to the running app over its socket,
//! starting the app first if needed. No GPUI here.

use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;

use serde_json::{Value, json};

use super::{Request, Response, socket_path, tools};

/// Protocol revisions we speak; the client's is echoed back when it's one of them.
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// How long a started app gets to open its socket.
const LAUNCH_WAIT: Duration = Duration::from_secs(20);

pub fn run() -> i32 {
    let mut app = None::<Connection>;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch
                    .into_iter()
                    .filter_map(|m| handle(m, &mut app))
                    .collect();
                (!replies.is_empty()).then(|| Value::Array(replies))
            }
            Ok(message) => handle(message, &mut app),
            Err(err) => Some(error(Value::Null, -32700, &format!("parse error: {err}"))),
        };
        if let Some(reply) = reply {
            let ok = writeln!(stdout, "{reply}").and_then(|()| stdout.flush());
            if ok.is_err() {
                break;
            }
        }
    }
    0
}

/// The reply to one JSON-RPC message; `None` for notifications.
fn handle(message: Value, app: &mut Option<Connection>) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOLS.contains(v))
                .unwrap_or(PROTOCOLS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "buffer", "version": env!("CARGO_PKG_VERSION") },
                "instructions": tools::INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools::list() }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (text, failed) = match call(app, name, args) {
                Ok(value) => (pretty(&value), false),
                Err(err) => (err, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        }
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn pretty(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

/// One tool call outside MCP (`buffer open`), starting the app if needed.
pub fn send(tool: &str, args: Value) -> Result<Value, String> {
    call(&mut None, tool, args)
}

/// Sends a tool call to the app, (re)connecting or starting it as needed.
fn call(app: &mut Option<Connection>, tool: &str, args: Value) -> Result<Value, String> {
    let request = Request {
        tool: tool.to_string(),
        args,
    };
    // A connection kept from an earlier call may belong to an app that has since quit.
    if let Some(conn) = app.as_mut()
        && let Ok(response) = conn.send(&request)
    {
        return response.into_result();
    }
    *app = None;
    let mut conn = Connection::open().map_err(|err| format!("Buffer isn't reachable: {err}"))?;
    let response = conn
        .send(&request)
        .map_err(|err| format!("lost the connection to Buffer: {err}"))?;
    *app = Some(conn);
    response.into_result()
}

struct Connection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Connection {
    /// Connects to the app's socket, starting the app if nothing is listening.
    fn open() -> Result<Self, String> {
        let path = socket_path();
        if let Ok(stream) = UnixStream::connect(&path) {
            return Self::from(stream);
        }
        launch_app()?;
        let start = Instant::now();
        while start.elapsed() < LAUNCH_WAIT {
            std::thread::sleep(Duration::from_millis(250));
            if let Ok(stream) = UnixStream::connect(&path) {
                return Self::from(stream);
            }
        }
        Err(format!(
            "started the app, but it didn't open {} in time",
            path.display()
        ))
    }

    fn from(stream: UnixStream) -> Result<Self, String> {
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
        })
    }

    fn send(&mut self, request: &Request) -> std::io::Result<Response> {
        let mut line = serde_json::to_string(request)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;
        let mut reply = String::new();
        if self.reader.read_line(&mut reply)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(serde_json::from_str(&reply)?)
    }
}

/// Starts the app this binary belongs to: the `.app` bundle through `open` (in the background),
/// else the binary itself, detached so it outlives this bridge.
fn launch_app() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let result = match bundle_of(&exe) {
        Some(bundle) => Command::new("open")
            .arg("-g")
            .arg(bundle)
            .status()
            .map(|_| ()),
        None => {
            let mut cmd = Command::new(&exe);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const DETACHED_PROCESS: u32 = 0x0000_0008;
                const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
            }
            cmd.spawn().map(|_| ())
        }
    };
    result.map_err(|err| format!("couldn't start Buffer: {err}"))
}

/// `…/Buffer.app` for `…/Buffer.app/Contents/MacOS/buffer`.
fn bundle_of(exe: &std::path::Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

impl Response {
    fn into_result(self) -> Result<Value, String> {
        match self {
            Response::Ok(value) => Ok(value),
            Response::Error(message) => Err(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_handshake_without_the_app() {
        let mut app = None;
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" } });
        let reply = handle(init, &mut app).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert!(handle(json!({ "method": "notifications/initialized" }), &mut app).is_none());
        let list = handle(json!({ "id": 2, "method": "tools/list" }), &mut app).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() > 20);
        let unknown = handle(json!({ "id": 3, "method": "nope" }), &mut app).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
        assert!(app.is_none());
    }

    #[test]
    fn finds_the_bundle() {
        let exe = std::path::Path::new("/Users/x/Applications/Buffer.app/Contents/MacOS/buffer");
        assert_eq!(
            bundle_of(exe),
            Some(PathBuf::from("/Users/x/Applications/Buffer.app"))
        );
        assert_eq!(
            bundle_of(std::path::Path::new("/repo/target/debug/buffer")),
            None
        );
    }
}
