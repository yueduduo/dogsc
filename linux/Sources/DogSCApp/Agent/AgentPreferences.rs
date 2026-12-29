//! Shared between the experience settings sheet and the assistant composer.
//! Discovery reads a local catalog and installed package metadata only. It
//! never runs a provider, inspects account state, or stores a conversation.
use super::{Mode, Provider};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Selection {
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub mode: Mode,
    pub codex: Selection,
    pub claude: Selection,
    pub captions: bool,
    pub clicks: bool,
}

impl Options {
    pub fn selected(&self, mode: Mode) -> Option<&Selection> {
        match mode {
            Mode::Codex => Some(&self.codex),
            Mode::Claude => Some(&self.claude),
            _ => None,
        }
    }
    pub fn set_model(&mut self, mode: Mode, model: Selection) {
        match mode {
            Mode::Codex => self.codex = model,
            Mode::Claude => self.claude = model,
            _ => {}
        }
    }
}

#[derive(Debug)]
pub(crate) struct Model {
    pub name: String,
    pub selected: Selection,
    pub levels: Vec<String>,
}

pub(crate) fn effort_title(level: &str) -> &str {
    match level {
        "minimal" => "最低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "很高",
        "max" => "最高",
        "ultra" => "超高",
        _ => level,
    }
}

fn codex_models(data: &[u8]) -> Vec<Model> {
    let Ok(doc) = serde_json::from_slice::<Value>(data) else {
        return Vec::new();
    };
    let Some(items) = doc["models"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|model| {
            if model["visibility"] != "list" {
                return None;
            }
            let slug = model["slug"].as_str().filter(|s| valid_model(s))?;
            let mut levels = Vec::new();
            for level in model["supported_reasoning_levels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["effort"].as_str())
            {
                if valid_effort(level) && !levels.iter().any(|s| s == level) {
                    levels.push(level.to_owned());
                }
            }
            let effort = model["default_reasoning_level"]
                .as_str()
                .filter(|&v| levels.iter().any(|l| l == v))
                .or_else(|| levels.first().map(String::as_str))
                .unwrap_or_default();
            Some(Model {
                name: model["display_name"]
                    .as_str()
                    .filter(|s| {
                        !s.trim().is_empty() && s.len() <= 80 && !s.chars().any(char::is_control)
                    })
                    .unwrap_or(slug)
                    .into(),
                selected: Selection {
                    model: slug.into(),
                    effort: effort.into(),
                },
                levels,
            })
        })
        .take(128)
        .collect()
}

fn claude_models() -> Vec<Model> {
    [("Opus", "high"), ("Sonnet", "medium"), ("Haiku", "low")]
        .into_iter()
        .map(|(name, effort)| {
            let count = if name == "Haiku" { 3 } else { 4 };
            Model {
                name: name.into(),
                selected: Selection {
                    model: name.to_ascii_lowercase(),
                    effort: effort.into(),
                },
                levels: ["low", "medium", "high", "xhigh"][..count]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            }
        })
        .collect()
}

pub(crate) fn valid_model(s: &str) -> bool {
    crate::mcp::plan::client::valid_model(s)
}
fn valid_effort(s: &str) -> bool {
    crate::mcp::plan::client::valid_effort(s)
}

fn config_path() -> PathBuf {
    glib::user_config_dir().join("dogsc").join("assistant.json")
}

fn read_options(path: &Path) -> Options {
    fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

fn write_options(path: &Path, options: &Options) -> Result<()> {
    let dir = path.parent().ok_or("找不到本机设置目录")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let data = serde_json::to_vec_pretty(options).map_err(|e| e.to_string())?;
    temp.write_all(&data).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) struct Cli {
    pub title: &'static str,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub note: Option<String>,
}

fn binary(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| crate::mcp::plan::client::is_executable(p))
}

fn safe_version(s: &str) -> Option<String> {
    (!s.is_empty()
        && s.len() < 40
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)))
    .then(|| s.to_owned())
}

