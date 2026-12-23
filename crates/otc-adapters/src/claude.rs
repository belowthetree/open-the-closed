use std::path::PathBuf;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, StepMetrics, StepSource};
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, value_to_string_lossy, NormalizedHookInput, ParseBatch,
    ParseContext, PendingAction, Platform,
};

pub fn parse_hook_payload(val: &Value, event_override: Option<&str>) -> Result<NormalizedHookInput> {
    let event = event_override
        .map(String::from)
        .or_else(|| val.get("hook_event_name").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| "Stop".to_string());
    let session_id = val
        .get("session_id")
        .and_then(Value::as_str)
        .context("missing session_id in claude hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok(NormalizedHookInput {
        platform: Platform::Claude,
        event,
        session_id,
        cwd,
        workspace_paths: Vec::new(),
        transcript_path: val
            .get("transcript_path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: val
            .get("agent_id")
            .and_then(Value::as_str)
            .map(String::from),
        agent_transcript_path: val
            .get("agent_transcript_path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        model_name: val.get("model").and_then(Value::as_str).map(String::from),
        last_assistant_message: val
            .get("last_assistant_message")
            .and_then(Value::as_str)
            .map(String::from),
        termination_reason: None,
        stop_hook_active: val
            .get("stop_hook_active")
            .and_then(Value::as_bool)
            .unwrap_or(false),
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

        let rec_type = record.get("type").and_then(Value::as_str).unwrap_or("");
        let timestamp = record
            .get("timestamp")
            .and_then(Value::as_str)
            .map(String::from);

        let mut extensions = Map::new();
        if let Some(parent_uuid) = record.get("parentUuid").and_then(Value::as_str) {
            extensions.insert(
                "io.anthropic.parent_uuid".to_string(),
                Value::String(parent_uuid.to_string()),
            );
        }
        if record.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            extensions.insert("io.anthropic.is_sidechain".to_string(), Value::Bool(true));
        }

        match rec_type {
            "user" => {
                let Some(msg) = record.get("message") else {
                    continue;
                };
                let content_val = msg.get("content").unwrap_or(&Value::Null);
                match content_val {
                    Value::String(text) => {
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
                    }
                    Value::Array(blocks) => {
                        let mut user_texts = Vec::new();
                        let mut tool_results = Vec::new();
                        for block in blocks {
                            match block.get("type").and_then(Value::as_str).unwrap_or("") {
                                "text" => {
                                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                                        user_texts.push(t.to_string());
                                    }
                                }
                                "tool_result" => {
                                    tool_results.push(block.clone());
                                }
                                _ => {}
                            }
                        }

                        if !tool_results.is_empty() {
                            for tr in tool_results {
                                let tool_use_id = tr
                                    .get("tool_use_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                let out_text = tr
                                    .get("content")
                                    .map(value_to_string_lossy)
                                    .unwrap_or_default();
                                let is_error = tr
                                    .get("is_error")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);

                                if let Some(pending) = ctx.pending_actions.remove(&tool_use_id) {
                                    ctx.pending_order.retain(|id| id != &tool_use_id);
                                    let mut action = pending.action;
                                    action.output = Some(out_text);
                                    action.status = if is_error {
                                        "error".to_string()
                                    } else {
                                        "ok".to_string()
                                    };
                                    // Attach back into the step emitted in this batch if present, otherwise emit update extension step.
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
                                            extensions: extensions.clone(),
                                        });
                                    }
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
                                extensions,
                            });
                        }
                    }
                    _ => {}
                }
            }
            "assistant" => {
                let Some(msg) = record.get("message") else {
                    continue;
                };
                let model = msg.get("model").and_then(Value::as_str).map(String::from);
                let metrics = msg.get("usage").map(|u| StepMetrics {
                    input_tokens: u.get("input_tokens").and_then(Value::as_u64),
                    cache_read_tokens: u.get("cache_read_input_tokens").and_then(Value::as_u64),
                    output_tokens: u.get("output_tokens").and_then(Value::as_u64),
                });

                let mut thinking_parts = Vec::new();
                let mut text_parts = Vec::new();
                let step_id = ctx.alloc_step_id();

                if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
                    for block in blocks {
                        match block.get("type").and_then(Value::as_str).unwrap_or("") {
                            "thinking" if ctx.include_thinking => {
                                if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                                    thinking_parts.push(t.to_string());
                                }
                            }
                            "text" => {
                                if let Some(t) = block.get("text").and_then(Value::as_str) {
                                    text_parts.push(t.to_string());
                                }
                            }
                            "tool_use" => {
                                let id = block
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool")
                                    .to_string();
                                let raw_name = block
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("unknown")
                                    .to_string();
                                let args = block.get("input").cloned().unwrap_or(Value::Null);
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
                }

                let thinking = if thinking_parts.is_empty() {
                    None
                } else {
                    Some(thinking_parts.join("\n"))
                };
                batch.steps.push(AtifStep {
                    step_id,
                    source: StepSource::Agent,
                    timestamp,
                    model,
                    thinking,
                    content: extract_text_content_blocks(&text_parts.join("\n")),
                    actions: Vec::new(),
                    compaction: None,
                    metrics,
                    extensions,
                });
            }
            _ => {}
        }
    }

    batch
}
