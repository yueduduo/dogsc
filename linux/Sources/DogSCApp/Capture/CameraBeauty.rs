//! The preview and camera encoder use the same FFmpeg 4.2 filters. This
//! basic version estimates skin from chroma. It has no face detector.
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beauty {
    pub smoothing: f64,
    pub whitening: f64,
}

impl Beauty {
    pub(super) const PRESET: Self = Self {
        smoothing: 0.25,
        whitening: 0.1,
    };
    pub(crate) fn validate(self) -> Result<(), String> {
        if [self.smoothing, self.whitening]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
        {
            Ok(())
        } else {
            Err("磨皮与美白强度必须在 0 到 1 之间。".into())
        }
    }
    pub(super) fn enabled(self) -> bool {
        self.smoothing > 0. || self.whitening > 0.
    }

    pub(crate) fn filter(self) -> String {
        if !self.enabled() {
            return String::new();
        }
        // Preserve high-contrast details with a luma threshold. Fade the
        // lift towards the blacks and highlights to avoid clipping.
        let mut chain = vec![];
        if self.smoothing > 0. {
            chain.push(format!(
                "smartblur=lr=1.8:ls={:.5}:lt=12:cr=1.2:cs={:.5}:ct=8",
                self.smoothing * 0.88,
                self.smoothing * 0.35
            ));
        }
        if self.whitening > 0. {
            chain.push(format!(
                "lut=y='val+max(0,min(1,(val-28)/50))*(235-val)*{:.5}'",
                self.whitening * 0.175
            ));
        }
        format!(
            "format=yuv420p,split=2[base][fx];\
                 [base]chromakey=color=0x806994:yuv=1:similarity=0.034:blend=0.046[mask];\
                 [fx]{}[clear];[clear][mask]overlay=shortest=1",
            chain.join(",")
        )
    }
}

const FRAME: usize = 480 * 270 * 3;

// No camera device is opened by this helper. The existing GStreamer preview
// supplies RGB frames. Both queues are bounded so slow devices cannot build
// up an increasing delay. Closing the dialog terminates the child immediately.
pub(super) struct PreviewFilter {
    pub settings: Beauty,
    child: Child,
    input: SyncSender<Vec<u8>>,
    output: Receiver<Vec<u8>>,
}

impl PreviewFilter {
    pub fn new(settings: Beauty) -> Result<Self, String> {
        settings.validate()?;
        let mut child = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgb24",
                "-video_size",
                "480x270",
                "-framerate",
                "25",
                "-i",
                "pipe:0",
                "-filter_threads",
                "1",
                "-vf",
                &settings.filter(),
                "-an",
                "-c:v",
                "rawvideo",
                "-threads",
                "1",
                "-pix_fmt",
                "rgb24",
                "-f",
                "rawvideo",
                "-flush_packets",
                "1",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动美颜预览 · {e}"))?;
        let mut writer = child.stdin.take().unwrap();
        let mut reader = child.stdout.take().unwrap();
        let (input, rx) = mpsc::sync_channel::<Vec<u8>>(1);
        let (tx, output) = mpsc::sync_channel(1);
        thread::spawn(move || {
            while let Ok(data) = rx.recv() {
                if writer.write_all(&data).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || loop {
            let mut data = vec![0; FRAME];
            if reader.read_exact(&mut data).is_err() || tx.send(data).is_err() {
                break;
            }
        });
        Ok(Self {
            settings,
            child,
            input,
            output,
        })
    }

    pub fn apply(&self, data: Vec<u8>) -> Result<Option<Vec<u8>>, String> {
        if data.len() != FRAME {
            return Err("摄像头的预览帧尺寸异常。".into());
        }
        let _ = self.input.try_send(data);
        match self.output.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                Err("美颜预览中断，请检查 FFmpeg 的 smartblur 和 chromakey 滤镜。".into())
            }
        }
    }
}

impl Drop for PreviewFilter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn preview_filters_tinted_texture_and_preserves_edges() {
        assert!(Beauty::default().filter().is_empty());
        let mut rgb = vec![0; FRAME];
        for (i, pixel) in rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let x = i % 480;
            *pixel = if x >= 240 {
                [30, 110, 230]
            } else if x < 24 {
                [8, 8, 8]
            } else if (x + i / 480) % 2 == 0 {
                [207, 156, 133]
            } else {
                [195, 144, 121]
            };
        }
        let render = |settings: Beauty| {
            let filter = PreviewFilter::new(settings).unwrap();
            let now = Instant::now();
            loop {
                if let Some(data) = filter.apply(rgb.clone()).unwrap() {
                    break data;
                }
                assert!(now.elapsed() < Duration::from_secs(4));
                thread::sleep(Duration::from_millis(18));
            }
        };
        let smooth = render(Beauty {
            smoothing: 1.,
            whitening: 0.,
        });
        let light = render(Beauty {
            smoothing: 0.,
            whitening: 1.,
        });
        let i = (480 * 125 + 100) * 3;
        assert!(smooth[i].abs_diff(smooth[i + 3]) < rgb[i].abs_diff(rgb[i + 3]));
        assert!(light[i] > rgb[i] + 3 && light[i + 1] > rgb[i + 1] + 5);
        for x in [12, 400] {
            let edge = (480 * 125 + x) * 3;
            for channel in edge..edge + 3 {
                assert!(light[channel].abs_diff(rgb[channel]) < 6);
            }
        }
    }
}
