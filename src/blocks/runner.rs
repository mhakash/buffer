//! Runs a block's script, blocking; call it off the main thread.
//!
//! The script runs through the user's login shell (`$SHELL -l -c`), because an app launched from
//! the Dock gets a bare `PATH` without Homebrew. Contract: the input JSON on stdin and as
//! `BLOCK_<PARAM>` env vars (whole: `BUFFER_BLOCK_INPUT`); stdout is the Markdown, plus what a
//! Python/Node script's `run(params)` returns; a non-zero exit is a failure (stderr shown).
//! It runs in its own process group so a timeout kills whatever the script started too.
//!
//! Windows: no login shell (apps get the user's full `PATH` there); the command runs directly
//! with the helpers first on `PATH`, `python3` means `python`, a timeout kills the process tree,
//! and `keychain:` values come from Windows Credential Manager.

use std::{
    io::{self, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use serde_json::{Map, Value};

use super::model::Output;

/// Stdout beyond this is dropped (and the output marked truncated).
const STDOUT_CAP: usize = 1024 * 1024;
const STDERR_CAP: usize = 16 * 1024;
const KEYCHAIN: &str = "keychain:";

pub struct Job {
    /// Shell that runs the command as a login shell (unused on Windows: no login shell there).
    #[cfg_attr(windows, allow(dead_code))]
    pub shell: PathBuf,
    /// Working directory: the block's folder.
    pub dir: PathBuf,
    /// `[interpreter, script]`, or `[./script]` when there is no interpreter.
    pub command: Vec<String>,
    pub input: Map<String, Value>,
    /// Extra environment; `keychain:<service>` values are resolved here.
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}

/// Python and Node scripts run through a harness that also prints what their `run(params)`
/// returns, so a script can return its Markdown instead of printing it.
const PY_HARNESS: &str = include_str!("harness.py");
const JS_HARNESS: &str = include_str!("harness.js");

impl Job {
    pub fn command(interpreter: &str, script: &str) -> Vec<String> {
        let interpreter = interpreter.trim();
        if interpreter.is_empty() {
            return vec![format!("./{script}")];
        }
        let program = interpreter
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(interpreter)
            .trim_end_matches(".exe");
        let harness = if program.starts_with("python") {
            Some(("-c", PY_HARNESS))
        } else if program == "node" || program == "nodejs" {
            Some(("-e", JS_HARNESS))
        } else {
            None
        };
        match harness {
            Some((flag, code)) => vec![interpreter.into(), flag.into(), code.into(), script.into()],
            None => vec![interpreter.into(), script.into()],
        }
    }
}

/// The user's login shell (`$SHELL`, else zsh, the macOS default). Unused on Windows.
pub fn login_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| "/bin/zsh".into())
}

pub fn run(job: &Job) -> Output {
    let started = Instant::now();
    let ran_at = Utc::now();
    let finish = |markdown: String, stderr: String, ok: bool| Output {
        markdown,
        stderr,
        ok,
        ran_at,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    match execute(job) {
        Ok((stdout, stderr, ok)) => finish(stdout, stderr, ok),
        Err(err) => finish(String::new(), format!("{err:#}"), false),
    }
}

/// (stdout, stderr, succeeded)
fn execute(job: &Job) -> anyhow::Result<(String, String, bool)> {
    let mut cmd = command(job)?;
    cmd.current_dir(&job.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &job.input {
        let value = match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        cmd.env(format!("BLOCK_{}", env_name(key)), value);
    }
    let input = serde_json::to_vec(&job.input)?;
    cmd.env(
        "BUFFER_BLOCK_INPUT",
        String::from_utf8_lossy(&input).as_ref(),
    );
    for (key, value) in &job.env {
        let value = match value.strip_prefix(KEYCHAIN) {
            Some(service) => keychain(service.trim())?,
            None => value.clone(),
        };
        cmd.env(key, value);
    }
    #[cfg(windows)]
    if let Some((_, helpers)) = job.env.iter().find(|(k, _)| k == crate::vault::HELPERS_ENV) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut joined = std::ffi::OsString::from(helpers);
        joined.push(";");
        joined.push(path);
        cmd.env("PATH", joined);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("couldn't start {:?}: {e}", cmd.get_program()))?;
    let mut stdin = child.stdin.take();
    let writer = thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            // A script that never reads stdin closes it early: not an error.
            let _ = stdin.write_all(&input);
        }
    });
    let out = child
        .stdout
        .take()
        .map(|r| thread::spawn(|| drain(r, STDOUT_CAP)));
    let err = child
        .stderr
        .take()
        .map(|r| thread::spawn(|| drain(r, STDERR_CAP)));

    let deadline = Instant::now() + job.timeout.max(Duration::from_secs(1));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            kill_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let _ = writer.join();
    let (stdout, truncated) = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let (stderr, _) = err.and_then(|h| h.join().ok()).unwrap_or_default();

    let mut stdout = String::from_utf8_lossy(&stdout).into_owned();
    if truncated {
        stdout.push_str("\n\n*Output truncated.*");
    }
    let mut stderr = String::from_utf8_lossy(&stderr).trim().to_string();
    let ok = match status {
        Some(status) if status.success() => true,
        Some(status) => {
            if stderr.is_empty() {
                stderr = match status.code() {
                    Some(code) => format!("exited with status {code}"),
                    None => "killed by a signal".into(),
                };
            }
            false
        }
        None => {
            let note = format!("timed out after {}s", job.timeout.as_secs());
            stderr = if stderr.is_empty() {
                note
            } else {
                format!("{stderr}\n{note}")
            };
            false
        }
    };
    Ok((stdout, stderr, ok))
}