fn is_vscode_extension_path(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some(".vscode" | ".vscode-insiders" | ".vscode-server")
        )
    })
}

fn codex_sidecar_version(exe: &Path) -> Option<String> {
    let data = fs::read(exe.parent()?.join("codex-package.json")).ok()?;
    let value: Value = serde_json::from_slice(&data).ok()?;
    (value["variant"] == "codex")
        .then(|| value["version"].as_str().and_then(safe_version))
        .flatten()
}

fn agy_sidecar_version(exe: &Path) -> Option<String> {
    let data = fs::read(exe.parent()?.join("agy.version.json")).ok()?;
    let value: Value = serde_json::from_slice(&data).ok()?;
    value["version"].as_str().and_then(safe_version)
}

fn vscode_extension_version(
    home: &Path,
    prefix: &str,
    publisher: &str,
    name: &str,
) -> Option<(PathBuf, String)> {
    for (_, dir) in crate::mcp::plan::client::vscode_extension_dirs(home, prefix) {
        let Ok(data) = fs::read(dir.join("package.json")) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&data) else {
            continue;
        };
        if value["publisher"] == publisher && value["name"] == name {
            if let Some(version) = value["version"].as_str().and_then(safe_version) {
                return Some((dir, version));
            }
        }
    }
    None
}

fn package_version(exe: &Path, package: &str) -> Option<String> {
    let target = exe.canonicalize().ok()?;
    for dir in target.ancestors().skip(1).take(5) {
        if let Ok(data) = fs::read(dir.join("package.json")) {
            if let Ok(value) = serde_json::from_slice::<Value>(&data) {
                if value["name"] == package {
                    return value["version"].as_str().and_then(safe_version);
                }
            }
        }
    }
    None
}

pub(crate) struct Shared {
    pub options: Options,
    pub clients: [Cli; 3],
    codex: Vec<Model>,
    claude: Vec<Model>,
}
impl Global for Shared {}

impl Shared {
    pub fn catalog(&self, mode: Mode) -> &[Model] {
        match mode {
            Mode::Codex => &self.codex,
            Mode::Claude => &self.claude,
            _ => &[],
        }
    }
    pub fn available(&self, mode: Mode) -> bool {
        match mode {
            Mode::Codex => self.clients[0].path.is_some(),
            Mode::Claude => self.clients[1].path.is_some(),
            _ => true,
        }
    }
    pub fn selected_name(&self, mode: Mode) -> String {
        let Some(sel) = self.options.selected(mode) else {
            return mode.name().into();
        };
        if sel.model.is_empty() {
            return "默认模型".into();
        }
        let mut name = self
            .catalog(mode)
            .iter()
            .find(|m| m.selected.model == sel.model)
            .map_or_else(|| sel.model.clone(), |m| m.name.clone());
        if !sel.effort.is_empty() {
            name.push_str(" · ");
            name.push_str(effort_title(&sel.effort));
        }
        name
    }
    pub fn discover() -> Self {
        let cache = env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| glib::home_dir().join(".codex"))
            .join("models_cache.json");
        let codex = fs::metadata(&cache)
            .ok()
            .filter(|m| m.is_file() && m.len() < 8 * 1024 * 1024)
            .and_then(|_| fs::read(cache).ok())
            .map(|v| codex_models(&v))
            .unwrap_or_default();
        let home = glib::home_dir();
        let codex_path = Provider::Codex.executable();
        let codex_version = codex_path
            .as_ref()
            .and_then(|p| package_version(p, "@openai/codex").or_else(|| codex_sidecar_version(p)));
        let codex_note = codex_path
            .as_ref()
            .filter(|p| is_vscode_extension_path(p))
            .map(|_| "VS Code 扩展".to_owned());
        let claude_path = Provider::Claude.executable();
        let claude_version = claude_path
            .as_ref()
            .and_then(|p| package_version(p, "@anthropic-ai/claude-code"));
        let agy_ext = vscode_extension_version(
            &home,
            "google.google-antigravity-",
            "google",
            "google-antigravity",
        );
        let (agy_path, agy_version, agy_note) = match binary("agy")
            .or_else(|| crate::mcp::plan::client::antigravity_cli_in(&home))
        {
            Some(p) => (
                Some(p.clone()),
                package_version(&p, "@google/antigravity-cli").or_else(|| agy_sidecar_version(&p)),
                agy_ext.map(|(_, v)| format!("VS Code 扩展 v{v}")),
            ),
            None => match agy_ext {
                Some((dir, v)) => (Some(dir), Some(v), Some("VS Code 扩展".to_owned())),
                None => (None, None, None),
            },
        };
        let clients = [
            Cli {
                title: "Codex",
                path: codex_path,
                version: codex_version,
                note: codex_note,
            },
            Cli {
                title: "Claude Code",
                path: claude_path,
                version: claude_version,
                note: None,
            },
            Cli {
                title: "Antigravity CLI",
                path: agy_path,
                version: agy_version,
                note: agy_note,
            },
        ];
        Self {
            options: read_options(&config_path()),
            clients,
            codex,
            claude: claude_models(),
        }
    }
}

