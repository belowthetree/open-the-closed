use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, StepMetrics, StepSource};
use regex::Regex;
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, NormalizedHookInput, ParseBatch, ParseContext, PendingAction,
    Platform, SubagentRef,
};

fn subagent_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:conversationId|conversation_id)["']?\s*[:=]\s*["']([0-9a-f\-]{16,})["']"#)
            .expect("subagent id regex must compile")
    })
}

pub fn parse_hook_payload(val: &Value, event_override: Option<&str>) -> Result<NormalizedHookInput> {
    let event = event_override
        .map(String::from)
        .or_else(|| val.get("hookEventName").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| "Stop".to_string());
    let session_id = val
        .get("conversationId")
        .and_then(Value::as_str)
        .context("missing conversationId in antigravity hook payload")?
        .to_string();
    let workspace_paths: Vec<PathBuf> = val
        .get("workspacePaths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .or_else(|| workspace_paths.first().cloned())
        .unwrap_or_else(|| PathBuf::from("."));

    Ok(NormalizedHookInput {
        platform: Platform::Antigravity,
        event,
        session_id,
        cwd,
        workspace_paths,
        transcript_path: val
            .get("transcriptPath")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val.get("modelName").and_then(Value::as_str).map(String::from),
        last_assistant_message: None,
        termination_reason: val
            .get("terminationReason")
            .and_then(Value::as_str)
            .map(String::from),
        stop_hook_active: val
            .get("continuationActive")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn resolve_best_transcript_path(raw: &Path) -> PathBuf {
    if raw.file_name().and_then(|s| s.to_str()) == Some("transcript.jsonl") {
        let full = raw.with_file_name("transcript_full.jsonl");
        if full.exists() {
            return full;
        }
    }
    raw.to_path_buf()
}

pub fn parse_lines(lines: &[String], ctx: &mut ParseContext) -> ParseBatch {
    let mut batch = ParseBatch::default();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        let rec_type = record.get("type").and_then(Value::as_str).unwrap_or("");
        let source = record.get("source").and_then(Value::as_str).unwrap_or("");
        let timestamp = record
            .get("created_at")
            .and_then(Value::as_str)
            .map(String::from);

        let mut extensions = Map::new();
        if let Some(src_idx) = record.get("step_index").and_then(Value::as_u64) {
            extensions.insert(
                "google.antigravity.step_index".to_string(),
                Value::Number(src_idx.into()),
            );
        }

        if rec_type == "USER_INPUT" || source == "USER_EXPLICIT" {
            let text = record
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("");
            batch.steps.push(AtifStep {
                step_id: ctx.alloc_step_id(),
                source: StepSource::User,
                timestamp,
                model: None,
                thinking: None,
                content: extract_text_content_blocks(text),
                actions: Vec::new(),
                compaction: None,
                metrics: None,
                extensions,
            });
            continue;
        }

        if rec_type == "PLANNER_RESPONSE" {
            let step_id = ctx.alloc_step_id();
            let model = record
                .get("model")
                .and_then(Value::as_str)
                .map(String::from);
            let thinking = if ctx.include_thinking {
                record
                    .get("thinking")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            } else {
                None
            };
            let content_str = record
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("");
            let metrics = if record.get("input_tokens").is_some()
                || record.get("output_tokens").is_some()
                || record.get("cache_read_tokens").is_some()
            {
                Some(StepMetrics {
                    input_tokens: record.get("input_tokens").and_then(Value::as_u64),
                    cache_read_tokens: record.get("cache_read_tokens").and_then(Value::as_u64),
                    output_tokens: record.get("output_tokens").and_then(Value::as_u64),
                })
            } else {
                None
            };

            if let Some(calls) = record.get("tool_calls").and_then(Value::as_array) {
                for (idx, call) in calls.iter().enumerate() {
                    let raw_name = call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_string();
                    let args = decode_double_encoded_args(call.get("args"));
                    let action_id = call
                        .get("id")
                        .and_then(Value::as_str)
                        .map(String::from)
                        .unwrap_or_else(|| format!("agy_s{step_id}_c{idx}"));
                    let action = AtifAction {
                        action_id: action_id.clone(),
                        canonical_name: canonical_tool_name(&raw_name).to_string(),
                        raw_name,
                        executor: "harness".to_string(),
                        args,
                        output: None,
                        output_blob_ref: None,
                        truncated: false,
                        exit_code: None,
                        status: "pending".to_string(),
                        duration_ms: None,
                    };
                    ctx.pending_order.push(action_id.clone());
                    ctx.pending_actions
                        .insert(action_id, PendingAction { step_id, action });
                }
            }

            batch.steps.push(AtifStep {
                step_id,
                source: StepSource::Agent,
                timestamp,
                model,
                thinking,
                content: extract_text_content_blocks(content_str),
                actions: Vec::new(),
                compaction: None,
                metrics,
                extensions,
            });
            continue;
        }

        if rec_type == "GENERIC" {
            let output_text = record
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let exit_code = record
                .get("exit_code")
                .and_then(Value::as_i64)
                .map(|v| v as i32);
            let status_str = record.get("status").and_then(Value::as_str).unwrap_or("DONE");

            if let Some(pending_key) = ctx.pending_order.first().cloned() {
                ctx.pending_order.remove(0);
                if let Some(pending) = ctx.pending_actions.remove(&pending_key) {
                    let mut action = pending.action;
                    if action.canonical_name == "invoke_subagent" {
                        if let Some(caps) = subagent_id_regex().captures(&output_text) {
                            let sub_id = caps[1].to_string();
                            let role = action
                                .args
                                .get("Role")
                                .and_then(Value::as_str)
                                .map(String::from);
                            batch.discovered_subagents.push(SubagentRef {
                                id: sub_id,
                                role,
                                transcript_path: None,
                            });
                        }
                    }
                    action.output = Some(output_text);
                    action.exit_code = exit_code;
                    action.status = if status_str.eq_ignore_ascii_case("ERROR")
                        || exit_code.is_some_and(|c| c != 0)
                    {
                        "error".to_string()
                    } else {
                        "ok".to_string()
                    };

                    if let Some(step) = batch.steps.iter_mut().find(|s| s.step_id == pending.step_id)
                    {
                        step.actions.push(action);
                    } else {
                        batch.steps.push(AtifStep {
                            step_id: ctx.alloc_step_id(),
                            source: StepSource::System,
                            timestamp,
                            model: None,
                            thinking: None,
                            content: Vec::new(),
                            actions: vec![action],
                            compaction: None,
                            metrics: None,
                            extensions,
                        });
                    }
                    continue;
                }
            }

            if !output_text.is_empty() {
                batch.steps.push(AtifStep {
                    step_id: ctx.alloc_step_id(),
                    source: StepSource::System,
                    timestamp,
                    model: None,
                    thinking: None,
                    content: extract_text_content_blocks(&output_text),
                    actions: Vec::new(),
                    compaction: None,
                    metrics: None,
                    extensions,
                });
            }
        }
    }

    batch
}

pub fn decode_double_encoded_args(raw: Option<&Value>) -> Value {
    match raw {
        None => Value::Object(Map::new()),
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.clone())),
        Some(Value::Object(map)) => {
            let mut decoded = Map::with_capacity(map.len());
            for (k, v) in map {
                let next_val = match v {
                    Value::String(s) => {
                        let trimmed = s.trim();
                        if (trimmed.starts_with('"') && trimmed.ends_with('"'))
                            || (trimmed.starts_with('{') && trimmed.ends_with('}'))
                            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
                            || trimmed == "true"
                            || trimmed == "false"
                        {
                            serde_json::from_str(trimmed).unwrap_or_else(|_| v.clone())
                        } else {
                            v.clone()
                        }
                    }
                    other => other.clone(),
                };
                decoded.insert(k.clone(), next_val);
            }
            Value::Object(decoded)
        }
        Some(other) => other.clone(),
    }
}
