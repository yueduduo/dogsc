use super::{capture, InputMeter};
use std::{
    env,
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[test]
fn meter_silence_speech_and_release() {
    for invalid in [f64::NAN, f64::NEG_INFINITY, -55., -52.] {
        assert_eq!(capture::microphone_level(invalid), 0.);
    }
    let speech = capture::microphone_level(-26.);
    assert!((speech - 0.5f64.powf(0.62)).abs() < 1e-6);
    let mut meter = InputMeter::default();
    assert!(!meter.monitoring());
    assert!(meter.select(Some("missing")).is_err());
    assert!(meter.update(0.8));
    assert!(meter.update(0.));
    assert!((meter.value - 0.8 * 0.72).abs() < 1e-5);
    for _ in 0..24 {
        meter.update(0.);
    }
    assert_eq!(meter.value, 0.);
    assert!(!meter.update(0.001));
}

#[test]
fn meter_private_pulse_switch_and_disconnect() {
    const PROBE: &str = "DOGSC_TEST_INPUT_METER";
    let Some(home) = env::var_os(PROBE) else {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        assert!(Command::new(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env(PROBE, path)
            .env("HOME", path)
            .env("XDG_RUNTIME_DIR", path)
            .env("XDG_CONFIG_HOME", path)
            .env("XDG_CACHE_HOME", path)
            .env("PULSE_RUNTIME_PATH", path.join("pulse"))
            .env("PULSE_STATE_PATH", path.join("state"))
            .env("PULSE_SERVER", format!("unix:{}/socket", path.display()))
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .status()
            .unwrap()
            .success());
        return;
    };
    let path = std::path::Path::new(&home);
    assert_eq!(
        env::var("PULSE_SERVER").unwrap(),
        format!("unix:{}/socket", path.display())
    );
    assert!(!path.join("socket").exists());
    struct Server(std::process::Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _server = Server(
        Command::new("pulseaudio")
            .args([
                "--daemonize=no",
                "--log-level=error",
                "--use-pid-file=no",
                "--exit-idle-time=-1",
                "-n",
                "-L",
                &format!(
                    "module-native-protocol-unix socket={}/socket auth-anonymous=1",
                    path.display()
                ),
                "-L",
                "module-null-sink sink_name=private_test rate=48000",
                "-L",
                "module-sine sink=private_test frequency=551",
            ])
            .spawn()
            .unwrap(),
    );
    #[track_caller]
    fn until(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !done() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for private audio"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
    fn ctl(args: &[&str]) -> String {
        let output = Command::new("pactl").args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{:?} {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
    until(|| {
        capture::audio_sources()
            .1
            .contains(&"private_test.monitor".into())
    });
    let mut m = InputMeter::default();
    m.open();
    until(|| m.refresh(Instant::now(), None).unwrap());
    assert!(m.devices().is_empty());
    assert!(m.preferred().is_none());
    assert!(m.select(Some("private_test.monitor")).is_err());
    let create = |name: &str| {
        ctl(&[
            "load-module",
            "module-remap-source",
            &format!("source_name={name}"),
            "master=private_test.monitor",
        ])
    };
    create("signal");
    let muted = create("quiet");
    ctl(&["set-source-mute", "quiet", "1"]);
    m.open();
    until(|| m.refresh(Instant::now(), None).unwrap());
    assert_eq!(m.devices(), ["signal", "quiet"]);
    assert!(!m.monitoring(), "enumeration must not open a microphone");
    let outputs = || {
        ctl(&["list", "short", "source-outputs"])
            .lines()
            .filter(|line| line.contains("protocol-native.c"))
            .count()
    };
    let idle = outputs();
    m.select(Some("signal")).unwrap();
    until(|| {
        m.tick(Instant::now(), true).unwrap();
        m.value > 0.08
    });
    assert_eq!(outputs(), idle + 1);
    assert!(m.samples.last().unwrap() > &0.08);
    m.select(Some("quiet")).unwrap();
    assert_eq!(m.value, 0.);
    assert!(m.samples.iter().all(|v| *v == 0.));
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(50));
        m.tick(Instant::now(), true).unwrap();
    }
    assert_eq!(outputs(), idle + 1);
    assert_eq!(m.value, 0.);
    m.select(None).unwrap();
    until(|| outputs() == idle);
    m.select(Some("quiet")).unwrap();
    ctl(&["unload-module", &muted]);
    m.open();
    until(|| m.refresh(Instant::now(), Some("quiet")).is_err());
    assert!(!m.monitoring());
    assert_eq!(m.devices(), ["signal"]);
    m.select(Some("signal")).unwrap();
    m.dismiss();
    until(|| outputs() == idle);
}
