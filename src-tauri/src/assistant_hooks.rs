//! Safe hook installation and removal for supported AI coding assistants (#76).
//!
//! Supported agents:
//! - `claude`: `~/.claude/settings.json` (hooks + optional statusLine chaining)
//! - `antigravity`: `~/.gemini/config/hooks.json` (named `pixelhub-assistant` hook)
//! - `gemini`: `~/.gemini/settings.json` (hooks)
//! - `cursor`: `~/.cursor/hooks.json` (hooks)
//! - `codex`: `~/.codex/config.toml` (`notify` entry; refuses to overwrite user notify)
//! - `opencode`: `~/.config/opencode/plugins/pixelhub-status.js` (standalone plugin)
//!
//! All hooks delegate to a fast-fail helper script under `<app_data_dir>/hooks/`
//! that POSTs to `127.0.0.1:47633` with a short timeout and always exits 0 with
//! no stdout/stderr so an offline PixelHub never blocks or clutters the agent.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::assistant::ASSISTANT_PORT;

const HELPER_MARKER: &str = "pixelhub-hook";
const STATUSLINE_MARKER: &str = "pixelhub-statusline";
const STATUSLINE_BACKUP_FILE: &str = "claude-statusline-prev.json";
const OPENCODE_PLUGIN_FILE: &str = "pixelhub-status.js";
const ANTIGRAVITY_HOOK_KEY: &str = "pixelhub-assistant";

#[derive(Debug, Clone, Serialize)]
pub struct AssistantIntegrationInfo {
    pub agent: String,
    pub detected: bool,
    pub installed: bool,
    pub statusline_installed: bool,
    pub config_path: String,
    pub note: Option<String>,
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
    }
}

fn helper_script_path(hooks_dir: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        hooks_dir.join("pixelhub-hook.cmd")
    }
    #[cfg(not(target_os = "windows"))]
    {
        hooks_dir.join("pixelhub-hook.sh")
    }
}

fn statusline_script_path(hooks_dir: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        hooks_dir.join("pixelhub-statusline.cmd")
    }
    #[cfg(not(target_os = "windows"))]
    {
        hooks_dir.join("pixelhub-statusline.sh")
    }
}

fn quote_cmd(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if raw.contains(' ') {
        format!("\"{}\"", raw)
    } else {
        raw
    }
}

