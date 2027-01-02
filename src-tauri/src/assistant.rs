//! Local HTTP listener, multi-agent event adapters, session store, live screen
//! placeholders, and animated GIF encoder for AI coding assistant status (#76).
//!
//! Binds strictly to `127.0.0.1:47633` (like Dota 2 on 47631 and CS2 on 47632)
//! so hooks work out of the box without API tokens or blocking the agent.
//! Privacy: prompts, file paths, tool inputs, and command arguments are discarded
//! on ingest; only the short project folder name, tool name, model name, state,
//! and numeric metrics are kept in memory.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose, Engine as _};
use image::imageops::{resize, FilterType};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::assistant_hooks::{self, AssistantIntegrationInfo};
use crate::gif_frames::{self, AnimationFrame, MAX_GIF_FRAMES};

pub const ASSISTANT_PORT: u16 = 47633;
pub const DEFAULT_TIMEOUT_SECS: u64 = 600;
const MIN_TIMEOUT_SECS: u64 = 60;
const MAX_TIMEOUT_SECS: u64 = 7200;
const MAX_SESSIONS: usize = 16;
const MAX_GIF_CACHE: usize = 48;
const LCD_SIZE: u32 = 128;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 512 * 1024;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    Idle,
    Thinking,
    Working,
    Waiting,
    Done,
    Error,
}

impl AgentState {
    pub fn display_label(self) -> &'static str {
        match self {
            AgentState::Idle => "IDLE",
            AgentState::Thinking => "THINKING",
            AgentState::Working => "WORKING",
            AgentState::Waiting => "WAITING!",
            AgentState::Done => "DONE",
            AgentState::Error => "ERROR",
        }
    }

    pub fn priority(self) -> u8 {
        match self {
            AgentState::Waiting => 6,
            AgentState::Error => 5,
            AgentState::Working => 4,
            AgentState::Thinking => 3,
            AgentState::Done => 2,
            AgentState::Idle => 1,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantSession {
    pub session_id: String,
    pub agent: String,
    pub state: AgentState,
    pub tool: Option<String>,
    pub project: Option<String>,
    pub model: Option<String>,
    pub context_pct: Option<f32>,
    pub cost_usd: Option<f64>,
    pub limit_pct: Option<f32>,
    pub label: Option<String>,
    pub updated_at_ms: u64,
    pub age_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantStatus {
    pub listening: bool,
    pub port: u16,
    pub error: Option<String>,
    pub sessions: Vec<AssistantSession>,
}

#[derive(Debug, Clone)]
struct StoredSession {
    session_id: String,
    agent: String,
    state: AgentState,
    tool: Option<String>,
    project: Option<String>,
    model: Option<String>,
    context_pct: Option<f32>,
    cost_usd: Option<f64>,
    limit_pct: Option<f32>,
    label: Option<String>,
    updated_at: Instant,
    updated_at_ms: u64,
}

impl StoredSession {
    fn to_public(&self, now: Instant) -> AssistantSession {
        AssistantSession {
            session_id: self.session_id.clone(),
            agent: self.agent.clone(),
            state: self.state,
            tool: self.tool.clone(),
            project: self.project.clone(),
            model: self.model.clone(),
            context_pct: self.context_pct,
            cost_usd: self.cost_usd,
            limit_pct: self.limit_pct,
            label: self.label.clone(),
            updated_at_ms: self.updated_at_ms,
            age_secs: now.saturating_duration_since(self.updated_at).as_secs(),
        }
    }
}

#[derive(Default)]
struct StoreInner {
    listening: bool,
    server_error: Option<String>,
    timeout_secs: u64,
    sessions: HashMap<String, StoredSession>,
}

impl StoreInner {
    fn effective_timeout(&self) -> Duration {
        let secs = if self.timeout_secs == 0 {
            DEFAULT_TIMEOUT_SECS
        } else {
            self.timeout_secs
        };
        Duration::from_secs(secs.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS))
    }

    fn prune(&mut self, now: Instant) {
        let max_age = self.effective_timeout();
        self.sessions
            .retain(|_, s| now.saturating_duration_since(s.updated_at) < max_age);
    }

    fn sorted_sessions(&mut self, now: Instant) -> Vec<StoredSession> {
        self.prune(now);
        let mut list: Vec<StoredSession> = self.sessions.values().cloned().collect();
        list.sort_by(|a, b| {
            b.state
                .priority()
                .cmp(&a.state.priority())
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        list
    }

    fn enforce_cap(&mut self) {
        while self.sessions.len() > MAX_SESSIONS {
            // Prefer evicting oldest Idle/Done sessions first.
            let victim = self
                .sessions
                .iter()
                .min_by_key(|(_, s)| {
                    let bucket = match s.state {
                        AgentState::Idle => 0u8,
                        AgentState::Done => 1u8,
                        _ => 2u8,
                    };
                    (bucket, s.updated_at)
                })
                .map(|(k, _)| k.clone());
            if let Some(key) = victim {
                self.sessions.remove(&key);
            } else {
                break;
            }
        }
    }
}

static STORE: OnceLock<Mutex<StoreInner>> = OnceLock::new();
static SLOT_SESSIONS: LazyLock<Mutex<[Option<String>; 5]>> =
    LazyLock::new(|| Mutex::new([None, None, None, None, None]));
static GIF_CACHE: LazyLock<Mutex<Vec<(u64, String)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn store() -> &'static Mutex<StoreInner> {
    STORE.get_or_init(|| Mutex::new(StoreInner::default()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Sanitization & privacy helpers
// ---------------------------------------------------------------------------

/// Keeps only printable ASCII, collapsing whitespace and truncating to `max_len`.
fn sanitize_ascii(raw: &str, max_len: usize) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned.chars().take(max_len).collect())
}

/// Extracts strictly the final path segment (project folder name), never full paths.
fn extract_project_name(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed.rsplit(['/', '\\']).next()?;
    // Ignore bare Windows drive letters like "C:".
    if last.len() == 2 && last.ends_with(':') {
        return None;
    }
    let cleaned: String = last
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(24)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn normalize_agent(raw: Option<&str>) -> String {
    let candidate = raw.unwrap_or("custom").trim().to_ascii_lowercase();
    let cleaned: String = candidate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(20)
        .collect();
    match cleaned.as_str() {
        "" => "custom".to_string(),
        "claude-code" | "claudecode" | "claude_code" => "claude".to_string(),
        "gemini-cli" | "geminicli" | "gemini_cli" => "gemini".to_string(),
        "agy" | "antigravity-cli" | "antigravity_cli" => "antigravity".to_string(),
        "codex-cli" | "codexcli" | "codex_cli" | "openai-codex" => "codex".to_string(),
        "open-code" | "open_code" => "opencode".to_string(),
        other => other.to_string(),
    }
}

fn agent_display_name(agent: &str) -> String {
    match agent {
        "claude" => "CLAUDE".to_string(),
        "gemini" => "GEMINI".to_string(),
        "antigravity" => "ANTIGRAVITY".to_string(),
        "cursor" => "CURSOR".to_string(),
        "codex" => "CODEX".to_string(),
        "opencode" => "OPENCODE".to_string(),
        other => other.to_ascii_uppercase().chars().take(12).collect(),
    }
}

fn sanitize_session_id(raw: Option<&str>, agent: &str) -> String {
    if let Some(s) = raw {
        let cleaned: String = s
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
            .take(64)
            .collect();
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    format!("{}-default", agent)
}

fn str_at<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str))
}

fn f64_at(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_f64))
}

fn sanitize_pct(val: Option<f64>) -> Option<f32> {
    val.filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 100.0) as f32)
}

