//! Recorder preferences shared by both desktop entry points.
use std::path::PathBuf;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    #[serde(default)]
    pub(crate) language: u32,
    pub(crate) source_mode: u32,
    pub(crate) recent_project: Option<PathBuf>,
    pub(crate) open_editor: bool,
    pub(crate) directory: PathBuf,
    pub(crate) fps: u32,
    pub(crate) encoding: crate::capture::CaptureEncoding,
    pub(crate) delay: u32,
    pub(crate) cursor: bool,
    pub(crate) clicks: bool,
    #[serde(rename = "recordsKeyboardHints")]
    pub(crate) keyboard_hints: bool,
    pub(crate) show_pointer: bool,
    pub(crate) camera_preview: bool,
    pub(crate) preview_shape: PreviewShape,
    pub(crate) minimize: bool,
    #[serde(rename = "hidesDesktopFiles")]
    pub(crate) hide_desktop: bool,
    #[serde(rename = "hidesDock")]
    pub(crate) hide_dock: bool,
    pub(crate) mic: Option<String>,
    pub(crate) preferred_mic: Option<String>,
    pub(crate) system: Option<String>,
    pub(crate) camera: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PreviewShape {
    #[default]
    Circle,
    RoundedSquare,
    SourceAspect,
}

impl Settings {
    pub(crate) fn path() -> PathBuf {
        glib::user_config_dir().join("dogsc/recorder.json")
    }

    pub(crate) fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|data| serde_json::from_slice::<Settings>(&data).ok())
            .filter(|s| {
                matches!(s.delay, 0 | 3 | 5)
                    && matches!(s.fps, 30 | 60)
                    && s.source_mode <= 4
                    && s.directory.is_absolute()
            })
            .unwrap_or_default()
    }

    pub(crate) fn save(&self) -> Result<(), String> {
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
            fps: 60,
            encoding: Default::default(),
            delay: 0,
            cursor: true,
            clicks: true,
            keyboard_hints: false,
            show_pointer: true,
            camera_preview: true,
            preview_shape: PreviewShape::Circle,
            minimize: true,
            hide_desktop: false,
            hide_dock: false,
            mic: None,
            preferred_mic: None,
            system: None,
            camera: None,
        }
    }
}
