use super::*;
use crate::export::prepared::{settings as prefs, Action, Usage, Vault};

#[derive(Default)]
pub(super) struct State {
    package: Option<PathBuf>,
    usage: Option<Usage>,
    menu: bool,
    pending: Option<u32>,
    failed: bool,
    request: u64,
    busy: Option<Action>,
    version: u64,
    watching: bool,
}

fn size(bytes: u64) -> String {
    match bytes {
        0 => "0 MB".into(),
        1..=999 => format!("{bytes} B"),
        1000..=999999 => format!("{:.1} KB", bytes as f64 / 1e3),
        1000000..=999999999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

fn requires_confirmation(used: Option<u64>, current: u32, next: u32) -> bool {
    prefs::bytes(next) < prefs::bytes(current) && used.is_none_or(|v| v > prefs::bytes(next))
}

impl SettingsView {
    pub(super) fn init_cache(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.cache.menu = false;
        self.cache.pending = None;
        self.cache_refresh(Action::Maintain, cx);
        if self.cache.watching {
            return;
        }
        self.cache.watching = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            if this
                .update(cx, |s, cx| {
                    if s.cache.busy.is_none()
                        && (s.cache.package != s.current_package
                            || s.cache.version != prefs::usage_version())
                    {
                        s.cache_refresh(Action::Inspect, cx);
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
    }

    fn cache_refresh(&mut self, action: Action, cx: &mut Context<Self>) {
        if action == Action::Clear
            && (self.cache.package != self.current_package || self.cache.busy.is_some())
        {
            return;
        }
        if self.cache.package != self.current_package {
            self.cache.usage = None;
            self.cache.pending = None;
            self.cache.package.clone_from(&self.current_package);
        }
        self.cache.request += 1;
        let request = self.cache.request;
        let package = self.current_package.clone();
        self.cache.busy = Some(action);
        self.cache.version = prefs::usage_version();
        cx.spawn(async move |this, cx| {
            let target = package.clone();
            let result = cx
                .background_executor()
                .spawn(async move { Vault::automatic().manage(target.as_deref(), action) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.cache.request != request {
                    return;
                }
                s.cache.busy = None;
                if s.current_package != package {
                    s.cache_refresh(Action::Inspect, cx);
                    return;
                }
                s.cache.failed = result.is_err();
                s.cache.usage = result.ok();
                if action == Action::Clear {
                    s.status = match s.cache.usage {
                        None => "暂时无法管理缓存",
                        Some(value) if value.protected > 0 => "已保留正在导出的项目缓存",
                        Some(_) => "缓存清理完成",
                    }
                    .into();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cache_cap(&mut self, gb: u32, confirmed: bool, cx: &mut Context<Self>) {
        self.cache.menu = false;
        self.cache.pending = None;
        if self.current_package != self.cache.package {
            self.cache_refresh(Action::Inspect, cx);
            return;
        }
        if !confirmed
            && self.cache.package.is_some()
            && requires_confirmation(self.cache.usage.map(|u| u.current), prefs::limit(), gb)
        {
            self.cache.pending = Some(gb);
            self.scroll[Section::Editor as usize].scroll_to_bottom();
            return;
        }
        if let Err(e) = prefs::set_limit(gb) {
            self.status = format!("无法保存缓存设置 · {e}");
            return;
        }
        self.cache_refresh(Action::Maintain, cx);
    }

    pub(super) fn cache_settings(&self, cx: &Context<Self>) -> Div {
        let state = &self.cache;
        let gb = prefs::limit();
        let mut detail = if gb == 0 {
            format!("自动上限 {} GB", prefs::AUTO_GB)
        } else {
            "所有项目共用".into()
        };
        if let Some(free) = state.usage.and_then(|u| u.free) {
            detail += &format!(" · 磁盘可用 {}", size(free));
        }
        let cap = if gb == 0 {
            "自动 ▾".into()
        } else {
            format!("{gb} GB ▾")
        };
        let busy = state.busy.is_some();
        let mut group = self
            .group("导出缓存")
            .child(self.row(
                "后台预渲染",
                "关闭项目后保留，删除项目时清理",
                self.toggle("cache-idle", prefs::enabled(), cx, |s, _, _| {
                    if let Err(e) = prefs::set_enabled(!prefs::enabled()) {
                        s.status = format!("无法保存缓存设置 · {e}");
                    }
                }),
            ))
            .child(self.row(
                "缓存上限",
                &detail,
                self.button("cache-limit", &cap, cx, |s, _, _| {
                    if s.cache.busy.is_none() {
                        s.cache.menu = !s.cache.menu;
                        if s.cache.menu {
                            s.scroll[Section::Editor as usize].scroll_to_bottom();
                        }
                        s.cache.pending = None;
                    }
                }),
            ));
        if state.menu {
            let c = palette(self.dark);
            let mut menu = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .p(px(6.))
                .rounded(px(8.))
                .bg(rgb(c.well));
            for (row, values) in prefs::LIMITS.chunks(5).enumerate() {
                let mut choices = div().flex().gap(px(3.));
                for &v in values {
                    let title = if v == 0 {
                        "自动".to_string()
                    } else {
                        format!("{v} GB")
                    };
                    choices = choices.child(
                        div()
                            .id(("cache-limit-option", v as usize))
                            .flex()
                            .flex_1()
                            .h(px(26.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .rounded(px(5.))
                            .text_color(rgb(if gb == v { 0xffffff } else { c.text }))
                            .when(gb == v, |d| d.bg(rgb(c.blue)))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.cache_cap(v, false, cx);
                                cx.notify();
                            }))
                            .child(title),
                    );
                }
                menu = menu.child(choices.id(("cache-limits", row)));
            }
            group = group.child(menu).child(self.row(
                "自定义上限",
                "请输入 1 至 65536 的整数",
                self.action_link("cache-custom", "自定义…", cx, |s, w, cx| {
                    let gb = prefs::limit();
                    let start = if gb == 0 { prefs::AUTO_GB } else { gb };
                    let origin = s.current_package.clone();
                    s.prompt(
                        "缓存上限（GB）",
                        &start.to_string(),
                        w,
                        cx,
                        move |s, value, _, cx| {
                            if s.current_package != origin {
                                s.cache_refresh(Action::Inspect, cx);
                            } else if let Some(gb) = prefs::custom(&value) {
                                s.cache_cap(gb, false, cx);
                            } else {
                                s.status = "请输入 1 至 65536 的整数".into();
                            }
                            cx.notify();
                        },
                    );
                }),
            ));
        }
        if let Some(gb) = state.pending {
            group=group.child(self.note("调低缓存上限？当前项目的部分缓存可能被清理，下次需要重新渲染。项目和素材会保留。"))
                .child(div().flex().justify_end().gap(px(8.)).child(self.button("cancel-reduction","取消",cx,|s,_,_|s.cache.pending=None))
                    .child(self.button("reduce-limit","调低上限",cx,move|s,_,cx|s.cache_cap(gb,true,cx))));
        }
        let detail = match state.usage {
            _ if state.failed => "暂时无法管理缓存".into(),
            None => "所有项目共用".into(),
            Some(v) if state.package.is_some() => format!(
                "当前项目 {} · 其他项目 {}",
                size(v.current),
                size(v.total - v.current)
            ),
            Some(v) => format!("所有项目共用，已用 {}", size(v.total)),
        };
        let can_clear = !busy
            && state.pending.is_none()
            && !state.menu
            && state
                .usage
                .is_some_and(|u| u.total > u.current + u.protected);
        let clear = if state.busy == Some(Action::Clear) {
            "正在清理"
        } else if state.package.is_some() {
            "清理其他项目"
        } else {
            "清空缓存"
        };
        group = group.child(
            self.row(
                "缓存占用",
                &detail,
                div()
                    .opacity(if can_clear { 1. } else { 0.45 })
                    .child(self.button("cache-clear", clear, cx, move |s, _, cx| {
                        if can_clear {
                            s.cache_refresh(Action::Clear, cx);
                        }
                    })),
            ),
        );
        if let Some(usage) = state.usage.filter(|v| v.protected > 0) {
            group = group
                .child(self.note(format!("正在导出的项目保留 {} 缓存", size(usage.protected))));
        }
        group
    }
}
