//! Decode *every* video frame with FFmpeg. Preserve presentation timestamps
//! (even when the B-frames are stored out of order) for frame-accurate review.
//! Build with rustc --edition=2021 -O Tools/ReviewFrames.rs -o /tmp/review-frames
use std::{
    env,
    fs::File,
    io::{self, BufWriter, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

const WIDTH: usize = 960;
const HEIGHT: usize = 540;
const COLS: usize = 16;
const ROWS: usize = 12;
const CELL: usize = WIDTH / COLS * (HEIGHT / ROWS);
const LUMA: usize = WIDTH * HEIGHT;
const FRAME: usize = LUMA * 3 / 2;

fn timestamps(path: &Path) -> io::Result<Vec<u64>> {
    let output = Command::new("ffprobe")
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
        .arg(path)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("ffprobe failed"));
    }
    let mut pts = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|s| {
            s.split(',')
                .next()
                .unwrap_or("")
                .parse::<f64>()
                .map(|v| (v * 1_000_000.).round() as u64)
                .map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    pts.sort_unstable();
    if pts.is_empty() || pts.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(io::Error::other("Missing or duplicate video timestamps"));
    }
    Ok(pts)
}

#[derive(Debug, Default)]
struct Delta {
    mean: f64,
    luma_pct: f64,
    peak_pct: f64,
    col: usize,
    row: usize,
    chroma: f64,
}

fn compare(before: &[u8], after: &[u8]) -> Delta {
    let mut cells = [0u32; COLS * ROWS];
    let mut sum = 0u32;
    for (row, (a, b)) in before[..LUMA]
        .chunks_exact(WIDTH)
        .zip(after[..LUMA].chunks_exact(WIDTH))
        .enumerate()
    {
        let offset = row / (HEIGHT / ROWS) * COLS;
        for (x, (a, b)) in a
            .chunks_exact(WIDTH / COLS)
            .zip(b.chunks_exact(WIDTH / COLS))
            .enumerate()
        {
            let mut changed = 0u32;
            let mut absolute = 0u32;
            for (&u, &v) in a.iter().zip(b) {
                let d = u.abs_diff(v);
                absolute += u32::from(d);
                changed += u32::from(d >= 12);
            }
            sum += absolute;
            cells[offset + x] += changed;
        }
    }
    let chroma = before[LUMA..]
        .iter()
        .zip(&after[LUMA..])
        .map(|(&a, &b)| u32::from(a.abs_diff(b)))
        .sum::<u32>();
    let (&max, id) = cells.iter().zip(0..).max_by_key(|(v, _)| **v).unwrap();
    Delta {
        mean: sum as f64 / LUMA as f64,
        luma_pct: 100. * cells.iter().sum::<u32>() as f64 / LUMA as f64,
        peak_pct: 100. * max as f64 / CELL as f64,
        col: id % COLS,
        row: id / COLS,
        chroma: chroma as f64 / (FRAME - LUMA) as f64,
    }
}

fn main() -> io::Result<()> {
    let path = env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::other("expected path to a local MP4"))?;
    let path = Path::new(&path).canonicalize()?;
    let pts = timestamps(&path)?;
    eprintln!("{} presentation times", pts.len());
    let mut decoder = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-xerror",
            "-threads",
            "6",
            "-filter_threads",
            "2",
            "-i",
        ])
        .arg(&path)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-map",
            "0:v:0",
            "-vsync",
            "0",
            "-vf",
            "scale=960:540:flags=fast_bilinear,format=yuv420p",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut data = decoder.stdout.take().unwrap();
    let mut csv = BufWriter::new(File::create("frames.csv.part")?);
    let mut table = BufWriter::new(File::create("frames.js.part")?);
    writeln!(csv,"frame,pts_seconds,mean_luma_delta,luma_changed_percent,peak_tile_percent,tile_column,tile_row,mean_chroma_delta")?;
    writeln!(table, "const frames=[")?;
    let mut first = vec![0u8; FRAME];
    let mut second = vec![0u8; FRAME];
    for (n, &us) in pts.iter().enumerate() {
        data.read_exact(&mut second)?;
        let d = if n == 0 {
            Delta::default()
        } else {
            compare(&first, &second)
        };
        writeln!(
            csv,
            "{n},{}.{:06},{:.5},{:.5},{:.3},{},{},{:.5}",
            us / 1_000_000,
            us % 1_000_000,
            d.mean,
            d.luma_pct,
            d.peak_pct,
            d.col,
            d.row,
            d.chroma
        )?;
        writeln!(
            table,
            "[{us},{:.3},{:.2},{:.2},{},{},{:.3}],",
            d.mean, d.luma_pct, d.peak_pct, d.col, d.row, d.chroma
        )?;
        std::mem::swap(&mut first, &mut second);
        if n % 1800 == 0 {
            eprintln!("frame {n}: {:.2}s", us as f64 / 1e6);
            csv.flush()?;
        }
    }
    if data.read(&mut first[..1])? != 0 || !decoder.wait()?.success() {
        return Err(io::Error::other(
            "Mismatch between packets and decoded frames",
        ));
    }
    writeln!(table, "];")?;
    csv.flush()?;
    table.flush()?;
    std::fs::rename("frames.csv.part", "frames.csv")?;
    std::fs::rename("frames.js.part", "frames.js")?;
    eprintln!("Verified all {} frames", pts.len());
    Ok(())
}

#[test]
fn local_motion_on_tile_boundary_and_chroma_only_change() {
    let before = vec![100u8; FRAME];
    let mut after = before.clone();
    after[LUMA..].fill(170);
    let d = compare(&before, &after);
    assert_eq!(d.chroma, 70.);
    assert_eq!(d.peak_pct, 0.);
    for row in 45..90 {
        after[row * WIDTH + 120..row * WIDTH + 180].fill(220);
    }
    let d = compare(&before, &after);
    assert_eq!((d.col, d.row), (2, 1));
    assert_eq!(d.peak_pct, 100.);
    assert_eq!(d.mean, 120. / 192.);
}
