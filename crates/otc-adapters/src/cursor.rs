use std::path::PathBuf;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, StepSource};
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, value_to_string_lossy, NormalizedHookInput, ParseBatch,
    ParseContext, PendingAction, Platform,
};

pub fn parse_hook_payload(val: &Value, event_override: Option<&str>) -> Result<NormalizedHookInput> {
    let event = event_override
        .map(String::from)
        .or_else(|| val.get("hook_event_name").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| "stop".to_string());
    let session_id = val
        .get("conversation_id")
        .or_else(|| val.get("session_id"))
        .and_then(Value::as_str)
        .context("missing conversation_id in cursor hook payload")?
        .to_string();
    let workspace_paths: Vec<PathBuf> = val
        .get("workspace_roots")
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
        platform: Platform::Cursor,
        event,
        session_id,
        cwd,
        workspace_paths,
        transcript_path: val
            .get("transcript_path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val.get("model").and_then(Value::as_str).map(String::from),
        last_assistant_message: None,
        termination_reason: val.get("status").and_then(Value::as_str).map(String::from),
        stop_hook_active: false,
    })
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

        let role = record
            .get("role")
            .or_else(|| record.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let timestamp = record
            .get("timestamp")
            .and_then(Value::as_str)
            .map(String::from);
        let msg = record.get("message").unwrap_or(&record);

        match role {
            "user" => {
                let content_val = msg.get("content").unwrap_or(&Value::Null);
                let mut user_texts = Vec::new();
                let mut tool_results = Vec::new();
                if let Some(arr) = content_val.as_array() {
                    for b in arr {
                        match b.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text" => {
                                if let Some(t) = b.get("text").and_then(Value::as_str) {
                                    user_texts.push(t.to_string());
                                }
                            }
                            "tool_result" => tool_results.push(b.clone()),
                            _ => {}
                        }
                    }
                } else {
                    let s = value_to_string_lossy(content_val);
                    if !s.is_empty() {
                        user_texts.push(s);
                    }
                }

                for tr in tool_results {
                    let call_id = tr
                        .get("tool_use_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let out = tr
                        .get("content")
                        .map(value_to_string_lossy)
                        .unwrap_or_default();
                    if let Some(pending) = ctx.pending_actions.remove(&call_id) {
                        ctx.pending_order.retain(|id| id != &call_id);
                        let mut action = pending.action;
                        action.output = Some(out);
                        action.status = if tr.get("is_error").and_then(Value::as_bool) == Some(true)
                        {
                            "error".to_string()
                        } else {
                            "ok".to_string()
                        };
                        if let Some(step) =
                            batch.steps.iter_mut().find(|s| s.step_id == pending.step_id)
                        {
                            step.actions.push(action);
                        } else {
                            batch.steps.push(AtifStep {
                                step_id: ctx.alloc_step_id(),
                                source: StepSource::System,
                                timestamp: timestamp.clone(),
                                model: None,
                                thinking: None,
                                content: Vec::new(),
                                actions: vec![action],
                                compaction: None,
                                metrics: None,
                                extensions: Map::new(),
                            });
                        }
                    }
                }

                if !user_texts.is_empty() {
                    batch.steps.push(AtifStep {
                        step_id: ctx.alloc_step_id(),
                        source: StepSource::User,
                        timestamp,
                        model: None,
                        thinking: None,
                        content: extract_text_content_blocks(&user_texts.join("\n")),
                        actions: Vec::new(),
                        compaction: None,
                        metrics: None,
                        extensions: Map::new(),
                    });
                }
            }
            "assistant" => {
                let step_id = ctx.alloc_step_id();
                let model = msg.get("model").and_then(Value::as_str).map(String::from);
                let mut thinking_parts = Vec::new();
                let mut text_parts = Vec::new();

                if let Some(arr) = msg.get("content").and_then(Value::as_array) {
                    for b in arr {
                        match b.get("type").and_then(Value::as_str).unwrap_or("") {
                            "thinking" if ctx.include_thinking => {
                                if let Some(t) = b.get("thinking").and_then(Value::as_str) {
                                    thinking_parts.push(t.to_string());
                                }
                            }
                            "text" => {
                                if let Some(t) = b.get("text").and_then(Value::as_str) {
                                    text_parts.push(t.to_string());
                                }
                            }
                            "tool_use" => {
                                let id = b
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("cursor_tool")
                                    .to_string();
                                let raw_name = b
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool")
                                    .to_string();
                                let args = b
                                    .get("input")
                                    .cloned()
                                    .unwrap_or_else(|| Value::Object(Map::new()));
                                let action = AtifAction {
                                    action_id: id.clone(),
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
                                ctx.pending_order.push(id.clone());
                                ctx.pending_actions
                                    .insert(id, PendingAction { step_id, action });
                            }
                            _ => {}
                        }
                    }
                } else if let Some(c) = msg.get("content") {
                    let s = value_to_string_lossy(c);
                    if !s.is_empty() {
                        text_parts.push(s);
                    }
                }

                batch.steps.push(AtifStep {
                    step_id,
                    source: StepSource::Agent,
                    timestamp,
                    model,
                    thinking: (!thinking_parts.is_empty()).then(|| thinking_parts.join("\n")),
                    content: extract_text_content_blocks(&text_parts.join("\n")),
                    actions: Vec::new(),
                    compaction: None,
                    metrics: None,
                    extensions: Map::new(),
                });
            }
            _ => {
                let mut ext = Map::new();
                ext.insert("x.com.cursor.raw_event".to_string(), record);
                batch.steps.push(AtifStep {
                    step_id: ctx.alloc_step_id(),
                    source: StepSource::System,
                    timestamp,
                    model: None,
                    thinking: None,
                    content: Vec::new(),
                    actions: Vec::new(),
                    compaction: None,
                    metrics: None,
                    extensions: ext,
                });
            }
        }
    }

    batch
}
