//! Only explicit clicks on Send reach this module. No shell, interpolated
//! options, model-selected executables or MCP server attached to the project.
use super::MAX_BYTES;
use crate::project::Result;
use std::{
    fs,
    io::{Read, Seek, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub(crate) enum Provider {
    Codex,
    Claude,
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
        std::env::split_paths(&std::env::var_os("PATH")?)
            .filter(|p| p.is_absolute())
            .map(|dir| dir.join(name))
            .find(|path| {
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }

    fn configure(self, cmd: &mut Command) {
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
                    "-",
                ]);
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
            }
        }
    }

    pub fn generate(self, request: &str, cancel: &AtomicBool) -> Result<String> {
        let exe = self
            .executable()
            .ok_or_else(|| format!("找不到 {}，请检查 PATH", self.label()))?;
        let mut cmd = Command::new(exe);
        self.configure(&mut cmd);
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
            provider.configure(&mut cmd);
            let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
            for flag in required {
                assert!(args.contains(flag));
            }
            assert!(!args.contains(&"--enable"));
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
