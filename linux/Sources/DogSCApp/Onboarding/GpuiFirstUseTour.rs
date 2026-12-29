//! Optional recorder walkthrough. Starting the app always shows the strip.
use super::*;

pub(super) const LAST: usize = 3;
pub(super) fn page(index: usize) -> Page {
    if index > LAST {
        Page::Setup
    } else {
        Page::Tour(index)
    }
}

impl Recorder {
    pub(super) fn walkthrough(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(self.dark);
        let (icon,title,copy)=match index{
            0=>("dog-mark","选择录制范围","点左侧的来源按钮，在屏幕、窗口和区域之间切换。打开你需要的麦克风、摄像头或系统声音，点击蓝色录制按钮，再选定录制目标。"),
            1=>("record","录错了也能接着讲","按 Ctrl + Alt + M 标记需要重剪的位置。暂停后继续录制会生成新片段。按 Ctrl + Alt + S 停止，回看后可以保留项目、再录一段或进入剪辑台。"),
            2=>("scissors","剪掉重复的部分","空格键控制播放，左右方向键逐帧检查。在重复内容的起点和终点各按一次 S，选中中间的片段后按 D 删除。Ctrl + Z 可以撤销。"),
            _=>("export","保留工程，导出成片","按 Ctrl + E 打开导出面板。分享前请检查画面和音轨。保留工程目录和其中的原始录制，稍后还能从录制条继续剪辑。")
        };
        let display = if index == 0 {
            match capture::desktop() {
                Ok((_, _, w, h)) => format!("Xorg 桌面   {w} × {h}"),
                Err(e) => e,
            }
        } else {
            format!("DogSC    {} / {}", index + 1, LAST + 1)
        };
        self.card(490.)
            .h(px(304.))
            .p(px(22.))
            .items_center()
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(secondary(display, colors))
                    .child(
                        self.button("skip", "返回录制条", Tap::Go(Page::Setup), cx)
                            .w(px(44.))
                            .child("跳过"),
                    ),
            )
            .child(glyph(icon, 44., colors.blue))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(px(21.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(10.))
                    .px(px(9.))
                    .text_center()
                    .text_color(rgb(colors.muted))
                    .line_height(px(21.))
                    .child(copy),
            )
            .child(spacer())
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(row().gap(px(6.)).children((0..=LAST).map(|i| {
                        self.button(("step", i), "查看这一步", Tap::Go(Page::Tour(i)), cx)
                            .w(px(if i == index { 18. } else { 7. }))
                            .h(px(7.))
                            .rounded_full()
                            .bg(rgb(if i == index { colors.blue } else { colors.line }))
                    })))
                    .child(spacer())
                    .when(index > 0, |v| {
                        v.child(
                            self.button("back", "上一步", Tap::Go(page(index - 1)), cx)
                                .w(px(74.))
                                .child("上一步"),
                        )
                    })
                    .child(
                        self.button("next", "继续", Tap::Go(page(index + 1)), cx)
                            .w(px(90.))
                            .bg(rgb(colors.blue))
                            .text_color(rgb(colors.panel))
                            .child(if index == LAST {
                                "开始使用"
                            } else {
                                "下一步"
                            }),
                    ),
            )
            .into_any_element()
    }
}