fn sanitize_cost(val: Option<f64>) -> Option<f64> {
    val.filter(|v| v.is_finite() && *v >= 0.0 && *v < 10_000.0)
}

// ---------------------------------------------------------------------------
// Event patch & adapters
// ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
struct EventPatch {
    session_id: String,
    agent: String,
    remove: bool,
    state: Option<AgentState>,
    clear_tool: bool,
    tool: Option<String>,
    project: Option<String>,
    model: Option<String>,
    context_pct: Option<f32>,
    cost_usd: Option<f64>,
    limit_pct: Option<f32>,
    label: Option<String>,
}

fn parse_state_str(raw: &str) -> Option<Result<AgentState, ()>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "idle" | "ready" | "start" | "started" => Some(Ok(AgentState::Idle)),
        "thinking" | "planning" | "reasoning" | "prompt" | "retry" => {
            Some(Ok(AgentState::Thinking))
        }
        "working" | "running" | "busy" | "tool" | "executing" => Some(Ok(AgentState::Working)),
        "waiting" | "approval" | "permission" | "input" | "question" | "blocked" => {
            Some(Ok(AgentState::Waiting))
        }
        "done" | "complete" | "completed" | "finished" | "stop" | "stopped" => {
            Some(Ok(AgentState::Done))
        }
        "error" | "failed" | "failure" | "err" => Some(Ok(AgentState::Error)),
        "end" | "ended" | "closed" | "exit" | "remove" | "deleted" => Some(Err(())),
        _ => None,
    }
}

fn parse_canonical_event(payload: &Value) -> Option<EventPatch> {
    let agent = normalize_agent(str_at(payload, &["agent", "source", "assistant"]));
    let session_id = sanitize_session_id(
        str_at(payload, &["session_id", "sessionId", "id"]),
        &agent,
    );

    let mut patch = EventPatch {
        session_id,
        agent,
        ..Default::default()
    };

    if let Some(state_str) = str_at(payload, &["state", "status"]) {
        match parse_state_str(state_str) {
            Some(Ok(s)) => {
                patch.state = Some(s);
                if s != AgentState::Working {
                    patch.clear_tool = true;
                }
            }
            Some(Err(())) => {
                patch.remove = true;
                return Some(patch);
            }
            None => {}
        }
    }

    if let Some(tool) = str_at(payload, &["tool", "tool_name"]) {
        patch.tool = sanitize_ascii(tool, 16);
    }
    if let Some(proj) = str_at(payload, &["project", "cwd", "workspace"]) {
        patch.project = extract_project_name(proj);
    }
    if let Some(model) = str_at(payload, &["model"]) {
        patch.model = sanitize_ascii(model, 20);
    }
    patch.context_pct = sanitize_pct(f64_at(payload, &["context_pct", "ctx_pct", "context"]));
    patch.cost_usd = sanitize_cost(f64_at(payload, &["cost_usd", "cost"]));
    patch.limit_pct = sanitize_pct(f64_at(payload, &["limit_pct", "limit"]));
    if let Some(label) = str_at(payload, &["label"]) {
        patch.label = sanitize_ascii(label, 20);
    }

    if patch.state.is_none()
        && patch.tool.is_none()
        && patch.project.is_none()
        && patch.model.is_none()
        && patch.context_pct.is_none()
        && patch.cost_usd.is_none()
        && patch.limit_pct.is_none()
        && patch.label.is_none()
    {
        return None;
    }

    Some(patch)
}

