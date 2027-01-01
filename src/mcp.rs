//! `threelua mcp`: lets AI programs work in the editor through the Model Context Protocol.
//!
//! The AI program starts `threelua mcp` and talks to it over standard input and output. When an
//! editor window is open, each call goes on to that window over a local connection, so the user
//! watches the work happen. Otherwise the project is changed on disk by an editor without window.
use crate::editor::agent::{self, Alone, Answer, Content};
use crate::editor::prefs::data_dir;
use crate::project::Project;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value as J};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, SystemTime};

/// The newest protocol version this was written for.
const VERSION: &str = "2025-06-18";
const KNOWN: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
/// Longest request a window accepts.
const MOST: u64 = 64 << 20;
const READS: &[&str] = &["get_project", "get_tree", "find_objects", "get_object", "get_docs", "read_script", "check", "test_game", "screenshot", "get_output", "list_assets"];

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { T[(n >> (18 - 6 * k)) as usize & 63] as char } else { '=' });
        }
    }
    out
}
/// The result of a tool as the protocol wants it.
fn result(a: Answer) -> J {
    let list = a.and_then(|v| {
        v.into_iter()
            .map(|c| {
                Ok(match c {
                    Content::Text(t) => json!({ "type": "text", "text": t }),
                    Content::Image(i) => {
                        let mut png = std::io::Cursor::new(vec![]);
                        // Pictures have no see-through parts, and plain RGB is a good deal smaller.
                        image::DynamicImage::ImageRgba8(i).to_rgb8().write_to(&mut png, image::ImageFormat::Png)?;
                        json!({ "type": "image", "mimeType": "image/png", "data": base64(png.get_ref()) })
                    }
                })
            })
            .collect::<Result<Vec<J>>>()
    });
    match list {
        Ok(l) => json!({ "content": l }),
        Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
    }
}

// ---------------------------------------------------------------- the editor window's side

/// What the window does with a call.
pub enum Reply {
    Done(J),
    /// Run a private copy of this project. That takes a while, so the window does not wait.
    Test(Box<Project>),
    /// The window shows another project, or none.
    Elsewhere(Option<PathBuf>),
}
pub struct Call {
    /// The project the AI program works on; none means whatever is open.
    pub folder: Option<PathBuf>,
    pub tool: String,
    pub args: J,
    back: Sender<Reply>,
}
impl Call {
    pub fn answer(&self, a: Answer) {
        let _ = self.back.send(Reply::Done(result(a)));
    }
    pub fn reply(&self, r: Reply) {
        let _ = self.back.send(r);
    }
}
/// Accepts calls for one editor window. The file that tells others where to connect is
/// readable only by the user and goes away with this.
pub struct Server {
    pub calls: Receiver<Call>,
    file: PathBuf,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}
fn secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    // Each thread's RandomState starts from fresh random numbers of the operating system.
    (0..4).map(|_| std::thread::spawn(|| std::collections::hash_map::RandomState::new().build_hasher().finish()).join().unwrap()).map(|n| format!("{n:016x}")).collect()
}
impl Server {
    /// `wake` is called from another thread after a call was queued.
    pub fn start(dir: &Path, wake: impl Fn() + Send + Sync + Clone + 'static) -> Result<Server> {
        let listen = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = secret();
        std::fs::create_dir_all(dir)?;
        let port = listen.local_addr()?.port();
        let file = dir.join(format!("{}-{port}.json", std::process::id()));
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(&file)?.write_all(json!({ "port": port, "token": token }).to_string().as_bytes())?;
        let (tx, calls) = channel();
        std::thread::spawn(move || {
            for s in listen.incoming().flatten() {
                let (tx, token, wake) = (tx.clone(), token.clone(), wake.clone());
                std::thread::spawn(move || {
                    let _ = serve(s, &token, &tx, &wake);
                });
            }
        });
        Ok(Server { calls, file })
    }
}
/// One connection carries one call: a line of JSON each way.
fn serve(mut s: TcpStream, token: &str, tx: &Sender<Call>, wake: &dyn Fn()) -> Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    BufReader::new(s.try_clone()?.take(MOST)).read_line(&mut line)?;
    let j: J = serde_json::from_str(&line)?;
    if j["token"].as_str() != Some(token) {
        bail!("wrong token");
    }
    let (back, rx) = channel();
    let args = j["args"].clone();
    tx.send(Call { folder: j["folder"].as_str().map(PathBuf::from), tool: j["tool"].as_str().unwrap_or("").into(), args: args.clone(), back })?;
    wake();
    let out = match rx.recv()? {
        Reply::Done(j) => json!({ "result": j }),
        Reply::Test(p) => json!({ "result": result(caught(|| agent::test_game(*p, &args))) }),
        Reply::Elsewhere(f) => json!({ "elsewhere": f.map(|f| f.to_string_lossy().to_string()) }),
    };
    s.write_all(format!("{out}\n").as_bytes())?;
    Ok(())
}
/// A crash in one tool must not take the connection with it.
fn caught(f: impl FnOnce() -> Answer) -> Answer {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(anyhow!("this crashed inside ThreeLua, which is a bug in the engine")))
}
/// Whether two paths are the same folder, however they are written.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    let f = |p: &Path| std::fs::canonicalize(p).unwrap_or(p.into());
    f(a) == f(b)
}

