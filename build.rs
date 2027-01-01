fn main() {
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
