//! Completed, checksummed video GOPs only. Temporary files are private and a
//! cache miss (including corruption, quota, or concurrent eviction) is safe.
use super::*;
use gio::prelude::FileExt;
use std::{
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    time::SystemTime,
};

const RESERVE: u64 = 8 * 1024 * 1024 * 1024;
const LIMIT: u64 = 32_000_000_000;

#[derive(Clone)]
pub(crate) struct Vault {
    pub(super) root: PathBuf,
    pub(super) limit: u64,
    pub(super) reserve: u64,
}

fn valid_file(path: &Path) -> Option<fs::Metadata> {
    path.symlink_metadata().ok().filter(|m| m.is_file())
}

fn transfer(input: &Path, mut output: Option<&mut File>, cancel: &AtomicBool) -> Option<String> {
    let size = valid_file(input)?.len();
    if size == 0 {
        return None;
    }
    let mut file = File::open(input).ok()?;
    let mut hash = glib::Checksum::new(glib::ChecksumType::Sha256)?;
    let mut bytes = vec![0; 256 * 1024];
    let mut count = 0;
    while !cancel.load(Ordering::Relaxed) {
        let n = file.read(&mut bytes).ok()?;
        if n == 0 {
            return if count == size { hash.string() } else { None };
        }
        hash.update(&bytes[..n]);
        if let Some(ref mut output) = output {
            output.write_all(&bytes[..n]).ok()?;
        }
        count += n as u64;
    }
    None
}

impl Vault {
    pub(crate) fn automatic() -> Self {
        Self {
            root: glib::user_cache_dir().join("dogsc/PreparedVideo"),
            limit: LIMIT,
            reserve: RESERVE,
        }
    }

    pub(super) fn open(&self) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)?;
        let stat = self.root.symlink_metadata()?;
        if !stat.is_dir()
            || stat.mode() & 0o077 != 0
            || stat.uid() != fs::metadata("/proc/self")?.uid()
        {
            return Err(io::Error::other("视频缓存目录权限无效"));
        }
        Ok(())
    }

    pub(in crate::export) fn available(&self, additional: u64) -> bool {
        let info = gio::File::for_path(&self.root)
            .query_filesystem_info("filesystem::free", gio::Cancellable::NONE);
        info.is_ok_and(|info| {
            info.attribute_uint64("filesystem::free") >= self.reserve.saturating_add(additional)
        })
    }

    fn paths(&self, key: &str) -> (PathBuf, PathBuf) {
        (
            self.root.join(format!("{key}.mov")),
            self.root.join(format!("{key}.sha256")),
        )
    }

    pub(super) fn read(&self, key: &str, dest: Option<&Path>, cancel: &AtomicBool) -> bool {
        let (movie, stamp) = self.paths(key);
        if valid_file(&stamp).is_none_or(|v| v.len() != 64) {
            return false;
        }
        let Ok(digest) = fs::read_to_string(&stamp) else {
            return false;
        };
        let mut copy = match dest {
            Some(dest) => match File::create_new(dest) {
                Ok(file) => Some(file),
                Err(_) => return false,
            },
            None => None,
        };
        if transfer(&movie, copy.as_mut(), cancel).as_ref() == Some(&digest) {
            // The stamp doubles as the last-use time for bounded retention.
            if let Ok(f) = File::open(stamp) {
                let _ = f.set_modified(SystemTime::now());
            }
            return true;
        }
        if let Some(dest) = dest {
            let _ = fs::remove_file(dest);
        }
        false
    }

    // Prune only our own named pairs. Never recursively erase a directory.
    fn make_room(&self, key: &str, needed: u64) -> Option<()> {
        if needed > self.limit || !self.available(needed) {
            return None;
        }
        let mut total = needed;
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.root).ok()?.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "mov") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if id == key || id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let Some(stat) = valid_file(&path) else {
                continue;
            };
            let stamp = path.with_extension("sha256");
            let time = valid_file(&stamp).and_then(|m| m.modified().ok());
            total = total.saturating_add(stat.len());
            files.push((time, stat.len(), path, stamp));
        }
        files.sort_by_key(|entry| entry.0);
        for (_, bytes, path, stamp) in files {
            if total <= self.limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                let _ = fs::remove_file(stamp);
                total -= bytes;
            }
        }
        (total <= self.limit).then_some(())
    }

    pub(super) fn write(&self, key: &str, source: &Path, cancel: &AtomicBool) -> Option<()> {
        let lock = File::open(&self.root).ok()?;
        lock.try_lock().ok()?;
        self.make_room(key, valid_file(source)?.len())?;
        let mut movie = tempfile::NamedTempFile::new_in(&self.root).ok()?;
        let digest = transfer(source, Some(movie.as_file_mut()), cancel)?;
        let mut stamp = tempfile::NamedTempFile::new_in(&self.root).ok()?;
        stamp.write_all(digest.as_bytes()).ok()?;
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let paths = self.paths(key);
        // A torn pair can never pass the read-side integrity check.
        movie.persist(paths.0).ok()?;
        stamp.persist(paths.1).ok()?;
        Some(())
    }
}
