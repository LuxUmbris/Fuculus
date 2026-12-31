use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Activation {
    Extension,
    Marker(&'static [&'static str]),
}

#[derive(Clone, Copy)]
pub enum Backend {
    Process(&'static str, &'static [&'static str]),
    Json,
    Toml,
    Bash,
    /// Highlighting only.
    Plain,
}

pub struct Server {
    pub id: &'static str,
    pub extensions: &'static [&'static str],
    pub activation: Activation,
    pub backend: Backend,
}

use Activation::{Extension, Marker};
use Backend::{Bash, Json, Process, Toml};

macro_rules! server {
    ($id:expr, $ext:expr, $on:expr, $backend:expr) => {
        Server {
            id: $id,
            extensions: $ext,
            activation: $on,
            backend: $backend,
        }
    };
}

pub const SERVERS: &[Server] = &[
    server!(
        "rust",
        &["rs"],
        Marker(&["Cargo.toml"]),
        Process("rust-analyzer", &[])
    ),
    server!(
        "cpp",
        &["c", "h", "cc", "cpp", "cxx", "hpp"],
        Marker(&["CMakeLists.txt"]),
        Process("clangd", &[])
    ),
    server!(
        "patina",
        &["ptn"],
        Marker(&["Tare.toml"]),
        Process("patina-lsp", &[])
    ),
    server!(
        "python",
        &["py", "pyi"],
        Extension,
        Process("pyright-langserver", &["--stdio"])
    ),
    server!("json", &["json"], Extension, Json),
    server!("toml", &["toml"], Extension, Toml),
    server!("bash", &["sh", "bash"], Extension, Bash),
];

pub fn server_for(root: &Path, file: &Path) -> Option<&'static Server> {
    let ext = file.extension()?.to_str()?;
    crate::languages::servers().chain(SERVERS).find(|s| {
        s.extensions.contains(&ext)
            && match s.activation {
                Extension => true,
                Marker(names) => names.iter().any(|name| root.join(name).is_file() || file.ancestors().skip(1).any(|d| d.join(name).is_file())),
            }
    })
}

fn project_root(server: &Server, root: &Path, file: &Path) -> PathBuf {
    let Marker(names) = server.activation else {
        return root.to_path_buf();
    };
    file.ancestors()
        .skip(1)
        .filter(|d| names.iter().any(|name| d.join(name).is_file()))
        .last()
        .unwrap_or(root)
        .to_path_buf()
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    /// zero-based
    pub line: usize,
    pub column: usize,
    pub end: (usize, usize),
    pub severity: u64,
    pub raw: Value,
    pub message: String,
}

type Diagnostics = Arc<Mutex<HashMap<String, Vec<Diagnostic>>>>;

