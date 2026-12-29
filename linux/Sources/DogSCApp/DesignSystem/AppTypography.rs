//! Register the bundled UI fonts with this process only, before Pango starts.
use std::{
    ffi::{c_int, c_void, CString},
    os::unix::ffi::OsStrExt,
    path::Path,
};

#[link(name = "fontconfig")]
extern "C" {
    fn FcConfigGetCurrent() -> *mut c_void;
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const u8) -> c_int;
}

pub fn register() {
    let installed = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("../share/dogsc/Fonts")));
    let fonts = installed
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../Resources/Fonts"));
    if !fonts.is_dir() {
        return;
    }
    // SAFETY: the current config is borrowed. Startup is single-threaded and
    // each NUL-terminated filename lives until the C call has returned.
    let config = unsafe { FcConfigGetCurrent() };
    if config.is_null() {
        return;
    }
    for face in ["55-Regular", "65-Medium", "75-SemiBold"] {
        let path = fonts.join(format!("AlibabaPuHuiTi-3-{face}.otf"));
        if let Ok(name) = CString::new(path.as_os_str().as_bytes()) {
            if unsafe { FcConfigAppFontAddFile(config, name.as_ptr().cast()) } == 0 {
                eprintln!("未加载界面字体 {}", path.display());
            }
        }
    }
}
