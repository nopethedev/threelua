//! Command line entry point. The same program is the editor, the player and, with a game
//! attached to its end, a published game.
#![cfg_attr(windows, windows_subsystem = "windows")]
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use threelua::app::{self, player};
use threelua::{editor, play, project, project::Project, schema::P, template};

const HELP: &str = "ThreeLua - 3D game engine scripted in Lua

  threelua new <folder>                  create a project
  threelua editor [folder]               open the editor
  threelua run <folder>                  play a project in a window
  threelua build <folder> [--out file]   make a standalone game executable
           [--runtime threelua.exe]      (for another system, name its engine file)
  threelua check <folder>                find script and project mistakes
  threelua test <folder>                 run without a window and report errors
           [--seconds 5] [--scene Name]
  threelua screenshot <folder>           render a picture without a window
           [--out shot.png] [--scene Name] [--seconds 1] [--size 1920x1080] [--quality High]
           [--camera x,y,z,pitch,yaw]
  threelua docs <folder>                 write the Lua API reference
  threelua version

Without arguments the editor opens with its start screen.
run also takes --scene, --fullscreen, --size and --quality.";

struct Args {
    free: Vec<String>,
    opts: Vec<(String, String)>,
}
impl Args {
    fn parse(a: Vec<String>) -> Result<Args> {
        let mut r = Args { free: vec![], opts: vec![] };
        let mut it = a.into_iter();
        while let Some(s) = it.next() {
            match s.strip_prefix("--") {
                Some("fullscreen") => r.opts.push(("fullscreen".into(), "true".into())),
                Some(o) => {
                    let known = ["out", "runtime", "seconds", "scene", "size", "quality", "camera", "scale"];
                    if !known.contains(&o) {
                        bail!("unknown option --{o}");
                    }
                    r.opts.push((o.into(), it.next().with_context(|| format!("--{o} needs a value"))?));
                }
                None => r.free.push(s),
            }
        }
        Ok(r)
    }
    fn opt(&self, n: &str) -> Option<&str> {
        self.opts.iter().rev().find(|o| o.0 == n).map(|o| o.1.as_str())
    }
    fn num(&self, n: &str, d: f32) -> Result<f32> {
        self.opt(n).map(|v| v.parse().with_context(|| format!("--{n} needs a number"))).unwrap_or(Ok(d))
    }
    fn size(&self, d: (u32, u32)) -> Result<(u32, u32)> {
        let Some(s) = self.opt("size") else { return Ok(d) };
        let p = s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        p.filter(|(a, b): &(u32, u32)| (16..=16384).contains(a) && (16..=16384).contains(b)).context("--size looks like 1920x1080")
    }
    fn folder(&self) -> Result<PathBuf> {
        self.free.get(1).map(PathBuf::from).context("name the project folder")
    }
}

fn open(path: &Path) -> Result<Project> {
    let (p, warn) = Project::open(path)?;
    for w in warn {
        eprintln!("warning: {w}");
    }
    Ok(p)
}