fn parse_claude_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["hook_event_name", "event", "type"])?;
    // Ignore SubagentStop so a subagent finishing doesn't mark the parent done.
    if event == "SubagentStop" {
        return None;
    }
    let agent = "claude".to_string();
    let session_id = sanitize_session_id(str_at(payload, &["session_id", "sessionId"]), &agent);
    let project = str_at(payload, &["cwd"]).and_then(extract_project_name);
    let tool = str_at(payload, &["tool_name", "tool"]).and_then(|s| sanitize_ascii(s, 16));

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        ..Default::default()
    };

    match event {
        "SessionStart" => {
            patch.state = Some(AgentState::Idle);
            patch.clear_tool = true;
        }
        "UserPromptSubmit" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "PreToolUse" => {
            patch.state = Some(AgentState::Working);
            patch.tool = tool;
        }
        "PostToolUse" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "PostToolUseFailure" => {
            patch.state = Some(AgentState::Error);
            patch.tool = tool;
        }
        "PermissionRequest" | "Notification" => {
            patch.state = Some(AgentState::Waiting);
            if let Some(nt) = str_at(payload, &["notification_type"]) {
                patch.tool = sanitize_ascii(
                    match nt {
                        "permission_prompt" => "Approve",
                        "idle_prompt" => "Reply",
                        other => other,
                    },
                    16,
                );
            }
        }
        "Stop" => {
            patch.state = Some(AgentState::Done);
            patch.clear_tool = true;
        }
        "SessionEnd" => {
            patch.remove = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn parse_claude_statusline(payload: &Value) -> Option<EventPatch> {
    let agent = "claude".to_string();
    let session_id = sanitize_session_id(str_at(payload, &["session_id", "sessionId"]), &agent);

    let model = payload
        .get("model")
        .and_then(|m| {
            m.as_str()
                .or_else(|| str_at(m, &["display_name", "id", "name"]))
        })
        .and_then(|s| sanitize_ascii(s, 20));

    let cost_usd = sanitize_cost(
        payload
            .get("cost")
            .and_then(|c| f64_at(c, &["total_cost_usd", "cost_usd"]))
            .or_else(|| f64_at(payload, &["cost_usd"])),
    );

    let context_pct = sanitize_pct(payload.get("context_window").and_then(|cw| {
        f64_at(cw, &["used_percentage"]).or_else(|| {
            let size = f64_at(cw, &["context_window_size"])?;
            if size <= 0.0 {
                return None;
            }
            let usage = cw.get("current_usage")?;
            let input = f64_at(usage, &["input_tokens"]).unwrap_or(0.0);
            let cache_read = f64_at(usage, &["cache_read_input_tokens"]).unwrap_or(0.0);
            let cache_create = f64_at(usage, &["cache_creation_input_tokens"]).unwrap_or(0.0);
            Some((input + cache_read + cache_create) / size * 100.0)
        })
    }));

    let limit_pct = sanitize_pct(
        payload
            .get("rate_limits")
            .and_then(|rl| {
                rl.get("five_hour")
                    .and_then(|fh| f64_at(fh, &["used_percentage", "pct"]))
                    .or_else(|| {
                        rl.get("seven_day")
                            .and_then(|sd| f64_at(sd, &["used_percentage", "pct"]))
                    })
                    .or_else(|| f64_at(rl, &["used_percentage", "pct"]))
            })
            .or_else(|| {
                payload
                    .get("limits")
                    .and_then(|l| f64_at(l, &["used_percentage", "pct"]))
            }),
    );

    let project = payload
        .get("workspace")
        .and_then(|w| str_at(w, &["current_dir", "project_dir"]))
        .or_else(|| str_at(payload, &["cwd"]))
        .and_then(extract_project_name);

    if model.is_none()
        && cost_usd.is_none()
        && context_pct.is_none()
        && limit_pct.is_none()
        && project.is_none()
    {
        return None;
    }

    Some(EventPatch {
        session_id,
        agent,
        state: None, // Don't clobber active state; apply_patch creates Idle if new.
        model,
        cost_usd,
        context_pct,
        limit_pct,
        project,
        ..Default::default()
    })
}

fn parse_gemini_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["hook_event_name", "event", "type"])?;
    let agent = "gemini".to_string();
    let session_id = sanitize_session_id(str_at(payload, &["session_id", "sessionId"]), &agent);
    let project = str_at(payload, &["cwd"]).and_then(extract_project_name);
    let tool = str_at(payload, &["tool_name", "tool"]).and_then(|s| sanitize_ascii(s, 16));

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        ..Default::default()
    };

    match event {
        "SessionStart" => {
            patch.state = Some(AgentState::Idle);
            patch.clear_tool = true;
        }
        "BeforeAgent" | "BeforeModel" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "BeforeTool" => {
            patch.state = Some(AgentState::Working);
            patch.tool = tool;
        }
        "AfterTool" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "Notification" => {
            patch.state = Some(AgentState::Waiting);
        }
        "AfterAgent" => {
            patch.state = Some(AgentState::Done);
            patch.clear_tool = true;
        }
        "SessionEnd" => {
            patch.remove = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn parse_cursor_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["hook_event_name", "event", "type"])?;
    let agent = "cursor".to_string();
    let session_id = sanitize_session_id(
        str_at(payload, &["conversation_id", "generation_id", "session_id"]),
        &agent,
    );
    let project = payload
        .get("workspace_roots")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .or_else(|| str_at(payload, &["cwd"]))
        .and_then(extract_project_name);
    let tool = str_at(payload, &["tool_name", "tool"]).and_then(|s| sanitize_ascii(s, 16));
    let model = str_at(payload, &["model"]).and_then(|s| sanitize_ascii(s, 20));

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        model,
        ..Default::default()
    };

    match event {
        "beforeSubmitPrompt" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "preToolUse" | "beforeShellExecution" | "beforeMCPExecution" | "beforeReadFile" => {
            patch.state = Some(AgentState::Working);
            patch.tool = tool.or_else(|| {
                Some(
                    match event {
                        "beforeShellExecution" => "Shell",
                        "beforeMCPExecution" => "MCP",
                        "beforeReadFile" => "Read",
                        _ => "Tool",
                    }
                    .to_string(),
                )
            });
        }
        "postToolUse" | "afterFileEdit" | "afterShellExecution" | "afterMCPExecution" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "postToolUseFailure" => {
            patch.state = Some(AgentState::Error);
            patch.tool = tool;
        }
        "stop" => {
            let status = str_at(payload, &["status"]).unwrap_or("");
            patch.state = Some(if status.eq_ignore_ascii_case("error") {
                AgentState::Error
            } else {
                AgentState::Done
            });
            patch.clear_tool = true;
        }
        "sessionEnd" => {
            patch.remove = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn parse_codex_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["type", "hook_event_name", "event"])?;
    let agent = "codex".to_string();
    let session_id = sanitize_session_id(
        str_at(payload, &["thread-id", "thread_id", "session_id", "sessionId"]),
        &agent,
    );
    let project = str_at(payload, &["cwd"]).and_then(extract_project_name);
    let tool = str_at(payload, &["tool_name", "tool"]).and_then(|s| sanitize_ascii(s, 16));

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        ..Default::default()
    };

    match event {
        "SessionStart" => {
            patch.state = Some(AgentState::Idle);
            patch.clear_tool = true;
        }
        "UserPromptSubmit" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "PreToolUse" => {
            patch.state = Some(AgentState::Working);
            patch.tool = tool;
        }
        "PostToolUse" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "approval-requested" | "Notification" | "PermissionRequest" => {
            patch.state = Some(AgentState::Waiting);
        }
        "agent-turn-complete" | "Stop" => {
            patch.state = Some(AgentState::Done);
            patch.clear_tool = true;
        }
        "SessionEnd" => {
            patch.remove = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn parse_opencode_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["event", "type", "hook_event_name"])?;
    let props = payload.get("properties").unwrap_or(payload);
    let agent = "opencode".to_string();
    let session_id = sanitize_session_id(
        str_at(payload, &["session_id", "sessionID"])
            .or_else(|| str_at(props, &["session_id", "sessionID"])),
        &agent,
    );
    let project = str_at(payload, &["cwd", "project"])
        .or_else(|| str_at(props, &["cwd", "project"]))
        .and_then(extract_project_name);

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        ..Default::default()
    };

    match event {
        "session.created" => {
            patch.state = Some(AgentState::Idle);
            patch.clear_tool = true;
        }
        "session.status" => {
            let status_kind = props
                .get("status")
                .and_then(|s| s.as_str().or_else(|| str_at(s, &["type"])))
                .or_else(|| str_at(payload, &["status"]))
                .unwrap_or("busy");
            patch.state = Some(match status_kind {
                "idle" => AgentState::Done,
                "retry" | "thinking" => AgentState::Thinking,
                _ => AgentState::Working,
            });
            if patch.state != Some(AgentState::Working) {
                patch.clear_tool = true;
            }
        }
        "permission.asked" | "permission.updated" => {
            patch.state = Some(AgentState::Waiting);
        }
        "session.idle" => {
            patch.state = Some(AgentState::Done);
            patch.clear_tool = true;
        }
        "session.error" => {
            patch.state = Some(AgentState::Error);
            patch.clear_tool = true;
        }
        "session.deleted" => {
            patch.remove = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn friendly_antigravity_tool(name: &str) -> String {
    match name {
        "run_command" => "Run".to_string(),
        "edit_file" => "Edit".to_string(),
        "write_file" => "Write".to_string(),
        "read_file" => "Read".to_string(),
        "search_web" => "Search".to_string(),
        "invoke_subagent" => "Agent".to_string(),
        other => sanitize_ascii(other, 16).unwrap_or_else(|| "Tool".to_string()),
    }
}

fn parse_antigravity_hook(payload: &Value) -> Option<EventPatch> {
    let event = str_at(payload, &["hookEventName", "hook_event_name", "event"])?;
    let agent = "antigravity".to_string();
    let session_id = sanitize_session_id(
        str_at(payload, &["conversationId", "conversation_id", "session_id"]),
        &agent,
    );
    let project = payload
        .get("workspacePaths")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .or_else(|| str_at(payload, &["cwd"]))
        .and_then(extract_project_name);
    let model = str_at(payload, &["modelName", "model"])
        .filter(|m| !m.eq_ignore_ascii_case("auto"))
        .and_then(|s| sanitize_ascii(s, 20));
    let err_non_empty = str_at(payload, &["error"]).is_some_and(|e| !e.trim().is_empty());

    let mut patch = EventPatch {
        session_id,
        agent,
        project,
        model,
        ..Default::default()
    };

    match event {
        "SessionStart" => {
            patch.state = Some(AgentState::Idle);
            patch.clear_tool = true;
        }
        "PreInvocation" | "PostInvocation" => {
            patch.state = Some(AgentState::Thinking);
            patch.clear_tool = true;
        }
        "PreToolUse" => {
            let tool_name = payload
                .get("toolCall")
                .and_then(|tc| str_at(tc, &["name"]))
                .or_else(|| str_at(payload, &["tool_name", "tool"]))
                .unwrap_or("");
            if matches!(tool_name, "ask_question" | "notify_user" | "request_user_input") {
                patch.state = Some(AgentState::Waiting);
                patch.tool = Some("Question".to_string());
            } else {
                patch.state = Some(AgentState::Working);
                patch.tool = (!tool_name.is_empty()).then(|| friendly_antigravity_tool(tool_name));
            }
        }
        "PostToolUse" => {
            patch.state = Some(if err_non_empty {
                AgentState::Error
            } else {
                AgentState::Thinking
            });
            patch.clear_tool = true;
        }
        "Stop" => {
            let reason = str_at(payload, &["terminationReason"]).unwrap_or("");
            patch.state = Some(if err_non_empty || reason.eq_ignore_ascii_case("ERROR") {
                AgentState::Error
            } else {
                AgentState::Done
            });
            patch.clear_tool = true;
        }
        _ => return None,
    }

    Some(patch)
}

fn route_and_parse(path: &str, payload: &Value) -> Option<EventPatch> {
    match path {
        "/agent/event" => parse_canonical_event(payload),
        "/agent/hook/claude" => parse_claude_hook(payload),
        "/agent/statusline/claude" => parse_claude_statusline(payload),
        "/agent/hook/gemini" => parse_gemini_hook(payload),
        "/agent/hook/antigravity" => parse_antigravity_hook(payload),
        "/agent/hook/cursor" => parse_cursor_hook(payload),
        "/agent/hook/codex" => parse_codex_hook(payload),
        "/agent/hook/opencode" => parse_opencode_hook(payload),
        _ => None,
    }
}

fn apply_patch(patch: EventPatch) {
    let now = Instant::now();
    let ts = now_ms();
    let mut inner = lock(store());
    inner.prune(now);

    if patch.remove {
        inner.sessions.remove(&patch.session_id);
        return;
    }

    let entry = inner
        .sessions
        .entry(patch.session_id.clone())
        .or_insert_with(|| StoredSession {
            session_id: patch.session_id.clone(),
            agent: patch.agent.clone(),
            state: patch.state.unwrap_or(AgentState::Idle),
            tool: None,
            project: None,
            model: None,
            context_pct: None,
            cost_usd: None,
            limit_pct: None,
            label: None,
            updated_at: now,
            updated_at_ms: ts,
        });

    entry.agent = patch.agent;
    if let Some(state) = patch.state {
        entry.state = state;
    }
    if patch.clear_tool {
        entry.tool = None;
    }
    if patch.tool.is_some() {
        entry.tool = patch.tool;
    }
    if patch.project.is_some() {
        entry.project = patch.project;
    }
    if patch.model.is_some() {
        entry.model = patch.model;
    }
    if patch.context_pct.is_some() {
        entry.context_pct = patch.context_pct;
    }
    if patch.cost_usd.is_some() {
        entry.cost_usd = patch.cost_usd;
    }
    if patch.limit_pct.is_some() {
        entry.limit_pct = patch.limit_pct;
    }
    if patch.label.is_some() {
        entry.label = patch.label;
    }
    entry.updated_at = now;
    entry.updated_at_ms = ts;

    inner.enforce_cap();
}

// ---------------------------------------------------------------------------
// Formatting & live_screen.rs placeholders
// ---------------------------------------------------------------------------

fn format_ctx(pct: Option<f32>) -> Option<String> {
    pct.map(|p| format!("{:.0}%", p))
}

fn format_cost(cost: Option<f64>) -> Option<String> {
    cost.map(|c| {
        if c < 10.0 {
            format!("${:.2}", c)
        } else {
            format!("${:.1}", c)
        }
    })
}

fn format_limit(pct: Option<f32>) -> Option<String> {
    pct.map(|p| format!("L{:.0}%", p))
}

fn format_meta(s: &StoredSession) -> Option<String> {
    let mut parts: Vec<String> = Vec::with_capacity(2);
    if let Some(ctx) = format_ctx(s.context_pct) {
        parts.push(ctx);
    }
    if let Some(cost) = format_cost(s.cost_usd) {
        parts.push(cost);
    } else if let Some(lim) = format_limit(s.limit_pct) {
        parts.push(lim);
    }
    if !parts.is_empty() {
        return Some(parts.join(" "));
    }
    if let Some(ref model) = s.model {
        return Some(model.chars().take(16).collect());
    }
    if let Some(ref project) = s.project {
        if project.is_ascii() {
            return Some(project.chars().take(16).collect());
        }
    }
    if let Some(ref tool) = s.tool {
        return Some(tool.chars().take(16).collect());
    }
    None
}

fn session_field(s: &StoredSession, field: &str) -> Option<Option<String>> {
    Some(match field {
        "status" => Some(s.state.display_label().to_string()),
        "name" => Some(agent_display_name(&s.agent)),
        "tool" => s.tool.clone().or_else(|| Some(s.state.display_label().to_string())),
        "project" => s
            .project
            .as_deref()
            .filter(|p| p.is_ascii())
            .map(|p| p.to_string()),
        "model" => s.model.clone(),
        "ctx" => format_ctx(s.context_pct),
        "cost" => format_cost(s.cost_usd),
        "limit" => format_limit(s.limit_pct),
        "meta" => format_meta(s),
        _ => return None,
    })
}

const GLOBAL_KEYS: [&str; 10] = [
    "agent_status",
    "agent_name",
    "agent_tool",
    "agent_project",
    "agent_model",
    "agent_ctx",
    "agent_cost",
    "agent_limit",
    "agent_meta",
    "agent_count",
];

const CLAUDE_ALIAS_KEYS: [&str; 4] = ["claude_status", "claude_ctx", "claude_cost", "claude_limit"];

const SLOT_FIELDS: [&str; 9] = [
    "status", "name", "tool", "project", "model", "ctx", "cost", "limit", "meta",
];

fn parse_slot_key(key: &str) -> Option<(usize, &str)> {
    let rest = key.strip_prefix("agent_s")?;
    let (digit, field) = rest.split_once('_')?;
    let slot: usize = digit.parse().ok()?;
    if slot < 5 && SLOT_FIELDS.contains(&field) {
        Some((slot, field))
    } else {
        None
    }
}

pub fn is_assistant_placeholder(key: &str) -> bool {
    GLOBAL_KEYS.contains(&key)
        || CLAUDE_ALIAS_KEYS.contains(&key)
        || parse_slot_key(key).is_some()
}

/// Returns `None` for unknown keys; `Some(None)` when no session/value is available.
pub fn placeholder_value(key: &str) -> Option<Option<String>> {
    let now = Instant::now();
    let mut inner = lock(store());
    let sorted = inner.sorted_sessions(now);

    if key == "agent_count" {
        return Some(Some(sorted.len().to_string()));
    }

    if let Some((slot, field)) = parse_slot_key(key) {
        let session_id = lock(&SLOT_SESSIONS)[slot].clone();
        let session = session_id
            .as_deref()
            .and_then(|id| sorted.iter().find(|s| s.session_id == id))
            .or_else(|| sorted.get(slot));
        return Some(session.and_then(|s| session_field(s, field)).flatten());
    }

    if let Some(field) = key.strip_prefix("agent_") {
        let primary = sorted.first();
        return Some(primary.and_then(|s| session_field(s, field)).flatten());
    }

    if let Some(field) = key.strip_prefix("claude_") {
        let target = sorted
            .iter()
            .find(|s| s.agent == "claude")
            .or_else(|| sorted.first());
        return Some(target.and_then(|s| session_field(s, field)).flatten());
    }

    None
}

// ---------------------------------------------------------------------------
// HTTP server on 127.0.0.1:47633
// ---------------------------------------------------------------------------

pub fn start_server() {
    tauri::async_runtime::spawn(async move {
        match TcpListener::bind(("127.0.0.1", ASSISTANT_PORT)).await {
            Ok(listener) => {
                {
                    let mut inner = lock(store());
                    inner.listening = true;
                    inner.server_error = None;
                }
                serve(listener).await;
            }
            Err(e) => {
                let mut inner = lock(store());
                inner.listening = false;
                inner.server_error = Some(format!("Port {} is not available: {}", ASSISTANT_PORT, e));
            }
        }
    });
}

async fn serve(listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tauri::async_runtime::spawn(async move {
                    let _ = handle_connection(stream).await;
                });
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
}

async fn handle_connection(mut stream: TcpStream) -> std::io::Result<()> {
    let req = match tokio::time::timeout(REQUEST_TIMEOUT, read_http_request(&mut stream)).await {
        Ok(Ok(Some(req))) => req,
        _ => {
            write_json(&mut stream, 400, "Bad Request", &json!({ "ok": false })).await?;
            return stream.shutdown().await;
        }
    };

    if req.method == "GET" && req.path == "/health" {
        write_json(
            &mut stream,
            200,
            "OK",
            &json!({ "ok": true, "port": ASSISTANT_PORT }),
        )
        .await?;
        return stream.shutdown().await;
    }

    if req.method != "POST" {
        write_json(&mut stream, 405, "Method Not Allowed", &json!({ "ok": false })).await?;
        return stream.shutdown().await;
    }

    if let Ok(payload) = serde_json::from_slice::<Value>(&req.body) {
        if let Some(patch) = route_and_parse(&req.path, &payload) {
            apply_patch(patch);
        }
    }

    // Always return 200 OK quickly so hooks never stall or show errors to the user.
    write_json(&mut stream, 200, "OK", &json!({ "ok": true })).await?;
    stream.shutdown().await
}

struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> std::io::Result<Option<HttpRequest>> {
    let mut data = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if data.len() > MAX_HEADER_BYTES {
            return Ok(None);
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..n]);
    };

    let head = String::from_utf8_lossy(&data[..header_end]);
    let mut lines = head.lines();
    let Some(first_line) = lines.next() else {
        return Ok(None);
    };
    let mut first = first_line.split_whitespace();
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Ok(None);
    };
    let method = method.to_string();
    let path = target.split('?').next().unwrap_or(target).to_string();

    if method == "GET" {
        return Ok(Some(HttpRequest {
            method,
            path,
            body: Vec::new(),
        }));
    }

    let length = lines
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);

    if length > MAX_BODY_BYTES {
        return Ok(None);
    }

    while data.len() < header_end + length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..n]);
    }

    Ok(Some(HttpRequest {
        method,
        path,
        body: data[header_end..header_end + length].to_vec(),
    }))
}

