//! One preference for the toolbar and application settings. Byte limits
//! cap retained renders only and never reserve disk space.
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        LazyLock,
    },
};

pub(crate) const LIMITS: [u32; 10] = [0, 1, 2, 4, 8, 16, 32, 64, 128, 256];
pub(crate) const AUTO_GB: u32 = 32;
pub(crate) const GB: u64 = 1_000_000_000;
const IDLE: &str = "prepare-video-when-idle";
const CAP: &str = "export-cache-gb";
static ENABLED: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(fs::read(path(IDLE)).as_deref().ok() != Some(b"0")));
static LIMIT: LazyLock<AtomicU32> = LazyLock::new(|| {
    AtomicU32::new(
        fs::read_to_string(path(CAP))
            .ok()
            .and_then(|s| custom(&s))
            .unwrap_or_default(),
    )
});
static REVISION: AtomicU64 = AtomicU64::new(0);
static USAGE: AtomicU64 = AtomicU64::new(0);

fn path(name: &str) -> std::path::PathBuf {
    glib::user_config_dir().join("dogsc").join(name)
}
pub(super) fn save(path: &Path, value: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("缺少配置目录"))?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
pub(crate) fn custom(text: &str) -> Option<u32> {
    let text = text.trim();
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|v| (1..=65536).contains(v))
}
pub(crate) fn bytes(gb: u32) -> u64 {
    u64::from(if (1..=65536).contains(&gb) {
        gb
    } else {
        AUTO_GB
    }) * GB
}
pub(crate) fn limit() -> u32 {
    LIMIT.load(Ordering::Relaxed)
}
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
pub(crate) fn set_enabled(on: bool) -> io::Result<()> {
    save(&path(IDLE), if on { b"1" } else { b"0" })?;
    ENABLED.store(on, Ordering::Relaxed);
    refresh();
    Ok(())
}
pub(crate) fn set_limit(gb: u32) -> io::Result<()> {
    if gb > 65536 {
        return Err(io::Error::other("请输入 1 至 65536 的整数"));
    }
    save(&path(CAP), gb.to_string().as_bytes())?;
    LIMIT.store(gb, Ordering::Relaxed);
    refresh();
    Ok(())
}
pub(crate) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}
pub(crate) fn usage_version() -> u64 {
    USAGE.load(Ordering::Acquire)
}
pub(super) fn changed() {
    USAGE.fetch_add(1, Ordering::Release);
}
pub(super) fn refresh() {
    REVISION.fetch_add(1, Ordering::Release);
    changed();
}
