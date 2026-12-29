use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

#[test]
fn assistant_preferences_are_private_and_never_store_prompts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings/assistant.json");
    assert_eq!(read_options(&path), Options::default());
    let mut p = Options {
        mode: Mode::Claude,
        captions: true,
        ..Default::default()
    };
    p.set_model(
        Mode::Claude,
        Selection {
            model: "sonnet".into(),
            effort: "medium".into(),
        },
    );
    write_options(&path, &p).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o077, 0);
    assert_eq!(read_options(&path), p);
    let data = fs::read_to_string(&path).unwrap();
    assert!(!data.contains("prompt") && !data.contains("project") && !data.contains("history"));
    p.mode = Mode::Codex;
    p.clicks = true;
    p.set_model(
        Mode::Codex,
        Selection {
            model: "test-a".into(),
            effort: "low".into(),
        },
    );
    write_options(&path, &p).unwrap();
    let saved = read_options(&path);
    assert_eq!(saved, p);
    assert_eq!(saved.selected(Mode::Claude).unwrap().model, "sonnet");
    assert_eq!(saved.selected(Mode::Codex).unwrap().model, "test-a");
    assert!(saved.selected(Mode::Copy).is_none());
    fs::write(&path, "broken").unwrap();
    assert_eq!(read_options(&path), Options::default());
}

#[test]
fn only_visible_valid_local_models_and_efforts_enter_the_picker() {
    let data = json!({"models":[
        {"slug":"hidden","visibility":"hide"},
        {"slug":"--tools","visibility":"list"},
        {"slug":"slug\"\nmalicious","visibility":"list"},
        {"slug":"test-a","display_name":"Cached A","visibility":"list","default_reasoning_level":"high",
          "supported_reasoning_levels":[{"effort":"low"},{"effort":"high"},{"effort":"high"},{"effort":"--tools"}]},
        {"slug":"test-b","visibility":"list","default_reasoning_level":"bad",
          "supported_reasoning_levels":[{"effort":"medium"}]}
    ]});
    let models = codex_models(data.to_string().as_bytes());
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].selected.effort, "high");
    assert_eq!(models[0].levels, ["low", "high"]);
    assert_eq!(models[1].selected.effort, "medium");
    assert!(codex_models(b"invalid").is_empty());
    assert_eq!(claude_models()[1].selected.model, "sonnet");
}

#[test]
fn version_detection_does_not_report_a_host_extension_as_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("codex");
    fs::write(&exe, "not a real executable").unwrap();
    let pkg = tmp.path().join("package.json");
    fs::write(&pkg, r#"{"name":"chatgpt","version":"1.2"}"#).unwrap();
    assert!(package_version(&exe, "@openai/codex").is_none());
    fs::write(&pkg, r#"{"name":"@openai/codex","version":"2.3.4"}"#).unwrap();
    assert_eq!(
        package_version(&exe, "@openai/codex").as_deref(),
        Some("2.3.4")
    );
}

#[test]
fn detects_vscode_codex_and_antigravity_from_local_metadata() {
    let home = tempfile::tempdir().unwrap();
    let old_dir = home
        .path()
        .join(".vscode/extensions/openai.chatgpt-26.1.1-linux-x64/bin/linux-x86_64");
    let new_dir = home
        .path()
        .join(".vscode/extensions/openai.chatgpt-26.1209.41427-linux-x64/bin/linux-x86_64");
    fs::create_dir_all(&old_dir).unwrap();
    fs::create_dir_all(&new_dir).unwrap();
    let old_codex = old_dir.join("codex");
    let new_codex = new_dir.join("codex");
    fs::write(&old_codex, "#!/bin/sh\n").unwrap();
    fs::write(&new_codex, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&old_codex, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&new_codex, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        new_dir.join("codex-package.json"),
        r#"{"variant":"codex","version":"0.177.4"}"#,
    )
    .unwrap();
    let found = crate::mcp::plan::client::vscode_codex_in(home.path()).unwrap();
    assert_eq!(found, new_codex);
    assert!(is_vscode_extension_path(&found));
    assert_eq!(codex_sidecar_version(&found).as_deref(), Some("0.177.4"));

    let agy_dir = home.path().join(".gemini/bin");
    fs::create_dir_all(&agy_dir).unwrap();
    let agy = agy_dir.join("agy");
    fs::write(&agy, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(agy_dir.join("agy.version.json"), r#"{"version":"1.6.4"}"#).unwrap();
    assert_eq!(
        crate::mcp::plan::client::antigravity_cli_in(home.path()).as_deref(),
        Some(agy.as_path())
    );
    assert_eq!(agy_sidecar_version(&agy).as_deref(), Some("1.6.4"));

    let ext_dir = home
        .path()
        .join(".vscode/extensions/google.google-antigravity-1.14.0");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("package.json"),
        r#"{"publisher":"google","name":"google-antigravity","version":"1.14.0"}"#,
    )
    .unwrap();
    let (dir, version) = vscode_extension_version(
        home.path(),
        "google.google-antigravity-",
        "google",
        "google-antigravity",
    )
    .unwrap();
    assert_eq!(dir, ext_dir);
    assert_eq!(version, "1.14.0");
}

#[test]
fn copied_mcp_configs_bind_the_exact_chosen_project_without_shell_interpolation() {
    let exe = Path::new("/opt/dog sc/dogsc-mcp");
    let path = Path::new("/tmp/工程 \"A\" $(touch bad).dogscproject");
    for target in [Target::Other, Target::Claude, Target::Antigravity] {
        let data = target.format(exe, path).unwrap();
        let config: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(config["mcpServers"]["dogsc"]["command"], json!(exe));
        assert_eq!(config["mcpServers"]["dogsc"]["args"], json!([path]));
    }
    let opencode: Value =
        serde_json::from_str(&Target::OpenCode.format(exe, path).unwrap()).unwrap();
    assert_eq!(opencode["mcp"]["dogsc"]["command"], json!([exe, path]));
    let codex = Target::Codex.format(exe, path).unwrap();
    assert!(codex.contains(&format!("args = [{}]", json!(path))));
    assert!(Target::Help
        .format(exe, path)
        .unwrap()
        .contains("project_summary"));
    assert!(Target::Other
        .config(tempfile::tempdir().unwrap().path())
        .is_err());
}
