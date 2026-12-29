//! An idle worker holds a project snapshot only. Editing invalidates the
//! current request immediately, without joining a decoder on the UI thread.
use super::*;
use crate::export::prepared::{self, Pass, Span, Task, Vault};

fn preference() -> PathBuf {
    glib::user_config_dir().join("dogsc/prepare-video-when-idle")
}

static ENABLED: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(std::fs::read(preference()).as_deref().ok() != Some(b"0")));

enum Event {
    Ready(Span),
    Progress(f64),
    Done(crate::project::Result<()>),
}

pub(super) struct Worker {
    stop: Arc<AtomicBool>,
    updates: mpsc::Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Worker {
    fn launch(
        p: Project,
        settings: VideoSettings,
        inspect: bool,
        vault: Vault,
    ) -> std::io::Result<Self> {
        let (tx, updates) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let thread = std::thread::Builder::new()
            .name("dogsc-prepare".into())
            .spawn(move || {
                let pass = Pass {
                    task: if inspect {
                        Task::Inspect
                    } else {
                        Task::Prepare
                    },
                    vault: Some(&vault),
                    covered: &|span| {
                        let _ = tx.send(Event::Ready(span));
                    },
                };
                let result = pass.run(
                    &p,
                    &settings.options(),
                    None,
                    &|fraction| {
                        let _ = tx.send(Event::Progress(fraction));
                    },
                    &cancel,
                );
                let _ = tx.send(Event::Done(result));
            })?;
        Ok(Self {
            stop,
            updates,
            thread: Some(thread),
        })
    }
}

#[derive(Default)]
pub(super) struct Preparation {
    revision: String,
    settings: VideoSettings,
    inspect: bool,
    paused: bool,
    last_activity: Option<Instant>,
    worker: Option<Worker>,
    complete: bool,
    error: Option<String>,
    pub(super) coverage: Vec<Span>,
    pub(super) rendered: f64,
}

impl Preparation {
    pub(super) fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    pub(super) fn toggle(&mut self) -> std::io::Result<()> {
        let enabled = !Self::enabled();
        let file = preference();
        let dir = file
            .parent()
            .ok_or_else(|| std::io::Error::other("缺少配置目录"))?;
        std::fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        std::fs::write(tmp.path(), if enabled { b"1" } else { b"0" })?;
        tmp.persist(&file)?;
        ENABLED.store(enabled, Ordering::Relaxed);
        self.interrupt();
        self.revision.clear();
        Ok(())
    }

    fn interrupt(&mut self) {
        if let Some(worker) = self.worker.as_ref() {
            worker.stop.store(true, Ordering::Relaxed);
        }
        self.last_activity = Some(Instant::now());
        self.rendered = 0.;
    }

    pub(super) fn take_worker(&mut self) -> Option<Worker> {
        self.interrupt();
        self.revision.clear();
        self.worker.take()
    }

    fn poll(&mut self) {
        let Some(worker) = &self.worker else { return };
        let result = loop {
            match worker.updates.try_recv() {
                Ok(Event::Ready(span)) => {
                    if !worker.stop.load(Ordering::Relaxed) {
                        self.coverage.push(span);
                    }
                }
                Ok(Event::Progress(fraction)) => {
                    if !self.inspect && !worker.stop.load(Ordering::Relaxed) {
                        self.rendered = fraction;
                    }
                }
                Ok(Event::Done(result)) => break result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => break Err("后台预渲染意外停止".into()),
            }
        };
        if !worker.stop.load(Ordering::Relaxed) {
            self.complete = true;
            self.error = result.err();
        }
        self.rendered = 0.;
        self.worker = None;
    }

    pub(super) fn tick(
        &mut self,
        p: &Project,
        revision: &str,
        draft: Option<VideoSettings>,
        busy: bool,
    ) {
        self.poll();
        let settings = draft.unwrap_or(p.export_settings);
        let inspect = settings != p.export_settings;
        if self.revision != revision || self.settings != settings || self.inspect != inspect {
            self.interrupt();
            self.revision = revision.into();
            self.settings = settings;
            self.inspect = inspect;
            self.complete = false;
            self.error = None;
            self.coverage.clear();
        }
        self.paused = busy;
        if !Self::enabled() || busy {
            self.interrupt();
            return;
        }
        if self.complete || self.worker.is_some() {
            return;
        }
        let idle = Duration::from_millis(if inspect { 150 } else { 1400 });
        if self
            .last_activity
            .is_some_and(|instant| instant.elapsed() < idle)
        {
            return;
        }
        if !prepared::eligible(p, &settings.options()) {
            self.complete = true;
            return;
        }
        self.coverage.clear();
        match Worker::launch(p.clone(), settings, inspect, Vault::automatic()) {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => {
                self.complete = true;
                self.error = Some(e.to_string());
            }
        }
    }

    pub(super) fn percent(&self, duration: f64) -> u32 {
        let ready = self.coverage.iter().map(|s| s.end - s.start).sum::<f64>();
        ((ready / duration * 100. + 1e-6).floor() as u32).min(100)
    }

    pub(super) fn status(&self, duration: f64) -> String {
        if !Self::enabled() {
            return "已关闭，保留已有缓存".into();
        }
        if duration < 10. {
            return "不足 10 秒，按常规导出".into();
        }
        let percent = self.percent(duration);
        if let Some(error) = self.error.as_ref() {
            return if error.contains("磁盘空间") {
                "磁盘空间不足，已暂停"
            } else {
                "本次按常规导出"
            }
            .into();
        }
        if self.inspect {
            return if !self.complete {
                "正在检查缓存…".into()
            } else if percent == 0 {
                "这组参数暂无缓存".into()
            } else {
                format!("应用后可复用 {percent}%")
            };
        }
        if percent == 100 {
            return "已准备 100% 的画面".into();
        }
        if self.paused {
            return format!("暂停中 · 已准备 {percent}%");
        }
        if self.worker.is_some() {
            let count = (duration * f64::from(self.settings.frame_rate)).round();
            return format!("渲染中 · {:.0} / {:.0} 帧", count * self.rendered, count);
        }
        if percent > 0 {
            format!("已准备 {percent}%")
        } else {
            "空闲时自动准备".into()
        }
    }
}
