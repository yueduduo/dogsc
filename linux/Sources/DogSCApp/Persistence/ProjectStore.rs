//! Package layout and coding keys mirror ProjectStore and RecorderCore (schema 28).
use crate::project::*;
use crate::scene::Scene;
use chrono::Local;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[path = "InsertedMediaStore.rs"]
mod inserted;
#[path = "SegmentSceneStyle.rs"]
mod local_style;

const PRIMARY: &str = "00000000-0000-0000-0000-000000000001";
fn uuid() -> String {
    Uuid::new_v4().to_string().to_uppercase()
}

pub fn create_package(folder: &Path, name: Option<&str>) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let fallback = Local::now().format("录屏-%Y-%m-%d-%H-%M-%S").to_string();
    let title = name.unwrap_or(&fallback);
    if title.trim().is_empty() || title.contains('/') {
        return Err("工程名称无效".into());
    }
    let mut i = 1;
    loop {
        let suffix = if i == 1 {
            String::new()
        } else {
            format!("-{i}")
        };
        let root = folder.join(format!("{title}{suffix}.dogscproject"));
        match fs::DirBuilder::new().mode(0o700).create(&root) {
            Ok(()) => {
                for sub in ["media", "events", "recovery"] {
                    fs::create_dir(root.join(sub)).map_err(|e| e.to_string())?;
                }
                return Ok(root);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => i += 1,
            Err(e) => return Err(e.to_string()),
        }
    }
}

pub(crate) fn inside(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| format!("{relative} · {e}"))?;
    if Path::new(relative).is_absolute() || !path.starts_with(root) || !path.is_file() {
        return Err(format!("工程只能引用包内文件 · {relative}"));
    }
    Ok(path)
}

fn load_pointer(source: &mut Source) -> Result<()> {
    if let Some(path) = &source.events {
        let tracks = crate::cursor::read_tracks(path)?;
        source.pointer = tracks.pointer;
        source.pointer_cache = Default::default();
        source.keyboard = tracks.keyboard;
        source.clicks = source
            .pointer
            .iter()
            .filter(|s| s.click)
            .map(|s| (s.time, s.x, s.y))
            .collect();
    }
    Ok(())
}

/// Also recovers interrupted captures with at least one complete MOV fragment.
pub fn finish(root: &Path, kind: &str, markers: &[f64]) -> Result<Project> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if root.join("project.json").exists() || root.join("linux.json").exists() {
        return Err("该工程已有清单，不能重复生成".into());
    }
    let mut source = probe(&inside(&root, "media/screen-0001.mov")?)?;
    source.kind = kind.into();
    let file = |path: &str| {
        root.join(path)
            .exists()
            .then(|| inside(&root, path))
            .transpose()
    };
    source.mic = file("media/microphone.m4a")?;
    source.camera = file("media/camera-0001.mov")?;
    source.events = file("events/pointer.jsonl")?;
    load_pointer(&mut source)?;
    let mut p = Project::new(root, source);
    let duration = p.duration();
    p.markers = markers
        .iter()
        .enumerate()
        .map(|(i, &t)| Marker {
            id: Uuid::new_v4(),
            number: i + 1,
            duration: None,
            time: t.min(duration),
            name: format!("标记 {}", i + 1),
        })
        .collect();
    p.auto_zoom();
    p.save()?;
    Ok(p)
}

fn encode_source(root: &Path, src: &Source, id: &str, inherited: [f64; 4]) -> Result<Value> {
    let mut media = json!({});
    for (key, path) in [
        ("screen", Some(&src.video)),
        ("microphone", src.mic.as_ref()),
        ("camera", src.camera.as_ref()),
        ("pointerEvents", src.events.as_ref()),
        ("system", src.system.as_ref()),
    ] {
        if let Some(path) = path {
            let sync = src.aligned.get(key);
            let path = sync.map_or(path, |s| &s.original);
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "素材必须在工程目录中")?;
            media[key] = sync.map_or_else(|| json!({}), |s| s.reference.clone());
            media[key]["relativePath"] = json!(relative.to_str().ok_or("无法识别素材文件名")?);
        }
    }
    let capture = json!({"source":src.kind,"captureFrameRate":if src.fps>45. {60} else {30},
        "captureCodec":src.encoding.codec,"captureResolutionLimit":src.encoding.resolution,
        "compactHEVCWindow":src.encoding.compact_window,"recordsSystemAudio":src.has_audio || src.system.is_some(),
        "recordsMicrophone":src.mic.is_some(),"recordsCamera":src.camera.is_some()});
    Ok(
        json!({"id":id,"name":src.video.file_stem().unwrap_or_default().to_string_lossy(),"media":media,"capture":capture,"crop":encode_crop(src.crop.unwrap_or(inherited))}),
    )
}

