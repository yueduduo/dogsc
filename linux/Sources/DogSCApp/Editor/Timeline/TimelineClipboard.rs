//! Main-track copies ripple the linked lanes. Individual overlays paste at
//! the playhead without extending the project or touching adjacent clips.
use super::*;
use crate::project::AudioClip;

#[derive(Clone)]
pub(crate) enum Selection {
    Clip(Box<Project>),
    Subtitle(Cue),
    Mask(Mask),
    Sticker(Sticker),
    Zoom(Zoom),
    Motion(crate::scene::ScreenMotion),
    Audio(AudioClip),
    Video(crate::video::VideoClip),
}

impl Selection {
    pub(crate) fn capture(p: &Project, active: Tab, selected: Option<usize>, main: usize) -> Self {
        if let Some(i) = selected {
            let overlay = match active {
                Tab::Subtitle => p.cues.get(i).cloned().map(Self::Subtitle),
                Tab::Zoom => p.zooms.get(i).cloned().map(Self::Zoom),
                Tab::Motion => p.screen_motions.get(i).cloned().map(Self::Motion),
                Tab::Mask => p.masks.get(i).cloned().map(Self::Mask),
                Tab::Sticker => p.stickers.get(i).cloned().map(Self::Sticker),
                Tab::Video => p.video_clips.get(i).cloned().map(Self::Video),
                Tab::Sound => p.audio_clips.get(i).cloned().map(Self::Audio),
                _ => None,
            };
            if let Some(item) = overlay {
                return item;
            }
        }
        Self::Clip(Box::new(timeline::primary_editing::selection(p, main)))
    }

    pub(crate) fn insert(self, p: &mut Project, at: f64) -> Result<(Tab, usize)> {
        let duration = p.duration();
        if at >= duration {
            return Err("播放头已在片尾，请先移到要粘贴的位置。".into());
        }
        macro_rules! insert {
            ($lane:expr, $item:ident, $tab:expr) => {{
                $item.end = (at + ($item.end - $item.start)).min(duration);
                $item.start = at;
                let i = $lane.partition_point(|t| t.start <= at);
                $lane.insert(i, $item);
                Ok(($tab, i))
            }};
        }
        match self {
            Self::Subtitle(mut cue) => insert!(p.cues, cue, Tab::Subtitle),
            Self::Motion(mut shot) => {
                shot.lead_in = shot.lead_in.min(duration - at);
                insert!(p.screen_motions, shot, Tab::Motion)
            }
            Self::Zoom(mut zoom) => {
                zoom.automatic = false;
                insert!(p.zooms, zoom, Tab::Zoom)
            }
            Self::Mask(mut mask) => insert!(p.masks, mask, Tab::Mask),
            Self::Sticker(mut sticker) => {
                // Appending puts the new overlay above existing ones.
                sticker.end = (at + sticker.end - sticker.start).min(duration);
                sticker.start = at;
                p.stickers.push(sticker);
                Ok((Tab::Sticker, p.stickers.len() - 1))
            }
            Self::Video(mut video) => {
                video.end = (at + video.end - video.start).min(duration);
                video.start = at;
                p.video_clips.push(video);
                Ok((Tab::Video, p.video_clips.len() - 1))
            }
            Self::Audio(mut audio) => {
                let room = duration - at;
                audio.fade_in = audio.fade_in.min(room);
                audio.fade_out = audio.fade_out.min(room);
                insert!(p.audio_clips, audio, Tab::Sound)
            }
            Self::Clip(_) => Err("主轨片段应作为新片段插入。".into()),
        }
    }
}

impl Editor {
    pub(super) fn copy(&mut self) {
        let selection = Selection::capture(&self.project, self.active, self.selected, self.index());
        if matches!(selection, Selection::Clip(_)) {
            self.note("已复制片段及关联轨道 · Ctrl+V 粘贴到当前片段后");
        } else {
            self.note("已复制所选内容 · 移动播放头后按 Ctrl+V 粘贴");
        }
        self.clipboard = Some(selection);
    }

    pub(super) fn paste(&mut self) {
        let Some(selection) = self.clipboard.clone() else {
            self.note("请先用 Ctrl+C 复制片段。");
            return;
        };
        let Selection::Clip(copied) = selection else {
            let mut p = self.project.as_ref().clone();
            let at = self.position;
            match selection.insert(&mut p, at).and_then(|result| {
                p.validate()
                    .and_then(|_| self.check_tracks(&p))
                    .map(|_| result)
            }) {
                Ok((tab, index)) => {
                    self.commit(p, at);
                    self.tab(tab, Some(index));
                }
                Err(message) => self.note(&message),
            }
            return;
        };
        let i = self.index();
        let dest = self.clip_start() + self.project.segments[i].length();
        self.edit(dest + 1e-8, |p| insert_clip(p, *copied, i));
    }
}

pub(crate) fn insert_clip(p: &mut Project, mut copied: Project, i: usize) -> Result<()> {
    if copied.segments.len() != 1 || i >= p.segments.len() {
        return Err("目标片段已变化，请重新选择。".into());
    }
    let offset = p.duration();
    let mut clip = copied.segments.remove(0);
    let source = &copied.sources[clip.source];
    // The user can undo an import between copy and paste.
    clip.source = match p
        .sources
        .iter()
        .position(|s| s.video == source.video && s.inserted == source.inserted)
    {
        Some(i) => i,
        None => {
            p.sources.push(source.clone());
            p.sources.len() - 1
        }
    };
    p.segments.push(clip);
    for mut c in copied.cues {
        c.start += offset;
        c.end += offset;
        p.cues.push(c);
    }
    for mut z in copied.zooms {
        z.start += offset;
        z.end += offset;
        p.zooms.push(z);
    }
    for mut m in copied.masks {
        m.start += offset;
        m.end += offset;
        p.masks.push(m);
    }
    for mut s in copied.stickers {
        s.start += offset;
        s.end += offset;
        p.stickers.push(s);
    }
    for mut v in copied.video_clips {
        v.start += offset;
        v.end += offset;
        p.video_clips.push(v);
    }
    for mut shot in copied.screen_motions {
        shot.start += offset;
        shot.end += offset;
        p.screen_motions.push(shot);
    }
    for mut a in copied.audio_clips {
        a.start += offset;
        a.end += offset;
        p.audio_clips.push(a);
    }
    for mut m in copied.markers {
        m.time += offset;
        p.markers.push(m);
    }
    p.move_segment(p.segments.len() - 1, i + 1)?;
    p.refresh_markers();
    Ok(())
}

