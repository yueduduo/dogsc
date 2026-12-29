//! Local teleprompter text stays separate from project markers.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(super) const SPEEDS: [f64; 8] = [0.3, 0.5, 0.75, 1., 1.25, 1.5, 2., 2.5];

#[derive(Serialize, Deserialize)]
pub(crate) struct Draft {
    pub(crate) text: String,
    pub(crate) font_size: i32,
    pub(crate) opacity: f64,
    pub(crate) speed: f64,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            text: String::new(),
            font_size: 22,
            opacity: 0.92,
            speed: 1.,
        }
    }
}
fn file() -> PathBuf {
    glib::user_config_dir().join("dogsc/memo.json")
}
impl Draft {
    pub(super) fn load() -> Self {
        let mut d: Draft = std::fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !SPEEDS.contains(&d.speed) {
            d.speed = 1.
        }
        d.font_size = d.font_size.clamp(12, 48);
        d.opacity = d.opacity.clamp(0.55, 1.);
        d
    }
    pub(super) fn save(&self) -> std::io::Result<()> {
        let path = file();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.persist(path)?;
        Ok(())
    }
}