/// Ensures the fast-fail forwarding helper script exists on disk.
fn ensure_helper_script(hooks_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(hooks_dir)
        .map_err(|e| format!("Failed to create hooks folder {}: {}", hooks_dir.display(), e))?;
    let path = helper_script_path(hooks_dir);

    #[cfg(target_os = "windows")]
    let body = format!(
        "@echo off\r\n\
setlocal\r\n\
set \"ROUTE=%~1\"\r\n\
if \"%ROUTE%\"==\"\" exit /b 0\r\n\
if not \"%~2\"==\"\" (\r\n\
  curl.exe -sS --connect-timeout 1 --max-time 2 -o NUL -X POST -H \"Content-Type: application/json\" --data-raw \"%~2\" \"http://127.0.0.1:{port}%ROUTE%\" >NUL 2>&1\r\n\
) else (\r\n\
  curl.exe -sS --connect-timeout 1 --max-time 2 -o NUL -X POST -H \"Content-Type: application/json\" --data-binary @- \"http://127.0.0.1:{port}%ROUTE%\" >NUL 2>&1\r\n\
)\r\n\
if /I \"%ROUTE%\"==\"/agent/hook/antigravity\" echo {{}}\r\n\
exit /b 0\r\n",
        port = ASSISTANT_PORT
    );

    #[cfg(not(target_os = "windows"))]
    let body = format!(
        "#!/bin/sh\n\
ROUTE=\"$1\"\n\
[ -z \"$ROUTE\" ] && exit 0\n\
if [ -n \"$2\" ]; then\n\
  curl -sS --connect-timeout 1 --max-time 2 -o /dev/null -X POST -H 'Content-Type: application/json' --data-raw \"$2\" \"http://127.0.0.1:{port}$ROUTE\" >/dev/null 2>&1 || true\n\
else\n\
  curl -sS --connect-timeout 1 --max-time 2 -o /dev/null -X POST -H 'Content-Type: application/json' --data-binary @- \"http://127.0.0.1:{port}$ROUTE\" >/dev/null 2>&1 || true\n\
fi\n\
if [ \"$ROUTE\" = \"/agent/hook/antigravity\" ]; then echo '{{}}'; fi\n\
exit 0\n",
        port = ASSISTANT_PORT
    );

    fs::write(&path, body)
        .map_err(|e| format!("Failed to write helper script {}: {}", path.display(), e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
    }

    Ok(path)
}

fn ensure_statusline_script(hooks_dir: &Path, prev_command: Option<&str>) -> Result<PathBuf, String> {
    fs::create_dir_all(hooks_dir)
        .map_err(|e| format!("Failed to create hooks folder {}: {}", hooks_dir.display(), e))?;
    let path = statusline_script_path(hooks_dir);

    let chain_cmd = prev_command.map(str::trim).filter(|s| !s.is_empty());

    #[cfg(target_os = "windows")]
    let body = match chain_cmd {
        Some(prev) => format!(
            "@echo off\r\n\
setlocal\r\n\
set \"TMPFILE=%TEMP%\\pixelhub-sl-%RANDOM%%RANDOM%.json\"\r\n\
more > \"%TMPFILE%\" 2>NUL\r\n\
curl.exe -sS --connect-timeout 1 --max-time 2 -o NUL -X POST -H \"Content-Type: application/json\" --data-binary @\"%TMPFILE%\" \"http://127.0.0.1:{port}/agent/statusline/claude\" >NUL 2>&1\r\n\
type \"%TMPFILE%\" | ({prev})\r\n\
del /q \"%TMPFILE%\" >NUL 2>&1\r\n\
exit /b 0\r\n",
            port = ASSISTANT_PORT,
            prev = prev
        ),
        None => format!(
            "@echo off\r\n\
setlocal\r\n\
curl.exe -sS --connect-timeout 1 --max-time 2 -o NUL -X POST -H \"Content-Type: application/json\" --data-binary @- \"http://127.0.0.1:{port}/agent/statusline/claude\" >NUL 2>&1\r\n\
exit /b 0\r\n",
            port = ASSISTANT_PORT
        ),
    };

    #[cfg(not(target_os = "windows"))]
    let body = match chain_cmd {
        Some(prev) => format!(
            "#!/bin/sh\n\
TMPFILE=$(mktemp /tmp/pixelhub-sl.XXXXXX 2>/dev/null) || exit 0\n\
cat > \"$TMPFILE\" 2>/dev/null || true\n\
curl -sS --connect-timeout 1 --max-time 2 -o /dev/null -X POST -H 'Content-Type: application/json' --data-binary @\"$TMPFILE\" \"http://127.0.0.1:{port}/agent/statusline/claude\" >/dev/null 2>&1 || true\n\
({prev}) < \"$TMPFILE\" || true\n\
rm -f \"$TMPFILE\" >/dev/null 2>&1 || true\n\
exit 0\n",
            port = ASSISTANT_PORT,
            prev = prev
        ),
        None => format!(
            "#!/bin/sh\n\
curl -sS --connect-timeout 1 --max-time 2 -o /dev/null -X POST -H 'Content-Type: application/json' --data-binary @- \"http://127.0.0.1:{port}/agent/statusline/claude\" >/dev/null 2>&1 || true\n\
exit 0\n",
            port = ASSISTANT_PORT
        ),
    };

    fs::write(&path, body)
        .map_err(|e| format!("Failed to write statusLine script {}: {}", path.display(), e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
    }

    Ok(path)
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid JSON in {}: {}", path.display(), e))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| format!("Expected JSON object in {}", path.display()))
}

fn write_json_atomic(path: &Path, obj: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(obj.clone()))
        .map_err(|e| format!("Failed to serialize JSON: {}", e))?;
    let partial = path.with_extension("json.part");
    fs::write(&partial, format!("{}\n", text))
        .map_err(|e| format!("Failed to write {}: {}", partial.display(), e))?;
    fs::rename(&partial, path)
        .map_err(|e| format!("Failed to save {}: {}", path.display(), e))?;
    Ok(())
}

fn entry_has_marker(entry: &Value, marker: &str) -> bool {
    if let Some(cmd) = entry.get("command").and_then(Value::as_str) {
        if cmd.contains(marker) {
            return true;
        }
    }
    if let Some(hooks) = entry.get("hooks").and_then(Value::as_array) {
        return hooks.iter().any(|h| {
            h.get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains(marker))
        });
    }
    false
}

