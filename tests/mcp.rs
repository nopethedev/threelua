//! The MCP server, driven the way an AI program does: over its standard input and output, and
//! through an open editor.
use serde_json::{json, Value as J};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::channel;
use threelua::editor::{theme, Editor, Studio};
use threelua::mcp::{Client, Server};
use threelua::render::gpu::Gpu;

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("threelua-mcp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}
struct Ai {
    p: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    n: i32,
}
impl Ai {
    /// Starts the real program with a home folder of its own, so no open editor is found.
    fn start(home: &PathBuf, args: &[&str]) -> Ai {
        std::fs::create_dir_all(home).unwrap();
        let mut p = Command::new(env!("CARGO_BIN_EXE_threelua")).arg("mcp").args(args).env("HOME", home).env("XDG_DATA_HOME", home).env("APPDATA", home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        Ai { to: p.stdin.take().unwrap(), from: BufReader::new(p.stdout.take().unwrap()), p, n: 0 }
    }
    fn ask(&mut self, method: &str, params: J) -> J {
        self.n += 1;
        writeln!(self.to, "{}", json!({ "jsonrpc": "2.0", "id": self.n, "method": method, "params": params })).unwrap();
        let mut l = String::new();
        self.from.read_line(&mut l).unwrap();
        let j: J = serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l}"));
        assert_eq!(j["id"], self.n);
        j
    }
    fn call(&mut self, tool: &str, args: J) -> (bool, String, J) {
        unpack(&self.ask("tools/call", json!({ "name": tool, "arguments": args }))["result"])
    }
    fn ok(&mut self, tool: &str, args: J) -> String {
        let (ok, t, _) = self.call(tool, args);
        assert!(ok, "{tool}: {t}");
        t
    }
}
fn unpack(r: &J) -> (bool, String, J) {
    let c = r["content"].as_array().unwrap_or_else(|| panic!("{r}"));
    let text = c.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    let pic = c.iter().find(|c| c["type"] == "image").cloned().unwrap_or(J::Null);
    (r["isError"] != true, text, pic)
}

#[test]
fn build_a_game_without_a_window() {
    let place = temp("alone");
    let mut ai = Ai::start(&place.join("home"), &[]);
    let r = ai.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    assert_eq!(r["result"]["serverInfo"]["name"], "threelua");
    writeln!(ai.to, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
    let r = ai.ask("tools/list", json!({}));
    assert!(r["result"]["tools"].as_array().unwrap().len() > 20);
    assert_eq!(ai.ask("nonsense", json!({}))["error"]["code"], -32601);
    writeln!(ai.to, "{{broken").unwrap();
    let mut l = String::new();
    ai.from.read_line(&mut l).unwrap();
    assert!(l.contains("-32700"), "{l}");

    let (ok, t, _) = ai.call("get_tree", json!({}));
    assert!(!ok && t.contains("open_project"), "says what to do: {t}");
    let dir = place.join("Door Game");
    ai.ok("create_project", json!({ "folder": dir, "template": "blank" }));
    let t = ai.ok(
        "create_objects",
        json!({ "objects": [
            { "Class": "Part", "Name": "Ground", "Props": { "Size": [60, 1, 60], "Position": [0, -0.5, 0], "Anchored": true, "Material": "Grass", "Color": "#4a8040" } },
            { "Class": "Part", "Name": "Big Door", "Props": { "Size": [4, 8, 0.5], "Position": [0, 4, 0], "Anchored": true, "Shinyness": 3 }, "Children": [
                { "Class": "Script", "Name": "Open", "Props": { "Source": "print('hello', script.Parent.Name)" } } ] } ] }),
    );
    assert!(t.contains("Scenes.Scene1[\"Big Door\"]") || t.contains("Big Door"), "{t}");
    assert!(t.contains("Shinyness does not exist"), "a wrong name is reported: {t}");
    let tree = ai.ok("get_tree", json!({ "path": "Scenes.Scene1" }));
    assert!(tree.contains("Ground (Part)") && tree.contains("    Open (Script)"), "{tree}");
    // Scripts: a mistake is reported, edits are exact, and the test runs the game.
    let t = ai.ok("write_script", json!({ "path": "Scenes.Scene1[\"Big Door\"].Open", "source": "local d = script.Parent\nif d then\nprint('x'" }));
    assert!(t.contains("syntax error"), "{t}");
    assert!(ai.ok("check", json!({})).contains("Open"));
    ai.ok("write_script", json!({ "path": "Scenes.Scene1[\"Big Door\"].Open", "source": "local d = script.Parent\nd.Swing:Play()\nd.Swing.Ended:Wait()\nprint(`open at {d.Rotation.Y}`)" }));
    let (ok, t, _) = ai.call("edit_script", json!({ "path": "Scenes.Scene1[\"Big Door\"].Open", "old": "nope", "new": "" }));
    assert!(!ok && t.contains("not in the script"));
    ai.ok("edit_script", json!({ "path": "Scenes.Scene1[\"Big Door\"].Open", "old": "open at", "new": "turned to" }));
    ai.ok(
        "set_animation",
        json!({ "parent": "Scenes.Scene1[\"Big Door\"]", "name": "Swing", "tracks": [{ "target": "", "property": "Rotation", "keys": [{ "time": 0, "value": [0, 0, 0] }, { "time": 1, "value": [0, 90, 0], "style": "Linear" }] }] }),
    );
    let (ok, t, pic) = ai.call("test_game", json!({ "seconds": 2, "screenshot": true }));
    assert!(ok && t.contains("turned to 90") && t.starts_with("0 errors"), "{t}");
    assert!(pic["data"].as_str().unwrap().len() > 2000, "a picture comes back");
    let (ok, _, pic) = ai.call("screenshot", json!({ "width": 320, "height": 200, "position": [10, 8, 14], "look_at": [0, 4, 0] }));
    assert!(ok && pic["mimeType"] == "image/png");

    // Properties, references, copies, deleting, undo.
    ai.ok("set_properties", json!({ "changes": [{ "path": "Scenes.Scene1.Ground", "properties": { "Material": "Sand", "Name": "Beach" }, "attributes": { "Level": 3 }, "tags": ["Floor"] }] }));
    let o: J = serde_json::from_str(&ai.ok("get_object", json!({ "path": "Scenes.Scene1.Beach" }))).unwrap();
    assert_eq!((o["properties"]["Material"].as_str(), o["attributes"]["Level"].as_f64()), (Some("Sand"), Some(3.0)), "{o}");
    ai.ok("duplicate_object", json!({ "path": "Scenes.Scene1[\"Big Door\"]", "count": 3, "offset": [6, 0, 0] }));
    assert!(ai.ok("find_objects", json!({ "class": "BasePart" })).starts_with("5 objects"));
    ai.ok("undo", json!({}));
    assert!(ai.ok("find_objects", json!({ "class": "BasePart" })).starts_with("2 objects"));
    let (ok, t, _) = ai.call("delete_objects", json!({ "paths": ["Scenes.Scene1"] }));
    assert!(!ok && t.contains("at least one scene"), "{t}");
    ai.ok("set_settings", json!({ "settings": { "maxFps": 120, "quality": "Low" } }));
    let (ok, t, _) = ai.call("set_settings", json!({ "settings": { "maxFps": "fast" } }));
    assert!(!ok, "{t}");
    assert!(ai.ok("get_docs", json!({ "name": "Part" })).contains("Anchored"));
    assert!(ai.ok("get_docs", json!({ "name": "Material" })).contains("Grass"));

    // All of it is on disk.
    let (p, _) = threelua::project::Project::open(&dir).unwrap();
    assert_eq!(p.settings.max_fps, 120);
    let s = p.dom.find(p.dom.scenes, "Scene1").unwrap();
    assert!(p.dom.find(s, "Beach").is_some() && p.dom.find(s, "Ground").is_none());
    drop(ai.to);
    assert!(ai.p.wait().unwrap().success(), "ends when the AI program leaves");
    std::fs::remove_dir_all(place).unwrap();
}

#[test]
fn work_in_the_open_editor() {
    let place = temp("live");
    let dir = place.join("Game");
    threelua::template::create_at(&dir, "Game").unwrap();
    let gpu = Gpu::headless().unwrap();
    let ctx = egui::Context::default();
    theme::fonts(&ctx);
    let mut s = Studio::new(ctx, Editor::open(dir.clone()).unwrap(), &gpu);
    let server = Server::start(&place.join("live"), || {}).unwrap();
    let (tx, rx) = channel();
    let (live, folder) = (place.join("live"), dir.clone());
    let ai = std::thread::spawn(move || {
        let mut c = Client::new(None, Some(live.clone()));
        let mut call = |t: &str, a: J| unpack(&c.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": t, "arguments": a } })).unwrap()["result"]);
        let r = vec![
            call("create_objects", json!({ "objects": [{ "Class": "Part", "Name": "FromAI", "Props": { "Anchored": true, "Position": [0, 20, 0] } }] })),
            call("test_game", json!({ "seconds": 1, "lua": "print(workspace.FromAI.Position.Y)" })),
            call("screenshot", json!({ "width": 400, "height": 240 })),
            call("play", json!({})),
            call("run_lua", json!({ "code": "workspace.FromAI.Name" })),
            call("delete_objects", json!({ "paths": ["Scenes.Scene1.FromAI"] })),
            call("stop", json!({})),
            call("undo", json!({})),
        ];
        // A wrong token gets nothing.
        let f = std::fs::read_dir(&live).unwrap().next().unwrap().unwrap().path();
        let j: J = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        let mut t = std::net::TcpStream::connect(("127.0.0.1", j["port"].as_u64().unwrap() as u16)).unwrap();
        writeln!(t, "{}", json!({ "token": "guess", "tool": "get_tree" })).unwrap();
        let mut l = String::new();
        let _ = BufReader::new(t).read_line(&mut l);
        assert_eq!(l, "");
        // Another project than the one in the window is not touched there.
        let mut c = Client::new(Some(folder.join("nothing")), Some(live));
        let other = c.handle(&json!({ "id": 1, "method": "tools/call", "params": { "name": "get_tree" } })).unwrap();
        tx.send((r, unpack(&other["result"]))).unwrap();
    });
    let (r, other) = loop {
        if let Ok(r) = rx.try_recv() {
            break r;
        }
        assert!(!ai.is_finished() || rx.try_recv().is_ok(), "the client failed");
        if let Ok(c) = server.calls.recv_timeout(std::time::Duration::from_millis(20)) {
            s.serve(&c);
        }
    };
    ai.join().unwrap();
    for (n, r) in r.iter().enumerate() {
        assert_eq!(r.0, n != 5, "{n}: {}", r.1);
    }
    assert!(r[1].1.contains("20"), "the test sees unsaved work: {}", r[1].1);
    assert!(r[2].2["data"].as_str().unwrap().len() > 2000);
    assert!(r[4].1.contains("FromAI"), "{}", r[4].1);
    assert!(r[5].1.contains("Call stop first"), "{}", r[5].1);
    assert!(!other.0);
    assert!(s.ed.cur.find(s.ed.scene, "FromAI").is_none(), "undone");
    assert!(!std::fs::read_to_string(dir.join("scenes/Scene1.json")).unwrap().contains("FromAI"), "the window decides when to save");
    drop(server);
    assert_eq!(std::fs::read_dir(place.join("live")).unwrap().count(), 0, "the address goes away");
    std::fs::remove_dir_all(place).unwrap();
}
