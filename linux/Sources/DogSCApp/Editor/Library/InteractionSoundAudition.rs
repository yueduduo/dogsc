//! The GPUI player already ticks for transport. Its clock also drives this
//! one active request; a pending hover owns neither a timer nor a pipeline.
use super::*;

pub(super) struct Request {
    name: &'static str,
    hover: bool,
    due: Option<Instant>,
    progress: f32,
    root: PathBuf,
}

impl Request {
    fn new(name: &'static str, hover: bool, root: PathBuf, now: Instant) -> Self {
        let delay = if hover { 180 } else { 0 };
        Self {
            name,
            hover,
            root,
            due: Some(now + Duration::from_millis(delay)),
            progress: 0.,
        }
    }

    fn leaves(&self, name: &str) -> bool {
        self.hover && self.name == name
    }

    fn begin(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            true
        } else {
            false
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn typing_progress(&self, name: &str) -> Option<f32> {
        self.player
            .sample
            .as_ref()
            .filter(|sample| sample.name == name && sample.due.is_none())
            .map(|sample| sample.progress)
    }

    fn dismiss_typing(&mut self) {
        self.player.sample = None;
        self.player.audio.fade_audition();
    }

    pub(in crate::workspace) fn hover_typing(&mut self, name: &'static str, inside: bool) {
        if !inside {
            // The next enter may arrive before the previous exit.
            if self
                .player
                .sample
                .as_ref()
                .is_some_and(|sample| sample.leaves(name))
            {
                self.dismiss_typing();
            }
            return;
        }
        if self.playing
            || self.recording_voice()
            || self.timeline.skim.is_some()
            || self.volume <= 0.
            || self.project.interaction.sound_mix.typing_volume <= 0.
            || self
                .player
                .sample
                .as_ref()
                .is_some_and(|sample| sample.name == name)
        {
            return;
        }
        self.dismiss_typing();
        self.player.sample = Some(Request::new(
            name,
            true,
            self.project.root.clone(),
            Instant::now(),
        ));
    }

    pub(in crate::workspace) fn audition_typing(&mut self, name: &'static str) {
        let stop = self.typing_progress(name).is_some();
        self.dismiss_typing();
        if stop {
            return;
        }
        if self.recording_voice() {
            self.status = "录制旁白时不能试听音效。".into();
            return;
        }
        if self.volume <= 0. || self.project.interaction.sound_mix.typing_volume <= 0. {
            self.status = "调高监视器和打字音量后可试听。".into();
            return;
        }
        if self.playing {
            self.toggle_play();
        }
        self.player.sample = Some(Request::new(
            name,
            false,
            self.project.root.clone(),
            Instant::now(),
        ));
    }

    pub(super) fn poll_typing_preview(&mut self, active: bool) -> bool {
        let visible = active
            && self.active == Tab::Keyboard
            && self.right
            && !self.export.visible
            && !self.settings
            && !self.mode.focused
            && self.project.interaction.typing_sounds;
        if visible {
            crate::interaction::prepare_typing_examples();
        }
        if self.player.sample.is_none() {
            return false;
        }
        let level = self.project.interaction.sound_mix.typing_volume * f64::from(self.volume);
        if self.playing || self.recording_voice() || level <= 0. {
            self.stop_audio_preview();
            return true;
        }
        let Some(request) = &mut self.player.sample else {
            return false;
        };
        if !visible || request.root != self.project.root || self.timeline.skim.is_some() {
            self.dismiss_typing();
            return true;
        }
        if request.begin(Instant::now()) {
            if let Err(error) = self.player.audio.listen_typing(request.name, level) {
                if !request.hover {
                    self.status = error;
                }
                self.player.sample = None;
            }
            return true;
        }
        if request.due.is_some() {
            return false;
        }
        if let Some(progress) = self.player.audio.audition_progress() {
            let changed = progress != request.progress;
            request.progress = progress;
            changed
        } else {
            self.player.sample = None;
            true
        }
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/InteractionSoundAuditionTests.rs"]
mod tests;