fn hooks_object_has_marker(root: &Map<String, Value>, marker: &str) -> bool {
    root.get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|hooks| {
            hooks.values().any(|arr| {
                arr.as_array()
                    .is_some_and(|list| list.iter().any(|e| entry_has_marker(e, marker)))
            })
        })
}

fn remove_marked_hooks(root: &mut Map<String, Value>, marker: &str) {
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut empty_keys = Vec::new();
    for (event, val) in hooks.iter_mut() {
        if let Some(arr) = val.as_array_mut() {
            arr.retain(|e| !entry_has_marker(e, marker));
            if arr.is_empty() {
                empty_keys.push(event.clone());
            }
        }
    }
    for k in empty_keys {
        hooks.remove(&k);
    }
    if hooks.is_empty() {
        root.remove("hooks");
    }
}

fn merge_nested_hooks(
    root: &mut Map<String, Value>,
    events: &[&str],
    command: &str,
    marker: &str,
    timeout_secs: u64,
) {
    remove_marked_hooks(root, marker);
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks_obj) = hooks.as_object_mut() else {
        return;
    };
    let entry = json!({
        "hooks": [
            {
                "type": "command",
                "command": command,
                "timeout": timeout_secs
            }
        ]
    });
    for event in events {
        let arr = hooks_obj
            .entry((*event).to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = arr.as_array_mut() {
            list.push(entry.clone());
        }
    }
}

fn merge_cursor_hooks(root: &mut Map<String, Value>, events: &[&str], command: &str, marker: &str) {
    remove_marked_hooks(root, marker);
    root.entry("version").or_insert_with(|| json!(1));
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks_obj) = hooks.as_object_mut() else {
        return;
    };
    let entry = json!({
        "command": command
    });
    for event in events {
        let arr = hooks_obj
            .entry((*event).to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = arr.as_array_mut() {
            list.push(entry.clone());
        }
    }
}

// ---------------------------------------------------------------------------
// Per-agent config paths & operations
// ---------------------------------------------------------------------------

const CLAUDE_EVENTS: [&str; 9] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SessionEnd",
];

const GEMINI_EVENTS: [&str; 7] = [
    "SessionStart",
    "BeforeAgent",
    "BeforeTool",
    "AfterTool",
    "Notification",
    "AfterAgent",
    "SessionEnd",
];

const CURSOR_EVENTS: [&str; 7] = [
    "beforeSubmitPrompt",
    "preToolUse",
    "postToolUse",
    "postToolUseFailure",
    "beforeShellExecution",
    "afterShellExecution",
    "stop",
];

fn config_path_in(home: &Path, agent: &str) -> Option<PathBuf> {
    Some(match agent {
        "claude" => home.join(".claude").join("settings.json"),
        "antigravity" => home.join(".gemini").join("config").join("hooks.json"),
        "gemini" => home.join(".gemini").join("settings.json"),
        "cursor" => home.join(".cursor").join("hooks.json"),
        "codex" => home.join(".codex").join("config.toml"),
        "opencode" => home
            .join(".config")
            .join("opencode")
            .join("plugins")
            .join(OPENCODE_PLUGIN_FILE),
        _ => return None,
    })
}

