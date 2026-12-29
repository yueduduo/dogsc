use super::*;
use crate::localization::text as tr;
use std::sync::LazyLock;

const SOURCE: &str = "https://github.com/laogou717/dogsc";
const FEEDBACK: &str = "https://github.com/laogou717/dogsc/issues";
const RELEASES: &str = "https://github.com/laogou717/dogsc/releases";
const GUIDE: &str = "https://laogou717.github.io/dogsc/guide.html";
const VERSION: &str = env!("CARGO_PKG_VERSION");

impl SettingsView {
    pub(super) fn about_page(&self, cx: &Context<Self>) -> Div {
        if self.general.support {
            return self.support_sheet(cx);
        }
        let p = palette(self.dark);
        let open = |id, label, url: &'static str| {
            self.button(id, label, cx, move |_, _, cx| cx.open_url(url))
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(16.))
                    .py(px(14.))
                    .child(glyph("dog-mark", 68., p.text))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("DogSC"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(p.muted))
                                    .child(format!("{} {VERSION} · Ubuntu / GPUI", tr("版本"))),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child("© 2026 神烦老狗 · MIT"),
                            ),
                    ),
            )
            .child(self.group("").child(self.row(
                "更新记录",
                "上游版本信息，Linux 版需手动更新",
                open("about-releases", "查看", RELEASES),
            )))
            .child(
                self.group("")
                    .child(self.row(
                        "反馈问题",
                        "在 GitHub 上提交",
                        open("about-feedback", "打开", FEEDBACK),
                    ))
                    .child(self.row(
                        "源代码",
                        "在 GitHub 上查看",
                        open("about-source", "打开", SOURCE),
                    ))
                    .child(self.row(
                        "首次使用引导",
                        "查看上游使用指南",
                        open("about-guide", "打开", GUIDE),
                    ))
                    .child(self.row(
                        "请作者喝杯咖啡",
                        "免费开源 · 自愿支持",
                        self.button("about-support", "赞赏…", cx, |view, _, _| {
                            view.general.support = true
                        }),
                    )),
            )
    }
    fn support_sheet(&self, cx: &Context<Self>) -> Div {
        static PHOTO: LazyLock<Arc<Image>> = LazyLock::new(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Jpeg,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../Resources/Support/AppreciationCode.jpg"
                ))
                .to_vec(),
            ))
        });
        let p = palette(self.dark);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .pt(px(14.))
            .child(
                div()
                    .flex()
                    .w(px(332.))
                    .items_center()
                    .gap(px(10.))
                    .child(glyph("export-donate", 20., p.blue))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr("请我喝杯咖啡")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child(tr("免费开源 · 自愿支持")),
                            ),
                    )
                    .child(
                        self.button("about-support-close", "关闭", cx, |view, _, _| {
                            view.general.support = false
                        }),
                    ),
            )
            .child(
                img(PHOTO.clone())
                    .size(px(332.))
                    .object_fit(ObjectFit::Contain),
            )
    }
}
