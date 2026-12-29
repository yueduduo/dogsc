//! A confirmed discard may only move the original, inactive package to trash.
use std::{fs::File, path::Path};

pub(super) fn discard(root: &Path, original: Option<&File>) -> Result<(), String> {
    use gio::prelude::*;
    use std::os::unix::fs::MetadataExt;
    // The package may have been moved or replaced while the card was
    // open. Keep the old directory handle so inode reuse is impossible.
    let original = original
        .ok_or("无法核实原录制目录，已保留项目。")?
        .metadata()
        .map_err(|e| e.to_string())?;
    let lock = std::fs::File::open(root).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "项目仍在使用中")?;
    let current = lock.metadata().map_err(|e| e.to_string())?;
    if current.ino() != original.ino()
        || current.dev() != original.dev()
        || root.extension().is_none_or(|e| e != "dogscproject")
        || root.canonicalize().as_deref().ok() != Some(root)
        || !root.join("recovery/recording.json").is_file()
    {
        return Err("无法核实录制目录，已保留项目。".into());
    }
    gio::File::for_path(root)
        .trash(gio::Cancellable::NONE)
        .map_err(|e| format!("无法移到回收站，已保留项目。{e}"))
}
