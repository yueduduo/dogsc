use super::*;
impl Project {
    pub fn srt(&self) -> String {
        self.srt_with_secondary(true)
    }

    pub fn srt_with_secondary(&self, show: bool) -> String {
        fn stamp(t: f64) -> String {
            let ms = (t * 1000.).round() as u64;
            format!(
                "{:02}:{:02}:{:02},{:03}",
                ms / 3600000,
                ms / 60000 % 60,
                ms / 1000 % 60,
                ms % 1000
            )
        }
        let mut cues: Vec<_> = self.cues.iter().collect();
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        cues.iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "{}\n{} --> {}\n{}\n\n",
                    i + 1,
                    stamp(c.start),
                    stamp(c.end),
                    if show {
                        &c.text
                    } else {
                        c.text.lines().next().unwrap_or("")
                    }
                )
            })
            .collect()
    }

    pub fn import_srt(&mut self, path: &Path) -> Result<()> {
        let pattern = regex::Regex::new(r"^(\d+):([0-5]\d):([0-5]\d)[,.](\d{3})$").unwrap();
        let seconds = |s: &str| -> Result<f64> {
            let cap = pattern
                .captures(s.trim())
                .ok_or_else(|| format!("SRT 时间无效 · {s}"))?;
            let n = |i: usize| {
                cap[i]
                    .parse::<u32>()
                    .map(f64::from)
                    .map_err(|e| e.to_string())
            };
            Ok(3600. * n(1)? + 60. * n(2)? + n(3)? + n(4)? / 1000.)
        };
        let text = fs::read_to_string(path)
            .map_err(|e| e.to_string())?
            .replace("\r\n", "\n");
        let mut cues = vec![];
        let duration = self.duration();
        for block in regex::Regex::new(r"\n[ \t]*\n+")
            .unwrap()
            .split(text.trim_start_matches('\u{feff}').trim())
        {
            let mut lines = block.lines();
            let mut line = lines.next().ok_or("字幕为空")?;
            if line.trim().parse::<usize>().is_ok() {
                line = lines.next().ok_or("缺少字幕时间")?;
            }
            let (a, b) = line.split_once("-->").ok_or("SRT 时间格式无效")?;
            let (start, end) = (seconds(a)?, seconds(b)?);
            let text = lines.collect::<Vec<_>>().join("\n");
            if end <= start || text.trim().is_empty() {
                return Err(format!("字幕无效 · {line}"));
            }
            if start < duration {
                cues.push(Cue {
                    start,
                    end: end.min(duration),
                    text,
                });
            }
        }
        if cues.is_empty() {
            return Err("没有位于成片范围内的字幕".into());
        }
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.cues = cues;
        Ok(())
    }
}