fn dir_detected(home: &Path, agent: &str) -> bool {
    match agent {
        "claude" => home.join(".claude").is_dir(),
        "antigravity" => {
            home.join(".gemini").join("config").is_dir()
                || home.join(".gemini").join("antigravity").is_dir()
        }
        "gemini" => home.join(".gemini").is_dir(),
        "cursor" => home.join(".cursor").is_dir(),
        "codex" => home.join(".codex").is_dir(),
        "opencode" => home.join(".config").join("opencode").is_dir(),
        _ => false,
    }
}

fn inspect_in(home: &Path, agent: &str) -> AssistantIntegrationInfo {
    let path = config_path_in(home, agent).unwrap_or_default();
    let detected = dir_detected(home, agent);
    let mut installed = false;
    let mut statusline_installed = false;
    let mut note = None;

    match agent {
        "claude" | "gemini" | "cursor" => {
            if let Ok(obj) = read_json_object(&path) {
                installed = hooks_object_has_marker(&obj, HELPER_MARKER);
                if agent == "claude" {
                    statusline_installed = obj
                        .get("statusLine")
                        .and_then(|sl| sl.get("command"))
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.contains(STATUSLINE_MARKER));
                }
            }
        }
        "antigravity" => {
            if let Ok(obj) = read_json_object(&path) {
                installed = obj.contains_key(ANTIGRAVITY_HOOK_KEY)
                    || serde_json::to_string(&obj)
                        .is_ok_and(|s| s.contains(HELPER_MARKER));
            }
        }
        "codex" => {
            if let Ok(text) = fs::read_to_string(&path) {
                let notify_line = text
                    .lines()
                    .find(|l| {
                        let t = l.trim_start();
                        t.starts_with("notify") && t[6..].trim_start().starts_with('=')
                    });
                if let Some(line) = notify_line {
                    if line.contains(HELPER_MARKER) {
                        installed = true;
                    } else {
                        note = Some("A custom notify command is already configured in config.toml".to_string());
                    }
                }
            }
        }
        "opencode" => {
            installed = path.exists();
        }
        _ => {}
    }

    AssistantIntegrationInfo {
        agent: agent.to_string(),
        detected,
        installed,
        statusline_installed,
        config_path: path.to_string_lossy().to_string(),
        note,
    }
}

pub fn list_integrations(_hooks_dir: Option<&Path>) -> Vec<AssistantIntegrationInfo> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    ["claude", "antigravity", "gemini", "cursor", "codex", "opencode"]
        .into_iter()
        .map(|agent| inspect_in(&home, agent))
        .collect()
}

fn install_codex_toml(path: &Path, helper: &Path) -> Result<Option<String>, String> {
    let existing = if path.exists() {
        fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?
    } else {
        String::new()
    };

    let helper_str = helper.to_string_lossy().replace('\\', "/");
    let target_line = format!("notify = [\"{}\", \"/agent/hook/codex\"]", helper_str);

    let mut has_foreign_notify = false;
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;

    for line in existing.lines() {
        let trimmed = line.trim_start();
        let is_notify = trimmed.starts_with("notify")
            && trimmed
                .get(6..)
                .is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_notify {
            if line.contains(HELPER_MARKER) {
                if !replaced {
                    lines.push(target_line.clone());
                    replaced = true;
                }
            } else {
                has_foreign_notify = true;
                lines.push(line.to_string());
            }
        } else {
            lines.push(line.to_string());
        }
    }

    if has_foreign_notify {
        return Ok(Some(
            "Existing custom notify command kept; add PixelHub manually or remove it first."
                .to_string(),
        ));
    }

    if !replaced {
        // Insert before first `[table]` header so `notify` remains a top-level key.
        let insert_at = lines
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .unwrap_or(lines.len());
        lines.insert(insert_at, target_line);
        if insert_at + 1 < lines.len() && !lines[insert_at + 1].trim().is_empty() {
            lines.insert(insert_at + 1, String::new());
        }
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let out = format!("{}\n", lines.join("\n"));
    fs::write(path, out).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(None)
}

fn uninstall_codex_toml(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let existing = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let lines: Vec<&str> = existing
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            let is_notify = trimmed.starts_with("notify")
                && trimmed
                    .get(6..)
                    .is_some_and(|rest| rest.trim_start().starts_with('='));
            !(is_notify && line.contains(HELPER_MARKER))
        })
        .collect();
    let out = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    fs::write(path, out).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

