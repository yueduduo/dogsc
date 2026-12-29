use super::*;

fn sample() -> (tempfile::TempDir, Vault, PathBuf, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault {
        root: temp.path().join("vault"),
        limit: 1000,
        reserve: 0,
        session: None,
    };
    let first = temp.path().join("当前项目");
    let second = temp.path().join("备用项目");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let file = temp.path().join("picture.mov");
    fs::write(&file, b"1234567890").unwrap();
    (temp, vault, first, second, file)
}
fn save(v: &Vault, name: &str, src: &Path) -> bool {
    v.write(&name.repeat(64), src, &AtomicBool::new(false))
        .is_some()
}
fn hit(v: &Vault, name: &str) -> bool {
    v.read(&name.repeat(64), None, &AtomicBool::new(false))
}

#[test]
fn cache_controls_custom_limits_follow_native_numeric_rules() {
    assert_eq!(settings::LIMITS, [0, 1, 2, 4, 8, 16, 32, 64, 128, 256]);
    assert_eq!(settings::bytes(0), 32_000_000_000);
    assert_eq!(settings::bytes(u32::MAX), settings::bytes(0));
    assert_eq!(settings::bytes(65536), 65_536_000_000_000);
    assert_eq!(settings::custom("\n 00042 "), Some(42));
    assert_eq!(settings::custom("65536"), Some(65536));
    for invalid in [
        "",
        "0",
        "-1",
        "+1",
        "1.0",
        "2 GB",
        "65537",
        "２",
        "1 2",
        "00000000000000000",
    ] {
        assert_eq!(settings::custom(invalid), None);
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("isolated/limit");
    settings::save(&file, b"1").unwrap();
    settings::save(&file, b"12345").unwrap();
    assert_eq!(fs::read(file).unwrap(), b"12345");
}

#[test]
fn cache_controls_breakdown_clear_other_and_block_stale_background_republish() {
    let (_tmp, vault, first, second, file) = sample();
    let a = vault.session(&first, false).unwrap();
    let b = vault.session(&second, false).unwrap();
    assert!(save(&a, "a", &file) && save(&b, "b", &file));
    let summary = vault.manage(Some(&first), Action::Inspect).unwrap();
    assert_eq!(
        (summary.current, summary.total, summary.protected),
        (10, 20, 0)
    );
    assert!(summary.free.is_some());
    let after = vault.manage(Some(&first), Action::Clear).unwrap();
    assert_eq!((after.current, after.total), (10, 10));
    assert!(hit(&a, "a") && !hit(&b, "b"));
    assert!(save(&a, "c", &file));
    assert!(!save(&b, "b", &file));
    let fresh = vault.session(&second, false).unwrap();
    assert!(save(&fresh, "b", &file));
    assert_eq!(vault.manage(None, Action::Clear).unwrap().total, 0);
    assert!(!save(&a, "a", &file) && !save(&fresh, "b", &file));
}

#[test]
fn cache_controls_protect_active_delivery_from_cleanup_and_reduction() {
    let (_tmp, mut vault, first, second, file) = sample();
    let a = vault.session(&first, false).unwrap();
    let b = vault.session(&second, false).unwrap();
    assert!(save(&a, "a", &file) && save(&b, "b", &file));
    let live = vault.session(&second, true).unwrap();
    let summary = vault.manage(Some(&first), Action::Inspect).unwrap();
    assert_eq!(
        (summary.total, summary.current, summary.protected),
        (20, 10, 10)
    );
    let after = vault.manage(None, Action::Clear).unwrap();
    assert_eq!((after.total, after.protected), (10, 10));
    assert!(hit(&live, "b") && !hit(&a, "a"));
    vault.limit = 1;
    assert_eq!(vault.manage(None, Action::Maintain).unwrap().total, 10);
    drop(live);
    assert_eq!(vault.manage(None, Action::Maintain).unwrap().total, 0);
}

#[test]
fn cache_controls_reduction_favors_current_project_and_collects_deleted_packages() {
    let (_tmp, mut vault, first, second, file) = sample();
    let a = vault.session(&first, false).unwrap();
    let b = vault.session(&second, false).unwrap();
    assert!(save(&a, "a", &file));
    assert!(save(&b, "b", &file));
    vault.limit = 10;
    let summary = vault.manage(Some(&first), Action::Maintain).unwrap();
    assert_eq!((summary.total, summary.current), (10, 10));
    assert!(hit(&a, "a") && !hit(&b, "b"));
    fs::remove_dir(&first).unwrap();
    assert!(vault.manage(Some(&first), Action::Clear).is_err());
    assert_eq!(vault.manage(None, Action::Inspect).unwrap().total, 10);
    assert_eq!(vault.manage(None, Action::Maintain).unwrap().total, 0);
    assert!(!save(&a, "a", &file));
}

#[test]
fn cache_controls_limit_preserves_ready_sections_until_next_pass() {
    let (_temp, mut vault, first, _other, file) = sample();
    vault.limit = 10;
    let active = vault.session(&first, false).unwrap();
    assert!(save(&active, "a", &file));
    assert!(!save(&active, "b", &file));
    assert!(active.limit_reached() && hit(&active, "a"));
    let next = vault.session(&first, false).unwrap();
    assert!(save(&next, "b", &file));
    assert!(!hit(&next, "a") && hit(&next, "b"));
}
