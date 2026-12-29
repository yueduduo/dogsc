//! Pause by closing the entire set of capture devices. Each subsequent take
//! has its own zero-based source clock. Only encoded durations enter the edit.
use crate::{
    capture::{Capture, Recorder},
    manifest,
    project::{Project, Result},
    recovery,
};
use std::path::{Path, PathBuf};

#[path = "RecordingKeyboardHints.rs"]
mod hints;

struct Take {
    keyboard: hints::Journal,
    root: PathBuf,
    recorder: Recorder,
    markers: Vec<f64>,
    marker_names: Vec<String>,
}

impl Take {
    fn start(config: &Capture, root: PathBuf, kind: &str, preview: bool) -> Result<Self> {
        let recorder = Recorder::start_with_preview(config.clone(), &root, preview)?;
        recovery::save(&root, kind, &[], &[])?;
        Ok(Self {
            root,
            recorder,
            markers: vec![],
            marker_names: vec![],
            keyboard: Default::default(),
        })
    }
}

pub struct Session {
    _lock: std::fs::File,
    config: Capture,
    kind: String,
    active: Option<Take>,
    saved: Option<Project>,
    desktop_style: bool,
    show_pointer: bool,
    keyboard_hints: bool,
    preview: bool,
}

impl Session {
    pub fn with_desktop_style(mut self) -> Self {
        self.desktop_style = true;
        self
    }
    pub(crate) fn show_pointer(mut self, visible: bool) -> Self {
        self.show_pointer = visible;
        self
    }
    pub fn create(
        config: Capture,
        parent: &Path,
        title: Option<&str>,
        kind: &str,
    ) -> Result<(PathBuf, Self)> {
        Self::create_with_preview(config, parent, title, kind, false)
    }
    pub(crate) fn camera_frame(&self) -> Option<Vec<u8>> {
        self.active.as_ref()?.recorder.camera_frame()
    }
    pub(crate) fn create_with_preview(
        config: Capture,
        parent: &Path,
        title: Option<&str>,
        kind: &str,
        preview: bool,
    ) -> Result<(PathBuf, Self)> {
        let root = manifest::create_package(parent, title)?;
        match Self::start_with_preview(config, &root, kind, preview) {
            Ok(session) => Ok((root, session)),
            Err(e) => {
                // Remove only empty directories we just created. Keep any
                // encoder logs, completed media and journals for diagnosis.
                for name in ["media", "events", "recovery"] {
                    let _ = std::fs::remove_dir(root.join(name));
                }
                let _ = std::fs::remove_dir(&root);
                Err(e)
            }
        }
    }

    pub fn start(config: Capture, root: &Path, kind: &str) -> Result<Self> {
        Self::start_with_preview(config, root, kind, false)
    }
    fn start_with_preview(config: Capture, root: &Path, kind: &str, preview: bool) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let lock = std::fs::File::open(&root).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "该工程正在使用中")?;
        if root.join("project.json").exists() || root.join("linux.json").exists() {
            return Err("请使用新建的空录制工程。".into());
        }
        let take = Take::start(&config, root, kind, preview)?;
        Ok(Self {
            _lock: lock,
            config,
            kind: kind.to_owned(),
            active: Some(take),
            saved: None,
            desktop_style: false,
            show_pointer: true,
            keyboard_hints: false,
            preview,
        })
    }

    pub fn elapsed(&self) -> f64 {
        self.saved.as_ref().map_or(0., Project::duration)
            + self
                .active
                .as_ref()
                .map_or(0., |take| take.recorder.elapsed())
    }

    pub fn paused(&self) -> bool {
        self.active.is_none()
    }

    pub fn health(&self) -> crate::capture::RecordingHealth {
        self.active
            .as_ref()
            .map(|take| take.recorder.health())
            .unwrap_or_default()
    }

    pub fn running(&mut self) -> bool {
        match self.active.as_mut() {
            Some(take) => take.recorder.running(),
            None => self.saved.is_some(),
        }
    }

    pub fn mark(&mut self) {
        self.mark_named("");
    }

    /// The prompter draft remains outside the recording package. Only the
    /// text explicitly submitted as a marker is written to this take.
    pub fn mark_named(&mut self, name: &str) -> bool {
        let Some(take) = &mut self.active else {
            return false;
        };
        let time = take.recorder.elapsed();
        if take.markers.last().is_some_and(|last| time - last < 0.3) {
            return false;
        }
        take.markers.push(time);
        take.marker_names.push(name.trim().to_owned());
        if let Err(e) = recovery::save(&take.root, &self.kind, &take.markers, &take.marker_names) {
            eprintln!("标记暂存在内存中，无法写入恢复记录 · {e}");
        }
        true
    }

    pub fn marks(&self) -> usize {
        self.saved.as_ref().map_or(0, |p| p.markers.len())
            + self.active.as_ref().map_or(0, |take| take.markers.len())
    }

    pub fn toggle_pause(&mut self) -> Result<()> {
        if self.active.is_some() {
            return self.finish_take();
        }
        let project = self.saved.as_ref().ok_or("首段录制未完成，请重新开始。")?;
        // Each take remains independently recoverable even if the app exits
        // before the outer manifest can be atomically replaced.
        let name = format!("take-{:04}", project.sources.len() + 1);
        let root = manifest::create_package(&project.root.join("media"), Some(&name))?;
        self.active = Some(Take::start(&self.config, root, &self.kind, self.preview)?);
        Ok(())
    }

    fn finish_take(&mut self) -> Result<()> {
        let Some(mut take) = self.active.take() else {
            return Ok(());
        };
        let stopped = take.recorder.stop();
        // A failed encoder may still have completed readable MOV fragments.
        let mut part =
            match recovery::finish(&take.root, &self.kind, &take.markers, &take.marker_names) {
                Ok(p) => p,
                Err(error) => {
                    return Err(format!(
                        "{} · {}",
                        stopped.err().unwrap_or(error),
                        take.root.display()
                    ))
                }
            };
        if let Some(project) = &mut self.saved {
            recovery::join(project, part)?;
        } else {
            if self.desktop_style {
                crate::scene::apply_mac_defaults(&mut part);
                part.show_keyboard = self.keyboard_hints && !self.config.camera_only;
                if !self.show_pointer && part.cursor.asset_id != "system.hidden" {
                    part.cursor.hidden_style = Some(std::mem::replace(
                        &mut part.cursor.asset_id,
                        "system.hidden".into(),
                    ));
                }
                // The recorder has already applied the selected camera mirror.
                part.scene.camera_mirrored = false;
                part.save()?;
            }
            self.saved = Some(part);
        }
        stopped.map_err(|e| format!("{e} · 已保留可读取的片段。"))
    }

    pub fn stop(mut self) -> Result<Project> {
        self.finish_take()?;
        self.saved
            .take()
            .ok_or_else(|| "没有可用的录制片段。".to_string())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.finish_take();
    }
}
