use super::*;
use crate::capture::{Capture, Recorder};
use std::{env, fs, process::Command, thread, time::Duration};
use x11rb::{protocol::xproto::PropMode, wrapper::ConnectionExt as _};

const CROP: Rect = (64, 56, 500, 302);
const MATTE: [u8; 3] = [32, 36, 44];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const YELLOW: [u8; 3] = [255, 255, 0];

fn color(bytes: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = ((y - CROP.1 as usize) * CROP.2 as usize + (x - CROP.0 as usize)) * 4;
    [bytes[i + 2], bytes[i + 1], bytes[i]]
}

fn snapshot(desktop: &mut Desktop) -> Fallible<Vec<u8>> {
    let mut data = Vec::new();
    desktop.frame(&mut data)?;
    assert_eq!(data.len(), CROP.2 as usize * CROP.3 as usize * 4);
    Ok(data)
}

fn window(conn: &RustConnection, parent: u32, rect: Rect, rgb: u32) -> Fallible<u32> {
    let id = conn.generate_id()?;
    conn.create_window(
        0,
        id,
        parent,
        rect.0 as i16,
        rect.1 as i16,
        rect.2 as u16,
        rect.3 as u16,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &xproto::CreateWindowAux::new().background_pixel(rgb),
    )?
    .check()?;
    conn.map_window(id)?.check()?;
    Ok(id)
}

fn property(
    conn: &RustConnection,
    w: u32,
    atom: u32,
    ty: AtomEnum,
    values: &[u32],
) -> Fallible<()> {
    conn.change_property32(PropMode::REPLACE, w, atom, ty, values)?
        .check()?;
    Ok(())
}

