//! The screen motion lane keeps perspective and rotations independent of
//! source-space camera zoom and all final-canvas overlays.
use super::*;
use crate::scene::ScreenMotion;

fn suggested(p: &Project, at: f64) -> Result<ScreenMotion> {
    let duration = p.duration();
    let start = at.min((duration - 0.1).max(0.));
    let next = p
        .screen_motions
        .iter()
        .filter(|m| m.start >= start)
        .map(|m| m.start)
        .fold(duration, f64::min);
    let span = (next - start).min(3.);
    if span < 0.05
        || p.screen_motions
            .iter()
            .any(|m| m.start <= start && start < m.end + m.return_duration)
    {
        return Err("此处已有 3D 运镜，请先移动播放头或选择已有片段。".into());
    }
    let transition = (span * 0.2).min(0.5);
    Ok(ScreenMotion {
        start,
        end: start + span - transition,
        lead_in: transition,
        return_duration: transition,
        x: 0.5,
        y: 0.5,
        scale: (p.scene.content_scale * 1.22).min(4.),
        rotation_x: -7.5,
        rotation_y: 11.,
        rotation_z: 2.2,
        perspective: 0.5,
        slow_push: false,
    })
}

impl Editor {
    pub(super) fn add_motion(&mut self) {
        let shot = match suggested(&self.project, self.position) {
            Ok(shot) => shot,
            Err(error) => {
                self.note(&error);
                return;
            }
        };
        let start = shot.start;
        let at = (shot.start + shot.lead_in + shot.end) * 0.5;
        let index = self
            .project
            .screen_motions
            .partition_point(|m| m.start < start);
        let before = self.project.clone();
        self.edit(at, |p| {
            p.screen_motions.insert(index, shot);
            Ok(())
        });
        if !Rc::ptr_eq(&before, &self.project) {
            self.tab(Tab::Motion, Some(index));
        }
    }

    fn motion_field(
        &self,
        index: usize,
        title: &'static str,
        value: f64,
        limits: (f64, f64),
        update: fn(&mut ScreenMotion, f64),
    ) {
        let ctrl = spin(&self.inspector, title, value, limits.0, limits.1, 0.5, 1);
        let weak = self.handle.clone();
        ctrl.connect_value_changed(move |ctrl| {
            apply(&weak, |e| {
                e.scene_change(title, |p| {
                    update(&mut p.screen_motions[index], ctrl.value())
                });
            })
        });
    }

    pub(super) fn motion_fields(&self) {
        let (panel, side, h) = (&self.panel, &self.inspector, &self.handle);
        heading(panel, "3D 运镜");
        panel.add(&button(h, "＋  在播放头添加", Self::add_motion));
        for (i, m) in self.project.screen_motions.iter().enumerate() {
            let at = (m.start + m.lead_in + m.end) * 0.5;
            self.list_item(
                &format!(
                    "{}   {:.1}×   {:.1}°",
                    clock(m.start),
                    m.scale,
                    m.rotation_y
                ),
                self.selected == Some(i),
                move |e| {
                    e.seek(at, false);
                    e.tab(Tab::Motion, Some(i));
                },
            );
        }
        heading(side, "3D 运镜");
        let Some(i) = self.selected else {
            side.add(&label("在左侧选择或添加运镜片段"));
            return;
        };
        let shot = &self.project.screen_motions[i];
        let push = gtk::CheckButton::with_label("缓慢推进");
        push.set_active(shot.slow_push);
        let weak = h.clone();
        push.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.scene_change("缓慢推进", |p| {
                    p.screen_motions[i].slow_push = b.is_active()
                })
            })
        });
        side.add(&push);
        self.motion_field(i, "中心 X (%)", shot.x * 100., (0., 100.), |m, v| {
            m.x = v / 100.
        });
        self.motion_field(i, "中心 Y (%)", shot.y * 100., (0., 100.), |m, v| {
            m.y = v / 100.
        });
        self.motion_field(i, "缩放 (%)", shot.scale * 100., (10., 400.), |m, v| {
            m.scale = v / 100.
        });
        self.motion_field(i, "俯仰 (°)", shot.rotation_x, (-75., 75.), |m, v| {
            m.rotation_x = v
        });
        self.motion_field(i, "偏转 (°)", shot.rotation_y, (-75., 75.), |m, v| {
            m.rotation_y = v
        });
        self.motion_field(i, "旋转 (°)", shot.rotation_z, (-180., 180.), |m, v| {
            m.rotation_z = v
        });
        self.motion_field(
            i,
            "透视 (%)",
            shot.perspective * 100.,
            (0., 100.),
            |m, v| m.perspective = v / 100.,
        );
        heading(side, "时长");
        let total = self.project.duration();
        let start = spin(side, "开始 (秒)", shot.start, 0., total, 0.1, 3);
        let end = spin(side, "结束 (秒)", shot.end, 0., total, 0.1, 3);
        let lead = spin(side, "进入 (秒)", shot.lead_in, 0., total, 0.05, 3);
        let ret = spin(side, "回落 (秒)", shot.return_duration, 0., total, 0.05, 3);
        primary(h, side, "应用时长", move |e| {
            let mut updated = e.project.screen_motions[i].clone();
            updated.start = start.value();
            updated.end = end.value();
            updated.lead_in = lead.value();
            updated.return_duration = ret.value();
            let at = (updated.start + updated.end + updated.lead_in) * 0.5;
            let before = e.project.clone();
            let mut index = i;
            e.edit(at, |p| {
                p.screen_motions.remove(i);
                index = p
                    .screen_motions
                    .partition_point(|m| m.start < updated.start);
                p.screen_motions.insert(index, updated);
                Ok(())
            });
            if !Rc::ptr_eq(&before, &e.project) {
                e.tab(Tab::Motion, Some(index));
            }
        });
        side.add(&button(h, "删除 3D 运镜", Self::delete));
    }
}