// Copy only portable properties. In particular, replacing a segment or
// assigning an entire overlay here would replace the target's media too.
impl Selection {
    pub(crate) fn transfer(&self, p: &mut Project, tab: Tab, i: usize) -> Result<()> {
        const MISSING: &str = "目标片段已变化，请重新选择。";
        match (self, tab) {
            (Self::Clip(source), Tab::Clip) => {
                let [clip] = source.segments.as_slice() else {
                    return Err("请复制单个主轨片段。".into());
                };
                let audio = &mut p.segments.get_mut(i).ok_or(MISSING)?.audio;
                let src = clip.audio;
                audio.system_volume = src.system_volume.or(audio.system_volume);
                audio.microphone_volume = src.microphone_volume.or(audio.microphone_volume);
                audio.is_system_muted = src.is_system_muted.or(audio.is_system_muted);
                audio.is_microphone_muted = src.is_microphone_muted.or(audio.is_microphone_muted);
            }
            (Self::Video(source), Tab::Video) => {
                p.video_clips.get_mut(i).ok_or(MISSING)?.opacity = source.opacity
            }
            (Self::Audio(source), Tab::Sound) => {
                let target = p.audio_clips.get_mut(i).ok_or(MISSING)?;
                target.volume = source.volume;
                target.fade_in = source.fade_in.min(target.end - target.start);
                target.fade_out = source.fade_out.min(target.end - target.start);
            }
            (Self::Mask(source), Tab::Mask) => {
                p.masks.get_mut(i).ok_or(MISSING)?.spotlight = source.spotlight
            }
            (Self::Zoom(source), Tab::Zoom) => {
                p.zooms.get_mut(i).ok_or(MISSING)?.scale = source.scale
            }
            (Self::Motion(source), Tab::Motion) => {
                let target = p.screen_motions.get_mut(i).ok_or(MISSING)?;
                target.scale = source.scale;
                target.rotation_x = source.rotation_x;
                target.rotation_y = source.rotation_y;
                target.rotation_z = source.rotation_z;
                target.perspective = source.perspective;
                target.slow_push = source.slow_push;
                target.lead_in = source.lead_in.min(target.end - target.start);
                target.return_duration = source.return_duration.min(target.end - target.start);
            }
            (Self::Sticker(source), Tab::Sticker) => {
                let target = p.stickers.get(i).ok_or(MISSING)?;
                match (&source.title, &target.title) {
                    (Some(style), Some(card))
                        if style.face != card.face || style.ink != card.ink =>
                    {
                        let rect = (target.x, target.y, target.width, target.height);
                        let mut card = card.clone();
                        card.face = style.face;
                        card.ink.clone_from(&style.ink);
                        p.edit_title(i, card)?;
                        let t = &mut p.stickers[i];
                        (t.x, t.y, t.width, t.height) = rect;
                    }
                    (Some(_), None) | (None, Some(_)) => {
                        return Err("标题与图片贴图不能互相粘贴属性。".into())
                    }
                    _ => {}
                }
                let target = &mut p.stickers[i];
                target.opacity = source.opacity;
                target.motion = source.motion;
            }
            (Self::Subtitle(_), Tab::Subtitle) => {
                return Err("当前字幕使用全片样式，不能单独粘贴属性。".into())
            }
            _ => return Err("请选中与复制来源同类型的片段。".into()),
        }
        Ok(())
    }
}

impl Editor {
    pub(super) fn paste_attributes(&mut self) {
        let Some(source) = self.clipboard.as_ref() else {
            self.note("请先用 Ctrl+C 复制片段。");
            return;
        };
        let tab = self.active;
        let index = if tab == Tab::Clip {
            self.index()
        } else if let Some(i) = self.selected {
            i
        } else {
            self.note("请选择要粘贴属性的同类片段。");
            return;
        };
        // Reject locked targets before generating any title artwork.
        if self.locked_tracks.contains(&tab) {
            self.note("请先解锁目标轨道。");
            return;
        }
        let mut candidate = self.project.as_ref().clone();
        if let Err(message) = source
            .transfer(&mut candidate, tab, index)
            .and_then(|_| candidate.validate())
            .and_then(|_| self.check_tracks(&candidate))
        {
            self.note(&message);
            return;
        }
        if candidate.segments == self.project.segments
            && candidate.zooms == self.project.zooms
            && candidate.screen_motions == self.project.screen_motions
            && candidate.masks == self.project.masks
            && candidate.audio_clips == self.project.audio_clips
            && candidate.video_clips == self.project.video_clips
            && candidate.stickers == self.project.stickers
        {
            self.note("目标片段的属性已相同。");
            return;
        }
        self.pause();
        self.commit(candidate, self.position);
        if tab != Tab::Clip {
            self.tab(tab, Some(index));
        }
        self.note("已粘贴片段属性 · Ctrl+Z 撤销");
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/TimelineClipboardTests.rs"]
mod tests;