/// Reads to the end (so the writer never blocks on a full pipe), keeping the first `cap` bytes.
fn drain(mut r: impl Read, cap: usize) -> (Vec<u8>, bool) {
    let (mut kept, mut truncated, mut buf) = (Vec::new(), false, [0u8; 8192]);
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let room = cap.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
                truncated |= n > room;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    (kept, truncated)
}

/// The login shell running the job's command in its own process group.
#[cfg(unix)]
fn command(job: &Job) -> anyhow::Result<Command> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(&job.shell);
    // `exec "$@"`: the shell replaces itself with the command, args passed verbatim (no quoting).
    // Helpers go first on PATH after the login profile has set it (the profile would reset it).
    cmd.args([
        "-l",
        "-c",
        "[ -n \"$BUFFER_HELPERS\" ] && PATH=\"$BUFFER_HELPERS:$PATH\"; exec \"$@\"",
        "buffer-block",
    ])
    .args(&job.command)
    .process_group(0);
    Ok(cmd)
}

/// The job's command run directly, without a console window. A script with no interpreter
/// (`./name`) is resolved in the block's folder; `.cmd`/`.bat` ones go through `cmd.exe`.
#[cfg(windows)]
fn command(job: &Job) -> anyhow::Result<Command> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (program, args) = job
        .command
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("no command to run"))?;
    let program = match program.strip_prefix("./") {
        Some(script) => job.dir.join(script),
        // The bare `python3` is usually the Microsoft Store stub on Windows.
        None if program == "python3" => PathBuf::from("python"),
        None => PathBuf::from(program),
    };
    let mut cmd = Command::new(program);
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

/// SIGKILL to the whole process group (the script and anything it spawned).
#[cfg(unix)]
fn kill_group(pid: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Kills the process tree (the script and anything it spawned).
#[cfg(windows)]
fn kill_group(pid: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// `limit` → `LIMIT`, `max-items` → `MAX_ITEMS`.
fn env_name(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// A generic password from the login keychain, by service name.
#[cfg(not(windows))]
fn keychain(service: &str) -> anyhow::Result<String> {
    let out = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-w", "-s", service])
        .stdin(Stdio::null())
        .output()?;
    anyhow::ensure!(
        out.status.success(),
        "keychain item {service:?} not found (add it with: security add-generic-password -s {service} -a $USER -w)"
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// A generic credential from Windows Credential Manager, by target name.
#[cfg(windows)]
fn keychain(service: &str) -> anyhow::Result<String> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };
    let name: Vec<u16> = service.encode_utf16().chain(Some(0)).collect();
    let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; on success `cred` points at a credential we free below.
    let found = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) } != 0;
    anyhow::ensure!(
        found && !cred.is_null(),
        "credential {service:?} not found in Windows Credential Manager (add it with: cmdkey /generic:{service} /user:%USERNAME% /pass)"
    );
    // SAFETY: the blob is `CredentialBlobSize` bytes owned by `cred`, copied before it's freed.
    let blob = unsafe {
        let c = &*cred;
        let blob = if c.CredentialBlob.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
        };
        CredFree(cred.cast());
        blob
    };
    Ok(credential_text(&blob).trim_end().to_string())
}