/// A windowed Windows program starts without a console; borrow the one it was started from.
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::*;
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h as isize == -1 {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
fn main() {
    attach_console();
    let typed = std::env::args().len() > 1;
    if let Err(e) = real_main() {
        if typed {
            eprintln!("error: {e:#}");
        } else {
            app::alert(&format!("{e:#}"));
        }
        std::process::exit(1);
    }
}
fn play(project: Project, a: &Args) -> Result<()> {
    player::run(player::Setup {
        project,
        scene: a.opt("scene").map(String::from),
        fullscreen: a.opt("fullscreen").is_some(),
        size: a.opt("size").map(|_| a.size((0, 0))).transpose()?,
        quality: a.opt("quality").map(String::from),
    })
}
/// Problems found without running anything.
fn check(p: &Project) -> Vec<String> {
    let mut out = vec![];
    let d = &p.dom;
    if d.find(d.scenes, &p.settings.start_scene).is_none() {
        out.push(format!("the start scene \"{}\" does not exist", p.settings.start_scene));
    }
    d.walk(d.root, &mut |id, i| {
        if let Some(s) = i.try_get(P::Source) {
            let threelua::types::Value::Str(s) = s else { return };
            if let Some((line, e)) = threelua::lua::check_syntax(s) {
                out.push(format!("{}:{line}: {e}", d.path(id)));
            }
        }
        for (def, v) in i.props() {
            let threelua::types::Value::Str(s) = v else { continue };
            if s.starts_with("assets/") && !matches!(def.id, P::Source | P::Text) && !p.files.exists(s) {
                out.push(format!("{}.{}: the file {s} does not exist", d.path(id), def.id.name()));
            }
        }
    });
    out
}
fn real_main() -> Result<()> {
    let a = Args::parse(std::env::args().skip(1).collect());
    if let Some(files) = project::embedded(&std::env::current_exe()?)? {
        let (p, _) = Project::load(files)?;
        return play(p, &a.unwrap_or(Args { free: vec![], opts: vec![] }));
    }
    let a = a?;
    match a.free.first().map(|s| s.as_str()).unwrap_or("editor") {
        "new" => {
            let f = a.folder()?;
            let name = f.file_name().context("name the new folder")?.to_string_lossy().to_string();
            template::create_at(&f, &name)?;
            println!("Created {}\n\n  threelua editor {0}\n  threelua run {0}", f.display());
        }
        "editor" => editor::window::run(a.free.get(1).map(PathBuf::from))?,
        "run" => play(open(&a.folder()?)?, &a)?,
        "build" => {
            let f = a.folder()?;
            let p = open(&f)?;
            let bad = check(&p);
            if !bad.is_empty() {
                bail!("fix these first:\n  {}", bad.join("\n  "));
            }
            let rt = match a.opt("runtime") {
                Some(r) => PathBuf::from(r),
                None => std::env::current_exe()?,
            };
            let exe = rt.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            let n = editor::file_name(&p.settings.name);
            let out = a.opt("out").map(PathBuf::from).unwrap_or_else(|| f.join("build").join(if exe { format!("{n}.exe") } else { n }));
            let size = project::publish(&f, &rt, &out)?;
            println!("{} ({:.1} MB)", out.display(), size as f64 / 1e6);
        }
        "check" => {
            let p = open(&a.folder()?)?;
            let bad = check(&p);
            bad.iter().for_each(|b| println!("{b}"));
            if !bad.is_empty() {
                bail!("{} problem{}", bad.len(), if bad.len() == 1 { "" } else { "s" });
            }
            println!("No problems in {} objects", p.dom.count());
        }
        "test" => {
            let p = open(&a.folder()?)?;
            let all: Vec<String> = p.dom.children(p.dom.scenes).iter().map(|s| p.dom.get(*s).unwrap().name.to_string()).collect();
            let scenes = a.opt("scene").map(|s| vec![s.to_string()]).unwrap_or(all);
            let (mut errors, secs) = (0, a.num("seconds", 5.0)?);
            for s in scenes {
                let mut h = play::Headless::new(&p, Some(s.clone()), (1280, 720))?;
                h.run(secs);
                h.log.iter().for_each(|l| println!("{}", play::format_log(l)));
                println!("{s}: {} errors in {secs} simulated seconds", h.errors());
                errors += h.errors();
            }
            if errors > 0 {
                bail!("{errors} script errors");
            }
        }
        "docs" => {
            let n = threelua::docs::write(&a.folder()?)?;
            println!("Wrote {n} pages");
        }
        "screenshot" => {
            let mut p = open(&a.folder()?)?;
            if let Some(s) = a.opt("scale") {
                p.settings.render_scale = s.parse()?;
            }
            let size = a.size((1920, 1080))?;
            let mut h = play::Headless::new(&p, a.opt("scene").map(String::from), size)?;
            h.run(a.num("seconds", 1.0)?);
            for l in &h.log {
                eprintln!("{}", play::format_log(l));
            }
            let mut r = play::offscreen(a.opt("quality").unwrap_or(&p.settings.quality))?;
            let t = std::time::Instant::now();
            let img = match a.opt("camera") {
                Some(c) => {
                    let v: Vec<f32> = c.split(',').map(|n| n.trim().parse()).collect::<Result<_, _>>()?;
                    let [x, y, z, pitch, yaw] = v[..] else { bail!("--camera looks like x,y,z,pitch,yaw") };
                    let w = h.engine.world.borrow();
                    let mut f = play::frame(&w).context("the scene has no camera")?;
                    let cf = threelua::types::CFrame::new([x, y, z].into(), threelua::types::euler_to_quat([pitch, yaw, 0.0].into()));
                    f.view = threelua::engine::view_from(&cf, 1.1, w.viewport);
                    f.nodes = &[];
                    r.picture(&f, size.0, size.1)?
                }
                None => h.picture(&mut r)?,
            };
            for e in &r.assets.problems {
                eprintln!("warning: {e}");
            }
            let out = a.opt("out").unwrap_or("screenshot.png");
            img.save(out).with_context(|| format!("cannot write {out}"))?;
            println!("{out}: {}x{} on {} in {} ms, {:?}", size.0, size.1, r.gpu.name(), t.elapsed().as_millis(), r.stats);
        }
        "version" => println!("ThreeLua {}", env!("CARGO_PKG_VERSION")),
        "help" => println!("{HELP}"),
        c => bail!("unknown command {c}\n\n{HELP}"),
    }
    Ok(())
}
