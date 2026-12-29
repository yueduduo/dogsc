//! Build an offline review page. Source video and generated frame tables stay
//! in the ignored dist directory. All annotations in docs/video use the 30 fps
//! edition's zero-based frame numbers. The browser steps the 60 fps edition.
use serde_json::json;
use std::{fs, path::Path, process::Command};
type Mark = (usize, String, String, String);
fn marks() -> Vec<Mark> {
    let mut out = Vec::new();
    for i in 0..6 {
        let file = format!("docs/video/{i:02}.json");
        let group: Vec<Mark> = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!(group[0].0, i * 3600);
        for (n, name, state, linux) in &group {
            assert!(
                *n < (i + 1) * 3600
                    && *n < 19994
                    && !name.is_empty()
                    && !state.is_empty()
                    && !linux.is_empty()
            );
        }
        out.extend(group);
    }
    assert!(out.windows(2).all(|w| w[0].0 < w[1].0));
    out
}
fn nearest(times: &[u64], us: u64) -> usize {
    let hi = times.partition_point(|&v| v < us).min(times.len() - 1);
    let lo = hi.saturating_sub(1);
    if us.abs_diff(times[lo]) <= us.abs_diff(times[hi]) {
        lo
    } else {
        hi
    }
}
fn main() {
    let root = Path::new("dist/reference");
    let times: Vec<u64> = fs::read_to_string(root.join("frames.csv"))
        .unwrap()
        .lines()
        .skip(1)
        .enumerate()
        .map(|(i, l)| {
            let mut fields = l.split(',');
            assert_eq!(i, fields.next().unwrap().parse::<usize>().unwrap());
            fields.next().unwrap().replace('.', "").parse().unwrap()
        })
        .collect();
    assert_eq!(times.len(), 39987);
    let original = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(root.join("BV1xA2KztE8r.mp4"))
        .output()
        .unwrap();
    assert!(original.status.success());
    let mut stamp: Vec<u64> = String::from_utf8(original.stdout)
        .unwrap()
        .lines()
        .map(|line| line.replace('.', "").parse().unwrap())
        .collect();
    stamp.sort_unstable();
    assert_eq!(stamp.len(), 19994);
    let mut table = Vec::new();
    let mut md="# DogSC 画面索引\n\n视频为 [神烦老狗的 DogSC 演示](https://www.bilibili.com/video/BV1xA2KztE8r/)。\n\n帧号从 0 开始。先在 30 帧版辨认页面，再按播放时间映射到 60 帧版的最近帧。标注位置用于定位演示，转场首帧和标签所述动作可能相差几帧。差异列是本次移植期间的检查记录，部分功能已在后续修改。\n\n| 时间 | 高清帧 | 页面 | 可见变化 | Linux 对照 |\n|---|---:|---|---|---|\n".to_string();
    for (n, title, detail, linux) in marks() {
        let hd = nearest(&times, stamp[n]);
        let ms = times[hd] / 1000;
        let stamp = format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000);
        md.push_str(&format!("|{stamp}|{hd}|{title}|{detail}|{linux}|\n"));
        table.push(json!([hd, title, detail, linux, n]));
    }
    assert!(table
        .windows(2)
        .all(|w| w[0][0].as_u64() < w[1][0].as_u64()));
    println!("{} entries, {} frames", table.len(), times.len());
    fs::write(
        root.join("pages.js"),
        format!(
            "const entries = {};\n",
            serde_json::to_string(&table).unwrap()
        ),
    )
    .unwrap();
    fs::write(
        root.join("pages.json"),
        serde_json::to_string_pretty(&table).unwrap(),
    )
    .unwrap();
    fs::write(root.join("pages.md"), md).unwrap();
    for file in ["index.html", "comparisons.js"] {
        fs::copy(Path::new("docs/video").join(file), root.join(file)).unwrap();
    }
}
#[test]
fn chapters_are_ordered_and_nonempty() {
    assert!(!marks().is_empty());
}
#[test]
fn pts_match_uses_closest_frame_and_respects_last_frame() {
    let pts = [0, 16688, 33313, 50000];
    for (t, expected) in [(0, 0), (20900, 1), (30000, 2), (50000, 3), (81000, 3)] {
        assert_eq!(nearest(&pts, t), expected);
    }
}