pub fn path_of(uri: &str) -> Option<PathBuf> {
    let mut bytes = uri.strip_prefix("file://")?.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

pub fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn send(input: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    write!(input, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    input.flush()
}

fn receive(output: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            length = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    output.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

struct Wire {
    input: std::sync::mpsc::Sender<Value>,
    ready: bool,
    queue: Vec<Value>,
    next: u64,
    pending: HashMap<u64, std::sync::mpsc::Sender<Value>>,
    stopped: bool,
}

struct Client {
    child: Child,
    wire: Arc<Mutex<Wire>>,
}

impl Client {
    fn start(program: &str, args: &[&str], root: &Path, found: Diagnostics) -> io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let mut output = BufReader::new(child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?);
        send(
            &mut input,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "processId": std::process::id(),
                "rootUri": uri(root),
                "capabilities": {"textDocument": {"publishDiagnostics": {"relatedInformation": true, "codeDescriptionSupport": true}, "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "refactor", "source"]}}}, "completion": {"completionItem": {"resolveSupport": {"properties": ["additionalTextEdits"]}}}, "hover": {"contentFormat": ["markdown", "plaintext"]}}}
            }}),
        )?;
        let (queue, outgoing) = std::sync::mpsc::channel::<Value>();
        let mut pipe = input;
        std::thread::spawn(move || {
            for message in outgoing {
                if send(&mut pipe, &message).is_err() {
                    break;
                }
            }
        });
        let input = queue;
        let wire = Arc::new(Mutex::new(Wire {
            input,
            ready: false,
            queue: Vec::new(),
            next: 1,
            pending: HashMap::new(),
            stopped: false,
        }));
        let shared = wire.clone();
        std::thread::spawn(move || {
            while let Some(message) = receive(&mut output) {
                let Ok(mut wire) = shared.lock() else { return };
                if message["method"] == "textDocument/publishDiagnostics" {
                    let params = &message["params"];
                    let list = params["diagnostics"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|d| Diagnostic {
                            line: d["range"]["start"]["line"].as_u64().unwrap_or(0) as usize,
                            column: d["range"]["start"]["character"].as_u64().unwrap_or(0) as usize,
                            end: (
                                d["range"]["end"]["line"].as_u64().unwrap_or(0) as usize,
                                d["range"]["end"]["character"].as_u64().unwrap_or(0) as usize,
                            ),
                            severity: d["severity"].as_u64().unwrap_or(1),
                            message: {
                                let mut text =
                                    d["message"].as_str().unwrap_or_default().to_string();
                                for related in
                                    d["relatedInformation"].as_array().into_iter().flatten()
                                {
                                    text.push_str(&format!(
                                        "\n\nhelp: {}",
                                        related["message"].as_str().unwrap_or_default()
                                    ));
                                }
                                if let Some(link) = d["codeDescription"]["href"].as_str() {
                                    text.push_str(&format!("\n\n{link}"));
                                }
                                text
                            },
                            raw: d.clone(),
                        });
                    if let (Some(key), Ok(mut all)) = (params["uri"].as_str(), found.lock()) {
                        all.insert(key.to_string(), list.collect());
                    }
                } else if message.get("method").is_some() && message.get("id").is_some() {
                    let result = match message["params"]["items"].as_array() {
                        Some(items) => json!(vec![Value::Null; items.len()]),
                        None => Value::Null,
                    };
                    let _ = wire
                        .input
                        .send(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
                } else if message["id"] == 1 {
                    wire.ready = true;
                    let _ = wire
                        .input
                        .send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
                    for queued in std::mem::take(&mut wire.queue) {
                        let _ = wire.input.send(queued);
                    }
                } else if let Some(reply) = message["id"]
                    .as_u64()
                    .and_then(|id| wire.pending.remove(&id))
                {
                    let _ = reply.send(message["result"].clone());
                }
            }
            if let Ok(mut wire) = shared.lock() {
                wire.stopped = true;
                wire.pending.clear();
            }
        });
        Ok(Self { child, wire })
    }

    fn notify(&self, method: &str, params: Value) -> io::Result<()> {
        let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let mut wire = self
            .wire
            .lock()
            .map_err(|_| io::Error::other("lsp lock poisoned"))?;
        if wire.ready {
            wire.input.send(message).map_err(io::Error::other)
        } else {
            wire.queue.push(message);
            Ok(())
        }
    }
}

impl Client {
    fn request(&self, method: &str, params: Value) -> Option<std::sync::mpsc::Receiver<Value>> {
        let mut wire = self.wire.lock().ok()?;
        wire.next += 1;
        let id = wire.next;
        let (reply, answer) = std::sync::mpsc::channel();
        wire.pending.insert(id, reply);
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if wire.ready {
            wire.input.send(message).ok()?;
        } else {
            wire.queue.push(message);
        }
        Some(answer)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn at(text: &str, offset: usize, message: String) -> Diagnostic {
    let before = &text.as_bytes()[..offset.min(text.len())];
    let line = before.iter().filter(|&&b| b == b'\n').count();
    let column = before.iter().rev().take_while(|&&b| b != b'\n').count();
    Diagnostic {
        line,
        column,
        end: (line, column + 1),
        severity: 1,
        raw: Value::Null,
        message,
    }
}

fn check(backend: Backend, text: &str) -> Vec<Diagnostic> {
    match backend {
        Json => serde_json::from_str::<Value>(text)
            .err()
            .map(|e| {
                let (line, column) = (e.line().saturating_sub(1), e.column().saturating_sub(1));
                Diagnostic {
                    line,
                    column,
                    end: (line, column + 1),
                    severity: 1,
                    raw: Value::Null,
                    message: e.to_string(),
                }
            })
            .into_iter()
            .collect(),
        Toml => toml::from_str::<toml::Table>(text)
            .err()
            .map(|e| {
                at(
                    text,
                    e.span().map_or(0, |s| s.start),
                    e.message().to_string(),
                )
            })
            .into_iter()
            .collect(),
        Bash => {
            let mut parser = tree_sitter::Parser::new();
            if parser
                .set_language(&tree_sitter_bash::LANGUAGE.into())
                .is_err()
            {
                return Vec::new();
            }
            let Some(tree) = parser.parse(text, None) else {
                return Vec::new();
            };
            let mut found = Vec::new();
            let mut stack = vec![tree.root_node()];
            while let Some(node) = stack.pop() {
                if node.is_error() || node.is_missing() {
                    let message = if node.is_missing() {
                        format!("Missing {}", node.kind())
                    } else {
                        "Syntax error".into()
                    };
                    found.push(at(text, node.start_byte(), message));
                } else if node.has_error() {
                    stack.extend((0..node.child_count()).filter_map(|i| node.child(i as u32)));
                }
            }
            found
        }
        Process(..) | Backend::Plain => Vec::new(),
    }
}

#[derive(Default)]
pub struct Manager {
    clients: HashMap<(PathBuf, &'static str), Client>,
    versions: HashMap<String, i32>,
    diagnostics: Diagnostics,
}

impl Manager {
    pub fn sync(&mut self, root: &Path, file: &Path, text: &str) -> io::Result<()> {
        let Some(server) = server_for(root, file) else {
            return Ok(());
        };
        let key = uri(file);
        let Process(program, args) = server.backend else {
            if let Ok(mut all) = self.diagnostics.lock() {
                all.insert(key, check(server.backend, text));
            }
            return Ok(());
        };
        let root = &project_root(server, root, file);
        let slot = (root.to_path_buf(), server.id);
        if !self.clients.contains_key(&slot) {
            let client = Client::start(program, args, root, self.diagnostics.clone())?;
            self.clients.insert(slot.clone(), client);
            self.versions.remove(&key);
        }
        let client = &self.clients[&slot];
        let version = self.versions.entry(key.clone()).or_insert(0);
        *version += 1;
        if *version == 1 {
            let language = match file.extension().and_then(|e| e.to_str()) {
                Some("c" | "h") => "c",
                Some("cc" | "cpp" | "cxx" | "hpp") => "cpp",
                _ => server.id,
            };
            client.notify("textDocument/didOpen", json!({"textDocument": {"uri": key, "languageId": language, "version": 1, "text": text}}))
        } else {
            client.notify("textDocument/didChange", json!({"textDocument": {"uri": key, "version": version}, "contentChanges": [{"text": text}]}))
        }
    }

    pub fn request(
        &self,
        root: &Path,
        file: &Path,
        method: &str,
        line: u32,
        character: u32,
    ) -> Option<std::sync::mpsc::Receiver<Value>> {
        let server = server_for(root, file)?;
        let client = self
            .clients
            .get(&(project_root(server, root, file), server.id))?;
        client.request(method, json!({"textDocument": {"uri": uri(file)}, "position": {"line": line, "character": character}}))
    }

    pub fn resolve(
        &self,
        root: &Path,
        file: &Path,
        item: &Value,
    ) -> Option<std::sync::mpsc::Receiver<Value>> {
        let server = server_for(root, file)?;
        self.clients
            .get(&(project_root(server, root, file), server.id))?
            .request("completionItem/resolve", item.clone())
    }

    pub fn reload(&mut self) {
        self.clients.clear();
        self.versions.clear();

        if let Ok(mut all) = self.diagnostics.lock() {
            all.clear();
        }
    }

    pub fn status(&self, root: &Path, file: &Path) -> String {
        let Some(server) = server_for(root, file) else {
            let ext = file
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            return match crate::languages::servers().chain(SERVERS)
                .find(|s| s.extensions.contains(&ext))
                .map(|s| s.activation)
            {
                Some(Marker(names)) => format!("no {} found", names.join(" or ")),
                _ => "words only".into(),
            };
        };
        let Process(program, _) = server.backend else {
            return if matches!(server.backend, Backend::Plain) { "words only".into() } else { "syntax check".into() };
        };
        match self
            .clients
            .get(&(project_root(server, root, file), server.id))
        {
            None => format!("{program} NOT FOUND"),
            Some(client) => match client.wire.lock() {
                Ok(wire) if wire.stopped => format!("{program} STOPPED (is it installed?)"),
                Ok(wire) if !wire.ready => format!("{program} starting…"),
                _ => format!("{program} ready"),
            },
        }
    }

    pub fn saved(&self, root: &Path, file: &Path) {
        let Some(server) = server_for(root, file) else {
            return;
        };
        if let Some(client) = self
            .clients
            .get(&(project_root(server, root, file), server.id))
        {
            let _ = client.notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri(file)}}),
            );
        }
    }

    pub fn code_actions(
        &self,
        root: &Path,
        file: &Path,
        start: (u32, u32),
        end: (u32, u32),
    ) -> Option<std::sync::mpsc::Receiver<Value>> {
        let server = server_for(root, file)?;
        let client = self
            .clients
            .get(&(project_root(server, root, file), server.id))?;
        let touching: Vec<Value> = self
            .diagnostics(file)
            .into_iter()
            .filter(|d| d.line <= end.0 as usize && d.end.0 >= start.0 as usize)
            .map(|d| d.raw)
            .collect();
        client.request("textDocument/codeAction", json!({
            "textDocument": {"uri": uri(file)},
            "range": {"start": {"line": start.0, "character": start.1}, "end": {"line": end.0, "character": end.1}},
            "context": {"diagnostics": touching}
        }))
    }

    pub fn problems(&self) -> HashMap<PathBuf, u64> {
        let mut worst = HashMap::new();
        let Ok(all) = self.diagnostics.lock() else {
            return worst;
        };
        for (key, list) in all.iter() {
            let Some(level) = list.iter().map(|d| d.severity).filter(|s| *s <= 2).min() else {
                continue;
            };
            let Some(path) = path_of(key) else { continue };
            for part in path.ancestors() {
                let entry = worst.entry(part.to_path_buf()).or_insert(level);
                *entry = (*entry).min(level);
            }
        }
        worst
    }

    pub fn diagnostics(&self, file: &Path) -> Vec<Diagnostic> {
        self.diagnostics
            .lock()
            .ok()
            .and_then(|all| all.get(&uri(file)).cloned())
            .unwrap_or_default()
    }
}