// ---------------------------------------------------------------- the AI program's side

pub struct Client {
    folder: Option<PathBuf>,
    /// Where open editors leave their address.
    live: Option<PathBuf>,
    alone: Option<(Alone, SystemTime)>,
}
enum Found {
    Result(J),
    /// An editor is open with another project, or on its start screen.
    Other(Option<String>),
    None,
}
impl Client {
    pub fn new(folder: Option<PathBuf>, live: Option<PathBuf>) -> Client {
        Client { folder, live, alone: None }
    }
    fn ask(&self, tool: &str, args: &J) -> Found {
        let mut out = Found::None;
        let Some(list) = self.live.as_ref().and_then(|d| std::fs::read_dir(d).ok()) else { return out };
        for f in list.flatten().map(|f| f.path()) {
            let Some(j) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<J>(&b).ok()) else { continue };
            let Some(port) = j["port"].as_u64().map(|p| p as u16) else { continue };
            let Ok(s) = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(2)) else {
                // Left behind by an editor that did not close normally.
                let _ = std::fs::remove_file(&f);
                continue;
            };
            let r = (|| -> Result<J> {
                let mut s = s;
                s.set_read_timeout(Some(Duration::from_secs(180)))?;
                let q = json!({ "token": j["token"], "folder": self.folder.as_ref().map(|f| f.to_string_lossy().to_string()), "tool": tool, "args": args });
                s.write_all(format!("{q}\n").as_bytes())?;
                let mut line = String::new();
                BufReader::new(s).read_line(&mut line)?;
                Ok(serde_json::from_str(&line)?)
            })();
            match r {
                Ok(mut j) if j["result"].is_object() => return Found::Result(j["result"].take()),
                Ok(j) if !matches!(out, Found::Other(Some(_))) => out = Found::Other(j["elsewhere"].as_str().map(String::from)),
                Ok(_) => {}
                // The call may have been carried out, so it must not run a second time elsewhere.
                Err(_) => return Found::Result(result(Err(anyhow!("the editor did not answer. It may be showing a file dialog, or it was closed")))),
            }
        }
        out
    }
    fn call(&mut self, tool: &str, args: &J) -> J {
        match tool {
            "open_project" | "create_project" => return result(self.open(tool, args)),
            _ if !agent::tools().iter().any(|t| t.0 == tool) => return result(Err(anyhow!("there is no tool {tool}"))),
            _ => {}
        }
        match self.ask(tool, args) {
            Found::Result(r) => {
                self.alone = None;
                return r;
            }
            Found::Other(_) | Found::None if self.folder.is_some() => {}
            _ => return result(Err(anyhow!("no project is open. Open one in ThreeLua, or call open_project or create_project"))),
        }
        result(caught(|| self.call_alone(tool, args)))
    }
    fn call_alone(&mut self, tool: &str, args: &J) -> Answer {
        let folder = self.folder.clone().unwrap();
        // Someone may have changed the files in the meantime.
        if self.alone.as_ref().is_none_or(|a| a.1 != newest(&folder)) {
            self.alone = Some((Alone::open(folder.clone())?, newest(&folder)));
        }
        let (a, stamp) = self.alone.as_mut().unwrap();
        let r = a.call(tool, args);
        *stamp = newest(&folder);
        r
    }
    fn open(&mut self, tool: &str, args: &J) -> Answer {
        let folder = PathBuf::from(args["folder"].as_str().context("folder is missing")?);
        if !folder.is_absolute() {
            bail!("give the whole path of the folder, such as {}", if cfg!(windows) { "C:\\Games\\MyGame" } else { "/home/me/MyGame" });
        }
        self.alone = None;
        if tool == "create_project" {
            Alone::create(&folder, args["template"].as_str().unwrap_or("player"))?;
        }
        Project::open(&folder)?;
        self.folder = Some(folder);
        let said = match self.ask("show", &J::Null) {
            Found::Result(_) => "It is open in the editor window.".to_string(),
            Found::Other(Some(f)) => format!("The editor window shows another project ({f}), so this one is changed on disk. The user can open it there to watch."),
            _ => "No editor window is open, so changes are saved straight to the project's files.".into(),
        };
        Ok(vec![Content::Text(said)])
    }
    /// Answers one message. Notifications have no answer.
    pub fn handle(&mut self, m: &J) -> Option<J> {
        let id = m.get("id")?.clone();
        let method = m["method"].as_str()?;
        let p = &m["params"];
        let r = match method {
            "initialize" => {
                let v = p["protocolVersion"].as_str().filter(|v| KNOWN.contains(v)).unwrap_or(VERSION);
                Ok(json!({
                    "protocolVersion": v, "capabilities": { "tools": {} },
                    "serverInfo": { "name": "threelua", "title": "ThreeLua", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": agent::ABOUT,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": list() })),
            "tools/call" => match p["name"].as_str() {
                Some(n) => Ok(self.call(n, &p["arguments"])),
                None => Err((-32602, "name is missing".to_string())),
            },
            m => Err((-32601, format!("unknown method {m}"))),
        };
        Some(match r {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        })
    }
}
fn newest(folder: &Path) -> SystemTime {
    fn look(d: &Path, deep: u32, t: &mut SystemTime) {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = f.metadata() else { continue };
            if m.is_dir() && deep > 0 && f.file_name() != "build" {
                look(&f.path(), deep - 1, t);
            } else if f.path().extension().is_some_and(|e| e == "json" || e == "lua") {
                *t = (*t).max(m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            }
        }
    }
    let mut t = SystemTime::UNIX_EPOCH;
    look(folder, 4, &mut t);
    t
}
/// Every tool: the editor's, and the two that choose a project.
fn all_tools() -> Vec<(&'static str, &'static str, J)> {
    let folder = json!({ "type": "string", "description": "Whole path of the project folder" });
    let mut v = vec![
        ("open_project", "Chooses the project to work on. Not needed when one is already open in the editor.", json!({ "type": "object", "properties": { "folder": folder }, "required": ["folder"] })),
        (
            "create_project",
            "Makes a new project in a new or empty folder and opens it.",
            json!({ "type": "object", "properties": { "folder": folder, "template": { "type": "string", "enum": ["blank", "base", "player", "demo"], "description": "blank: camera and light only. base: ground and a few things. player (default): base with a character to walk around with. demo: the sample game Moonfall" } }, "required": ["folder"] }),
        ),
    ];
    v.extend(agent::tools());
    v
}
fn list() -> Vec<J> {
    all_tools()
        .into_iter()
        .map(|(n, d, s)| json!({ "name": n, "description": d, "inputSchema": s, "annotations": { "readOnlyHint": READS.contains(&n), "destructiveHint": n == "delete_objects", "openWorldHint": false } }))
        .collect()
}
/// The page about the tools for the docs folder.
pub fn reference() -> String {
    let mut o = String::from("# MCP tools\n\n_Generated by `threelua docs docs` from the engine's own tables, so it always matches the program._\n\nHow to connect is in [AI tools](mcp.md).\n");
    for (n, d, s) in all_tools() {
        o += &format!("\n## {n}\n\n{d}\n");
        let props = s["properties"].as_object().unwrap();
        if !props.is_empty() {
            o += "\n| Argument | | |\n|---|---|---|\n";
        }
        for (k, p) in props {
            let need = s["required"].as_array().unwrap().iter().any(|r| r == k);
            let d = p["description"].as_str().or(p["items"]["description"].as_str()).unwrap_or("List of `{path, properties, attributes, tags}`");
            o += &format!("| `{k}` | {}{} | {} |\n", p["type"].as_str().unwrap(), if need { ", needed" } else { "" }, d.replace('|', "\\|"));
        }
    }
    o
}
/// Where open editors leave their address.
pub fn live_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("live"))
}
/// Runs until the AI program closes its end.
pub fn run(folder: Option<PathBuf>) -> Result<()> {
    if let Some(f) = &folder {
        Project::open(f)?;
    }
    let folder = folder.map(|f| std::path::absolute(&f).unwrap_or(f));
    let mut c = Client::new(folder, live_dir());
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<J>(&line) {
            Ok(J::Array(v)) => {
                let v: Vec<J> = v.iter().filter_map(|m| c.handle(m)).collect();
                (!v.is_empty()).then_some(J::Array(v))
            }
            Ok(m) => c.handle(&m),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("not JSON: {e}") } })),
        };
        if let Some(a) = answer {
            writeln!(out, "{a}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_matches_the_standard() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }
    #[test]
    fn every_tool_is_described() {
        for t in list() {
            assert!(t["description"].as_str().unwrap().len() > 15, "{t}");
            assert_eq!(t["inputSchema"]["type"], "object");
            for r in t["inputSchema"]["required"].as_array().unwrap() {
                assert!(t["inputSchema"]["properties"][r.as_str().unwrap()].is_object(), "{t}");
            }
        }
        assert!(READS.iter().all(|r| all_tools().iter().any(|t| t.0 == *r)));
    }
}