impl Project {
    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(if self.imported {
            "linux.json"
        } else {
            "project.json"
        })
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        if self.sources[0].inserted.is_some() {
            return Err("工程缺少原始主录制".into());
        }
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        let ids: Vec<_> = (0..self.sources.len())
            .map(|i| if i == 0 { PRIMARY.into() } else { uuid() })
            .collect();
        let sources: Vec<_> = self
            .sources
            .iter()
            .zip(&ids)
            .filter(|(s, _)| s.inserted.is_none())
            .map(|(s, id)| encode_source(&root, s, id, self.scene.crop))
            .collect::<Result<_>>()?;
        let mut overrides = vec![];
        let segments: Vec<_> = self
            .segments
            .iter()
            .map(|s| {
                let id = uuid();
                if s.audio != SegmentAudio::default() {
                    overrides.push(json!(id));
                    overrides.push(json!(s.audio));
                }
                let mut segment = json!({"id":id,
                    "sourceStart":s.start,"sourceDuration":s.duration,"playbackRate":s.speed,"crop":s.crop.map(encode_crop)});
                if let Some(media) = &self.sources[s.source].inserted {
                    segment["media"] = media.encode(&root)?;
                    if let Some(style) = &media.style {
                        style.scene.validate(&root)?;
                        segment["sceneStyle"] = style.record.clone();
                    }
                } else {
                    segment["sourceID"] = json!(ids[s.source]);
                }
                Ok(segment)
            })
            .collect::<Result<_>>()?;
        // A repeated clip exposes several heads on Linux's output ruler,
        // but Swift requires one marker per source anchor. Keep exact output
        // positions for pre-existing Linux projects with per-use notes.
        let mut markers: Vec<Value> = vec![];
        let mut by_id = std::collections::HashMap::<Uuid, usize>::new();
        for m in &self.markers {
            if let Some(&i) = by_id.get(&m.id) {
                let row = &mut markers[i];
                if row["linuxTimes"].is_null() {
                    row["linuxTimes"] = json!([row["linuxTime"]]);
                }
                row["linuxTimes"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(m.time));
                continue;
            }
            let (idx, time) = self.locate(m.time);
            let source = self.segments[idx].source;
            let mut record = json!({"id":m.id.to_string().to_uppercase(),"sourceTime":time,
                "name":m.name,"number":m.number,"linuxTime":m.time,"duration":m.duration});
            if let Some(media) = &self.sources[source].inserted {
                record["insertedSourceID"] = json!(media.origin());
            } else {
                record["sourceID"] = json!(ids[source]);
            }
            by_id.insert(m.id, markers.len());
            markers.push(record);
        }
        let zooms:Vec<_>=self.zooms.iter().enumerate().map(|(i,z)|{
            // Swift's endTime excludes the trailing ease-out.
            let (enter,fade)=crate::motion::transitions(&self.zooms,i);
            json!({"id":uuid(),"startTime":z.start,"endTime":z.end-fade,"enterDuration":enter,"exitDuration":fade,
                "scale":z.scale,"focus":{"x":z.x,"y":z.y},"origin":if z.automatic {"automatic"} else {"manual"}})
        }).collect();
        let cues: Vec<_> = self
            .cues
            .iter()
            .map(|c| {
                let mut lines = c.text.splitn(2, '\n');
                json!({"id":uuid(),"timing":{"startTime":c.start,
            "duration":c.end-c.start},"text":lines.next(),"secondaryText":lines.next()})
            })
            .collect();
        let masks: Vec<_> = self
            .masks
            .iter()
            .map(|m| {
                json!({
                    "id":uuid(),"timing":{"startTime":m.start,"duration":m.end-m.start},
                    "sourceRect":{"x":m.x,"y":m.y,"width":m.width,"height":m.height},
                    "cornerRadius":0,"style":if m.spotlight {"spotlight"} else {"blur"},
                    "intensity":1,"spotlightDimming":0.62,"transitionStyle":"none"
                })
            })
            .collect();
        let videos: Vec<_> = self
            .video_clips
            .iter()
            .enumerate()
            .map(|(i, v)| v.encode(self, i))
            .collect::<Result<_>>()?;
        let mut stickers = vec![];
        for (index, s) in self.stickers.iter().enumerate() {
            let path = s.image.canonicalize().map_err(|e| e.to_string())?;
            let relative = path
                .strip_prefix(&root)
                .map_err(|_| "贴图必须在工程目录中")?;
            let mut encoded = json!({ "titleCard":s.title,
                "id":uuid(),"timing":{"startTime":s.start,"duration":s.end-s.start},
                "relativePath":relative.to_str().ok_or("无法识别贴图文件名")?,
                "position":{"x":s.x+s.width/2.,"y":s.y+s.height/2.},
                "width":s.width,"linuxHeight":s.height,"rotationDegrees":0,
                "opacity":s.opacity,"cornerRadius":0,"borderWidth":0,"borderColor":"#FFFFFF",
                "shadowOpacity":0,"shadowRadius":0,"shadowOffsetX":0,"shadowOffsetY":0,
                "backdropBlur":0,"layerIndex":index
            });
            if let Some(title) = &s.html {
                encoded["linuxMotionTitle"] = json!(title);
            }
            s.motion.write(&mut encoded);
            stickers.push(encoded);
        }
        let mut audio = vec![];
        for clip in &self.audio_clips {
            let path = clip.path.canonicalize().map_err(|e| e.to_string())?;
            let relative = path.strip_prefix(&root).map_err(|_| "音轨必须位于工程内")?;
            audio.push(json!({
                "id":uuid(),"timing":{"startTime":clip.start,"duration":clip.end-clip.start},
                "sourcePath":relative.to_str().ok_or("无法识别音频文件名")?,
                "sourceStart":clip.source_start,"volume":clip.volume,"isMuted":clip.volume==0.,
                "kind":clip.kind,"fadeIn":clip.fade_in,"fadeOut":clip.fade_out,
                "playbackRate":clip.speed,"ducksUnderSpeech":false
            }));
        }
        let shots:Vec<_>=self.screen_motions.iter().map(|s|json!({
            "id":uuid(),"origin":"manual","paceMode":if s.slow_push{"缓缓推进"}else{"定格聚焦"},
            "timing":{"startTime":s.start,"duration":s.end-s.start,"leadInDuration":s.lead_in,"returnDuration":s.return_duration},
            "target":{"position":{"x":s.x,"y":s.y},"scale":s.scale,"rotationX":s.rotation_x,"rotationY":s.rotation_y,
                "rotationZ":s.rotation_z,"perspective":s.perspective}
        })).collect();
        let mut data = json!({
            "version":28,"title":self.title,"createdAt":self.created,"capture":sources[0]["capture"],
            "media":sources[0]["media"],"additionalSources":&sources[1..],
            "exportSettings":self.export_settings.encode(),
            "cursorStyle":self.cursor,
            "canvas":encode_canvas(self),
            "camera":encode_camera(self),
            "motion":{"cursor":self.motion.cursor,
                "cursorSpringMass":self.motion.cursor_spring_mass,
                "cursorSpringStiffness":self.motion.cursor_spring_stiffness,
                "cursorSpringDamping":self.motion.cursor_spring_damping,
                "lens":{"diagonalFocus":self.scene.diagonal_focus,"depth":self.scene.depth,"focusAngle":self.scene.focus_angle,"focusDirection":"手动",
                "vignetteEnabled":self.scene.vignette_enabled,"vignetteStrength":self.scene.vignette_strength,
                "texture":self.scene.texture,"textureStrength":self.scene.texture_strength,"scanlineStrength":self.scene.scanline_strength}},
            "audio":{"isSystemMuted":self.system_muted,"isMicrophoneMuted":self.mic_muted,"systemVolume":self.system_volume,"microphoneVolume":self.mic_volume,"clickSounds":self.interaction.click_sounds,"typingSounds":self.interaction.typing_sounds,"motionSounds":self.interaction.motion_sounds,"soundMix":self.interaction.sound_mix},
            "recordingMarkers":markers,"timeline":{"sourceSequence":{"kind":"edited","segments":segments},
                "primarySegmentAudioOverrides":overrides,"screenMotionClips":shots,
                "zoomClips":zooms,"subtitleCues":cues,"mosaicClips":masks,"stickerClips":stickers,"videoClips":videos,
                "subtitleStyle":self.subtitle,"audioClips":audio},
            "dogscLinux":{"version":1,"background":self.background,"scene":self.scene}
        });
        self.encode_keyboard(&mut data["timeline"])?;
        // Preserve Mac projects (unrepresented settings, effects and tracks) by
        // saving the Linux edit separately. Atomic replace on the same volume.
        let mut f = tempfile::NamedTempFile::new_in(&root).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut f, &data).map_err(|e| e.to_string())?;
        f.flush()
            .and_then(|_| f.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        let path = self.manifest_path();
        if path.exists() {
            let name = path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("工程路径无效")?;
            let mut original = fs::File::open(inside(&root, name)?).map_err(|e| e.to_string())?;
            let mut backup = tempfile::NamedTempFile::new_in(&root).map_err(|e| e.to_string())?;
            std::io::copy(&mut original, &mut backup)
                .and_then(|_| backup.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            backup
                .persist(path.with_extension("previous.json"))
                .map_err(|e| e.to_string())?;
        }
        f.persist(path).map_err(|e| e.to_string())?;
        fs::File::open(root)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut root = path.canonicalize().map_err(|e| e.to_string())?;
        if root.is_file()
            && matches!(
                root.file_name().and_then(|s| s.to_str()),
                Some("project.json" | "linux.json")
            )
        {
            root.pop();
        }
        let sidecar = root.join("linux.json").is_file();
        let manifest = inside(
            &root,
            if sidecar {
                "linux.json"
            } else {
                "project.json"
            },
        )?;
        let data: Value = serde_json::from_slice(&fs::read(manifest).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if !matches!(data["version"].as_u64(), Some(23..=28)) {
            return Err("仅支持 DogSC 第 23–28 版工程格式".into());
        }
        if !data["dogscLinux"].is_null() && data["dogscLinux"]["version"] != 1 {
            return Err("未知的 Linux 工程版本，拒绝覆盖".into());
        }
        let timeline = &data["timeline"];
        if !timeline.is_object() {
            return Err("工程缺少时间线".into());
        }
        // Silently ignoring a mask, mute or crop could expose private content.
        for key in ["animationClips", "screenEffectClips", "cameraMotionClips"] {
            if !timeline[key].is_null() && timeline[key] != json!([]) && timeline[key] != json!({})
            {
                return Err(format!(
                    "此工程包含尚未支持的轨道 {key}，请先在 Mac 上导出成片"
                ));
            }
        }
        let source = decode_source(&root, &data)?;
        let mut p = Self::new(root, source);
        p.export_settings = crate::export::VideoSettings::decode(&data["exportSettings"]);
        p.imported = sidecar || data["dogscLinux"].is_null();
        if let Some(s) = data["title"].as_str() {
            p.title = s.into();
        }
        if let Some(s) = data["createdAt"].as_str() {
            p.created = s.into();
        }
        p.padding = data["canvas"]["padding"].as_f64().unwrap_or(0.).round() as u32;
        p.scene = decode_scene(&data)?;
        if !data["cursorStyle"].is_null() {
            p.cursor =
                serde_json::from_value(data["cursorStyle"].clone()).map_err(|e| e.to_string())?;
        }
        if !data["motion"].is_null() {
            p.motion = serde_json::from_value(data["motion"].clone()).map_err(|e| e.to_string())?;
        }
        if let Some(s) = data["dogscLinux"]["background"].as_str() {
            p.background = s.into();
        } else if matches!(
            data["canvas"]["backgroundSource"]["patternPreset"].as_str(),
            Some("工程白网格" | "建筑极简点")
        ) {
            p.background = "#F7F8FA".into();
            p.scene.pattern_color = "#70757F".into();
        }
        let audio = &data["audio"];
        if !audio.is_null() {
            p.interaction = serde_json::from_value(audio.clone()).map_err(|e| e.to_string())?;
        }
        p.system_volume = audio["systemVolume"].as_f64().unwrap_or(1.);
        p.mic_volume = audio["microphoneVolume"].as_f64().unwrap_or(1.);
        p.system_muted = audio["isSystemMuted"] == true;
        p.mic_muted = audio["isMicrophoneMuted"] == true;
        p.show_camera = data["camera"]["isHidden"] != true;
        let mut ids = vec![PRIMARY];
        for r in array(&data, "additionalSources")? {
            let crop = decode_crop(r)?;
            let id = r["id"].as_str().ok_or("录制素材缺少 ID")?;
            if ids.contains(&id) {
                return Err("录制素材 ID 重复".into());
            }
            ids.push(id);
            let mut source = decode_source(&p.root, r)?;
            source.crop = crop.or_else(|| data["dogscLinux"].is_null().then_some([0., 0., 1., 1.]));
            p.sources.push(source);
        }
        let index = |s: &Value| {
            ids.iter()
                .position(|id| *id == s["sourceID"].as_str().unwrap_or(PRIMARY))
                .ok_or("找不到片段素材")
        };
        let mut overrides = std::collections::HashMap::new();
        let values = &timeline["primarySegmentAudioOverrides"];
        if let Some(entries) = values.as_object() {
            for (id, record) in entries {
                overrides.insert(id.as_str(), record);
            }
        } else {
            let pairs = array(timeline, "primarySegmentAudioOverrides")?.as_chunks::<2>();
            if !pairs.1.is_empty() {
                return Err("片段声音设置缺少对应值".into());
            }
            for [name, record] in pairs.0 {
                let id = name.as_str().ok_or("片段声音设置缺少 ID")?;
                if overrides.insert(id, record).is_some() {
                    return Err("片段声音设置重复".into());
                }
            }
        }
        let seq = &timeline["sourceSequence"];
        match seq["kind"].as_str() {
            Some("edited") => {
                p.segments.clear();
                for s in array(seq, "segments")? {
                    if s["media"].is_null() && !s["sceneStyle"].is_null() {
                        return Err("暂不支持原录制片段的独立场景样式".into());
                    }
                    let start = number(s, "sourceStart")?;
                    let duration = number(s, "sourceDuration")?;
                    // Older inserted styles stored a crop in their canvas.
                    // Detach it on import so resetting appearance never widens it.
                    let crop = decode_crop(s)?
                        .or(decode_crop(&s["sceneStyle"]["canvas"])?
                            .filter(|r| *r != [0., 0., 1., 1.]));
                    let source = if s["media"].is_null() {
                        index(s)?
                    } else {
                        inserted::decode(&mut p, s, start + duration)?
                    };
                    p.segments.push(Segment {
                        keyboard: Default::default(),
                        crop,
                        audio: match s["id"].as_str().and_then(|id| overrides.remove(id)) {
                            Some(value) => serde_json::from_value(value.clone())
                                .map_err(|e| format!("无法还原片段音量 · {e}"))?,
                            None => SegmentAudio::default(),
                        },
                        source,
                        start,
                        duration,
                        speed: s["playbackRate"].as_f64().unwrap_or(1.),
                    });
                }
            }
            Some("fullRecording") => (),
            None if seq.is_null() => (),
            _ => return Err("未知的主轨道类型".into()),
        }
        p.decode_keyboard(timeline)?;
        if !overrides.is_empty() {
            return Err("无法将片段音量对应到主轨".into());
        }
        for item in array(timeline, "screenMotionClips")? {
            let t = &item["timing"];
            let target = &item["target"];
            let start = number(t, "startTime")?;
            p.screen_motions.push(crate::scene::ScreenMotion {
                start,
                end: start + number(t, "duration")?,
                lead_in: t["leadInDuration"].as_f64().unwrap_or(0.4),
                return_duration: t["returnDuration"].as_f64().unwrap_or(0.),
                x: target["position"]["x"].as_f64().unwrap_or(0.5),
                y: target["position"]["y"].as_f64().unwrap_or(0.5),
                scale: target["scale"].as_f64().unwrap_or(1.),
                rotation_x: target["rotationX"].as_f64().unwrap_or(0.),
                rotation_y: target["rotationY"].as_f64().unwrap_or(0.),
                rotation_z: target["rotationZ"].as_f64().unwrap_or(0.),
                perspective: target["perspective"].as_f64().unwrap_or(0.65),
                slow_push: item["paceMode"] == "缓缓推进",
            });
        }
        p.validate()?;
        let duration = p.duration();
        if !timeline["subtitleStyle"].is_null() {
            p.subtitle = serde_json::from_value(timeline["subtitleStyle"].clone())
                .map_err(|e| e.to_string())?;
        }
        for a in array(timeline, "audioClips")? {
            if !a["videoOrigin"].is_null() {
                return Err("暂不支持从画中画视频分离的音轨".into());
            }
            let t = &a["timing"];
            let start = number(t, "startTime")?;
            let duration = number(t, "duration")?;
            let path = inside(&p.root, a["sourcePath"].as_str().ok_or("音频片段缺少来源")?)?;
            p.audio_clips.push(AudioClip {
                start,
                end: start + duration,
                path,
                source_start: a["sourceStart"].as_f64().unwrap_or(0.),
                volume: if a["isMuted"] == true {
                    0.
                } else {
                    a["volume"].as_f64().unwrap_or(0.6)
                },
                speed: a["playbackRate"].as_f64().unwrap_or(1.),
                kind: a["kind"].as_str().unwrap_or("music").into(),
                fade_in: a["fadeIn"].as_f64().unwrap_or(0.).min(duration),
                fade_out: a["fadeOut"].as_f64().unwrap_or(0.).min(duration),
            });
        }
        for clip in array(timeline, "videoClips")? {
            p.video_clips
                .push(crate::video::VideoClip::decode(&p, clip)?);
        }
        for s in array(timeline, "stickerClips")? {
            if s["hidesScreen"] == true
                || s["hidesCamera"] == true
                || s["rotationDegrees"].as_f64().unwrap_or(0.) != 0.
                || s["backdropBlur"].as_f64().unwrap_or(0.) > 0.
            {
                return Err("此工程含暂不支持的贴图样式，无法安全还原".into());
            }
            let t = &s["timing"];
            let start = number(t, "startTime")?;
            let image = inside(&p.root, s["relativePath"].as_str().ok_or("贴图缺少路径")?)?;
            let (fmt, w, h) = gdk_pixbuf::Pixbuf::file_info(&image).ok_or("无法读取工程贴图")?;
            if !matches!(fmt.name().as_deref(), Some("png" | "jpeg")) {
                return Err("仅支持 PNG/JPEG 贴图".into());
            }
            let width = number(s, "width")?;
            let (cw, ch) = crate::scene::canvas_size(&p);
            let ratio = cw / ch;
            let height = s["linuxHeight"]
                .as_f64()
                .unwrap_or(width * h as f64 / w as f64 * ratio);
            let x = number(&s["position"], "x")? - width / 2.;
            let y = number(&s["position"], "y")? - height / 2.;
            let (title, motion) = crate::title::decode(s)?;
            p.stickers.push(Sticker {
                html: serde_json::from_value(s["linuxMotionTitle"].clone())
                    .map_err(|e| e.to_string())?,
                title,
                motion,
                start,
                end: start + number(t, "duration")?,
                x,
                y,
                width,
                height,
                opacity: number(s, "opacity")?,
                image,
            });
        }
        for m in array(timeline, "mosaicClips")? {
            let t = &m["timing"];
            let r = &m["sourceRect"];
            let start = number(t, "startTime")?;
            p.masks.push(Mask {
                start,
                end: start + number(t, "duration")?,
                x: number(r, "x")?,
                y: number(r, "y")?,
                width: number(r, "width")?,
                height: number(r, "height")?,
                spotlight: m["style"] == "spotlight",
            });
        }
        for z in array(timeline, "zoomClips")? {
            let end =
                (number(z, "endTime")? + z["exitDuration"].as_f64().unwrap_or(0.)).min(duration);
            p.zooms.push(Zoom {
                start: number(z, "startTime")?,
                end,
                x: z["focus"]["x"].as_f64().unwrap_or(0.5),
                y: z["focus"]["y"].as_f64().unwrap_or(0.5),
                scale: z["scale"].as_f64().unwrap_or(1.6),
                automatic: z["origin"] == "automatic",
            });
        }
        for c in array(timeline, "subtitleCues")? {
            let t = &c["timing"];
            let start = number(t, "startTime")?;
            let mut text = c["text"].as_str().ok_or("缺少字幕文本")?.to_string();
            if let Some(second) = c["secondaryText"].as_str() {
                text.push('\n');
                text.push_str(second);
            }
            p.cues.push(Cue {
                start,
                end: start + number(t, "duration")?,
                text,
            });
        }
        let records = array(&data, "recordingMarkers")?;
        for (i, mark) in records.iter().enumerate() {
            let marker = Marker {
                id: mark["id"]
                    .as_str()
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .unwrap_or_else(Uuid::new_v4),
                number: mark["number"].as_u64().map_or(i + 1, |n| n.max(1) as usize),
                time: 0.,
                name: mark["name"].as_str().unwrap_or_default().trim().to_owned(),
                duration: mark["duration"]
                    .as_f64()
                    .filter(|d| d.is_finite() && *d > 0.),
            };
            let times = if !data["dogscLinux"].is_null() && !mark["linuxTime"].is_null() {
                if let Some(times) = mark["linuxTimes"].as_array() {
                    times
                        .iter()
                        .map(|v| v.as_f64().ok_or_else(|| "标记时间错误".to_string()))
                        .collect::<Result<Vec<_>>>()?
                } else {
                    vec![number(mark, "linuxTime")?]
                }
            } else {
                let source =
                    if mark["insertedSourceID"].is_null() {
                        index(mark)?
                    } else {
                        let origin = mark["insertedSourceID"]
                            .as_str()
                            .ok_or("插入素材标记的时钟 ID 无效")?;
                        let Some(idx) = p.sources.iter().position(|s| {
                            s.inserted.as_ref().is_some_and(|m| m.origin() == origin)
                        }) else {
                            continue;
                        };
                        idx
                    };
                p.marker_positions(source, number(mark, "sourceTime")?)
            };
            p.markers.extend(times.into_iter().map(|time| Marker {
                time,
                ..marker.clone()
            }));
        }
        // Preserve the explicit order of one-to-one Linux records. Swift
        // anchors and grouped heads expand into the order of the ruler.
        if data["dogscLinux"].is_null() || p.markers.len() != records.len() {
            p.markers
                .sort_by(|a, b| a.time.total_cmp(&b.time).then(a.number.cmp(&b.number)));
        }
        p.validate()?;
        Ok(p)
    }
}

fn encode_canvas(p: &Project) -> Value {
    let scene = &p.scene;
    let ratio = match scene.aspect.as_str() {
        "original" => "适应",
        s @ ("16:9" | "9:16" | "4:3" | "3:4" | "1:1" | "2.39:1" | "1:2.39") => s,
        _ => "自定义",
    };
    let mut canvas = json!({
        "padding":p.padding,"aspectRatio":ratio,"cornerRadius":scene.corner_radius,
        "crop":{"x":scene.crop[0],"y":scene.crop[1],"width":scene.crop[2],"height":scene.crop[3]},
        "contentScale":scene.content_scale,"contentPosition":{"x":scene.content_x,"y":scene.content_y},
        "shadowStrength":scene.shadow,"borderWidth":scene.border,"borderHex":scene.border_color,
        "screenFrame":scene.frame,"screenFrameTitle":scene.frame_title,
        "screenFrameScale":scene.frame_scale.clamp(0.6,1.6),
        "screenFrameBrowserAddress":scene.frame_address,"patternOpacity":scene.pattern_opacity,
        "patternScale":scene.pattern_scale
    });
    if ratio == "自定义" {
        canvas["customAspectRatio"] = json!({"width":scene.ratio(),"height":1.});
    }
    if let Some(path) = &scene.background_image {
        canvas["backgroundSource"] = json!({"kind":"projectImage","relativePath":path});
    } else if let Some(preset) = match scene.pattern.as_str() {
        "grid" => Some("黑曜石网格"),
        "dots" => Some("暗夜星阵"),
        "mesh" => Some("立体等角网"),
        _ => None,
    } {
        canvas["backgroundSource"] = json!({"kind":"pattern","patternPreset":preset});
    }
    canvas
}

fn encode_camera(p: &Project) -> Value {
    let s = &p.scene;
    let shape = match s.camera_shape.as_str() {
        "circle" => "圆形",
        "square" => "方形",
        "horizontal" => "横向",
        "vertical" => "纵向",
        _ => "原始比例",
    };
    json!({"isHidden":!p.show_camera,"isMirrored":s.camera_mirrored,"isFullscreen":s.camera_fullscreen,
        "position":{"x":s.camera_x,"y":s.camera_y},"size":s.camera_width,
        "shape":shape,"roundness":s.camera_roundness,"shadowStrength":s.camera_shadow,
        "borderWidth":s.camera_border,"contentScale":s.camera_content_scale,
        "contentPosition":{"x":s.camera_content_x,"y":s.camera_content_y}})
}

fn decode_scene(data: &Value) -> Result<Scene> {
    if !data["dogscLinux"]["scene"].is_null() {
        return serde_json::from_value(data["dogscLinux"]["scene"].clone())
            .map_err(|e| e.to_string());
    }
    let c = &data["canvas"];
    let cam = &data["camera"];
    let lens = &data["motion"]["lens"];
    let defaults = Scene::default();
    let aspect = match c["aspectRatio"].as_str() {
        None | Some("适应") => "original".into(),
        Some("自定义") => {
            let a = &c["customAspectRatio"];
            format!("{}:{}", number(a, "width")?, number(a, "height")?)
        }
        Some(ratio) => ratio.to_owned(),
    };
    let background_image = if c["backgroundSource"]["kind"] == "projectImage" {
        Some(PathBuf::from(
            c["backgroundSource"]["relativePath"]
                .as_str()
                .ok_or("缺少画布背景路径")?,
        ))
    } else {
        None
    };
    let hex = c["borderHex"].as_str().unwrap_or(&defaults.border_color);
    Ok(Scene {
        diagonal_focus: lens["diagonalFocus"].as_bool().unwrap_or(false),
        depth: lens["depth"].as_f64().unwrap_or(defaults.depth),
        focus_angle: lens["focusAngle"].as_f64().unwrap_or(defaults.focus_angle),
        vignette_enabled: lens["vignetteEnabled"].as_bool().unwrap_or(false),
        vignette_strength: lens["vignetteStrength"]
            .as_f64()
            .unwrap_or(defaults.vignette_strength),
        texture: lens["texture"].as_str().unwrap_or("none").into(),
        texture_strength: lens["textureStrength"]
            .as_f64()
            .unwrap_or(defaults.texture_strength),
        scanline_strength: lens["scanlineStrength"]
            .as_f64()
            .unwrap_or(defaults.scanline_strength),
        aspect,
        background_image,
        crop: if c["crop"].is_null() {
            defaults.crop
        } else {
            let r = &c["crop"];
            [
                number(r, "x")?,
                number(r, "y")?,
                number(r, "width")?,
                number(r, "height")?,
            ]
        },
        content_scale: c["contentScale"].as_f64().unwrap_or(1.),
        content_x: c["contentPosition"]["x"].as_f64().unwrap_or(0.5),
        content_y: c["contentPosition"]["y"].as_f64().unwrap_or(0.5),
        corner_radius: c["cornerRadius"].as_f64().unwrap_or(defaults.corner_radius),
        shadow: c["shadowStrength"].as_f64().unwrap_or(defaults.shadow),
        border: c["borderWidth"].as_f64().unwrap_or(defaults.border),
        border_color: format!("#{}", hex.trim_start_matches('#')),
        camera_x: cam["position"]["x"].as_f64().unwrap_or(defaults.camera_x),
        camera_y: cam["position"]["y"].as_f64().unwrap_or(defaults.camera_y),
        camera_width: cam["size"].as_f64().unwrap_or(defaults.camera_width),
        camera_shape: match cam["shape"].as_str() {
            Some("圆形") => "circle",
            Some("方形" | "连续圆角") => "square",
            Some("横向" | "圆角矩形") => "horizontal",
            Some("纵向") => "vertical",
            _ => "original",
        }
        .into(),
        camera_mirrored: cam["isMirrored"].as_bool().unwrap_or(false),
        camera_fullscreen: cam["isFullscreen"].as_bool().unwrap_or(false),
        camera_content_x: cam["contentPosition"]["x"].as_f64().unwrap_or(0.5),
        camera_content_y: cam["contentPosition"]["y"].as_f64().unwrap_or(0.5),
        camera_content_scale: cam["contentScale"].as_f64().unwrap_or(1.),
        camera_border: cam["borderWidth"].as_f64().unwrap_or(0.),
        camera_shadow: cam["shadowStrength"].as_f64().unwrap_or(0.),
        camera_roundness: cam["roundness"].as_f64().unwrap_or(0.),
        frame: c["screenFrame"].as_str().unwrap_or("none").into(),
        frame_scale: c["screenFrameScale"].as_f64().unwrap_or(1.),
        frame_title: c["screenFrameTitle"].as_str().unwrap_or_default().into(),
        frame_address: c["screenFrameBrowserAddress"]
            .as_str()
            .unwrap_or_default()
            .into(),
        pattern: match c["backgroundSource"]["patternPreset"].as_str() {
            Some("黑曜石网格" | "工程白网格") => "grid",
            Some("暗夜星阵" | "建筑极简点") => "dots",
            Some("立体等角网") => "mesh",
            _ => "none",
        }
        .into(),
        pattern_color: defaults.pattern_color,
        pattern_opacity: c["patternOpacity"]
            .as_f64()
            .unwrap_or(defaults.pattern_opacity),
        pattern_scale: c["patternScale"]
            .as_f64()
            .unwrap_or(defaults.pattern_scale)
            .clamp(0.25, 4.),
    })
}

fn encode_crop([x, y, w, h]: [f64; 4]) -> Value {
    json!({"x":x,"y":y,"width":w,"height":h})
}

fn decode_crop(r: &Value) -> Result<Option<[f64; 4]>> {
    let c = &r["crop"];
    if c.is_null() {
        return Ok(None);
    }
    let rect = [
        number(c, "x")?,
        number(c, "y")?,
        number(c, "width")?,
        number(c, "height")?,
    ];
    if !crate::scene::valid_crop(rect) {
        return Err("素材裁切范围无效".into());
    }
    Ok(Some(rect))
}

fn check_crop(r: &Value) -> Result<()> {
    let c = &r["crop"];
    if !c.is_null()
        && (number(c, "x")? != 0.
            || number(c, "y")? != 0.
            || number(c, "width")? != 1.
            || number(c, "height")? != 1.)
    {
        return Err("工程含自定义裁切，无法安全还原画面范围".into());
    }
    Ok(())
}

fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .ok_or_else(|| format!("工程字段无效 · {key}"))
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    if v[key].is_null() {
        return Ok(&[]);
    }
    v[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("工程字段无效 · {key}"))
}

fn decode_source(root: &Path, record: &Value) -> Result<Source> {
    if !record["cameraContentCrop"].is_null() {
        check_crop(&json!({"crop":record["cameraContentCrop"]}))?;
    }
    let track = |key: &str| -> Result<Option<PathBuf>> {
        let r = &record["media"][key];
        if r.is_null() {
            return Ok(None);
        }
        Ok(Some(inside(
            root,
            r["relativePath"].as_str().ok_or("缺少工程素材路径")?,
        )?))
    };
    let mut source = probe(&track("screen")?.ok_or("工程没有主视频")?)?;
    source.encoding = source.encoding.with_manifest(&record["capture"]);
    if let Some(s) = record["capture"]["source"].as_str() {
        source.kind = s.into();
    }
    source.mic = track("microphone")?;
    source.system = track("system")?;
    source.camera = track("camera")?;
    source.events = track("pointerEvents")?;
    crate::media_timeline::prepare(&mut source, &record["media"])?;
    load_pointer(&mut source)?;
    Ok(source)
}