#[test]
fn filter_activation_preserves_unfiltered_and_isolated_sources() {
    let mut cfg = Capture::default();
    let args = |cfg: &Capture| {
        let (cmd, _) =
            crate::capture::command(cfg, std::path::Path::new("media"), Some(CROP), 0.).unwrap();
        cmd.get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert!(!cfg.surface_filter.enabled());
    assert!(args(&cfg).iter().any(|s| s == "x11grab"));
    cfg.surface_filter.hide_desktop = true;
    let filtered = args(&cfg);
    assert!(filtered.iter().any(|s| s == "rawvideo"));
    assert!(!filtered.iter().any(|s| s == "x11grab"));
    cfg.window = Some(77);
    assert_eq!(args(&cfg), filtered);
}

#[test]
fn private_x11_filter_respects_stacking_workspaces_and_recorded_pixels() -> Fallible<()> {
    if env::var_os("DOGSC_TEST_SURFACE_FILTER").is_none() {
        let home = tempfile::tempdir()?;
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 640x480x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", home.path())
            .env("XDG_RUNTIME_DIR", home.path())
            .env("DOGSC_TEST_SURFACE_FILTER", "1")
            .env("XDG_SESSION_TYPE", "x11")
            .env("PULSE_SERVER", "unix:/nonexistent")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .status()?;
        assert!(status.success(), "private Xvfb capture failed");
        return Ok(());
    }
    assert_eq!(crate::capture::desktop()?, (0, 0, 640, 480));
    let (conn, root) = display()?;
    let a = Atoms::new(&conn)?;
    let desktop = window(&conn, root, (0, 0, 640, 480), 0xff0000)?;
    let frame = window(&conn, root, (104, 84, 252, 152), 0x00aa00)?;
    let application = window(&conn, frame, (6, 6, 240, 140), 0x00ff00)?;
    let dock = window(&conn, root, (260, 170, 140, 160), 0xffff00)?;
    let popup = window(&conn, root, (290, 220, 50, 40), 0xff00ff)?;
    let bar = window(&conn, root, (170, 130, 50, 44), 0x0000ff)?;
    let foreign = window(&conn, root, (430, 120, 70, 70), 0xffffff)?;
    let minimized = window(&conn, root, (430, 220, 70, 50), 0xffffff)?;
    let unmapped = window(&conn, root, (430, 290, 70, 30), 0xffffff)?;
    conn.unmap_window(unmapped)?.check()?;
    property(&conn, desktop, a.kind, AtomEnum::ATOM, &[a.desktop])?;
    property(&conn, dock, a.kind, AtomEnum::ATOM, &[a.dock])?;
    property(&conn, root, a.current, AtomEnum::CARDINAL, &[2])?;
    property(
        &conn,
        root,
        a.stacking,
        AtomEnum::WINDOW,
        &[
            desktop,
            application,
            dock,
            popup,
            bar,
            foreign,
            minimized,
            unmapped,
        ],
    )?;
    property(&conn, foreign, a.workspace, AtomEnum::CARDINAL, &[7])?;
    property(&conn, minimized, a.state, AtomEnum::ATOM, &[a.hidden])?;
    let filter = CaptureSurfaceFilter {
        hide_desktop: true,
        hide_dock: true,
        recorder: Some(bar),
    };
    let mut desktop_only = Desktop::open(
        CROP,
        CaptureSurfaceFilter {
            hide_dock: false,
            ..filter
        },
    )?;
    let mut dock_only = Desktop::open(
        CROP,
        CaptureSurfaceFilter {
            hide_desktop: false,
            ..filter
        },
    )?;
    let mut both = Desktop::open(CROP, filter)?;
    let original = || -> Fallible<Vec<u8>> {
        Ok(conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                root,
                CROP.0 as i16,
                CROP.1 as i16,
                CROP.2 as u16,
                CROP.3 as u16,
                u32::MAX,
            )?
            .reply()?
            .data)
    };
    let before = original()?;
    assert_eq!(color(&before, 180, 144), [0, 0, 255]);
    let first = snapshot(&mut desktop_only)?;
    assert_eq!(color(&first, 86, 74), MATTE);
    assert_eq!(color(&first, 282, 184), YELLOW);
    let second = snapshot(&mut dock_only)?;
    assert_eq!(color(&second, 86, 74), RED);
    assert_eq!(color(&second, 282, 184), MATTE);
    assert_eq!(color(&second, 442, 301), RED);
    let filtered = snapshot(&mut both)?;
    for (x, y) in [
        (86, 74),
        (282, 184),
        (180, 144),
        (445, 134),
        (444, 231),
        (442, 301),
    ] {
        assert_eq!(color(&filtered, x, y), MATTE, "unexpected pixel at {x},{y}");
    }
    assert_eq!(color(&filtered, 146, 107), GREEN);
    assert_eq!(color(&filtered, 305, 232), [255, 0, 255]);
    assert_eq!(
        before,
        original()?,
        "the physical desktop must remain unchanged"
    );

    // A Shell panel without a separate dock window may still publish the
    // space it reserves. Only the current workspace's margin is excluded.
    conn.unmap_window(dock)?.check()?;
    property(
        &conn,
        root,
        a.workarea,
        AtomEnum::CARDINAL,
        &[0, 0, 640, 480, 0, 0, 640, 480, 130, 0, 510, 480],
    )?;
    let margins = snapshot(&mut dock_only)?;
    assert_eq!(color(&margins, 86, 74), MATTE);
    assert_eq!(color(&margins, 155, 74), RED);
    assert_eq!(color(&margins, 116, 110), GREEN);
    conn.map_window(dock)?.check()?;

    // A transparent gap in a shaped recorder is still visible on-screen.
    let shape = |width| -> Fallible<()> {
        use x11rb::protocol::shape::SO;
        conn.shape_rectangles(
            SO::SET,
            SK::BOUNDING,
            xproto::ClipOrdering::UNSORTED,
            bar,
            0,
            0,
            &[xproto::Rectangle {
                x: 0,
                y: 0,
                width,
                height: 44,
            }],
        )?
        .check()?;
        Ok(())
    };
    shape(22)?;
    let shaped = snapshot(&mut both)?;
    assert_eq!(color(&shaped, 180, 144), MATTE);
    assert_eq!(color(&shaped, 210, 144), GREEN);
    shape(50)?;

    // Configure, map/unmap, and EWMH changes must invalidate the old mask.
    conn.configure_window(bar, &xproto::ConfigureWindowAux::new().x(117).y(106))?
        .check()?;
    let moved = snapshot(&mut both)?;
    assert_eq!(color(&moved, 180, 144), GREEN);
    assert_eq!(color(&moved, 134, 117), MATTE);
    conn.unmap_window(bar)?.check()?;
    assert_eq!(color(&snapshot(&mut both)?, 134, 117), GREEN);
    conn.map_window(bar)?.check()?;
    assert_eq!(color(&snapshot(&mut both)?, 134, 117), MATTE);
    property(&conn, root, a.current, AtomEnum::CARDINAL, &[7])?;
    assert_eq!(color(&snapshot(&mut both)?, 445, 134), [255; 3]);
    property(&conn, root, a.current, AtomEnum::CARDINAL, &[2])?;
    property(&conn, foreign, a.workspace, AtomEnum::CARDINAL, &[u32::MAX])?;
    assert_eq!(color(&snapshot(&mut both)?, 445, 134), [255; 3]);
    property(&conn, foreign, a.workspace, AtomEnum::CARDINAL, &[7])?;
    let temp = tempfile::tempdir()?;
    for dir in ["events", "media", "recovery"] {
        fs::create_dir(temp.path().join(dir))?;
    }
    let config = Capture {
        rect: Some(CROP),
        surface_filter: filter,
        fps: 15,
        cursor: false,
        clicks: false,
        ..Default::default()
    };
    let mut recorder = Recorder::start(config, temp.path())?;
    thread::sleep(Duration::from_millis(750));
    assert!(recorder.running());
    recorder.stop()?;
    let frames = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(temp.path().join("media/screen-0001.mov"))
        .args([
            "-pix_fmt", "bgr0", "-threads", "1", "-f", "rawvideo", "pipe:1",
        ])
        .output()?;
    assert!(
        frames.status.success(),
        "{}",
        String::from_utf8_lossy(&frames.stderr)
    );
    let frame_len = CROP.2 as usize * CROP.3 as usize * 4;
    assert!(frames.stdout.len() >= frame_len * 2);
    for data in frames.stdout.chunks_exact(frame_len) {
        for (x, y, expected) in [
            (86, 74, MATTE),
            (282, 184, MATTE),
            (134, 117, MATTE),
            (180, 144, GREEN),
            (445, 134, MATTE),
            (305, 232, [255, 0, 255]),
        ] {
            let rgb = color(data, x, y);
            assert!(
                rgb.into_iter()
                    .zip(expected)
                    .all(|(v, e)| v.abs_diff(e) < 12),
                "capture {x},{y}: {rgb:?}, expected {expected:?}"
            );
        }
    }
    Ok(())
}
