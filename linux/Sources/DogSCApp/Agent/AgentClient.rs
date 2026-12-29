//! Only explicit clicks on Send reach this module. No shell, interpolated
//! options, model-selected executables or MCP server attached to the project.
use super::MAX_BYTES;
use crate::project::Result;
use std::{
    fs,
    io::{Read, Seek, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(crate) fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub(crate) fn vscode_extension_dirs(home: &Path, prefix: &str) -> Vec<(Vec<u64>, PathBuf)> {
    let mut found = Vec::new();
    for root in [
        ".vscode/extensions",
        ".vscode-insiders/extensions",
        ".vscode-server/extensions",
    ] {
        let Ok(entries) = fs::read_dir(home.join(root)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(rest) = name.strip_prefix(prefix) else {
                continue;
            };
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let version = rest
                .split('-')
                .next()
                .unwrap_or_default()
                .split('.')
                .map(|part| part.parse::<u64>().unwrap_or(0))
                .collect::<Vec<_>>();
            found.push((version, path));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    found
}

pub(crate) fn vscode_codex_in(home: &Path) -> Option<PathBuf> {
    let arches: &[&str] = match std::env::consts::ARCH {
        "x86_64" => &["linux-x86_64"],
        "aarch64" => &["linux-arm64", "linux-aarch64"],
        _ => return None,
    };
    for (_, dir) in vscode_extension_dirs(home, "openai.chatgpt-") {
        for arch in arches {
            let candidate = dir.join("bin").join(arch).join("codex");
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn antigravity_cli_in(home: &Path) -> Option<PathBuf> {
    [home.join(".gemini/bin/agy"), home.join(".local/bin/agy")]
        .into_iter()
        .find(|path| is_executable(path))
}

#[derive(Clone, Copy)]
pub(crate) enum Provider {
    Codex,
    Claude,
}

pub(crate) fn valid_model(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-:/".contains(&c))
}
pub(crate) fn valid_effort(s: &str) -> bool {
    matches!(
        s,
        "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra" | "persistent"
    )
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }

    pub fn executable(self) -> Option<PathBuf> {
        let name = match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        };
        let from_path = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .filter(|p| p.is_absolute())
                .map(|dir| dir.join(name))
                .find(|path| is_executable(path))
        });
        if from_path.is_some() {
            return from_path;
        }
        match self {
            Self::Codex => vscode_codex_in(&glib::home_dir()),
            Self::Claude => None,
        }
    }

    fn configure(self, cmd: &mut Command, model: &str, effort: &str) -> Result<()> {
        if !model.is_empty() && !valid_model(model)
            || !effort.is_empty() && (!valid_effort(effort) || model.is_empty())
        {
            return Err("请在 AI 助手设置中重新选择模型和思考强度。".into());
        }
        match self {
            Self::Codex => {
                cmd.args(["-a", "never"]);
                for feature in [
                    "shell_tool",
                    "unified_exec",
                    "shell_snapshot",
                    "code_mode",
                    "code_mode_host",
                    "apps",
                    "plugins",
                    "hooks",
                    "view_image",
                    "computer_use",
                    "browser_use",
                    "image_generation",
                    "multi_agent",
                    "multi_agent_v2",
                ] {
                    cmd.args(["--disable", feature]);
                }
                cmd.args([
                    "exec",
                    "--ephemeral",
                    "--ignore-user-config",
                    "--ignore-rules",
                    "--skip-git-repo-check",
                    "--sandbox",
                    "read-only",
                    "--color",
                    "never",
                    "-c",
                    "mcp_servers={}",
                    "-c",
                    "web_search=\"disabled\"",
                ]);
                if !model.is_empty() {
                    cmd.arg("-c").arg(format!("model=\"{model}\""));
                }
                if !effort.is_empty() {
                    cmd.arg("-c")
                        .arg(format!("model_reasoning_effort=\"{effort}\""));
                }
                cmd.arg("-");
            }
            Self::Claude => {
                cmd.args([
                    "--print",
                    "--output-format",
                    "text",
                    "--restricted",
                    "--tools",
                    "",
                    "--permission-mode",
                    "dontAsk",
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--no-session-persistence",
                ]);
                if !model.is_empty() {
                    cmd.args(["--model", model]);
                }
                if !effort.is_empty() {
                    cmd.args(["--effort", effort]);
                }
            }
        }
        Ok(())
    }

    pub fn generate(self, request: &str, cancel: &AtomicBool) -> Result<String> {
        self.generate_with(request, cancel, "", "")
    }
    pub fn generate_with(
        self,
        request: &str,
        cancel: &AtomicBool,
        model: &str,
        effort: &str,
    ) -> Result<String> {
        let exe = self
            .executable()
            .ok_or_else(|| format!("找不到 {}，请检查 PATH", self.label()))?;
        let mut cmd = Command::new(exe);
        self.configure(&mut cmd, model, effort)?;
        run(&mut cmd, request, cancel)
    }
}

fn run(cmd: &mut Command, request: &str, cancel: &AtomicBool) -> Result<String> {
    let error = |e| format!("无法启动或读取 AI 客户端 · {e}");
    let work = tempfile::tempdir().map_err(error)?;
    fs::set_permissions(work.path(), fs::Permissions::from_mode(0o500)).map_err(error)?;
    // Use anonymous files to avoid filling pipes when cancelled or when a CLI
    // stops reading. The prompt never appears in the process argument list.
    let mut input = tempfile::tempfile().map_err(error)?;
    input.write_all(request.as_bytes()).map_err(error)?;
    input.rewind().map_err(error)?;
    let mut output = tempfile::tempfile().map_err(error)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let mut child = cmd
        .current_dir(work.path())
        .env_remove("PWD")
        .env_remove("OLDPWD")
        .process_group(0)
        .stdin(input)
        .stdout(output.try_clone().map_err(error)?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(error)?;
    let started = Instant::now();
    loop {
        let reason = match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                return Err(format!(
                    "AI 客户端失败（{status}），请检查登录、版本和网络连接"
                ))
            }
            Err(e) => error(e),
            Ok(None) if cancel.load(Ordering::Relaxed) => "已取消".into(),
            Ok(None) if started.elapsed() > Duration::from_secs(180) => "AI 请求超时".into(),
            Ok(None) if output.metadata().is_ok_and(|m| m.len() > MAX_BYTES as u64) => {
                "响应超过 256 KiB".into()
            }
            Ok(None) => {
                thread::sleep(Duration::from_millis(80));
                continue;
            }
        };
        // npm launchers may wrap the actual client in a child process.
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .status();
        let _ = child.kill();
        let _ = child.wait();
        return Err(reason);
    }
    output.rewind().map_err(error)?;
    let mut text = String::new();
    output
        .take((MAX_BYTES + 1) as u64)
        .read_to_string(&mut text)
        .map_err(error)?;
    if text.len() > MAX_BYTES || text.contains('\0') || text.trim().is_empty() {
        return Err("AI 客户端没有返回有效的文本计划".into());
    }
    let text = text.trim();
    let unwrapped = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(text);
    Ok(unwrapped.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_options_do_not_enable_execution() {
        for (provider, required) in [
            (
                Provider::Codex,
                &[
                    "--ignore-user-config",
                    "--ignore-rules",
                    "--ephemeral",
                    "shell_tool",
                    "unified_exec",
                    "read-only",
                    "hooks",
                    "mcp_servers={}",
                ][..],
            ),
            (
                Provider::Claude,
                &[
                    "--restricted",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--no-session-persistence",
                ][..],
            ),
        ] {
            let mut cmd = Command::new("test");
            provider.configure(&mut cmd, "", "").unwrap();
            let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
            for flag in required {
                assert!(args.contains(flag));
            }
            assert!(!args.contains(&"--enable"));
        }
    }

    #[test]
    fn configured_models_and_efforts_keep_the_tools_disabled() {
        for (provider, model) in [(Provider::Codex, "test-a"), (Provider::Claude, "sonnet")] {
            let mut cmd = Command::new("not-executed");
            provider.configure(&mut cmd, model, "high").unwrap();
            let args = cmd
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect::<Vec<_>>();
            match provider {
                Provider::Codex => {
                    assert_eq!(args.last(), Some(&"-"));
                    assert!(args.contains(&"model=\"test-a\""));
                    assert!(args.contains(&"model_reasoning_effort=\"high\""));
                    assert!(args.contains(&"mcp_servers={}") && args.contains(&"read-only"));
                }
                Provider::Claude => {
                    assert!(args.windows(2).any(|a| a == ["--model", "sonnet"]));
                    assert!(args.windows(2).any(|a| a == ["--effort", "high"]));
                    assert!(args.windows(2).any(|a| a == ["--tools", ""]));
                }
            }
            for (bad, level) in [
                ("--allowedTools", ""),
                ("ok\nkey=bad", ""),
                ("a\"b", ""),
                ("x", "high;run"),
                ("", "low"),
            ] {
                let mut cmd = Command::new("not-executed");
                assert!(provider.configure(&mut cmd, bad, level).is_err());
                assert_eq!(cmd.get_args().count(), 0);
            }
        }
    }

    #[test]
    fn stdin_json_is_data_and_cancel_stops_the_process() {
        // The stand-in accepts a plan on stdin and echoes it as a fenced response.
        let code =
            r#"{"edits":[{"name":"marker_add","arguments":{"start":1,"name":"$(echo bad)"}}]}"#;
        let text = format!("```json\n{code}\n```");
        let cancel = AtomicBool::new(false);
        assert_eq!(
            run(&mut Command::new("/bin/cat"), &text, &cancel).unwrap(),
            code
        );
        assert!(run(&mut Command::new("/bin/false"), &text, &cancel).is_err());
        assert!(run(
            &mut Command::new("/bin/cat"),
            &"a".repeat(MAX_BYTES + 1),
            &cancel
        )
        .is_err());
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                cancel.store(true, Ordering::Relaxed);
            });
            let now = Instant::now();
            assert_eq!(
                run(Command::new("/bin/sleep").arg("15"), "", &cancel).unwrap_err(),
                "已取消"
            );
            assert!(now.elapsed() < Duration::from_secs(5));
        });
    }
}
