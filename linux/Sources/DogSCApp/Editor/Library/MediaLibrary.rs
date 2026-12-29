use super::*;

impl Editor {
    pub(super) fn clip_list(&self, panel: &gtk::Box) {
        let h = &self.handle;
        let mut t = 0.;
        let index = self.index();
        for (i, s) in self.project.segments.iter().enumerate() {
            let target = t + 1e-8;
            self.list_item_in(
                panel,
                &format!("{}    第 {} 段   {:.2}×", clock(t), i + 1, s.speed),
                index == i,
                move |editor| editor.seek(target, false),
            );
            t += s.length();
        }
        if !self.project.markers.is_empty() {
            heading(panel, "标记");
            let controls = gtk::Box::new(Horizontal, 5);
            controls.set_homogeneous(true);
            controls.add(&button(h, "上一处 [", |e| e.jump_to_marker(false)));
            controls.add(&button(h, "下一处 ]", |e| e.jump_to_marker(true)));
            panel.add(&controls);
            for mark in &self.project.markers {
                let at = mark.time;
                self.list_item_in(
                    panel,
                    &format!("{}    {}", clock(at), mark.label()),
                    false,
                    move |e| e.seek(at, false),
                );
            }
        }
    }
    pub(super) fn clip_fields(&self) {
        let (h, side) = (&self.handle, &self.inspector);
        self.library_panel();
        let index = self.index();
        let clip = &self.project.segments[index];
        let src = &self.project.sources[clip.source];
        heading(side, &format!("第 {} 段", index + 1));
        let file = label(&src.video.file_name().unwrap_or_default().to_string_lossy());
        file.set_tooltip_text(Some(&src.video.display().to_string()));
        side.add(&file);
        side.add(&label(&format!(
            "{} × {}    {:.2} fps",
            src.width, src.height, src.fps
        )));
        let (start, end) = (clip.start, clip.start + clip.duration);
        let a = spin(side, "起点 (秒)", start, start, end, 0.1, 3);
        let b = spin(side, "终点 (秒)", end, start, end, 0.1, 3);
        let speed = spin(side, "倍速", clip.speed, 1., 100., 0.25, 2);
        primary(h, side, "应用片段", move |editor| {
            editor.edit(editor.clip_start() + 1e-8, |p| {
                if a.value() != start || b.value() != end {
                    p.trim(index, a.value(), b.value())?
                }
                if speed.value() != p.segments[index].speed {
                    p.speed(index, speed.value())?
                }
                Ok(())
            })
        });
        let tools = gtk::Box::new(Horizontal, 6);
        tools.set_homogeneous(true);
        for (name, right) in [("←  左移", false), ("右移  →", true)] {
            let btn = button(h, name, move |e| e.reorder(right));
            btn.set_sensitive(if right {
                index + 1 < self.project.segments.len()
            } else {
                index > 0
            });
            tools.add(&btn);
        }
        side.add(&tools);
        let duration = spin(side, "定格 (秒)", 2., 0.05, 120., 0.05, 2);
        let cuts = gtk::Box::new(Horizontal, 5);
        cuts.set_homogeneous(true);
        cuts.add(&button(h, "定格一帧", move |e| {
            e.freeze_at_playhead(duration.value())
        }));
        let merge = button(h, "合并切口", Self::merge_cut);
        merge.set_sensitive(self.project.segments.len() > 1);
        merge.set_tooltip_text(Some("合并离播放头最近的切口，需同一素材连续且倍速相同"));
        cuts.add(&merge);
        side.add(&cuts);
        self.segment_audio(index);
        side.add(&button(h, "单独导出此片段  Alt+X", |e| {
            e.render_video(true)
        }));
        side.add(&button(h, "删除此片段", Self::delete));
    }

    fn segment_audio(&self, index: usize) {
        let h = &self.handle;
        let settings = &self.project.segments[index].audio;
        let expander = gtk::Expander::new(Some("片段音量与静音"));
        expander.set_expanded(settings != &crate::project::SegmentAudio::default());
        let controls = gtk::Box::new(Vertical, 5);
        let channel = |title: &str, volume: Option<f64>, muted: Option<bool>, global: f64| {
            heading(&controls, title);
            let own = gtk::CheckButton::with_label("单独设置音量");
            own.set_active(volume.is_some());
            controls.add(&own);
            let gain = spin(
                &controls,
                "音量 (%)",
                volume.unwrap_or(global) * 100.,
                0.,
                100.,
                1.,
                0,
            );
            gain.set_sensitive(own.is_active());
            let linked = gain.clone();
            own.connect_toggled(move |b| linked.set_sensitive(b.is_active()));
            let mute = gtk::ComboBoxText::new();
            for label in ["继承全片", "静音", "取消静音"] {
                mute.append_text(label);
            }
            mute.set_active(Some(match muted {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            }));
            field(&controls, "静音", &mute);
            (own, gain, mute)
        };
        let system = channel(
            "系统声音",
            settings.system_volume,
            settings.is_system_muted,
            self.project.system_volume,
        );
        let microphone = channel(
            "麦克风",
            settings.microphone_volume,
            settings.is_microphone_muted,
            self.project.mic_volume,
        );
        let actions = gtk::Box::new(Horizontal, 5);
        actions.set_homogeneous(true);
        primary(h, &actions, "应用", move |e| {
            let read =
                |(enabled, gain, mute): &(gtk::CheckButton, gtk::SpinButton, gtk::ComboBoxText)| {
                    let volume = enabled.is_active().then(|| gain.value() / 100.);
                    let muted = match mute.active() {
                        Some(1) => Some(true),
                        Some(2) => Some(false),
                        _ => None,
                    };
                    (volume, muted)
                };
            let (system_volume, is_system_muted) = read(&system);
            let (microphone_volume, is_microphone_muted) = read(&microphone);
            e.edit(e.position, |p| {
                p.segments[index].audio = crate::project::SegmentAudio {
                    system_volume,
                    is_system_muted,
                    microphone_volume,
                    is_microphone_muted,
                };
                Ok(())
            })
        });
        actions.add(&button(h, "继承全片", move |e| {
            e.edit(e.position, |p| {
                p.segments[index].audio = Default::default();
                Ok(())
            })
        }));
        controls.add(&actions);
        expander.add(&controls);
        self.inspector.add(&expander);
    }

    pub(super) fn freeze_at_playhead(&mut self, duration: f64) {
        self.pause();
        let project = self.project.as_ref().clone();
        let path = project.sources[project.segments[self.index()].source]
            .video
            .clone();
        self.start_job(path, Work::Freeze(self.position, duration), project);
    }

    pub(super) fn merge_cut(&mut self) {
        let index = self.index();
        let left = index > 0
            && (index + 1 == self.project.segments.len()
                || self.position - self.clip_start() < self.project.segments[index].length() / 2.);
        self.edit(self.position, |p| {
            p.merge(if left { index - 1 } else { index })
        });
    }

    pub(super) fn append_project(&mut self) {
        self.pause();
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some("选择要导入的 .dogscproject 工程目录"),
            self.window.upgrade().as_ref(),
            gtk::FileChooserAction::SelectFolder,
            &[("取消", Response::Cancel), ("导入", Response::Ok)],
        );
        if dialog.run() == Response::Ok {
            if let Some(path) = dialog.filename() {
                self.start_job(path, Work::Append, self.project.as_ref().clone());
            }
        }
        dialog.close();
    }

    pub(super) fn append(&mut self) {
        if let Some(path) = self.pick("添加视频或工程 project.json 到片尾", None) {
            self.start_job(path, Work::Append, self.project.as_ref().clone())
        }
    }
}
