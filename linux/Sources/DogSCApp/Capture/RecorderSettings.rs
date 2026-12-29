//! Recorder preferences shared by both desktop entry points.
use std::path::PathBuf;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    #[serde(default)]
    pub(super) language: u32,
    pub(super) source_mode: u32,
    pub(super) recent_project: Option<PathBuf>,
    pub(super) open_editor: bool,
    pub(super) directory: PathBuf,
    pub(super) fps: u32,
    pub(super) encoding: crate::capture::CaptureEncoding,
    pub(super) delay: u32,
    pub(super) cursor: bool,
    pub(super) clicks: bool,
    pub(super) minimize: bool,
    pub(super) mic: Option<String>,
    pub(super) system: Option<String>,
    pub(super) camera: Option<String>,
}

impl Settings {
    fn path() -> PathBuf {
        glib::user_config_dir().join("dogsc/recorder.json")
    }

    pub(super) fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|data| serde_json::from_slice::<Settings>(&data).ok())
            .filter(|s| {
                matches!(s.delay, 0 | 3 | 5)
                    && matches!(s.fps, 30 | 60)
                    && s.directory.is_absolute()
            })
            .unwrap_or_default()
    }

    pub(super) fn save(&self) -> Result<(), String> {
        let path = Self::path();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&file, self).map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            directory: glib::user_special_dir(glib::UserDirectory::Videos)
                .unwrap_or_else(|| glib::home_dir().join("Videos"))
                .join("DogSC/项目"),
            language: 0,
            source_mode: 0,
            recent_project: None,
            open_editor: false,
            fps: 30,
            encoding: Default::default(),
            delay: 3,
            cursor: true,
            clicks: true,
            minimize: true,
            mic: None,
            system: None,
            camera: None,
        }
    }
}