fn opencode_plugin_source() -> String {
    format!(
        "// Installed by PixelHub (remove from Settings -> Assistants).\n\
const URL = 'http://127.0.0.1:{port}/agent/hook/opencode';\n\
\n\
export const PixelHubStatusPlugin = async ({{ directory }}) => {{\n\
  const send = (payload) => {{\n\
    const controller = new AbortController();\n\
    const timer = setTimeout(() => controller.abort(), 800);\n\
    fetch(URL, {{\n\
      method: 'POST',\n\
      headers: {{ 'Content-Type': 'application/json' }},\n\
      body: JSON.stringify({{ ...payload, cwd: directory }}),\n\
      signal: controller.signal,\n\
    }})\n\
      .catch(() => {{}})\n\
      .finally(() => clearTimeout(timer));\n\
  }};\n\
\n\
  return {{\n\
    event: async ({{ event }}) => {{\n\
      if (!event?.type) return;\n\
      send({{ event: event.type, properties: event.properties ?? {{}} }});\n\
    }},\n\
  }};\n\
}};\n",
        port = ASSISTANT_PORT
    )
}

fn install_in(
    home: &Path,
    hooks_dir: &Path,
    agent: &str,
    include_statusline: bool,
) -> Result<AssistantIntegrationInfo, String> {
    let path = config_path_in(home, agent)
        .ok_or_else(|| format!("Unsupported assistant: {}", agent))?;
    let mut note = None;

    match agent {
        "claude" => {
            let helper = ensure_helper_script(hooks_dir)?;
            let cmd = format!("{} /agent/hook/claude", quote_cmd(&helper));
            let mut obj = read_json_object(&path)?;
            merge_nested_hooks(&mut obj, &CLAUDE_EVENTS, &cmd, HELPER_MARKER, 5);

            if include_statusline {
                let backup_path = hooks_dir.join(STATUSLINE_BACKUP_FILE);
                let prev_cmd = obj
                    .get("statusLine")
                    .and_then(|sl| sl.get("command"))
                    .and_then(Value::as_str)
                    .filter(|c| !c.contains(STATUSLINE_MARKER))
                    .map(str::to_string);
                if let Some(ref prev) = prev_cmd {
                    let _ = fs::write(
                        &backup_path,
                        json!({ "command": prev }).to_string(),
                    );
                }
                let saved_prev = prev_cmd.or_else(|| {
                    fs::read_to_string(&backup_path)
                        .ok()
                        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                        .and_then(|v| v.get("command").and_then(Value::as_str).map(str::to_string))
                });
                let sl_script = ensure_statusline_script(hooks_dir, saved_prev.as_deref())?;
                obj.insert(
                    "statusLine".to_string(),
                    json!({
                        "type": "command",
                        "command": quote_cmd(&sl_script)
                    }),
                );
            }
            write_json_atomic(&path, &obj)?;
        }
        "antigravity" => {
            let helper = ensure_helper_script(hooks_dir)?;
            let cmd = format!("{} /agent/hook/antigravity", quote_cmd(&helper));
            let handler = json!({
                "type": "command",
                "command": cmd,
                "timeout": 5
            });
            let grouped = json!([
                {
                    "matcher": "*",
                    "hooks": [handler.clone()]
                }
            ]);
            let mut obj = read_json_object(&path)?;
            obj.insert(
                ANTIGRAVITY_HOOK_KEY.to_string(),
                json!({
                    "enabled": true,
                    "SessionStart": [handler.clone()],
                    "PreInvocation": [handler.clone()],
                    "PostInvocation": [handler.clone()],
                    "PreToolUse": grouped.clone(),
                    "PostToolUse": grouped,
                    "Stop": [handler]
                }),
            );
            write_json_atomic(&path, &obj)?;
        }
        "gemini" => {
            let helper = ensure_helper_script(hooks_dir)?;
            let cmd = format!("{} /agent/hook/gemini", quote_cmd(&helper));
            let mut obj = read_json_object(&path)?;
            merge_nested_hooks(&mut obj, &GEMINI_EVENTS, &cmd, HELPER_MARKER, 5);
            write_json_atomic(&path, &obj)?;
        }
        "cursor" => {
            let helper = ensure_helper_script(hooks_dir)?;
            let cmd = format!("{} /agent/hook/cursor", quote_cmd(&helper));
            let mut obj = read_json_object(&path)?;
            merge_cursor_hooks(&mut obj, &CURSOR_EVENTS, &cmd, HELPER_MARKER);
            write_json_atomic(&path, &obj)?;
        }
        "codex" => {
            let helper = ensure_helper_script(hooks_dir)?;
            note = install_codex_toml(&path, &helper)?;
        }
        "opencode" => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
            }
            fs::write(&path, opencode_plugin_source())
                .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
        }
        _ => return Err(format!("Unsupported assistant: {}", agent)),
    }

    let mut info = inspect_in(home, agent);
    if note.is_some() {
        info.note = note;
    }
    Ok(info)
}

