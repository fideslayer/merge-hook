//! Test helpers: a loopback fake HTTP server and a fake `gh`. No network.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use merge_hook::hook::github::Gh;
use merge_hook::hook::{self, Guard};
use merge_hook::{Config, TokenSource};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub query: String,
    pub auth: Option<String>,
    pub body: String,
}

pub type Handler = Arc<dyn Fn(&Req) -> (u16, Value) + Send + Sync>;

pub struct Fake {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Req>>>,
}

/// Serve every request with `handler` on a loopback port, one connection at a time.
pub fn serve(handler: Handler) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let Some(req) = read_request(&mut stream) else {
                continue;
            };
            let (status, body) = handler(&req);
            log.lock().unwrap().push(req);
            let raw = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
                raw.len()
            );
        }
    });
    Fake { url, requests }
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<Req> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_owned(), q.to_owned()),
        None => (target.clone(), String::new()),
    };
    let mut auth = None;
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "authorization" => auth = Some(value.trim().to_owned()),
                "content-length" => length = value.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(Req {
        method,
        path,
        query,
        auth,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A fixed token source: `Ok(token)` or `Err(why)`.
pub struct Tokens(pub Result<String, String>);

impl TokenSource for Tokens {
    fn token(&self) -> Result<String, String> {
        self.0.clone()
    }
}

pub const HINT: &str = "run `test sign-in`";

/// A throwaway state folder, a Config pointing at `base`, and a signed-in token source.
pub struct Home {
    pub dir: tempfile::TempDir,
    pub config: Config,
    pub tokens: Tokens,
}

pub fn home(base: &str) -> Home {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = Config {
        state_dir: dir.path().join(".fideslayer"),
        registry_url: base.to_owned(),
        sign_in_hint: HINT.to_owned(),
    };
    let tokens = Tokens(Ok("test-token".to_owned()));
    Home {
        dir,
        config,
        tokens,
    }
}

/// Fake `gh`. `pr view <key>` answers with the head commit set for that key
/// (`""` for the current branch). `api repos/...` answers with `repo_id`.
pub struct FakeGh {
    pub heads: HashMap<String, String>,
    pub repo_id: u64,
    pub calls: Mutex<Vec<(Vec<String>, Option<PathBuf>)>>,
}

impl FakeGh {
    pub fn new(heads: &[(&str, &str)], repo_id: u64) -> Self {
        Self {
            heads: heads
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            repo_id,
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn view_calls(&self) -> Vec<(Vec<String>, Option<PathBuf>)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, _)| a[1] == "view")
            .cloned()
            .collect()
    }
    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl Gh for FakeGh {
    fn run(&self, args: &[String], dir: Option<&Path>) -> anyhow::Result<String> {
        self.calls
            .lock()
            .unwrap()
            .push((args.to_vec(), dir.map(Path::to_path_buf)));
        if args[0] == "pr" {
            let key = args
                .get(2)
                .filter(|a| !a.starts_with('-'))
                .cloned()
                .unwrap_or_default();
            let Some(head) = self.heads.get(&key) else {
                anyhow::bail!("no pull request found");
            };
            let number = if key.is_empty() {
                "5".to_owned()
            } else {
                key.trim_start_matches('#').to_owned()
            };
            let number = number.rsplit('/').next().unwrap().to_owned();
            let url = format!("https://github.com/acme/api/pull/{number}");
            Ok(json!({ "headRefOid": head, "url": url }).to_string())
        } else {
            Ok(json!({ "id": self.repo_id }).to_string())
        }
    }
}

/// Build the PreToolUse event JSON for a Bash command.
pub fn bash_event(command: &str, cwd: &str) -> String {
    json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": command },
        "cwd": cwd,
        "session_id": "s1",
    })
    .to_string()
}

/// Build the PreToolUse event JSON for an MCP tool call.
pub fn mcp_event(tool: &str, input: Value, cwd: &str) -> String {
    json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
        "cwd": cwd,
        "session_id": "s1",
    })
    .to_string()
}

pub fn routes(map: HashMap<String, (u16, Value)>) -> Handler {
    Arc::new(move |req: &Req| {
        let key = format!("{} {}", req.method, req.path);
        map.get(&key)
            .cloned()
            .unwrap_or((404, json!({ "error": "not_found" })))
    })
}

pub const BAD_BASE: &str = "http://127.0.0.1:1";

/// Run `git` in `dir`, and fail the test when it fails.
pub fn git_in(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Run the hook on one Bash command and return what it printed.
pub fn answer(home: &Home, gh: &FakeGh, command: &str, cwd: &str) -> String {
    let guard = Guard {
        config: &home.config,
        gh,
        tokens: &home.tokens,
    };
    let mut out = Vec::new();
    let _ = hook::run(bash_event(command, cwd).as_bytes(), &mut out, &guard);
    String::from_utf8(out).unwrap()
}

/// Run the hook on one MCP merge call from `cwd` and return what it printed.
pub fn answer_mcp(home: &Home, gh: &FakeGh, input: Value, cwd: &str) -> String {
    let guard = Guard {
        config: &home.config,
        gh,
        tokens: &home.tokens,
    };
    let event = mcp_event("mcp__github__merge_pull_request", input, cwd);
    let mut out = Vec::new();
    let _ = hook::run(event.as_bytes(), &mut out, &guard);
    String::from_utf8(out).unwrap()
}

pub fn denied(out: &str) -> bool {
    let value: Value = serde_json::from_str(out).expect("hook output is JSON");
    value["hookSpecificOutput"]["permissionDecision"] == "deny"
}

pub fn warning(out: &str) -> String {
    let value: Value = serde_json::from_str(out).expect("hook output is JSON");
    value["systemMessage"]
        .as_str()
        .expect("systemMessage")
        .to_owned()
}
