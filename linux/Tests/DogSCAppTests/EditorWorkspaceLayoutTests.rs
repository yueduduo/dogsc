use super::*;
use std::process::Command;
use x11rb::protocol::xproto::PropMode;
use x11rb::wrapper::ConnectionExt as _;

// Use real monitor and dock properties in a disposable root window.
#[test]
fn randr_shared_edge_secondary_output_and_panel_insets() {
    const CHILD: &str = "DOGSC_LAYOUT_X11_CHILD";
    if std::env::var_os(CHILD).is_none() {
        assert!(Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 3200x1080x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .env(CHILD, "1")
            .status()
            .unwrap()
            .success());
        return;
    }
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    for monitor in [
        ["A", "1920/520x1080/295+0+0", "screen"],
        ["B", "1280/350x1024/280+1920+0", "none"],
    ] {
        let output = Command::new("xrandr")
            .arg("--setmonitor")
            .args(monitor)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let set = |name: &[u8], data: &[u32]| {
        let atom = conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        conn.change_property32(PropMode::REPLACE, root, atom, AtomEnum::CARDINAL, data)
            .unwrap()
            .check()
            .unwrap();
    };
    set(b"_NET_CURRENT_DESKTOP", &[1]);
    set(b"_NET_WORKAREA", &[0, 0, 3200, 1080, 60, 30, 3140, 1020]);
    for scale in [1., 1.25, 1.5, 2.] {
        let p = |x, y| point(px(x / scale), px(y / scale));
        let root_bounds = Bounds::new(p(0., 0.), size(px(3200. / scale), px(1080. / scale)));
        let selected = |x| work_area(&conn, root, root_bounds, Some(p(x, 225.)), scale);
        let left = selected(1919.);
        let right = selected(1920.);
        assert_eq!(left.origin, p(60., 30.));
        assert_eq!(left.bottom_right(), p(1920., 1050.));
        assert_eq!(right.origin, p(1920., 30.));
        assert_eq!(right.bottom_right(), p(3200., 1024.));
        assert_eq!(for_strip(root_bounds, p(2200., 125.), scale), right);
    }
}
