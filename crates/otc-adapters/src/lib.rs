pub mod antigravity;
pub mod claude;
pub mod codex;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use otc_atif::{AtifAction, AtifStep, CompactionInfo, ContentBlock, StepMetrics, StepSource};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Platform {
    #[serde(rename = "claude-code")]
    Claude,
    Antigravity,
    Codex,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
        }
    }

    pub fn parse_flag(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Some(Self::Claude),
            "antigravity" | "agy" => Some(Self::Antigravity),
            "codex" | "codex-cli" => Some(Self::Codex),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedHookInput {
    pub platform: Platform,
    pub event: String,
    pub session_id: String,
    pub cwd: PathBuf,
    #[serde(default)]
    pub workspace_paths: Vec<PathBuf>,
    #[serde(default)]
    pub transcript_path: Option<PathBuf>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_transcript_path: Option<PathBuf>,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub last_assistant_message: Option<String>,
    #[serde(default)]
    pub termination_reason: Option<String>,
    #[serde(default)]
    pub stop_hook_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingAction {
    pub step_id: u64,
    pub action: AtifAction,
}

#[derive(Debug, Clone, Default)]
pub struct ParseBatch {
    pub steps: Vec<AtifStep>,
    pub discovered_subagents: Vec<SubagentRef>,
    pub models_used: Vec<String>,
    pub next_step_id: u64,
    pub token_summary: StepMetrics,
    pub turn_delta: u64,
    pub last_test_command: Option<String>,
    pub last_test_exit_code: Option<i32>,
    pub last_build_exit_code: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubagentRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct ParseContext {
    pub next_step_id: u64,
    pub include_thinking: bool,
    pub pending_actions: BTreeMap<String, PendingAction>,
    pub pending_order: Vec<String>,
}

impl ParseContext {
    pub fn new(next_step_id: u64, include_thinking: bool) -> Self {
        Self {
            next_step_id: next_step_id.max(1),
            include_thinking,
            pending_actions: BTreeMap::new(),
            pending_order: Vec::new(),
        }
    }

    pub fn alloc_step_id(&mut self) -> u64 {
        let id = self.next_step_id.max(1);
        self.next_step_id = id + 1;
        id
    }
}

pub fn parse_hook_stdin(
    platform: Platform,
    event_override: Option<&str>,
    stdin_str: &str,
) -> Result<NormalizedHookInput> {
    let val: Value = serde_json::from_str(stdin_str.trim())?;
    match platform {
        Platform::Claude => claude::parse_hook_payload(&val, event_override),
        Platform::Antigravity => antigravity::parse_hook_payload(&val, event_override),
        Platform::Codex => codex::parse_hook_payload(&val, event_override),
    }
}

pub fn render_hook_stdout(platform: Platform, event: &str) -> &'static str {
    match platform {
        Platform::Antigravity => {
            if event.eq_ignore_ascii_case("Stop") {
                r#"{"decision":"allow"}"#
            } else {
                "{}"
            }
        }
        Platform::Codex => "",
        Platform::Claude => "{}",
    }
}

pub fn resolve_transcript_path(platform: Platform, raw: &Path) -> PathBuf {
    match platform {
        Platform::Antigravity => antigravity::resolve_best_transcript_path(raw),
        _ => raw.to_path_buf(),
    }
}

pub fn parse_transcript_lines(
    platform: Platform,
    lines: &[String],
    ctx: &mut ParseContext,
) -> ParseBatch {
    let mut batch = match platform {
        Platform::Claude => claude::parse_lines(lines, ctx),
        Platform::Antigravity => antigravity::parse_lines(lines, ctx),
        Platform::Codex => codex::parse_lines(lines, ctx),
    };
    batch.next_step_id = ctx.next_step_id;
    update_batch_stats(&mut batch);
    batch
}

pub fn make_compaction_step(step_id: u64, trigger: &str, reason: Option<String>) -> AtifStep {
    AtifStep {
        step_id,
        source: StepSource::System,
        timestamp: Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        model: None,
        thinking: None,
        content: Vec::new(),
        actions: Vec::new(),
        compaction: Some(CompactionInfo {
            trigger: trigger.to_string(),
            reason,
            summary_ref: None,
        }),
        metrics: None,
        extensions: Map::new(),
    }
}

pub fn value_to_string_lossy(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| {
                if let Some(s) = item.as_str() {
                    Some(s.to_string())
                } else if item.get("type").and_then(Value::as_str) == Some("text") {
                    item.get("text").and_then(Value::as_str).map(String::from)
                } else {
                    Some(item.to_string())
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn extract_text_content_blocks(text: &str) -> Vec<ContentBlock> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![ContentBlock::Text {
            text: text.to_string(),
        }]
    }
}

fn update_batch_stats(batch: &mut ParseBatch) {
    let mut input = 0u64;
    let mut cache_read = 0u64;
    let mut output = 0u64;
    let mut saw_metrics = false;

    for step in &batch.steps {
        if step.source == StepSource::User {
            batch.turn_delta += 1;
        }
        if let Some(m) = &step.model {
            if !m.is_empty() && !batch.models_used.contains(m) {
                batch.models_used.push(m.clone());
            }
        }
        if let Some(metrics) = &step.metrics {
            saw_metrics = true;
            input += metrics.input_tokens.unwrap_or(0);
            cache_read += metrics.cache_read_tokens.unwrap_or(0);
            output += metrics.output_tokens.unwrap_or(0);
        }
        for action in &step.actions {
            if action.canonical_name == "shell_command" {
                if let Some(cmd) = action
                    .args
                    .get("command")
                    .or_else(|| action.args.get("CommandLine"))
                    .or_else(|| action.args.get("cmd"))
                    .and_then(Value::as_str)
                {
                    let lower = cmd.to_ascii_lowercase();
                    if is_test_command(&lower) {
                        batch.last_test_command = Some(cmd.to_string());
                        if let Some(code) = action.exit_code {
                            batch.last_test_exit_code = Some(code);
                        }
                    } else if is_build_command(&lower) {
                        if let Some(code) = action.exit_code {
                            batch.last_build_exit_code = Some(code);
                        }
                    }
                }
            }
        }
    }

    if saw_metrics {
        batch.token_summary = StepMetrics {
            input_tokens: Some(input),
            cache_read_tokens: Some(cache_read),
            output_tokens: Some(output),
        };
    }
}

fn is_test_command(lower: &str) -> bool {
    lower.contains("cargo test")
        || lower.contains("npm test")
        || lower.contains("pnpm test")
        || lower.contains("pytest")
        || lower.contains("go test")
        || lower.contains("vitest")
        || lower.contains("jest")
}

fn is_build_command(lower: &str) -> bool {
    lower.contains("cargo build")
        || lower.contains("npm run build")
        || lower.contains("pnpm build")
        || lower.contains("go build")
        || lower.contains("tsc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdout_contracts_match_each_platform() {
        assert_eq!(render_hook_stdout(Platform::Antigravity, "Stop"), r#"{"decision":"allow"}"#);
        assert_eq!(render_hook_stdout(Platform::Antigravity, "SessionStart"), "{}");
        assert_eq!(render_hook_stdout(Platform::Antigravity, "PostToolUse"), "{}");
        assert_eq!(render_hook_stdout(Platform::Codex, "Stop"), "");
        assert_eq!(render_hook_stdout(Platform::Codex, "SessionEnd"), "");
        assert_eq!(render_hook_stdout(Platform::Claude, "Stop"), "{}");
    }

    #[test]
    fn parses_all_three_hook_payload_styles() {
        let cc = r#"{"session_id":"s1","transcript_path":"/tmp/cc.jsonl","cwd":"/repo","hook_event_name":"Stop","last_assistant_message":"done"}"#;
        let cc_in = parse_hook_stdin(Platform::Claude, None, cc).unwrap();
        assert_eq!(cc_in.session_id, "s1");
        assert_eq!(cc_in.event, "Stop");
        assert_eq!(cc_in.last_assistant_message.as_deref(), Some("done"));

        let agy = r#"{"conversationId":"c1","workspacePaths":["/repo"],"transcriptPath":"/tmp/t.jsonl","modelName":"neon","hookEventName":"Stop","cwd":"/repo","terminationReason":"NO_TOOL_CALL"}"#;
        let agy_in = parse_hook_stdin(Platform::Antigravity, None, agy).unwrap();
        assert_eq!(agy_in.session_id, "c1");
        assert_eq!(agy_in.model_name.as_deref(), Some("neon"));
        assert_eq!(agy_in.termination_reason.as_deref(), Some("NO_TOOL_CALL"));

        let cdx = r#"{"session_id":"x1","turn_id":"t1","transcript_path":null,"cwd":"/repo","hook_event_name":"Stop","model":"gpt-5","stop_hook_active":true}"#;
        let cdx_in = parse_hook_stdin(Platform::Codex, None, cdx).unwrap();
        assert_eq!(cdx_in.session_id, "x1");
        assert!(cdx_in.stop_hook_active);
        assert!(cdx_in.transcript_path.is_none());
    }
}
