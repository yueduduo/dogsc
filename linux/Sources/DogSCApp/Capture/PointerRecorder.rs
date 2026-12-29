//! Only in-bounds samples and left/right clicks are persisted. The RECORD
//! subscription excludes the keyboard. Movement works without X11 RECORD.
use super::*;
use serde_json::json;
use std::sync::{mpsc, Arc, Mutex};
use x11rb::{
    protocol::{
        record::{self, ConnectionExt as _},
        xfixes::ConnectionExt as _,
        xproto::ButtonPressEvent,
    },
    x11_utils::TryParse,
};

#[derive(Clone)]
struct Journal {
    file: Arc<Mutex<File>>,
    started: Instant,
    rect: Rect,
    window: Option<u32>,
}

impl Journal {
    fn point(&self, conn: &RustConnection, root: u32, x: i16, y: i16) -> Option<(f64, f64)> {
        if let Some(id) = self.window {
            return window::point(conn, root, id, x, y, self.rect)
                .ok()
                .flatten();
        }
        let (left, top, w, h) = self.rect;
        let x = f64::from(i32::from(x) - left) / f64::from(w);
        let y = f64::from(i32::from(y) - top) / f64::from(h);
        ((0.0..1.).contains(&x) && (0.0..1.).contains(&y)).then_some((x, y))
    }

    fn record(&self, kind: &str, (x, y): (f64, f64), cursor: Option<&str>) -> Fallible<f64> {
        let mut file = self.file.lock().map_err(|_| "鼠标记录线程中断")?;
        let time = self.started.elapsed().as_secs_f64();
        let mut data = json!({"time":time,"location":{"x":x,"y":y},"kind":kind,"modifiers":[]});
        if let Some(cursor) = cursor {
            data["cursorAssetID"] = cursor.into();
        }
        writeln!(file, "{data}")?;
        Ok(time)
    }
}

struct Buttons {
    control: RustConnection,
    context: u32,
    worker: thread::JoinHandle<Fallible<Vec<Click>>>,
}

impl Buttons {
    fn start(journal: Journal) -> Fallible<Self> {
        let (control, _) = display()?;
        let (stream, _) = display()?;
        let (lookup, root) = display()?;
        let context = control.generate_id()?;
        let range = record::Range {
            device_events: record::Range8 {
                first: xproto::BUTTON_PRESS_EVENT,
                last: xproto::BUTTON_PRESS_EVENT,
            },
            ..Default::default()
        };
        control
            .record_create_context(context, 0, &[record::CS::ALL_CLIENTS.into()], &[range])?
            .check()?;
        let (ready, rx) = mpsc::channel();
        let worker = thread::spawn(move || -> Fallible<Vec<Click>> {
            let mut clicks = vec![];
            for reply in stream.record_enable_context(context)? {
                let reply = reply?;
                if reply.category == 4 {
                    ready.send(())?
                }
                if reply.category != 0 || reply.client_swapped {
                    continue;
                }
                for bytes in reply.data.as_chunks::<32>().0 {
                    let (event, _) = ButtonPressEvent::try_parse(bytes)?;
                    let kind = match event.detail {
                        1 => "leftClick",
                        3 => "rightClick",
                        _ => continue,
                    };
                    if let Some((x, y)) = journal.point(&lookup, root, event.root_x, event.root_y) {
                        let time = journal.record(kind, (x, y), None)?;
                        clicks.push((time, x, y));
                    }
                }
            }
            Ok(clicks)
        });
        rx.recv_timeout(Duration::from_secs(2))?;
        Ok(Self {
            control,
            context,
            worker,
        })
    }

    fn stop(self) -> Fallible<Vec<Click>> {
        self.control.record_disable_context(self.context)?.check()?;
        self.worker.join().map_err(|_| "鼠标点击记录线程意外退出")?
    }
}

fn role(name: &[u8]) -> &'static str {
    match name {
        b"hand1" | b"hand2" | b"pointer" | b"pointing_hand" => "system.pointing-hand",
        b"text" | b"xterm" | b"vertical-text" => "system.ibeam",
        b"crosshair" | b"cross" | b"tcross" => "system.crosshair",
        b"not-allowed" | b"forbidden" | b"no-drop" => "system.not-allowed",
        b"grab" | b"openhand" => "system.open-hand",
        b"grabbing" | b"closedhand" => "system.closed-hand",
        _ => "system.arrow",
    }
}

struct Movement {
    stop: mpsc::Sender<()>,
    worker: thread::JoinHandle<Fallible<()>>,
}

impl Movement {
    fn start(journal: Journal) -> Fallible<Self> {
        let (conn, root) = display()?;
        let shapes = conn
            .xfixes_query_version(4, 0)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|v| v.major_version >= 2);
        let (stop, rx) = mpsc::channel();
        let worker = thread::spawn(move || -> Fallible<()> {
            let mut previous = None;
            loop {
                let location = conn.query_pointer(root)?.reply()?;
                let next = journal
                    .point(&conn, root, location.root_x, location.root_y)
                    .map(|point| {
                        let asset = if shapes {
                            conn.xfixes_get_cursor_image_and_name()
                                .ok()
                                .and_then(|c| c.reply().ok())
                                .map(|r| role(&r.name))
                                .unwrap_or("system.arrow")
                        } else {
                            "system.arrow"
                        };
                        (point, asset)
                    });
                if next != previous {
                    if let Some((point, asset)) = next {
                        journal.record("move", point, Some(asset))?;
                    } else if let Some((last, _)) = previous {
                        // Disappearance retains only the last in-bounds point.
                        journal.record("move", last, Some("system.hidden"))?;
                    }
                    previous = next;
                }
                if !matches!(
                    rx.recv_timeout(Duration::from_micros(16667)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
            Ok(())
        });
        Ok(Self { stop, worker })
    }
    fn stop(self) -> Fallible<()> {
        let _ = self.stop.send(());
        self.worker.join().map_err(|_| "鼠标轨迹线程意外退出")?
    }
}

pub(super) struct Pointer {
    pub(super) file: Arc<Mutex<File>>,
    buttons: Option<Buttons>,
    movement: Option<Movement>,
}

impl Pointer {
    pub(super) fn start(
        rect: Rect,
        config: &Capture,
        path: &Path,
        started: Instant,
    ) -> Fallible<Self> {
        let journal = Journal {
            file: Arc::new(Mutex::new(File::create_new(path)?)),
            started,
            rect,
            window: config.window,
        };
        let file = journal.file.clone();
        let movement = config
            .cursor
            .then(|| Movement::start(journal.clone()))
            .transpose()?;
        let buttons = config.clicks.then(|| Buttons::start(journal)).transpose()?;
        Ok(Self {
            file,
            buttons,
            movement,
        })
    }
    pub(super) fn stop(self) -> Fallible<Vec<Click>> {
        let movement = self.movement.map(Movement::stop).transpose();
        let buttons = self.buttons.map(Buttons::stop).transpose();
        movement?;
        Ok(buttons?.unwrap_or_default())
    }
}
