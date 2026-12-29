//! The toolbar popover edits a draft. Selecting options in the delivery sheet
//! commits immediately, exactly as in EditorExportPreferenceSession.
use super::*;

pub(super) struct Draft {
    pub(super) original: VideoSettings,
    pub(super) settings: VideoSettings,
    pub(super) baseline: VideoSettings,
    pub(super) remember: bool,
    pub(super) frames: mpsc::Receiver<(usize, Arc<RenderImage>)>,
}

impl Draft {
    fn new(p: &Project, cx: &Context<Workspace>) -> Self {
        let (tx, frames) = mpsc::channel();
        let duration = p.duration();
        let slots: Vec<_> = (0..6)
            .map(|index| {
                let (segment, time) = p.locate(duration * (index as f64 + 0.5) / 6.);
                let source = &p.sources[p.segments[segment].source];
                (source.video.clone(), time)
            })
            .collect();
        cx.background_executor()
            .spawn(async move {
                for (index, (path, time)) in slots.into_iter().enumerate() {
                    if let Some(frame) = inspector::library::thumbnail_at(&path, time) {
                        if tx.send((index, frame)).is_err() {
                            break;
                        }
                    }
                }
            })
            .detach();
        Self {
            original: p.export_settings,
            settings: p.export_settings,
            baseline: VideoSettings::for_new_project(),
            remember: false,
            frames,
        }
    }

    pub(super) fn update(&mut self, settings: VideoSettings) {
        self.settings = settings;
        if self.baseline == settings || !settings.can_remember() {
            self.remember = false;
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn export_preferences_open(&self) -> bool {
        self.export.preferences.is_some()
    }

    pub(in crate::workspace) fn open_export_preferences(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings = false;
        self.typing = false;
        if self.export.preferences.take().is_none() && !self.exporting() {
            self.export.preferences = Some(Draft::new(&self.project, cx));
        }
        cx.notify();
    }

    fn commit_options(&mut self, settings: VideoSettings) -> bool {
        if self.project.export_settings == settings {
            return true;
        }
        self.edit(|p| {
            p.export_settings = settings;
            Ok(())
        })
    }

    pub(super) fn apply_preferences(&mut self) -> bool {
        let Some(draft) = self.export.preferences.take() else {
            return true;
        };
        if self.project.export_settings != draft.original {
            self.status = "导出设置已变化，请重新打开导出偏好。".into();
            return false;
        }
        if !self.commit_options(draft.settings) {
            return false;
        }
        if draft.settings != draft.original {
            // An earlier audio-only export or completed background delivery
            // must not hide a video preset the user just applied.
            self.export.dismiss();
            self.export.options = draft.settings.options();
            self.export.hevc = draft.settings.hevc;
        }
        if draft.remember {
            if let Err(message) = draft.settings.remember() {
                self.status = format!("无法保存新项目默认设置 · {message}");
                return false;
            }
        }
        true
    }

    pub(super) fn choose_video_option(&mut self, choice: Choice, index: usize) {
        if let Some(draft) = self.export.preferences.as_mut() {
            draft.update(choice.apply(draft.settings, draft.original.frame_rate, index));
            return;
        }
        let current = self.project.export_settings;
        let settings = choice.apply(current, current.frame_rate, index);
        if self.commit_options(settings) {
            self.export.hevc = settings.hevc;
            self.export.options = settings.options();
            if let Some(snapshot) = &mut self.export.project {
                snapshot.export_settings = settings;
            }
            self.export.error.clear();
        } else {
            self.export.error = self.status.clone();
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Resolution,
    Rate,
    Codec,
    Quality,
}

impl Choice {
    pub(super) fn apply(
        self,
        mut settings: VideoSettings,
        saved_rate: u32,
        i: usize,
    ) -> VideoSettings {
        match self {
            Self::Resolution => settings.resolution = HEIGHTS[i].0,
            Self::Rate => settings.frame_rate = [30, 60, saved_rate][i],
            Self::Codec => settings.hevc = i == 1,
            Self::Quality => settings.crf = QUALITY[i].0,
        }
        settings
    }

    pub(super) fn values(
        self,
        settings: VideoSettings,
        rate: u32,
        compact: bool,
    ) -> (&'static str, Vec<&'static str>, usize) {
        match self {
            Self::Resolution => (
                "export-resolution",
                HEIGHTS.iter().map(|v| v.1).collect(),
                HEIGHTS
                    .iter()
                    .position(|v| v.0 == settings.resolution)
                    .unwrap_or(0),
            ),
            Self::Rate => {
                let mut labels = if compact {
                    vec!["30 fps", "60 fps"]
                } else {
                    vec!["30", "60"]
                };
                match rate {
                    90 => labels.push(if compact { "90 fps" } else { "90" }),
                    120 => labels.push(if compact { "120 fps" } else { "120" }),
                    _ => {}
                }
                let index = match settings.frame_rate {
                    30 => 0,
                    60 => 1,
                    _ => 2,
                };
                ("export-rate", labels, index)
            }
            Self::Codec => (
                "export-codec",
                vec!["H.264", "HEVC"],
                usize::from(settings.hevc),
            ),
            Self::Quality => (
                "export-quality",
                QUALITY.iter().map(|v| v.1).collect(),
                quality(settings.crf),
            ),
        }
    }
}