async fn write_json(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &Value,
) -> std::io::Result<()> {
    let bytes = body.to_string().into_bytes();
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        reason,
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&bytes).await
}

// ---------------------------------------------------------------------------
// GIF encoding helper (cached in memory by content hash)
// ---------------------------------------------------------------------------

fn hash_frames(frames: &[String], delay_ms: u32, size: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in delay_ms.to_le_bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    for b in size.to_le_bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    for f in frames {
        for b in f.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn encode_frames_cached(frames: Vec<String>, delay_ms: u32, size: u32) -> Result<String, String> {
    if frames.is_empty() {
        return Err("No frames provided".to_string());
    }
    let delay_ms = delay_ms.clamp(20, 2000);
    let target_size = size.clamp(16, 480);
    let key = hash_frames(&frames, delay_ms, target_size);
    if let Some((_, url)) = lock(&GIF_CACHE).iter().find(|(k, _)| *k == key) {
        return Ok(url.clone());
    }

    let mut anim_frames = Vec::with_capacity(frames.len().min(MAX_GIF_FRAMES));
    for raw in frames.into_iter().take(MAX_GIF_FRAMES) {
        let bytes = gif_frames::decode_base64_bytes(&raw)?;
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode frame: {}", e))?
            .to_rgba8();
        let rgba = if img.dimensions() == (target_size, target_size) {
            img
        } else {
            resize(&img, target_size, target_size, FilterType::Nearest)
        };
        anim_frames.push(AnimationFrame { rgba, delay_ms });
    }

    let gif_bytes = gif_frames::encode_animated_gif(&anim_frames)?;
    let url = format!(
        "data:image/gif;base64,{}",
        general_purpose::STANDARD.encode(gif_bytes)
    );

    let mut cache = lock(&GIF_CACHE);
    if cache.len() >= MAX_GIF_CACHE {
        cache.remove(0);
    }
    cache.push((key, url.clone()));
    Ok(url)
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_assistant_status(timeout_secs: Option<u64>) -> AssistantStatus {
    let now = Instant::now();
    let mut inner = lock(store());
    if let Some(secs) = timeout_secs {
        inner.timeout_secs = secs.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS);
    }
    let listening = inner.listening;
    let error = inner.server_error.clone();
    let sessions = inner
        .sorted_sessions(now)
        .into_iter()
        .map(|s| s.to_public(now))
        .collect();
    AssistantStatus {
        listening,
        port: ASSISTANT_PORT,
        error,
        sessions,
    }
}

#[tauri::command]
pub fn sync_assistant_slots(slots: Vec<Option<String>>) -> Result<(), String> {
    let mut arr: [Option<String>; 5] = [None, None, None, None, None];
    for (i, v) in slots.into_iter().take(5).enumerate() {
        arr[i] = v.filter(|s| !s.trim().is_empty());
    }
    *lock(&SLOT_SESSIONS) = arr;
    Ok(())
}

#[tauri::command]
pub fn simulate_assistant_event(payload: Value) -> Result<(), String> {
    let patch = parse_canonical_event(&payload)
        .ok_or_else(|| "Invalid assistant event payload".to_string())?;
    apply_patch(patch);
    Ok(())
}

#[tauri::command]
pub fn clear_assistant_sessions() -> Result<(), String> {
    lock(store()).sessions.clear();
    *lock(&SLOT_SESSIONS) = [None, None, None, None, None];
    Ok(())
}

#[tauri::command]
pub async fn encode_agent_gif(
    frames: Vec<String>,
    delay_ms: u32,
    size: Option<u32>,
) -> Result<String, String> {
    let target_size = size.unwrap_or(LCD_SIZE);
    tokio::task::spawn_blocking(move || encode_frames_cached(frames, delay_ms, target_size))
        .await
        .map_err(|e| format!("Failed to encode mascot GIF: {}", e))?
}

fn hooks_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| d.join("hooks"))
        .map_err(|e| format!("No app data folder: {}", e))
}

