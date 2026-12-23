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
        .context("missing session_id in codex hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    Ok(NormalizedHookInput {
        platform: Platform::Codex,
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
        let payload = record.get("payload").unwrap_or(&Value::Null);

        match rec_type {
            "session_meta" => {
                if let Some(m) = payload.get("model").and_then(Value::as_str) {
                    if !batch.models_used.iter().any(|x| x == m) {
                        batch.models_used.push(m.to_string());
                    }
                }
            }
            "event_msg" => {
                let sub_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
                if sub_type == "UserPromptSubmit" || sub_type == "user_message" {
                    let text = payload
                        .get("text")
                        .or_else(|| payload.get("message"))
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
                        extensions: Map::new(),
                    });
                } else if sub_type == "token_count" {
                    let info = payload.get("info").unwrap_or(payload);
                    let usage = info.get("last_token_usage").unwrap_or(info);
                    if usage.get("input_tokens").is_some() || usage.get("output_tokens").is_some() {
                        batch.steps.push(AtifStep {
                            step_id: ctx.alloc_step_id(),
                            source: StepSource::System,
                            timestamp,
                            model: None,
                            thinking: None,
                            content: Vec::new(),
                            actions: Vec::new(),
                            compaction: None,
                            metrics: Some(StepMetrics {
                                input_tokens: usage.get("input_tokens").and_then(Value::as_u64),
                                cache_read_tokens: usage
                                    .get("cached_input_tokens")
                                    .and_then(Value::as_u64),
                                output_tokens: usage.get("output_tokens").and_then(Value::as_u64),
                            }),
                            extensions: Map::new(),
                        });
                    }
                } else {
                    let mut ext = Map::new();
                    ext.insert("x.com.openai.codex_raw_event".to_string(), record.clone());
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
            "response_item" => {
                let item_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
                match item_type {
                    "message" => {
                        let role = payload.get("role").and_then(Value::as_str).unwrap_or("assistant");
                        let source = if role == "user" {
                            StepSource::User
                        } else if role == "system" {
                            StepSource::System
                        } else {
                            StepSource::Agent
                        };
                        let text = payload
                            .get("content")
                            .map(value_to_string_lossy)
                            .unwrap_or_default();
                        batch.steps.push(AtifStep {
                            step_id: ctx.alloc_step_id(),
                            source,
                            timestamp,
                            model: None,
                            thinking: None,
                            content: extract_text_content_blocks(&text),
                            actions: Vec::new(),
                            compaction: None,
                            metrics: None,
                            extensions: Map::new(),
                        });
                    }
                    "reasoning" if ctx.include_thinking => {
                        let text = payload
                            .get("summary")
                            .or_else(|| payload.get("content"))
                            .map(value_to_string_lossy)
                            .unwrap_or_default();
                        if !text.is_empty() {
                            batch.steps.push(AtifStep {
                                step_id: ctx.alloc_step_id(),
                                source: StepSource::Agent,
                                timestamp,
                                model: None,
                                thinking: Some(text),
                                content: Vec::new(),
                                actions: Vec::new(),
                                compaction: None,
                                metrics: None,
                                extensions: Map::new(),
                            });
                        }
                    }
                    "function_call" => {
                        let step_id = ctx.alloc_step_id();
                        let call_id = payload
                            .get("call_id")
                            .or_else(|| payload.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("call")
                            .to_string();
                        let raw_name = payload
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_string();
                        let args = match payload.get("arguments") {
                            Some(Value::String(s)) => {
                                serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.clone()))
                            }
                            Some(other) => other.clone(),
                            None => Value::Object(Map::new()),
                        };
                        let action = AtifAction {
                            action_id: call_id.clone(),
                            canonical_name: canonical_tool_name(&raw_name).to_string(),
                            raw_name,
                            executor: "sandbox".to_string(),
                            args,
                            output: None,
                            output_blob_ref: None,
                            truncated: false,
                            exit_code: None,
                            status: "pending".to_string(),
                            duration_ms: None,
                        };
                        ctx.pending_order.push(call_id.clone());
                        ctx.pending_actions
                            .insert(call_id, PendingAction { step_id, action });
                        batch.steps.push(AtifStep {
                            step_id,
                            source: StepSource::Agent,
                            timestamp,
                            model: None,
                            thinking: None,
                            content: Vec::new(),
                            actions: Vec::new(),
                            compaction: None,
                            metrics: None,
                            extensions: Map::new(),
                        });
                    }
                    "function_call_output" => {
                        let call_id = payload
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let output_str = payload
                            .get("output")
                            .map(value_to_string_lossy)
                            .unwrap_or_default();

                        if let Some(pending) = ctx.pending_actions.remove(&call_id) {
                            ctx.pending_order.retain(|id| id != &call_id);
                            let mut action = pending.action;
                            action.output = Some(output_str);
                            action.status = "ok".to_string();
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
                                    extensions: Map::new(),
                                });
                            }
                        }
                    }
                    _ => {
                        let mut ext = Map::new();
                        ext.insert("x.com.openai.codex_raw_event".to_string(), record.clone());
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
            _ => {
                let mut ext = Map::new();
                ext.insert("x.com.openai.codex_raw_event".to_string(), record.clone());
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
