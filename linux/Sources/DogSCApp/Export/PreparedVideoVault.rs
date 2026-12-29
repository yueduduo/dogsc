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
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, os::unix::ffi::OsStrExt, sync::Arc};
const MAX_FILES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Inspect,
    Maintain,
    Clear,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Usage {
    pub(crate) total: u64,
    pub(crate) current: u64,
    pub(crate) protected: u64,
    pub(crate) free: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Hash, PartialEq, Eq)]
struct Owner {
    path: Vec<u8>,
    volume: u64,
    inode: u64,
}
impl Owner {
    fn new(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let info = root.metadata()?;
        if !info.is_dir() {
            return Err(io::Error::other("项目路径无效"));
        }
        Ok(Self {
            path: root.as_os_str().as_bytes().to_vec(),
            volume: info.dev(),
            inode: info.ino(),
        })
    }
    fn exists(&self) -> bool {
        let path = Path::new(std::ffi::OsStr::from_bytes(&self.path));
        path.is_absolute() && Self::new(path).is_ok_and(|v| v == *self)
    }
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    digest: String,
    owner: Option<Owner>,
    size: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Generation {
    id: String,
    kept: Option<(Owner, String)>,
}
impl Generation {
    fn token(&self, owner: &Owner) -> String {
        self.kept
            .as_ref()
            .filter(|s| &s.0 == owner)
            .map_or_else(|| self.id.clone(), |v| v.1.clone())
    }
}

/// An exclusive lock on an ephemeral, uniquely named ticket survives even
/// when a second application process opens Settings. A crash unlocks it.
pub(super) struct Session {
    owner: Owner,
    generation: String,
    lease: Option<tempfile::NamedTempFile>,
    ready: std::sync::Mutex<HashSet<String>>,
    full: AtomicBool,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            drop(lease);
            settings::changed();
        }
    }
}

fn receipt(stamp: &Path, size: u64) -> Option<Receipt> {
    let meta = valid_file(stamp)?;
    if meta.len() > 65536 {
        return None;
    }
    let bytes = fs::read(stamp).ok()?;
    // Cache entries written before project ownership was recorded remain usable.
    if bytes.len() == 64 && bytes.iter().all(|c| c.is_ascii_hexdigit()) {
        return Some(Receipt {
            digest: String::from_utf8(bytes).ok()?,
            owner: None,
            size,
        });
    }
    serde_json::from_slice::<Receipt>(&bytes)
        .ok()
        .filter(|r| r.size == size && r.digest.len() == 64)
}
struct Entry {
    movie: PathBuf,
    stamp: PathBuf,
    used: Option<SystemTime>,
    size: u64,
    current: bool,
    protected: bool,
    stale: bool,
}
struct Scan {
    entries: Vec<Entry>,
    usage: Usage,
}
impl Scan {
    fn trim(&mut self, limit: u64, count: usize, action: Action) -> io::Result<bool> {
        // Keep open projects ahead of other projects. Within each group
        // remove stale entries first, then the least recently used pictures.
        self.entries.sort_by_key(|e| (!e.stale, e.current, e.used));
        let mut retained = self.entries.len();
        for entry in &self.entries {
            if entry.protected {
                continue;
            }
            if action == Action::Clear {
                if entry.current {
                    continue;
                }
            } else if !entry.stale && retained <= count && self.usage.total <= limit {
                break;
            }
            fs::remove_file(&entry.movie)?;
            if valid_file(&entry.stamp).is_some() {
                fs::remove_file(&entry.stamp)?;
            }
            retained -= 1;
            self.usage.total -= entry.size;
            if entry.current {
                self.usage.current -= entry.size;
            }
        }
        Ok(retained <= count && self.usage.total <= limit)
    }
}

#[derive(Clone)]
pub(crate) struct Vault {
    pub(super) root: PathBuf,
    pub(super) limit: u64,
    pub(super) reserve: u64,
    pub(super) session: Option<Arc<Session>>,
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
            limit: 0,
            session: None,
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

