//! A pass owns a snapshot. It may inspect coverage, fill missing pictures
//! while idle, or deliver an MP4. Only delivery ever produces a soundtrack.
use super::*;
#[path = "PreparedVideoFingerprint.rs"]
mod fingerprint;
#[path = "ExportCachePreferences.rs"]
pub(crate) mod settings;
#[path = "PreparedVideoVault.rs"]
mod vault;
pub(super) use fingerprint::Fingerprint;
pub(crate) use vault::{Action, Usage, Vault};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) reused: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Task {
    Inspect,
    Prepare,
    Deliver,
    // Disabling idle work preserves and can still read completed pictures.
    ReuseOnly,
}

pub(crate) struct Pass<'a> {
    pub(crate) task: Task,
    pub(crate) vault: Option<&'a Vault>,
    pub(crate) covered: &'a dyn Fn(Span),
}

pub(crate) fn eligible(p: &Project, options: &ExportOptions) -> bool {
    options.codec != "aac" && p.duration() >= 10.
}

impl Pass<'_> {
    pub(crate) fn run(
        &self,
        project: &Project,
        options: &ExportOptions,
        output: Option<&Path>,
        progress: &dyn Fn(f64),
        stop: &AtomicBool,
    ) -> Result<(), String> {
        if !self.background() {
            let output = output.ok_or("请选择导出文件")?;
            if !eligible(project, options) {
                return export_editor(project, output, options, progress, stop);
            }
            let session = self
                .vault
                .filter(|v| self.task != Task::ReuseOnly || v.root.is_dir())
                .and_then(|v| v.session(&project.root, true).ok());
            let active = Pass {
                task: self.task,
                vault: session.as_ref(),
                covered: self.covered,
            };
            return render(
                project,
                output,
                options,
                progress,
                stop,
                Mode::Prepared(&active),
            );
        }
        if !eligible(project, options) {
            return Ok(());
        }
        let vault = self.vault.ok_or("视频缓存未开启")?;
        let vault = vault
            .session(&project.root, false)
            .map_err(|e| e.to_string())?;
        let active = Pass {
            task: self.task,
            vault: Some(&vault),
            covered: self.covered,
        };
        // Do not reserve or even inspect the user's eventual export path.
        render(
            project,
            &vault.root.join("scratch"),
            options,
            progress,
            stop,
            Mode::Prepared(&active),
        )
    }

    pub(super) fn background(&self) -> bool {
        matches!(self.task, Task::Inspect | Task::Prepare)
    }

    pub(super) fn reuse(
        &self,
        key: Option<&str>,
        batch: &Batch<'_>,
        part: &Path,
        cancel: &AtomicBool,
    ) -> Result<bool, String> {
        let hit = self.vault.zip(key).is_some_and(|(vault, key)| {
            vault.read(key, (!self.background()).then_some(part), cancel)
        });
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        if hit {
            (self.covered)(Span {
                start: batch.start,
                end: batch.end,
                reused: true,
            });
        } else if self.task == Task::Prepare && !self.vault.is_some_and(|v| v.available(0)) {
            return Err("磁盘空间不足，后台预渲染已暂停".into());
        }
        Ok(hit || self.task == Task::Inspect)
    }

    pub(super) fn save(
        &self,
        key: Option<&str>,
        batch: &Batch<'_>,
        part: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if self.task == Task::ReuseOnly {
            return Ok(());
        }
        if self
            .vault
            .zip(key)
            .and_then(|(v, k)| v.write(k, part, cancel))
            .is_some()
        {
            (self.covered)(Span {
                start: batch.start,
                end: batch.end,
                reused: false,
            });
        } else if cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        } else if self.background() {
            if self.vault.is_some_and(Vault::limit_reached) {
                return Err("已达缓存上限，可调高".into());
            }
            return Err("暂时无法保存预渲染片段".into());
        }
        if self.background() {
            fs::remove_file(part).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Partition on the absolute output clock. A final sub-second tail stays
/// with its predecessor. Cuts remain local to this pass, never the project.
pub(super) fn sections(project: &Project, fps: u32) -> Vec<Segment> {
    let mut result = Vec::new();
    let mut at = 0.;
    let mut boundary = 10.;
    let tail = (project.duration() * fps as f64).round() / fps as f64 - 1.;
    for original in &project.segments {
        let mut segment = original.clone();
        let end = at + original.length();
        while boundary <= tail && boundary <= end + 1e-9 {
            let length = boundary - at;
            let cut = length * segment.speed;
            if end - boundary > 1e-9 && length > 1e-9 {
                result.push(Segment {
                    duration: cut,
                    ..segment.clone()
                });
                segment.start += cut;
                segment.duration -= cut;
            }
            at = boundary;
            boundary += 10.;
        }
        result.push(segment);
        at = end;
    }
    result
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/ExportCacheSettingsTests.rs"]
mod management;
#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/PreparedVideoCacheTests.rs"]
mod tests;
