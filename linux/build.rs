fn main() {
    // Focal installs the versioned runtime with the desktop. The unversioned
    // linker alias is supplied separately by libxkbcommon-x11-dev.
    let lib = std::path::Path::new("/usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-unknown-linux-gnu")
        && lib.exists()
        && !lib.with_extension("").exists()
    {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let alias = out.join("libxkbcommon-x11.so");
        if !alias.exists() {
            std::os::unix::fs::symlink(lib, alias).expect("link libxkbcommon-x11");
        }
        println!("cargo:rustc-link-search=native={}", out.display());
    }
}
