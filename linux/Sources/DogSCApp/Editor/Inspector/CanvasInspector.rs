//! Project-owned backgrounds, live canvas controls and reusable scene presets.
use super::*;
use crate::scene::Scene;
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub(super) struct CameraDrag {
    pub(super) rect: Rect,
    canvas: Rect,
    offset: (f64, f64),
}

impl CameraDrag {
    pub(super) fn update(&mut self, px: f64, py: f64) {
        let (x, y, w, h) = self.canvas;
        self.rect.0 = (px - self.offset.0).clamp(x, x + (w - self.rect.2).max(0.));
        self.rect.1 = (py - self.offset.1).clamp(y, y + (h - self.rect.3).max(0.));
    }

    fn normalized(&self, scene: &Scene) -> (f64, f64) {
        let (x, y, w, h) = self.canvas;
        let (px, py, pw, ph) = self.rect;
        let pos = |v: f64, space: f64, original: f64| {
            if space < 1e-6 {
                original
            } else {
                (v / space).clamp(0., 1.)
            }
        };
        (
            pos(px - x, w - pw, scene.camera_x),
            pos(py - y, h - ph, scene.camera_y),
        )
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Preset {
    pub(crate) name: String,
    scene: Scene,
    padding: u32,
    background: String,
    show_camera: bool,
    #[serde(default)]
    cursor: Option<crate::cursor::CursorStyle>,
    #[serde(default)]
    mic_muted: Option<bool>,
    #[serde(default)]
    system_muted: Option<bool>,
    mic_volume: f64,
    system_volume: f64,
}

fn io_error(e: std::io::Error) -> String {
    e.to_string()
}

impl Preset {
    pub(crate) fn save(base: &Path, name: String, p: &Project) -> Result<PathBuf> {
        p.validate()?;
        fs::create_dir_all(base).map_err(io_error)?;
        let draft = tempfile::tempdir_in(base).map_err(io_error)?;
        let mut scene = p.scene.clone();
        if let Some(image) = &scene.background_image {
            let source = p.root.join(image);
            let file = if Pixbuf::file_info(&source)
                .and_then(|(f, _, _)| f.name())
                .as_deref()
                == Some("png")
            {
                "background.png"
            } else {
                "background.jpg"
            };
            fs::copy(source, draft.path().join(file)).map_err(io_error)?;
            scene.background_image = Some(file.into());
        }
        let preset = Self {
            name,
            scene,
            padding: p.padding,
            background: p.background.clone(),
            show_camera: p.show_camera,
            cursor: Some(p.cursor.clone()),
            mic_muted: Some(p.mic_muted),
            system_muted: Some(p.system_muted),
            mic_volume: p.mic_volume,
            system_volume: p.system_volume,
        };
        let bytes = serde_json::to_vec_pretty(&preset).map_err(|e| e.to_string())?;
        fs::write(draft.path().join("scene.json"), bytes).map_err(io_error)?;
        let dest = base.join(uuid::Uuid::new_v4().to_string());
        fs::rename(draft.path(), &dest).map_err(io_error)?;
        Ok(dest)
    }

    pub(crate) fn read(dir: &Path) -> Result<Self> {
        let bytes = fs::read(dir.join("scene.json")).map_err(io_error)?;
        let preset: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        preset.scene.validate(dir)?;
        Ok(preset)
    }

    pub(crate) fn apply(&self, dir: &Path, p: &mut Project) -> Result<()> {
        self.scene.validate(dir)?;
        p.scene = self.scene.clone();
        if let Some(image) = &self.scene.background_image {
            p.set_background_image(&dir.join(image))?;
        }
        p.padding = self.padding;
        p.background = self.background.clone();
        p.show_camera = self.show_camera;
        if let Some(cursor) = &self.cursor {
            p.cursor = cursor.clone();
        }
        p.mic_muted = self.mic_muted.unwrap_or(p.mic_muted);
        p.system_muted = self.system_muted.unwrap_or(p.system_muted);
        p.mic_volume = self.mic_volume;
        p.system_volume = self.system_volume;
        p.validate()
    }
}

pub(crate) fn presets_root() -> PathBuf {
    glib::user_config_dir().join("dogsc/scenes")
}

impl Editor {
    pub(super) fn update_backdrop(&mut self) {
        let Some(image) = self.project.scene.background_image.as_ref() else {
            self.backdrop = None;
            return;
        };
        let path = self.project.root.join(image);
        if self
            .backdrop
            .as_ref()
            .is_some_and(|(existing, _)| *existing == path)
        {
            return;
        }
        let pixbuf = Pixbuf::from_file_at_scale(&path, 1920, 1080, true).ok();
        if pixbuf.is_none() {
            self.note("无法读取工程背景图。");
        }
        self.backdrop = Some((path, pixbuf));
    }

    pub(super) fn start_camera_drag(&mut self, px: f64, py: f64) {
        if self.project.scene.camera_fullscreen {
            return;
        }
        let Some(pip) = self.preview.frame(Role::Camera) else {
            return;
        };
        let canvas = self.content().0;
        let rect = camera_rect(
            &self.project,
            canvas,
            pip.width() as f64,
            pip.height() as f64,
        );
        if px >= rect.0 && py >= rect.1 && px <= rect.0 + rect.2 && py <= rect.1 + rect.3 {
            self.pause();
            self.camera_drag = Some(CameraDrag {
                rect,
                canvas,
                offset: (px - rect.0, py - rect.1),
            });
        }
    }

    pub(super) fn finish_camera_drag(&mut self, px: f64, py: f64) {
        if let Some(mut drag) = self.camera_drag.take() {
            drag.update(px, py);
            let (x, y) = drag.normalized(&self.project.scene);
            self.edit(self.position, |p| {
                p.scene.camera_x = x;
                p.scene.camera_y = y;
                Ok(())
            });
        }
    }

    // Keep focus and slider grabs alive during live edits. Coalesce successive
    // changes to a single field without ever modifying a saved project.
    pub(super) fn scene_change(&mut self, key: &'static str, change: impl FnOnce(&mut Project)) {
        let mut p = self.project.as_ref().clone();
        change(&mut p);
        if let Err(error) = p.validate().and_then(|_| self.check_tracks(&p)) {
            self.note(&error);
            return;
        }
        let merge = self.scene_edit.is_some_and(|(field, time)| {
            field == key && time.elapsed() < Duration::from_millis(600)
        });
        if !merge {
            self.back.push_back((self.project.clone(), self.position));
            if self.back.len() > 50 {
                self.back.pop_front();
            }
            self.forward.clear();
        }
        self.scene_edit = Some((key, Instant::now()));
        self.project = Rc::new(p);
        self.title.set_text(&format!("{}  •", self.project.title));
        self.viewer.queue_draw();
        if self.active == Tab::Motion {
            self.timeline.queue_draw();
            self.note("3D 运镜已更新 · Ctrl+Z 撤销 · Ctrl+S 保存");
            return;
        }
        let (w, h) = crate::scene::canvas_size(&self.project);
        self.note(&format!("画布 {w:.0} × {h:.0} · Ctrl+Z 撤销 · Ctrl+S 保存"));
    }

    fn scene_number(
        &self,
        title: &'static str,
        value: f64,
        range: (f64, f64, f64),
        change: fn(&mut Project, f64),
    ) {
        let ctrl = spin(&self.inspector, title, value, range.0, range.1, range.2, 0);
        let weak = self.handle.clone();
        ctrl.connect_value_changed(move |ctrl| {
            apply(&weak, |e| {
                e.scene_change(title, |p| change(p, ctrl.value()))
            });
        });
    }

    fn scene_select(
        &self,
        title: &'static str,
        value: &str,
        values: &[(&str, &str)],
        change: fn(&mut Project, String),
    ) {
        let ctrl = gtk::ComboBoxText::new();
        for &(id, name) in values {
            ctrl.append(Some(id), name);
        }
        if !ctrl.set_active_id(Some(value)) {
            ctrl.append(Some(value), value);
            ctrl.set_active_id(Some(value));
        }
        let weak = self.handle.clone();
        ctrl.connect_changed(move |ctrl| {
            if let Some(id) = ctrl.active_id() {
                apply(&weak, |e| {
                    e.scene_change(title, |p| change(p, id.to_string()))
                });
            }
        });
        field(&self.inspector, title, &ctrl);
    }

    fn scene_text(&self, title: &'static str, value: &str, change: fn(&mut Project, String)) {
        let ctrl = gtk::Entry::new();
        ctrl.set_width_chars(14);
        ctrl.set_max_length(255);
        ctrl.set_text(value);
        let weak = self.handle.clone();
        ctrl.connect_changed(move |ctrl| {
            apply(&weak, |e| {
                e.scene_change(title, |p| change(p, ctrl.text().to_string()))
            });
        });
        field(&self.inspector, title, &ctrl);
    }

    fn scene_color(&self, title: &'static str, value: &str, change: fn(&mut Project, String)) {
        let ctrl = gtk::ColorButton::new();
        if let Ok(c) = gdk::RGBA::parse(value) {
            ctrl.set_rgba(&c);
        }
        let weak = self.handle.clone();
        ctrl.connect_color_set(move |ctrl| {
            apply(&weak, |e| {
                e.scene_change(title, |p| change(p, subtitles::hex(ctrl)))
            });
        });
        field(&self.inspector, title, &ctrl);
    }

    fn preset_fields(&self) {
        let h = &self.handle;
        let panel = &self.panel;
        heading(panel, "场景预设");
        primary(h, panel, "＋  存为场景预设", |e| {
            let Some(name) = e.ask_name("保存场景预设", "我的场景") else {
                return;
            };
            match Preset::save(&presets_root(), name, &e.project) {
                Ok(_) => {
                    e.refresh();
                    e.note("已保存画布、画中画、背景、鼠标样式与录音音量预设。");
                }
                Err(message) => e.note(&message),
            }
        });
        self.list_item("原始画面", false, |e| {
            e.edit(e.position, |p| {
                p.scene = Scene::default();
                p.padding = 0;
                p.background = "#2D3342".into();
                Ok(())
            })
        });
        for (name, aspect, bg, accent, pattern) in [
            ("蓝色渐变  16:9", "16:9", "#092351", "#39B5DE", "gradient"),
            ("浅色网格  4:3", "4:3", "#ECF0FA", "#7D92B4", "grid"),
            ("竖屏演示  9:16", "9:16", "#17182C", "#9A8DFC", "dots"),
            ("等角网格  1:1", "1:1", "#173335", "#83DFBB", "mesh"),
        ] {
            self.list_item(name, false, move |e| {
                e.edit(e.position, |p| {
                    p.scene = Scene {
                        aspect: aspect.into(),
                        corner_radius: 16.,
                        shadow: 0.45,
                        pattern: pattern.into(),
                        pattern_color: accent.into(),
                        pattern_opacity: 0.5,
                        ..Default::default()
                    };
                    p.padding = (p.sources[0].width / 20).min(1000);
                    p.background = bg.into();
                    Ok(())
                })
            });
        }
        if let Ok(entries) = fs::read_dir(presets_root()) {
            let mut presets: Vec<_> = entries
                .flatten()
                .filter(|entry| {
                    entry.file_type().is_ok_and(|f| f.is_dir())
                        && uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_ok()
                })
                .filter_map(|entry| Preset::read(&entry.path()).ok().map(|p| (p, entry.path())))
                .collect();
            presets.sort_by(|a, b| a.0.name.cmp(&b.0.name));
            for (preset, path) in presets {
                let name = preset.name.clone();
                let row = gtk::Box::new(Horizontal, 4);
                let src = path.clone();
                let b = button(h, "", move |e| {
                    e.edit(e.position, |p| preset.apply(&src, p))
                });
                if let Some(child) = b.child() {
                    b.remove(&child);
                }
                b.add(&label(&name));
                b.set_tooltip_text(Some(&name));
                row.pack_start(&b, true, true, 0);
                let remove = button(h, "×", move |e| {
                    let question = gtk::MessageDialog::new(
                        e.window.upgrade().as_ref(),
                        gtk::DialogFlags::MODAL,
                        gtk::MessageType::Question,
                        gtk::ButtonsType::OkCancel,
                        &format!("删除场景预设“{name}”？"),
                    );
                    let confirmed = question.run() == Response::Ok;
                    question.close();
                    if confirmed {
                        match fs::remove_dir_all(&path) {
                            Ok(_) => e.refresh(),
                            Err(error) => e.note(&error.to_string()),
                        }
                    }
                });
                remove.set_tooltip_text(Some("删除此预设"));
                row.add(&remove);
                panel.add(&row);
            }
        }
        heading(panel, "画中画");
        let camera = gtk::CheckButton::with_label("显示摄像头");
        camera.set_active(self.project.show_camera);
        camera.set_sensitive(self.project.sources.iter().any(|s| s.camera.is_some()));
        let weak = h.clone();
        camera.connect_toggled(move |cam| {
            apply(&weak, |e| {
                e.edit(e.position, |p| {
                    p.show_camera = cam.is_active();
                    Ok(())
                })
            })
        });
        panel.add(&camera);
        panel.add(&label("在预览中拖动调整位置"));
        let grid = gtk::Grid::new();
        grid.set_column_homogeneous(true);
        grid.set_column_spacing(4);
        grid.set_row_spacing(4);
        for (i, name) in ["↖", "↑", "↗", "←", "·", "→", "↙", "↓", "↘"]
            .iter()
            .enumerate()
        {
            let (col, row) = (i as i32 % 3, i as i32 / 3);
            let place = button(h, name, move |e| {
                e.edit(e.position, |p| {
                    p.scene.camera_x = 0.04 + 0.46 * col as f64;
                    p.scene.camera_y = 0.04 + 0.46 * row as f64;
                    Ok(())
                })
            });
            grid.attach(&place, col, row, 1, 1);
        }
        panel.add(&grid);
        panel.add(&button(h, "编辑摄像头样式…", |e| {
            e.right_panel.show();
            let scroll = e.right_panel.vadjustment();
            scroll.set_value((scroll.upper() - scroll.page_size()).max(0.));
        }));
    }

    pub(super) fn scene_fields(&self) {
        self.preset_fields();
        let (p, side, h) = (&self.project, &self.inspector, &self.handle);
        let s = &p.scene;
        heading(side, "画布");
        self.scene_select(
            "比例",
            &s.aspect,
            &[
                ("original", "原始比例"),
                ("16:9", "16:9"),
                ("9:16", "9:16"),
                ("4:3", "4:3"),
                ("3:4", "3:4"),
                ("1:1", "1:1"),
                ("2.39:1", "2.39:1"),
                ("1:2.39", "1:2.39"),
            ],
            |p, v| p.scene.aspect = v,
        );
        side.add(&button(h, "自定义比例…", |e| {
            let initial = e.project.scene.aspect.clone();
            if let Some(aspect) = e.ask_name("输入画布比例，例如 21:9", &initial) {
                e.edit(e.position, |p| {
                    p.scene.aspect = aspect;
                    Ok(())
                });
            }
        }));
        self.scene_number("边距 (px)", p.padding as f64, (0., 1000., 2.), |p, v| {
            p.padding = v as u32
        });
        self.scene_number("圆角 (px)", s.corner_radius, (0., 500., 1.), |p, v| {
            p.scene.corner_radius = v
        });
        self.scene_number("阴影 (%)", s.shadow * 100., (0., 100., 1.), |p, v| {
            p.scene.shadow = v / 100.
        });
        self.scene_number("边框 (px)", s.border, (0., 60., 1.), |p, v| {
            p.scene.border = v
        });
        self.scene_color("边框颜色", &s.border_color, |p, v| {
            p.scene.border_color = v
        });
        heading(side, "主画面");
        self.scene_number(
            "缩放 (%)",
            s.content_scale * 100.,
            (10., 400., 5.),
            |p, v| p.scene.content_scale = v / 100.,
        );
        self.scene_number(
            "中心 X (%)",
            s.content_x * 100.,
            (0., 100., 1.),
            |p, v| p.scene.content_x = v / 100.,
        );
        self.scene_number(
            "中心 Y (%)",
            s.content_y * 100.,
            (0., 100., 1.),
            |p, v| p.scene.content_y = v / 100.,
        );
        let crop = gtk::Expander::new(Some("裁切 · Shift + 拖动选区"));
        let fields = gtk::Box::new(Vertical, 4);
        let rect: [gtk::SpinButton; 4] = std::array::from_fn(|i| {
            spin(
                &fields,
                ["左 (%)", "上 (%)", "宽 (%)", "高 (%)"][i],
                s.crop[i] * 100.,
                if i < 2 { 0. } else { 2. },
                if i < 2 { 98. } else { 100. },
                1.,
                2,
            )
        });
        let buttons = gtk::Box::new(Horizontal, 4);
        buttons.set_homogeneous(true);
        primary(h, &buttons, "应用裁切", move |e| {
            e.edit(e.position, |p| {
                p.scene.crop = rect.each_ref().map(|spin| spin.value() / 100.);
                Ok(())
            })
        });
        buttons.add(&button(h, "重置", |e| {
            e.edit(e.position, |p| {
                p.scene.crop = [0., 0., 1., 1.];
                p.scene.content_scale = 1.;
                p.scene.content_x = 0.5;
                p.scene.content_y = 0.5;
                Ok(())
            })
        }));
        fields.add(&buttons);
        crop.add(&fields);
        side.add(&crop);
        heading(side, "画面效果");
        let diagonal = gtk::CheckButton::with_label("斜向景深");
        diagonal.set_active(s.diagonal_focus);
        let weak = h.clone();
        diagonal.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.scene_change("斜向景深", |p| p.scene.diagonal_focus = b.is_active())
            })
        });
        side.add(&diagonal);
        self.scene_number("景深 (%)", s.depth * 100., (0., 100., 1.), |p, v| {
            p.scene.depth = v / 100.
        });
        self.scene_number("角度 (°)", s.focus_angle, (-90., 90., 1.), |p, v| {
            p.scene.focus_angle = v
        });
        let vignette = gtk::CheckButton::with_label("暗角");
        vignette.set_active(s.vignette_enabled);
        let weak = h.clone();
        vignette.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.scene_change("暗角", |p| p.scene.vignette_enabled = b.is_active())
            })
        });
        side.add(&vignette);
        self.scene_number(
            "暗角 (%)",
            s.vignette_strength * 100.,
            (0., 100., 1.),
            |p, v| p.scene.vignette_strength = v / 100.,
        );
        self.scene_select(
            "镜头质感",
            &s.texture,
            &[
                ("none", "无"),
                ("crt", "CRT"),
                ("vhs", "VHS"),
                ("fisheye", "鱼眼"),
                ("film", "胶片"),
                ("macro", "微距"),
                ("prism", "棱镜"),
            ],
            |p, v| p.scene.texture = v,
        );
        self.scene_number(
            "质感 (%)",
            s.texture_strength * 100.,
            (0., 100., 1.),
            |p, v| p.scene.texture_strength = v / 100.,
        );
        self.scene_number(
            "扫描线 (%)",
            s.scanline_strength * 100.,
            (0., 100., 1.),
            |p, v| p.scene.scanline_strength = v / 100.,
        );
        heading(side, "背景");
        self.scene_color("背景颜色", &p.background, |p, v| p.background = v);
        let images = gtk::Box::new(Horizontal, 5);
        images.add(&button(h, "选择背景图", |e| {
            if let Some(file) = e.pick("选择 PNG 或 JPEG 背景图", None) {
                e.edit(e.position, |p| p.set_background_image(&file));
            }
        }));
        let clear = button(h, "清除", |e| {
            e.edit(e.position, |p| {
                p.scene.background_image = None;
                Ok(())
            })
        });
        clear.set_sensitive(s.background_image.is_some());
        images.add(&clear);
        side.add(&images);
        self.scene_select(
            "背景图案",
            &s.pattern,
            &[
                ("none", "无"),
                ("gradient", "渐变"),
                ("grid", "网格"),
                ("dots", "圆点"),
                ("mesh", "等角网格"),
            ],
            |p, v| p.scene.pattern = v,
        );
        self.scene_color("图案颜色", &s.pattern_color, |p, v| {
            p.scene.pattern_color = v
        });
        self.scene_number(
            "强度 (%)",
            s.pattern_opacity * 100.,
            (0., 100., 1.),
            |p, v| p.scene.pattern_opacity = v / 100.,
        );
        self.scene_number(
            "图案缩放 (%)",
            s.pattern_scale * 100.,
            (25., 400., 5.),
            |p, v| p.scene.pattern_scale = v / 100.,
        );
        heading(side, "屏幕外框");
        self.scene_select(
            "外框",
            &s.frame,
            &[
                ("none", "无"),
                ("windowLight", "浅色窗口"),
                ("windowDark", "深色窗口"),
                ("browserLight", "浅色浏览器"),
                ("browserDark", "深色浏览器"),
                ("devicePhone", "手机"),
                ("deviceTablet", "平板"),
            ],
            |p, v| p.scene.frame = v,
        );
        self.scene_text("标题", &s.frame_title, |p, v| p.scene.frame_title = v);
        self.scene_text("网址", &s.frame_address, |p, v| p.scene.frame_address = v);
        self.scene_number(
            "外框 (%)",
            s.frame_scale * 100.,
            (50., 200., 5.),
            |p, v| p.scene.frame_scale = v / 100.,
        );
        heading(side, "摄像头");
        self.scene_select(
            "形状",
            &s.camera_shape,
            &[
                ("original", "原始比例"),
                ("circle", "圆形"),
                ("square", "方形"),
                ("horizontal", "横屏"),
                ("vertical", "竖屏"),
            ],
            |p, v| p.scene.camera_shape = v,
        );
        let mirror = gtk::CheckButton::with_label("水平镜像");
        mirror.set_active(s.camera_mirrored);
        let weak = h.clone();
        mirror.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.scene_change("镜像", |p| p.scene.camera_mirrored = b.is_active())
            })
        });
        side.add(&mirror);
        let full = gtk::CheckButton::with_label("全屏摄像头");
        full.set_active(s.camera_fullscreen);
        let weak = h.clone();
        full.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.scene_change("全屏摄像头", |p| {
                    p.scene.camera_fullscreen = b.is_active()
                })
            })
        });
        side.add(&full);
        self.scene_number(
            "宽度 (%)",
            s.camera_width * 100.,
            (1., 100., 1.),
            |p, v| p.scene.camera_width = v / 100.,
        );
        self.scene_number("水平 (%)", s.camera_x * 100., (0., 100., 1.), |p, v| {
            p.scene.camera_x = v / 100.
        });
        self.scene_number("垂直 (%)", s.camera_y * 100., (0., 100., 1.), |p, v| {
            p.scene.camera_y = v / 100.
        });
        self.scene_number(
            "镜头缩放 (%)",
            s.camera_content_scale * 100.,
            (100., 400., 5.),
            |p, v| p.scene.camera_content_scale = v / 100.,
        );
        self.scene_number(
            "取景 X (%)",
            s.camera_content_x * 100.,
            (0., 100., 1.),
            |p, v| p.scene.camera_content_x = v / 100.,
        );
        self.scene_number(
            "取景 Y (%)",
            s.camera_content_y * 100.,
            (0., 100., 1.),
            |p, v| p.scene.camera_content_y = v / 100.,
        );
        self.scene_number(
            "圆度 (%)",
            s.camera_roundness * 100.,
            (0., 100., 1.),
            |p, v| p.scene.camera_roundness = v / 100.,
        );
        self.scene_number("白框 (px)", s.camera_border, (0., 18., 1.), |p, v| {
            p.scene.camera_border = v
        });
        self.scene_number(
            "投影 (%)",
            s.camera_shadow * 100.,
            (0., 100., 1.),
            |p, v| p.scene.camera_shadow = v / 100.,
        );
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/CanvasInspectorTests.rs"]
mod tests;
