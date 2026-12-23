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
        .or_else(|| {
            val.get("hook_event_name")
                .or_else(|| val.get("hookEventName"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_else(|| "agentStop".to_string());
    let session_id = val
        .get("sessionId")
        .or_else(|| val.get("session_id"))
        .and_then(Value::as_str)
        .context("missing sessionId in copilot hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    Ok(NormalizedHookInput {
        platform: Platform::Copilot,
        event,
        session_id,
        cwd,
        workspace_paths: Vec::new(),
        transcript_path: val
            .get("transcriptPath")
            .or_else(|| val.get("transcript_path"))
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val.get("model").and_then(Value::as_str).map(String::from),
        last_assistant_message: None,
        termination_reason: val
            .get("stopReason")
            .or_else(|| val.get("reason"))
            .and_then(Value::as_str)
            .map(String::from),
        stop_hook_active: val
            .get("stopHookActive")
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
        let data = record.get("data").unwrap_or(&record);

        match rec_type {
            "user.message" => {
                let text = data
                    .get("content")
                    .or_else(|| data.get("prompt"))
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
                    extensions: Map::new(),
                });
            }
            "assistant.reasoning" => {
                if ctx.include_thinking {
                    let text = data
                        .get("content")
                        .or_else(|| data.get("reasoning"))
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
            }
            "assistant.message" => {
                let text = data
                    .get("content")
                    .map(value_to_string_lossy)
                    .unwrap_or_default();
                let model = data.get("model").and_then(Value::as_str).map(String::from);
                batch.steps.push(AtifStep {
                    step_id: ctx.alloc_step_id(),
                    source: StepSource::Agent,
                    timestamp,
                    model,
                    thinking: None,
                    content: extract_text_content_blocks(&text),
                    actions: Vec::new(),
                    compaction: None,
                    metrics: None,
                    extensions: Map::new(),
                });
            }
            "tool.execution_start" => {
                let step_id = ctx.alloc_step_id();
                let call_id = data
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("cop_tool")
                    .to_string();
                let raw_name = data
                    .get("toolName")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let args = data
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()));
                let action = AtifAction {
                    action_id: call_id.clone(),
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
            "tool.execution_complete" => {
                let call_id = data
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let output_str = data
                    .get("result")
                    .and_then(|r| r.get("content"))
                    .or_else(|| data.get("result"))
                    .or_else(|| data.get("error"))
                    .map(value_to_string_lossy)
                    .unwrap_or_default();
                let success = data.get("success").and_then(Value::as_bool).unwrap_or(true);

                if let Some(pending) = ctx.pending_actions.remove(&call_id) {
                    ctx.pending_order.retain(|id| id != &call_id);
                    let mut action = pending.action;
                    action.output = Some(output_str);
                    action.status = if success {
                        "ok".to_string()
                    } else {
                        "error".to_string()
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
                            extensions: Map::new(),
                        });
                    }
                }
            }
            _ => {
                let mut ext = Map::new();
                ext.insert("x.com.github.copilot_raw_event".to_string(), record);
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
