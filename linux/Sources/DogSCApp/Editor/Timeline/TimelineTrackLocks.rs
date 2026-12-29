//! Session-only protection. Compare the result, including any tracks a
//! ripple edit would move, even if the edited clip lives on another row.
use super::*;

impl Tab {
    pub(crate) fn changed(self, before: &Project, after: &Project) -> bool {
        match self {
            Self::Clip => {
                // A keyboard edit is attached to a recording occurrence, but does not
                // modify its media. A locked primary track still permits these edits.
                before.segments.len() != after.segments.len()
                    || before.segments.iter().zip(&after.segments).any(|(a, b)| {
                        a.source != b.source
                            || a.start != b.start
                            || a.duration != b.duration
                            || a.speed != b.speed
                            || a.crop != b.crop
                            || a.audio != b.audio
                    })
                    || before.scene.crop != after.scene.crop
                    || before
                        .sources
                        .iter()
                        .map(|s| s.crop)
                        .ne(after.sources.iter().map(|s| s.crop))
            }
            Self::Subtitle => before.cues != after.cues || before.subtitle != after.subtitle,
            Self::Zoom => before.zooms != after.zooms,
            Self::Motion => before.screen_motions != after.screen_motions,
            Self::Mask => before.masks != after.masks,
            Self::Sound => before.audio_clips != after.audio_clips,
            Self::Sticker => before.stickers != after.stickers,
            Self::Video => before.video_clips != after.video_clips,
            Self::Style => false,
            Self::Keyboard => {
                before.show_keyboard != after.show_keyboard
                    || before.keyboard_style != after.keyboard_style
                    || before.interaction.typing_sounds != after.interaction.typing_sounds
                    || before.interaction.sound_mix.typing != after.interaction.sound_mix.typing
                    || before.interaction.sound_mix.typing_volume
                        != after.interaction.sound_mix.typing_volume
                    || before.keyboard_clips() != after.keyboard_clips()
            }
        }
    }
}

impl Editor {
    pub(super) fn check_tracks(&self, candidate: &Project) -> Result<()> {
        for &tab in &self.locked_tracks {
            if tab.changed(&self.project, candidate) {
                let name = timeline::ROWS
                    .iter()
                    .find(|row| row.0 == tab)
                    .map_or("轨道", |row| row.2);
                return Err(format!("“{name}”已锁定。点击轨道旁的锁即可解锁。"));
            }
        }
        Ok(())
    }

    pub(super) fn toggle_lock(&mut self, tab: Tab) {
        if self.locked_tracks.contains(&tab) {
            self.locked_tracks.retain(|t| *t != tab);
            self.note("已解除轨道锁定");
        } else {
            self.locked_tracks.push(tab);
            self.note("已锁定轨道，关联剪辑也会保留此轨道内容");
        }
        self.timeline.queue_draw();
    }
}