pub(crate) fn ensure(cx: &mut App) {
    if cx.try_global::<Shared>().is_none() {
        cx.set_global(Shared::discover());
    }
}

pub(crate) fn update(cx: &mut App, edit: impl FnOnce(&mut Options)) -> Result<()> {
    ensure(cx);
    let mut value = cx.global::<Shared>().options.clone();
    edit(&mut value);
    write_options(&config_path(), &value).map_err(|e| format!("无法保存 AI 设置 · {e}"))?;
    cx.global_mut::<Shared>().options = value;
    cx.refresh_windows();
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Target {
    Other,
    Claude,
    Codex,
    Antigravity,
    OpenCode,
    Help,
}
impl Target {
    pub fn config(self, project: &Path) -> Result<String> {
        let program = fs::read_link("/proc/self/exe")
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("dogsc-mcp")))
            .filter(|p| p.is_file())
            .or_else(|| binary("dogsc-mcp"));
        let path = project.canonicalize().map_err(|e| e.to_string())?;
        if !path.join("project.json").is_file() {
            return Err("请选择含 project.json 的 .dogscproject 工程。".into());
        }
        self.format(program.as_deref().unwrap_or(Path::new("dogsc-mcp")), &path)
    }

    fn format(self, exe: &Path, project: &Path) -> Result<String> {
        let exe = exe.to_str().ok_or("程序路径不是 UTF-8")?;
        let path = project.to_str().ok_or("工程路径不是 UTF-8")?;
        let mut entry = json!({"command":exe,"args":[path]});
        let config = match self {
            Self::Codex => {
                return Ok(format!(
                    "[mcp_servers.dogsc]\ncommand = {}\nargs = [{}]\ntool_timeout_sec = 900",
                    json!(exe),
                    json!(path)
                ))
            }
            Self::OpenCode => {
                json!({"mcp":{"dogsc":{"type":"local","command":[exe,path],"enabled":true,"timeout":900000}}})
            }
            Self::Help => {
                let config = Self::Other.format(Path::new(exe), Path::new(path))?;
                return Ok(format!("将下列 stdio MCP 服务器合入受信任客户端的本地配置。该客户端可读取字幕、点击和时间线，并修改此工程。先调用 project_summary 检查工程及版本，再请求编辑。剪辑台已打开时可实时预览，关闭时工具也能直接保存。\n\n{config}"));
            }
            _ => {
                if self == Self::Antigravity {
                    entry["timeoutSeconds"] = json!(900);
                }
                if self == Self::Claude {
                    entry["type"] = json!("stdio");
                }
                json!({"mcpServers":{"dogsc":entry}})
            }
        };
        serde_json::to_string_pretty(&config).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/AgentPreferencesTests.rs"]
mod tests;
