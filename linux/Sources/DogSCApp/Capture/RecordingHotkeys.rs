//! Passive X11 grabs, scoped to the active recording. No keyboard event subscription.
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ConnectionExt, GrabMode, ModMask},
        Event,
    },
    rust_connection::RustConnection,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Hotkey {
    Stop,
    Mark,
}

pub struct Hotkeys {
    connection: RustConnection,
    stop: u8,
    mark: u8,
    release: Option<(u8, u32)>,
}

impl Hotkeys {
    /// Dropping the dedicated connection releases both grabs, including if
    /// only part of the registration succeeded.
    pub fn new() -> Result<Self, String> {
        let (connection, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let setup = connection.setup();
        let root = setup.roots[screen].root;
        let mapping = connection
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        let keycode = |sym: u8| {
            mapping
                .keysyms
                .chunks(mapping.keysyms_per_keycode as usize)
                .position(|row| row.first() == Some(&u32::from(sym)))
                .map(|index| setup.min_keycode + index as u8)
                .ok_or_else(|| format!("当前键盘布局没有 {} 键。", char::from(sym)))
        };
        let stop = keycode(b's')?;
        let mark = keycode(b'm')?;
        for (key, label) in [(stop, 'S'), (mark, 'M')] {
            // Caps Lock and Num Lock are independent modifiers under Xorg.
            for lock in [
                ModMask::default(),
                ModMask::LOCK,
                ModMask::M2,
                ModMask::LOCK | ModMask::M2,
            ] {
                connection
                    .grab_key(
                        false,
                        root,
                        ModMask::CONTROL | ModMask::M1 | lock,
                        key,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )
                    .map_err(|e| e.to_string())?
                    .check()
                    .map_err(|_| format!("Ctrl+Alt+{label} 已被其他应用占用。"))?;
            }
        }
        Ok(Self {
            connection,
            stop,
            mark,
            release: None,
        })
    }

    pub fn poll(&mut self) -> Vec<Hotkey> {
        let mut actions = Vec::new();
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            match event {
                Event::KeyRelease(e) if e.detail == self.stop || e.detail == self.mark => {
                    self.release = Some((e.detail, e.time));
                }
                // X11 autorepeat pairs a release and press with the same timestamp.
                Event::KeyPress(e) if self.release != Some((e.detail, e.time)) => {
                    if e.detail == self.stop {
                        actions.push(Hotkey::Stop);
                    } else if e.detail == self.mark {
                        actions.push(Hotkey::Mark);
                    }
                }
                _ => {}
            }
        }
        actions
    }
}
