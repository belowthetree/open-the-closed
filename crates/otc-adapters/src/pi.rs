use std::path::PathBuf;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, CompactionInfo, StepMetrics, StepSource};
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, value_to_string_lossy, NormalizedHookInput, ParseBatch,
    ParseContext, PendingAction, Platform,
};

pub fn parse_hook_payload(val: &Value, event_override: Option<&str>) -> Result<NormalizedHookInput> {
    let event = event_override
        .map(String::from)
        .or_else(|| {
            val.get("hook_event_name")
                .or_else(|| val.get("event"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_else(|| "agent_end".to_string());
    let session_id = val
        .get("session_id")
        .or_else(|| val.get("sessionId"))
        .and_then(Value::as_str)
        .context("missing session_id in pi hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    Ok(NormalizedHookInput {
        platform: Platform::Pi,
        event,
        session_id,
        cwd,
        workspace_paths: Vec::new(),
        transcript_path: val
            .get("transcript_path")
            .or_else(|| val.get("session_file"))
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val.get("model").and_then(Value::as_str).map(String::from),
        last_assistant_message: None,
        termination_reason: None,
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

        let rec_type = record.get("type").and_then(Value::as_str).unwrap_or("");
        let timestamp = record
            .get("timestamp")
            .and_then(Value::as_str)
            .map(String::from);

        let mut extensions = Map::new();
        if let Some(id) = record.get("id").and_then(Value::as_str) {
            extensions.insert("dev.pi.entry_id".to_string(), Value::String(id.to_string()));
        }
        if let Some(parent_id) = record.get("parentId").and_then(Value::as_str) {
            extensions.insert(
                "dev.pi.parent_id".to_string(),
                Value::String(parent_id.to_string()),
            );
        }

        match rec_type {
            "session" => {}
            "compaction" => {
                batch.steps.push(AtifStep {
                    step_id: ctx.alloc_step_id(),
                    source: StepSource::System,
                    timestamp,
                    model: None,
                    thinking: None,
                    content: Vec::new(),
                    actions: Vec::new(),
                    compaction: Some(CompactionInfo {
                        trigger: "compaction".to_string(),
                        reason: record
                            .get("reason")
                            .and_then(Value::as_str)
                            .map(String::from),
                        summary_ref: None,
                    }),
                    metrics: None,
                    extensions,
                });
            }
            "message" => {
                let Some(msg) = record.get("message") else {
                    continue;
                };
                let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
                match role {
                    "user" => {
                        let text = msg
                            .get("content")
                            .map(value_to_string_lossy)
                            .unwrap_or_default();
                        batch.steps.push(AtifStep {
                            step_id: ctx.alloc_step_id(),
                            source: StepSource::User,
                            timestamp,
                            model: None,
                            thinking: None,
                            content: extract_text_content_blocks(&text),
                            actions: Vec::new(),
                            compaction: None,
                            metrics: None,
                            extensions,
                        });
                    }
                    "assistant" => {
                        let step_id = ctx.alloc_step_id();
                        let model = msg.get("model").and_then(Value::as_str).map(String::from);
                        let metrics = msg.get("usage").map(|u| StepMetrics {
                            input_tokens: u.get("input").and_then(Value::as_u64),
                            cache_read_tokens: u.get("cacheRead").and_then(Value::as_u64),
                            output_tokens: u.get("output").and_then(Value::as_u64),
                        });
                        let mut thinking_parts = Vec::new();
                        let mut text_parts = Vec::new();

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
                                    "toolCall" | "tool_use" => {
                                        let id = block
                                            .get("id")
                                            .and_then(Value::as_str)
                                            .unwrap_or("pi_tool")
                                            .to_string();
                                        let raw_name = block
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("unknown")
                                            .to_string();
                                        let args = block
                                            .get("arguments")
                                            .or_else(|| block.get("input"))
                                            .cloned()
                                            .unwrap_or_else(|| Value::Object(Map::new()));
                                        let action = AtifAction {
                                            action_id: id.clone(),
                                            canonical_name: canonical_tool_name(&raw_name)
                                                .to_string(),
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
                        } else if let Some(txt) = msg.get("content").and_then(Value::as_str) {
                            text_parts.push(txt.to_string());
                        }

                        batch.steps.push(AtifStep {
                            step_id,
                            source: StepSource::Agent,
                            timestamp,
                            model,
                            thinking: (!thinking_parts.is_empty())
                                .then(|| thinking_parts.join("\n")),
                            content: extract_text_content_blocks(&text_parts.join("\n")),
                            actions: Vec::new(),
                            compaction: None,
                            metrics,
                            extensions,
                        });
                    }
                    "toolResult" | "tool_result" => {
                        let call_id = msg
                            .get("toolCallId")
                            .or_else(|| msg.get("tool_call_id"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let out_text = msg
                            .get("content")
                            .map(value_to_string_lossy)
                            .unwrap_or_default();
                        let is_error = msg
                            .get("isError")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);

                        if let Some(pending) = ctx.pending_actions.remove(&call_id) {
                            ctx.pending_order.retain(|id| id != &call_id);
                            let mut action = pending.action;
                            action.output = Some(out_text);
                            action.status = if is_error {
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
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                extensions.insert("dev.pi.raw_event".to_string(), record);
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
                    extensions,
                });
            }
        }
    }

    batch
}