#[tauri::command]
pub fn get_assistant_integrations(app: AppHandle) -> Vec<AssistantIntegrationInfo> {
    let dir = hooks_dir(&app).ok();
    assistant_hooks::list_integrations(dir.as_deref())
}

#[tauri::command]
pub fn install_assistant_hooks(
    app: AppHandle,
    agent: String,
    include_statusline: Option<bool>,
) -> Result<AssistantIntegrationInfo, String> {
    let dir = hooks_dir(&app)?;
    assistant_hooks::install(&agent, &dir, include_statusline.unwrap_or(false))
}

#[tauri::command]
pub fn uninstall_assistant_hooks(
    app: AppHandle,
    agent: String,
) -> Result<AssistantIntegrationInfo, String> {
    let dir = hooks_dir(&app)?;
    assistant_hooks::uninstall(&agent, &dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_hooks_and_discards_prompts() {
        let prompt = json!({
            "session_id": "s-1",
            "hook_event_name": "UserPromptSubmit",
            "prompt": "super secret prompt",
            "cwd": "C:\\Users\\alice\\projects\\my-app"
        });
        let p = parse_claude_hook(&prompt).unwrap();
        assert_eq!(p.agent, "claude");
        assert_eq!(p.state, Some(AgentState::Thinking));
        assert_eq!(p.project.as_deref(), Some("my-app"));
        assert!(p.label.is_none());

        let tool = json!({
            "session_id": "s-1",
            "hook_event_name": "PreToolUse",
            "tool_name": "Edit",
            "tool_input": { "file_path": "/secret/key.pem" }
        });
        let p = parse_claude_hook(&tool).unwrap();
        assert_eq!(p.state, Some(AgentState::Working));
        assert_eq!(p.tool.as_deref(), Some("Edit"));

        let sub = json!({ "session_id": "s-1", "hook_event_name": "SubagentStop" });
        assert!(parse_claude_hook(&sub).is_none());

        let end = json!({ "session_id": "s-1", "hook_event_name": "SessionEnd" });
        assert!(parse_claude_hook(&end).unwrap().remove);
    }

    #[test]
    fn parses_claude_statusline_metrics_and_computed_context() {
        let payload = json!({
            "session_id": "sl-1",
            "model": { "display_name": "Opus 4.5" },
            "cost": { "total_cost_usd": 1.23 },
            "context_window": {
                "context_window_size": 200000,
                "current_usage": {
                    "input_tokens": 50000,
                    "cache_read_input_tokens": 30000,
                    "cache_creation_input_tokens": 20000
                }
            },
            "rate_limits": { "five_hour": { "used_percentage": 24.5 } },
            "workspace": { "current_dir": "/home/dev/pixelhub" }
        });
        let p = parse_claude_statusline(&payload).unwrap();
        assert!(p.state.is_none());
        assert_eq!(p.model.as_deref(), Some("Opus 4.5"));
        assert_eq!(p.cost_usd, Some(1.23));
        assert_eq!(p.context_pct, Some(50.0));
        assert_eq!(p.limit_pct, Some(24.5));
        assert_eq!(p.project.as_deref(), Some("pixelhub"));
    }

    #[test]
    fn parses_gemini_cursor_codex_opencode_hooks() {
        let gem = parse_gemini_hook(&json!({
            "session_id": "g1",
            "hook_event_name": "BeforeTool",
            "tool_name": "run_shell"
        }))
        .unwrap();
        assert_eq!(gem.agent, "gemini");
        assert_eq!(gem.state, Some(AgentState::Working));

        let cur = parse_cursor_hook(&json!({
            "conversation_id": "c1",
            "hook_event_name": "beforeShellExecution",
            "workspace_roots": ["/repo/webapp"]
        }))
        .unwrap();
        assert_eq!(cur.agent, "cursor");
        assert_eq!(cur.state, Some(AgentState::Working));
        assert_eq!(cur.project.as_deref(), Some("webapp"));

        let cur_err = parse_cursor_hook(&json!({
            "conversation_id": "c1",
            "hook_event_name": "stop",
            "status": "error"
        }))
        .unwrap();
        assert_eq!(cur_err.state, Some(AgentState::Error));

        let codex = parse_codex_hook(&json!({
            "thread-id": "x1",
            "type": "agent-turn-complete",
            "cwd": "C:\\code\\api"
        }))
        .unwrap();
        assert_eq!(codex.agent, "codex");
        assert_eq!(codex.state, Some(AgentState::Done));
        assert_eq!(codex.project.as_deref(), Some("api"));

        let oc = parse_opencode_hook(&json!({
            "event": "permission.asked",
            "properties": { "sessionID": "o1" }
        }))
        .unwrap();
        assert_eq!(oc.agent, "opencode");
        assert_eq!(oc.state, Some(AgentState::Waiting));
    }

    #[test]
    fn recognizes_all_assistant_placeholders() {
        assert!(is_assistant_placeholder("agent_status"));
        assert!(is_assistant_placeholder("agent_meta"));
        assert!(is_assistant_placeholder("agent_count"));
        assert!(is_assistant_placeholder("agent_s0_status"));
        assert!(is_assistant_placeholder("agent_s4_meta"));
        assert!(is_assistant_placeholder("claude_status"));
        assert!(is_assistant_placeholder("claude_limit"));
        assert!(!is_assistant_placeholder("agent_s5_status"));
        assert!(!is_assistant_placeholder("agent_unknown"));
    }

    #[test]
    fn extract_project_name_handles_paths_and_drive_roots() {
        assert_eq!(extract_project_name("C:\\Users\\a\\repo\\").as_deref(), Some("repo"));
        assert_eq!(extract_project_name("/home/u/pixelhub").as_deref(), Some("pixelhub"));
        assert_eq!(extract_project_name("C:\\"), None);
        assert_eq!(extract_project_name(""), None);
    }

    #[test]
    fn parses_antigravity_hooks_and_discards_sensitive_fields() {
        let start = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "SessionStart",
            "workspacePaths": ["C:\\work\\pixelhub"],
            "modelName": "auto",
            "lastUserInput": "secret prompt",
            "transcriptPath": "C:\\secret\\transcript.jsonl"
        }))
        .unwrap();
        assert_eq!(start.agent, "antigravity");
        assert_eq!(start.session_id, "conv-1");
        assert_eq!(start.state, Some(AgentState::Idle));
        assert_eq!(start.project.as_deref(), Some("pixelhub"));
        assert!(start.model.is_none());
        assert!(start.label.is_none());

        let pre_inv = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "PreInvocation",
            "modelName": "Gemini 2.5"
        }))
        .unwrap();
        assert_eq!(pre_inv.state, Some(AgentState::Thinking));
        assert_eq!(pre_inv.model.as_deref(), Some("Gemini 2.5"));

        let tool = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "run_command", "args": { "CommandLine": "secret" } }
        }))
        .unwrap();
        assert_eq!(tool.state, Some(AgentState::Working));
        assert_eq!(tool.tool.as_deref(), Some("Run"));

        let ask = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "PreToolUse",
            "toolCall": { "name": "ask_question" }
        }))
        .unwrap();
        assert_eq!(ask.state, Some(AgentState::Waiting));
        assert_eq!(ask.tool.as_deref(), Some("Question"));

        let post_err = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "PostToolUse",
            "error": "exit status 1"
        }))
        .unwrap();
        assert_eq!(post_err.state, Some(AgentState::Error));

        let stop_ok = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "Stop",
            "terminationReason": "NO_TOOL_CALL"
        }))
        .unwrap();
        assert_eq!(stop_ok.state, Some(AgentState::Done));

        let stop_err = parse_antigravity_hook(&json!({
            "conversationId": "conv-1",
            "hookEventName": "Stop",
            "terminationReason": "ERROR"
        }))
        .unwrap();
        assert_eq!(stop_err.state, Some(AgentState::Error));
    }
}
