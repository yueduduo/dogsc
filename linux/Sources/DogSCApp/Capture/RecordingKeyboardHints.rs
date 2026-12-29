//! The active DogSC editor can send semantic actions to its own recording.
//! No system-wide input hook, key codes, text or selection data enter this API.
use super::{Session, Take};
use crate::{
    capture::{Capture, Rect},
    keyboard::Activity,
};
use std::{
    fs::File,
    io::Write,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(super) struct Journal {
    file: Option<Arc<Mutex<File>>>,
    failed: bool,
}

fn records_editor(config: &Capture, bounds: Rect, focused: impl FnOnce(u32) -> bool) -> bool {
    if config.camera_only || bounds.2 == 0 || bounds.3 == 0 {
        return false;
    }
    if let Some(target) = config.window {
        return focused(target);
    }
    let Some((x, y, width, height)) = config.rect else {
        return true;
    };
    let (left, top, w, h) = bounds;
    let overlaps = |a: i32, b: u32, c: i32, d: u32| {
        a < c.saturating_add_unsigned(d) && c < a.saturating_add_unsigned(b)
    };
    overlaps(x, width, left, w) && overlaps(y, height, top, h)
}

impl Session {
    pub(crate) fn with_keyboard(mut self, enabled: bool) -> Self {
        self.keyboard_hints = enabled && !self.config.camera_only;
        self
    }

    pub(crate) fn editor_activity(
        &mut self,
        action: Activity,
        bounds: Rect,
        focused: impl FnOnce(u32) -> bool,
    ) {
        let Some(take) = &mut self.active else { return };
        if !self.keyboard_hints
            || take.keyboard.failed
            || !records_editor(&self.config, bounds, focused)
        {
            return;
        }
        if let Err(err) = take.write_hint(action) {
            take.keyboard.failed = true;
            eprintln!("录制继续，无法写入键盘提示 · {err}");
        }
    }
}

impl Take {
    fn write_hint(&mut self, action: Activity) -> std::io::Result<()> {
        let file = match &self.keyboard.file {
            Some(file) => file,
            None => self
                .keyboard
                .file
                .insert(match self.recorder.pointer_journal() {
                    Some(file) => file,
                    None => Arc::new(Mutex::new(File::create_new(
                        self.root.join("events/pointer.jsonl"),
                    )?)),
                }),
        };
        // Serialize under the same lock and clock as pointer samples, including
        // when recovering a partial take or starting another one after pause.
        let mut file = file
            .lock()
            .map_err(|_| std::io::Error::other("事件文件不可用"))?;
        let row = serde_json::json!({"time":self.recorder.elapsed(),"location":{"x":0.5,"y":0.5},
            "kind":"move","modifiers":[],"keyboardActivity":action});
        writeln!(file, "{row}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_include_the_recorded_editor() {
        let editor = (200, 100, 1600, 900);
        let mut config = Capture {
            rect: Some((0, 0, 200, 200)),
            ..Default::default()
        };
        assert!(!records_editor(&config, editor, |_| unreachable!()));
        config.rect = Some((0, 0, 201, 200));
        assert!(records_editor(&config, editor, |_| unreachable!()));
        config.window = Some(9);
        assert!(!records_editor(&config, editor, |target| target == 7));
        assert!(records_editor(&config, editor, |target| target == 9));
        config.camera_only = true;
        assert!(!records_editor(&config, editor, |_| unreachable!()));
    }
}