fn uninstall_in(
    home: &Path,
    hooks_dir: &Path,
    agent: &str,
) -> Result<AssistantIntegrationInfo, String> {
    let path = config_path_in(home, agent)
        .ok_or_else(|| format!("Unsupported assistant: {}", agent))?;

    match agent {
        "claude" | "gemini" | "cursor" => {
            if path.exists() {
                let mut obj = read_json_object(&path)?;
                remove_marked_hooks(&mut obj, HELPER_MARKER);
                if agent == "claude" {
                    let is_ours = obj
                        .get("statusLine")
                        .and_then(|sl| sl.get("command"))
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.contains(STATUSLINE_MARKER));
                    if is_ours {
                        let backup_path = hooks_dir.join(STATUSLINE_BACKUP_FILE);
                        let restored = fs::read_to_string(&backup_path)
                            .ok()
                            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                            .and_then(|v| v.get("command").and_then(Value::as_str).map(str::to_string));
                        match restored {
                            Some(cmd) => {
                                obj.insert(
                                    "statusLine".to_string(),
                                    json!({ "type": "command", "command": cmd }),
                                );
                            }
                            None => {
                                obj.remove("statusLine");
                            }
                        }
                        let _ = fs::remove_file(&backup_path);
                    }
                }
                write_json_atomic(&path, &obj)?;
            }
        }
        "antigravity" => {
            if path.exists() {
                let mut obj = read_json_object(&path)?;
                obj.remove(ANTIGRAVITY_HOOK_KEY);
                write_json_atomic(&path, &obj)?;
            }
        }
        "codex" => {
            uninstall_codex_toml(&path)?;
        }
        "opencode" => {
            if path.exists() {
                fs::remove_file(&path)
                    .map_err(|e| format!("Failed to remove {}: {}", path.display(), e))?;
            }
        }
        _ => return Err(format!("Unsupported assistant: {}", agent)),
    }

    Ok(inspect_in(home, agent))
}

pub fn install(
    agent: &str,
    hooks_dir: &Path,
    include_statusline: bool,
) -> Result<AssistantIntegrationInfo, String> {
    let home = home_dir().ok_or_else(|| "Could not locate user home directory".to_string())?;
    install_in(&home, hooks_dir, agent, include_statusline)
}

