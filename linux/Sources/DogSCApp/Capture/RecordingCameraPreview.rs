//! Use one V4L2 input. An anonymous, full-duplex socket carries the optional
//! XComposite input towards FFmpeg and a small BGRA preview back to the UI.
//! A single replaceable frame bounds memory even if the GPUI window stalls.
use super::Capture;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Default)]
pub(super) struct Frames(Arc<Mutex<Option<Vec<u8>>>>);

pub(super) struct Input(UnixStream);
impl Write for Input {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Write);
    }
}

impl Frames {
    pub(super) fn connect(
        &self,
        config: &Capture,
        cmd: &mut Command,
    ) -> io::Result<(Stdio, Option<Input>)> {
        let (mut server, child) = UnixStream::pair()?;
        let input = if config.window.is_some() {
            Some(Input(server.try_clone()?))
        } else {
            None
        };
        let target = self.clone();
        thread::Builder::new()
            .name("camera-preview".into())
            .spawn(move || {
                let mut frame = vec![0; 320 * 180 * 4];
                while server.read_exact(&mut frame).is_ok() {
                    if let Ok(mut pending) = target.0.lock() {
                        frame = pending
                            .replace(frame)
                            .unwrap_or_else(|| vec![0; 320 * 180 * 4]);
                    } else {
                        break;
                    }
                }
            })?;
        let mirror = if config.camera_mirror { "hflip," } else { "" };
        let beauty = config.beauty.filter();
        let separator = if beauty.is_empty() { "" } else { "," };
        let filter=format!("fps=12,scale=320:180:force_original_aspect_ratio=decrease,{mirror}{beauty}{separator}format=bgra,pad=320:180:(ow-iw)/2:(oh-ih)/2:color=black@0");
        cmd.args([
            "-map",
            if config.camera_only { "0:v:0" } else { "1:v:0" },
            "-vf",
            &filter,
            "-threads",
            "1",
            "-c:v",
            "rawvideo",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        Ok((Stdio::from(OwnedFd::from(child)), input))
    }
    pub(super) fn take(&self) -> Option<Vec<u8>> {
        self.0.lock().ok()?.take()
    }
}
