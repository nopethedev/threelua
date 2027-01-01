//! Command line entry point.
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use threelua::{app::player, play, project::Project};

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

fn main() {
    if let Err(e) = real_main() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
fn real_main() -> Result<()> {
    let a = Args::parse(std::env::args().skip(1).collect())?;
    match a.free.first().map(|s| s.as_str()).unwrap_or("help") {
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
        "run" => {
            let project = open(&a.folder()?)?;
            player::run(player::Setup {
                project,
                scene: a.opt("scene").map(String::from),
                fullscreen: a.opt("fullscreen").is_some(),
                size: a.opt("size").map(|_| a.size((0, 0))).transpose()?,
                quality: a.opt("quality").map(String::from),
            })?;
        }
        "version" => println!("ThreeLua {}", env!("CARGO_PKG_VERSION")),
        _ => println!("{HELP}"),
    }
    Ok(())
}