/// `cmdkey` and the Credential Manager UI store UTF-16; other tools store UTF-8.
#[cfg(any(windows, test))]
fn credential_text(blob: &[u8]) -> String {
    let utf16 = || {
        let units: Vec<u16> = blob
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    if blob.len() % 2 == 0 && blob.iter().skip(1).step_by(2).any(|&b| b == 0) {
        return utf16();
    }
    match std::str::from_utf8(blob) {
        Ok(text) => text.to_string(),
        Err(_) if blob.len() % 2 == 0 => utf16(),
        Err(_) => String::from_utf8_lossy(blob).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("buffer-runner-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn job(dir: PathBuf, script: &str, input: Value, timeout: u64) -> Job {
        fs::write(dir.join("run.sh"), script).unwrap();
        Job {
            shell: "/bin/sh".into(),
            dir,
            command: Job::command("sh", "run.sh"),
            input: input.as_object().cloned().unwrap_or_default(),
            env: vec![("GREETING".into(), "hi".into())],
            timeout: Duration::from_secs(timeout),
        }
    }

    #[cfg(unix)]
    #[test]
    fn passes_input_and_env_and_captures_stdout() {
        let dir = scratch("ok");
        let out = run(&job(
            dir.clone(),
            "read -r line; echo \"$line|$BLOCK_MAX_ITEMS|$GREETING|$(pwd -P)\"",
            json!({"max-items": 5}),
            10,
        ));
        assert!(out.ok, "{}", out.stderr);
        let real = fs::canonicalize(&dir).unwrap();
        assert_eq!(
            out.markdown.trim(),
            format!("{{\"max-items\":5}}|5|hi|{}", real.display())
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn helpers_come_first_on_path() {
        let dir = scratch("helpers");
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("buffer-get"), "#!/bin/sh\necho \"value of $1\"\n").unwrap();
        let status = Command::new("chmod")
            .args(["+x", &bin.join("buffer-get").display().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        let mut job = job(dir.clone(), "buffer-get TOKEN", json!({}), 10);
        job.env
            .push(("BUFFER_HELPERS".into(), bin.display().to_string()));
        let out = run(&job);
        assert!(out.ok, "{}", out.stderr);
        assert_eq!(out.markdown.trim(), "value of TOKEN");
        fs::remove_dir_all(dir).unwrap();
    }

    fn script_job(dir: &std::path::Path, interpreter: &str, file: &str, script: &str) -> Job {
        fs::write(dir.join(file), script).unwrap();
        Job {
            shell: login_shell_for_tests(),
            dir: dir.into(),
            command: Job::command(interpreter, file),
            input: json!({"who": "ana"}).as_object().cloned().unwrap(),
            env: Vec::new(),
            timeout: Duration::from_secs(20),
        }
    }

    fn login_shell_for_tests() -> PathBuf {
        if cfg!(windows) {
            PathBuf::new()
        } else {
            "/bin/sh".into()
        }
    }

    fn on_path(program: &str) -> bool {
        let program = if cfg!(windows) && program == "python3" {
            "python"
        } else {
            program
        };
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("where");
            c.arg(program);
            c
        } else {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", &format!("command -v {program}")]);
            c
        };
        cmd.stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// A `.cmd` script run without an interpreter.
    #[cfg(windows)]
    fn cmd_job(dir: PathBuf, script: &str, input: Value, timeout: u64) -> Job {
        fs::write(dir.join("run.cmd"), format!("@echo off\r\n{script}\r\n")).unwrap();
        Job {
            shell: PathBuf::new(),
            dir,
            command: Job::command("", "run.cmd"),
            input: input.as_object().cloned().unwrap_or_default(),
            env: vec![("GREETING".into(), "hi".into())],
            timeout: Duration::from_secs(timeout),
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_passes_input_and_env_and_captures_stdout() {
        let dir = scratch("ok");
        let out = run(&cmd_job(
            dir.clone(),
            "set /p line=\r\necho %line% %BLOCK_MAX_ITEMS% %GREETING% %CD%",
            json!({"max-items": 5}),
            10,
        ));
        assert!(out.ok, "{}", out.stderr);
        assert_eq!(
            out.markdown.trim(),
            format!("{{\"max-items\":5}} 5 hi {}", dir.display())
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_helpers_come_first_on_path() {
        let dir = scratch("helpers");
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("buffer-get.cmd"), "@echo value of %1\r\n").unwrap();
        let mut job = cmd_job(dir.clone(), "call buffer-get TOKEN", json!({}), 10);
        job.env
            .push((crate::vault::HELPERS_ENV.into(), bin.display().to_string()));
        let out = run(&job);
        assert!(out.ok, "{}", out.stderr);
        assert_eq!(out.markdown.trim(), "value of TOKEN");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_failure_keeps_stderr() {
        let dir = scratch("fail");
        let out = run(&cmd_job(
            dir.clone(),
            "echo oops>&2\r\nexit /b 3",
            json!({}),
            10,
        ));
        assert!(!out.ok);
        assert_eq!(out.stderr, "oops");
        let out = run(&cmd_job(dir.clone(), "exit /b 4", json!({}), 10));
        assert_eq!(out.stderr, "exited with status 4");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_timeout_kills_the_tree() {
        let dir = scratch("slow");
        let started = Instant::now();
        // The background child holds stdout open; killing only cmd.exe would hang the read.
        let out = run(&cmd_job(
            dir.clone(),
            "start /b ping -n 30 127.0.0.1\r\nping -n 30 127.0.0.1 >nul",
            json!({}),
            1,
        ));
        assert!(!out.ok);
        assert!(out.stderr.contains("timed out after 1s"), "{}", out.stderr);
        assert!(started.elapsed() < Duration::from_secs(10));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn credential_blobs() {
        let utf16: Vec<u8> = "tok€n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(credential_text(&utf16), "tok€n");
        assert_eq!(credential_text("ab".as_bytes()), "ab");
        assert_eq!(credential_text("tok€n".as_bytes()), "tok€n");
    }

    #[test]
    fn python_scripts_print_or_return() {
        if !on_path("python3") {
            return;
        }
        let dir = scratch("py");
        let cases = [
            "def run(p):\n    return f\"hi {p['who']}\"\n",
            "async def run(p):\n    return 'hi ' + p['who']\n",
            "import json, sys\nprint('hi', json.load(sys.stdin)['who'])\n",
            "import json, sys\np = json.load(sys.stdin)\nprint('hi', end=' ')\ndef run():\n    return p['who']\n",
        ];
        for script in cases {
            let out = run(&script_job(&dir, "python3", "run.py", script));
            assert!(out.ok, "{script}: {}", out.stderr);
            assert_eq!(out.markdown.trim(), "hi ana", "{script}");
        }
        let out = run(&script_job(
            &dir,
            "python3",
            "run.py",
            "def run(p):\n    raise ValueError('nope')\n",
        ));
        assert!(!out.ok);
        assert!(out.stderr.contains("ValueError: nope"), "{}", out.stderr);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn node_scripts_print_or_return() {
        if !on_path("node") {
            return;
        }
        let dir = scratch("node");
        let cases = [
            ("run.js", "exports.run = (p) => `hi ${p.who}`;\n"),
            ("run.js", "module.exports = async (p) => 'hi ' + p.who;\n"),
            (
                "run.mjs",
                "export async function run(p) { return 'hi ' + p.who; }\n",
            ),
            (
                "run.js",
                "console.log('hi', JSON.parse(require('fs').readFileSync(0, 'utf8')).who);\n",
            ),
        ];
        for (file, script) in cases {
            let out = run(&script_job(&dir, "node", file, script));
            assert!(out.ok, "{script}: {}", out.stderr);
            assert_eq!(out.markdown.trim(), "hi ana", "{script}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn failure_keeps_stderr() {
        let dir = scratch("fail");
        let out = run(&job(dir.clone(), "echo oops >&2; exit 3", json!({}), 10));
        assert!(!out.ok);
        assert_eq!(out.stderr, "oops");
        let out = run(&job(dir.clone(), "exit 4", json!({}), 10));
        assert_eq!(out.stderr, "exited with status 4");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_the_group() {
        let dir = scratch("slow");
        let started = Instant::now();
        // The background child holds stdout open; killing only the shell would hang the read.
        let out = run(&job(dir.clone(), "sleep 30 & sleep 30", json!({}), 1));
        assert!(!out.ok);
        assert!(out.stderr.contains("timed out after 1s"), "{}", out.stderr);
        assert!(started.elapsed() < Duration::from_secs(10));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn caps_stdout() {
        let (kept, truncated) = drain(&[7u8; 20_000][..], 10_000);
        assert_eq!(kept.len(), 10_000);
        assert!(truncated);
        assert!(!drain(&b"ab"[..], 10).1);
    }

    #[test]
    fn env_names() {
        assert_eq!(env_name("max-items"), "MAX_ITEMS");
        assert_eq!(env_name("jql"), "JQL");
    }
}