    fn cap(&self) -> u64 {
        if self.limit == 0 {
            settings::bytes(settings::limit())
        } else {
            self.limit
        }
    }
    fn free(&self) -> Option<u64> {
        let info = gio::File::for_path(&self.root)
            .query_filesystem_info("filesystem::free", gio::Cancellable::NONE)
            .ok()?;
        info.has_attribute("filesystem::free")
            .then(|| info.attribute_uint64("filesystem::free"))
    }
    pub(in crate::export) fn available(&self, additional: u64) -> bool {
        self.free()
            .is_some_and(|v| v >= self.reserve.saturating_add(additional))
    }
    pub(super) fn limit_reached(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.full.load(Ordering::Relaxed))
    }
    fn lock(&self) -> io::Result<File> {
        self.open()?;
        let file = File::open(&self.root)?;
        file.lock()?;
        Ok(file)
    }
    fn generation(&self) -> io::Result<Generation> {
        let file = self.root.join("generation.json");
        if valid_file(&file).is_some_and(|m| m.len() <= 65536) {
            Ok(serde_json::from_slice(&fs::read(file)?)?)
        } else {
            Ok(Generation::default())
        }
    }
    pub(super) fn session(&self, package: &Path, foreground: bool) -> io::Result<Self> {
        let _lock = self.lock()?;
        let owner = Owner::new(package)?;
        let generation = self.generation()?.token(&owner);
        let lease = if foreground {
            let mut ticket = tempfile::Builder::new()
                .prefix(".active-")
                .rand_bytes(16)
                .tempfile_in(&self.root)?;
            ticket.as_file().lock()?;
            serde_json::to_writer(&mut ticket, &owner)?;
            settings::changed();
            Some(ticket)
        } else {
            None
        };
        let mut vault = self.clone();
        vault.session = Some(Arc::new(Session {
            owner,
            generation,
            lease,
            ready: Default::default(),
            full: AtomicBool::new(false),
        }));
        Ok(vault)
    }
    fn scan(
        &self,
        current: Option<&Owner>,
        exclude: Option<&str>,
        cleanup: bool,
    ) -> io::Result<Scan> {
        let mut movies = Vec::new();
        let mut active = HashSet::new();
        for entry in fs::read_dir(&self.root)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(suffix) = name.strip_prefix(".active-") {
                if suffix.len() != 16
                    || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
                    || valid_file(&path).is_none_or(|m| m.len() > 65536)
                {
                    continue;
                }
                let Ok(ticket) = File::open(&path) else {
                    continue;
                };
                match ticket.try_lock() {
                    Ok(()) => {
                        if cleanup {
                            let _ = fs::remove_file(&path);
                        }
                    }
                    Err(std::fs::TryLockError::WouldBlock) => {
                        active.insert(serde_json::from_reader::<_, Owner>(ticket)?);
                    }
                    Err(std::fs::TryLockError::Error(e)) => return Err(e),
                }
                continue;
            }
            let Some(id) = name.strip_suffix(".mov") else {
                continue;
            };
            if Some(id) == exclude || id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            if let Some(stat) = valid_file(&path) {
                movies.push((path, stat.len()));
            }
        }
        let ready = self
            .session
            .as_ref()
            .map(|s| s.ready.lock().unwrap_or_else(|e| e.into_inner()));
        let mut entries = Vec::new();
        let mut usage = Usage::default();
        let mut exists = HashMap::new();
        for (movie, size) in movies {
            let stamp = movie.with_extension("sha256");
            let used = valid_file(&stamp).and_then(|s| s.modified().ok());
            let record = receipt(&stamp, size);
            let owner = record.as_ref().and_then(|r| r.owner.as_ref());
            let mine = current.is_some() && owner == current;
            // Do not evict another section this pass already counted as ready.
            let protected = owner.is_some_and(|o| active.contains(o))
                || ready.as_ref().is_some_and(|r| {
                    movie
                        .file_stem()
                        .and_then(|v| v.to_str())
                        .is_some_and(|name| r.contains(name))
                });
            let stale = record.is_none()
                || (cleanup
                    && owner
                        .is_some_and(|o| !*exists.entry(o.clone()).or_insert_with(|| o.exists())));
            usage.total += size;
            if mine {
                usage.current += size;
            } else if protected {
                usage.protected += size;
            }
            entries.push(Entry {
                movie,
                stamp,
                size,
                used,
                current: mine,
                protected,
                stale,
            });
        }
        Ok(Scan { entries, usage })
    }
    pub(crate) fn manage(&self, package: Option<&Path>, action: Action) -> io::Result<Usage> {
        let _lock = self.lock()?;
        let owner = package.map(Owner::new).transpose()?;
        let mut scan = self.scan(owner.as_ref(), None, action != Action::Inspect)?;
        if action == Action::Clear {
            let old = self.generation()?;
            let next = Generation {
                id: uuid::Uuid::new_v4().to_string(),
                kept: owner.map(|o| {
                    let token = old.token(&o);
                    (o, token)
                }),
            };
            settings::save(
                &self.root.join("generation.json"),
                &serde_json::to_vec(&next)?,
            )?;
            scan.trim(u64::MAX, usize::MAX, action)?;
            settings::refresh();
        } else if action == Action::Maintain {
            // A reduced ceiling can be temporarily exceeded by a live export.
            // Never invalidate that delivery to reach the new limit.
            scan.trim(self.cap(), MAX_FILES, action)?;
        }
        scan.usage.free = self.free();
        Ok(scan.usage)
    }

    fn paths(&self, key: &str) -> (PathBuf, PathBuf) {
        (
            self.root.join(format!("{key}.mov")),
            self.root.join(format!("{key}.sha256")),
        )
    }

    fn mark_ready(&self, key: &str) {
        if let Some(s) = &self.session {
            s.ready
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key.into());
        }
    }
    pub(super) fn read(&self, key: &str, dest: Option<&Path>, cancel: &AtomicBool) -> bool {
        let (movie, stamp) = self.paths(key);
        let Some(receipt) = valid_file(&movie).and_then(|m| receipt(&stamp, m.len())) else {
            return false;
        };
        if let Some((s, o)) = self.session.as_ref().zip(receipt.owner.as_ref()) {
            if &s.owner != o {
                return false;
            }
        }
        let digest = &receipt.digest;
        let mut copy = match dest {
            Some(dest) => match File::create_new(dest) {
                Ok(file) => Some(file),
                Err(_) => return false,
            },
            None => None,
        };
        if transfer(&movie, copy.as_mut(), cancel).as_ref() == Some(digest) {
            // Upgrade a verified legacy stamp on first use. A concurrent
            // cleanup must not resurrect a deleted entry.
            if let Some(session) = self.session.as_ref().filter(|_| receipt.owner.is_none()) {
                if let Ok(_lock) = self.lock() {
                    if valid_file(&movie).is_some_and(|m| m.len() == receipt.size)
                        && fs::read_to_string(&stamp).is_ok_and(|s| s == *digest)
                    {
                        let updated = Receipt {
                            owner: Some(session.owner.clone()),
                            ..receipt
                        };
                        if let Ok(bytes) = serde_json::to_vec(&updated) {
                            let _ = settings::save(&stamp, &bytes);
                        }
                    }
                }
            }
            self.mark_ready(key);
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

    pub(super) fn write(&self, key: &str, source: &Path, cancel: &AtomicBool) -> Option<()> {
        let size = valid_file(source)?.len();
        if !self.available(size) {
            return None;
        }
        let mut movie = tempfile::NamedTempFile::new_in(&self.root).ok()?;
        let digest = transfer(source, Some(movie.as_file_mut()), cancel)?;
        let mut stamp = tempfile::NamedTempFile::new_in(&self.root).ok()?;
        let owner = self.session.as_ref().map(|s| s.owner.clone());
        serde_json::to_writer(
            &mut stamp,
            &Receipt {
                digest,
                owner: owner.clone(),
                size,
            },
        )
        .ok()?;
        let _lock = self.lock().ok()?;
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if let Some(session) = &self.session {
            if self.generation().ok()?.token(&session.owner) != session.generation
                || !session.owner.exists()
            {
                return None;
            }
        }
        let mut scan = self.scan(owner.as_ref(), Some(key), true).ok()?;
        let cap = self.cap();
        let locked = scan
            .entries
            .iter()
            .filter(|e| e.protected)
            .map(|e| e.size)
            .sum::<u64>();
        if size > cap
            || locked > cap - size
            || !scan
                .trim(cap - size, MAX_FILES - 1, Action::Maintain)
                .ok()?
        {
            if let Some(session) = &self.session {
                session.full.store(true, Ordering::Relaxed);
            }
            return None;
        }
        let paths = self.paths(key);

        // A torn pair can never pass the read-side integrity check.
        movie.persist(paths.0).ok()?;
        stamp.persist(paths.1).ok()?;
        self.mark_ready(key);
        settings::changed();
        Some(())
    }
}