pub fn uninstall(agent: &str, hooks_dir: &Path) -> Result<AssistantIntegrationInfo, String> {
    let home = home_dir().ok_or_else(|| "Could not locate user home directory".to_string())?;
    uninstall_in(&home, hooks_dir, agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pixelhub-assistant-hooks-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn claude_merge_preserves_user_hooks_and_statusline() {
        let root = temp_dir("claude");
        let home = root.join("home");
        let hooks = root.join("hooks");
        let cfg = home.join(".claude").join("settings.json");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(
            &cfg,
            serde_json::to_string_pretty(&json!({
                "theme": "dark",
                "statusLine": { "type": "command", "command": "my-statusline.sh" },
                "hooks": {
                    "PreToolUse": [{ "hooks": [{ "type": "command", "command": "echo user" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let info = install_in(&home, &hooks, "claude", true).unwrap();
        assert!(info.installed);
        assert!(info.statusline_installed);

        // Idempotent second install.
        let info2 = install_in(&home, &hooks, "claude", true).unwrap();
        assert!(info2.installed);
        let obj = read_json_object(&cfg).unwrap();
        let pre = obj["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 2);

        // Uninstall restores user hook and user statusLine.
        let info3 = uninstall_in(&home, &hooks, "claude").unwrap();
        assert!(!info3.installed);
        assert!(!info3.statusline_installed);
        let after = read_json_object(&cfg).unwrap();
        assert_eq!(after["theme"], "dark");
        assert_eq!(after["statusLine"]["command"], "my-statusline.sh");
        assert_eq!(after["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn codex_refuses_to_overwrite_existing_notify() {
        let root = temp_dir("codex");
        let home = root.join("home");
        let hooks = root.join("hooks");
        let cfg = home.join(".codex").join("config.toml");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(&cfg, "model = \"o3\"\nnotify = [\"custom-notifier\"]\n").unwrap();

        let info = install_in(&home, &hooks, "codex", false).unwrap();
        assert!(!info.installed);
        assert!(info.note.is_some());
        assert!(fs::read_to_string(&cfg).unwrap().contains("custom-notifier"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn codex_install_and_uninstall_roundtrip() {
        let root = temp_dir("codex-rt");
        let home = root.join("home");
        let hooks = root.join("hooks");
        let cfg = home.join(".codex").join("config.toml");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(&cfg, "[features]\nfoo = true\n").unwrap();

        let info = install_in(&home, &hooks, "codex", false).unwrap();
        assert!(info.installed);
        let content = fs::read_to_string(&cfg).unwrap();
        assert!(content.find("notify").unwrap() < content.find("[features]").unwrap());

        let info2 = uninstall_in(&home, &hooks, "codex").unwrap();
        assert!(!info2.installed);
        assert!(fs::read_to_string(&cfg).unwrap().contains("[features]"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn opencode_plugin_create_and_delete() {
        let root = temp_dir("opencode");
        let home = root.join("home");
        let hooks = root.join("hooks");
        let info = install_in(&home, &hooks, "opencode", false).unwrap();
        assert!(info.installed);
        assert!(Path::new(&info.config_path).exists());

        let info2 = uninstall_in(&home, &hooks, "opencode").unwrap();
        assert!(!info2.installed);
        assert!(!Path::new(&info2.config_path).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn antigravity_hooks_merge_and_remove_preserves_other_hooks() {
        let root = temp_dir("antigravity");
        let home = root.join("home");
        let hooks = root.join("hooks");
        let cfg = home.join(".gemini").join("config").join("hooks.json");
        fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        fs::write(
            &cfg,
            serde_json::to_string_pretty(&json!({
                "user-linter": {
                    "PostToolUse": [{ "matcher": "edit_file", "hooks": [{ "command": "echo lint" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let info = install_in(&home, &hooks, "antigravity", false).unwrap();
        assert!(info.installed);
        assert!(info.detected);
        let obj = read_json_object(&cfg).unwrap();
        assert!(obj.contains_key("user-linter"));
        assert_eq!(obj[ANTIGRAVITY_HOOK_KEY]["enabled"], true);
        assert!(obj[ANTIGRAVITY_HOOK_KEY]["PreToolUse"].is_array());
        assert!(obj[ANTIGRAVITY_HOOK_KEY]["Stop"].is_array());

        let helper = helper_script_path(&hooks);
        let script = fs::read_to_string(&helper).unwrap();
        assert!(script.contains("/agent/hook/antigravity"));

        let info2 = uninstall_in(&home, &hooks, "antigravity").unwrap();
        assert!(!info2.installed);
        let after = read_json_object(&cfg).unwrap();
        assert!(after.contains_key("user-linter"));
        assert!(!after.contains_key(ANTIGRAVITY_HOOK_KEY));
        let _ = fs::remove_dir_all(&root);
    }
}
