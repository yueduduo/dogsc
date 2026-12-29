//! Small durable journal beside each take. An interrupted recording can leave
//! either an unfinished MOV or a complete take not yet in the parent manifest.
use crate::{
    manifest,
    project::{Project, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Journal {
    kind: String,
    markers: Vec<f64>,
    #[serde(default)]
    names: Vec<String>,
}

fn journal(root: &Path) -> Result<PathBuf> {
    let dir = root.join("recovery");
    if dir.canonicalize().map_err(|e| e.to_string())? != dir {
        return Err("录制恢复目录无效".into());
    }
    Ok(dir.join("recording.json"))
}

pub(crate) fn save(root: &Path, kind: &str, markers: &[f64], names: &[String]) -> Result<()> {
    let path = journal(root)?;
    let mut temp =
        tempfile::NamedTempFile::new_in(root.join("recovery")).map_err(|e| e.to_string())?;
    serde_json::to_writer(
        &mut temp,
        &Journal {
            kind: kind.to_owned(),
            markers: markers.to_owned(),
            names: names.to_owned(),
        },
    )
    .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn read(root: &Path) -> Result<Journal> {
    let path = journal(root)?;
    if !path.exists() {
        return Ok(Journal {
            kind: "整块屏幕".into(),
            markers: vec![],
            names: vec![],
        });
    }
    if path.canonicalize().map_err(|e| e.to_string())? != path || !path.is_file() {
        return Err("恢复记录必须是工程内的文件".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn take(root: &Path) -> Result<Project> {
    if root.join("project.json").exists() || root.join("linux.json").exists() {
        return Project::load(root);
    }
    let journal = read(root)?;
    finish(root, &journal.kind, &journal.markers, &journal.names)
}

pub(crate) fn finish(
    root: &Path,
    kind: &str,
    markers: &[f64],
    names: &[String],
) -> Result<Project> {
    let mut project = manifest::finish(root, kind, markers)?;
    let mut changed = false;
    for (marker, name) in project.markers.iter_mut().zip(names) {
        if !name.trim().is_empty() {
            marker.name = name.clone();
            changed = true;
        }
    }
    if changed {
        project.save()?;
    }
    Ok(project)
}

pub(crate) fn join(project: &mut Project, mut part: Project) -> Result<()> {
    for (i, marker) in part.markers.iter_mut().enumerate() {
        if marker.name == format!("标记 {}", i + 1) {
            marker.name = format!("标记 {}", project.markers.len() + i + 1);
        }
    }
    let mut combined = project.clone();
    combined.join_timeline(part);
    combined.auto_zoom();
    combined.save()?;
    *project = combined;
    Ok(())
}

/// Only add takes created by this recorder. Never regenerate an edited root
/// timeline or append a take twice when a recover command is repeated.
pub fn recover(path: &Path) -> Result<Project> {
    let root = path.canonicalize().map_err(|e| e.to_string())?;
    let lock = File::open(&root).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "录制或剪辑仍在进行中")?;
    let existing = root.join("project.json").exists() || root.join("linux.json").exists();
    if existing && !root.join("recovery/recording.json").is_file() {
        return Err("已有工程清单，没有中断的录制".into());
    }
    let mut project = take(&root)?;
    let media = root.join("media");
    if media.canonicalize().map_err(|e| e.to_string())? != media {
        return Err("录制媒体目录无效".into());
    }
    let mut dirs = vec![];
    for entry in fs::read_dir(media).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir()
            || !entry.file_name().to_string_lossy().starts_with("take-")
            || path.extension().is_none_or(|s| s != "dogscproject")
            || !path.join("recovery/recording.json").is_file()
            || project.sources.iter().any(|s| s.video.starts_with(&path))
        {
            continue;
        }
        dirs.push(path);
    }
    if dirs.is_empty() && existing {
        return Err("没有尚未合并的录制片段".into());
    }
    dirs.sort();
    for dir in dirs {
        let part = take(&dir)?;
        join(&mut project, part)?;
    }
    Ok(project)
}
