use std::path::{Path, PathBuf};

/// Packs the sample game for the Demo template, in the format `project::unpack` reads.
fn pack_demo() {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        println!("cargo:rerun-if-changed={}", d.display());
        let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect();
        v.sort();
        for p in v {
            if p.is_dir() {
                if p.file_name().unwrap() != "build" {
                    walk(&p, out);
                }
            } else {
                println!("cargo:rerun-if-changed={}", p.display());
                out.push(p);
            }
        }
    }
    let root = Path::new("samples/Moonfall");
    let mut files = vec![];
    walk(root, &mut files);
    let mut out = (files.len() as u32).to_le_bytes().to_vec();
    for p in files {
        let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let data = std::fs::read(&p).unwrap();
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend(data);
    }
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("demo.pak"), out).unwrap();
}
fn main() {
    pack_demo();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/threelua.ico");
    // Icon and version info in the Windows executable. Not fatal: the engine works without it.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::path::Path::new("assets/threelua.ico").exists()
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/threelua.ico");
        r.set("ProductName", "ThreeLua");
        r.set("FileDescription", "ThreeLua game engine");
        if let Err(e) = r.compile() {
            println!("cargo:warning=no exe icon: {e}");
        }
    }
}
