use std::path::PathBuf;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, StepMetrics, StepSource};
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, value_to_string_lossy, NormalizedHookInput, ParseBatch,
    ParseContext, Platform,
};

pub fn parse_hook_payload(val: &Value, event_override: Option<&str>) -> Result<NormalizedHookInput> {
    let event = event_override
        .map(String::from)
        .or_else(|| val.get("hook_event_name").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| "AfterAgent".to_string());
    let session_id = val
        .get("session_id")
        .and_then(Value::as_str)
        .context("missing session_id in gemini-cli hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    Ok(NormalizedHookInput {
        platform: Platform::GeminiCli,
        event,
        session_id,
        cwd,
        workspace_paths: Vec::new(),
        transcript_path: val
            .get("transcript_path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript: None,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val.get("model").and_then(Value::as_str).map(String::from),
        last_assistant_message: val
            .get("prompt_response")
            .and_then(Value::as_str)
            .map(String::from),
        termination_reason: None,
        stop_hook_active: val
            .get("stop_hook_active")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn parse_snapshot(doc: &Value, ctx: &mut ParseContext) -> ParseBatch {
    let mut batch = ParseBatch::default();
    let messages: &[Value] = if let Some(arr) = doc.get("messages").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = doc.as_array() {
        arr
    } else {
        return batch;
    };

    for msg in messages {
        if let Some(step) = message_to_step(msg, ctx) {
            batch.steps.push(step);
        }
    }
    batch
}

pub fn parse_lines(lines: &[String], ctx: &mut ParseContext) -> ParseBatch {
    let mut batch = ParseBatch::default();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if val.get("messages").is_some() {
            let sub = parse_snapshot(&val, ctx);
            batch.steps.extend(sub.steps);
        } else if let Some(step) = message_to_step(&val, ctx) {
            batch.steps.push(step);
        }
    }
    batch
}

fn message_to_step(msg: &Value, ctx: &mut ParseContext) -> Option<AtifStep> {
    let msg_type = msg.get("type").and_then(Value::as_str).unwrap_or("info");
    let source = match msg_type {
        "user" => StepSource::User,
        "gemini" | "assistant" | "model" => StepSource::Agent,
        _ => StepSource::System,
    };
    let timestamp = msg
        .get("timestamp")
        .and_then(Value::as_str)
        .map(String::from);
    let model = msg.get("model").and_then(Value::as_str).map(String::from);
    let text = msg
        .get("content")
        .map(value_to_string_lossy)
        .unwrap_or_default();

    let thinking = if ctx.include_thinking {
        msg.get("thoughts")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let subj = t.get("subject").and_then(Value::as_str).unwrap_or("");
                        let desc = t.get("description").and_then(Value::as_str).unwrap_or("");
                        if subj.is_empty() && desc.is_empty() {
                            None
                        } else if subj.is_empty() {
                            Some(desc.to_string())
                        } else if desc.is_empty() {
                            Some(subj.to_string())
                        } else {
                            Some(format!("{subj}: {desc}"))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let mut actions = Vec::new();
    if let Some(calls) = msg.get("toolCalls").and_then(Value::as_array) {
        for (idx, call) in calls.iter().enumerate() {
            let raw_name = call
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_string();
            let action_id = call
                .get("id")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("gem_tool_{idx}"));
            let args = call
                .get("args")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            let output = call
                .get("result")
                .or_else(|| call.get("resultDisplay"))
                .map(value_to_string_lossy)
                .filter(|s| !s.is_empty());
            let raw_status = call
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("success");
            let status = if raw_status.eq_ignore_ascii_case("error") {
                "error".to_string()
            } else {
                "ok".to_string()
            };
            actions.push(AtifAction {
                action_id,
                canonical_name: canonical_tool_name(&raw_name).to_string(),
                raw_name,
                executor: "harness".to_string(),
                args,
                output,
                output_blob_ref: None,
                truncated: false,
                exit_code: None,
                status,
                duration_ms: None,
            });
        }
    }

    let metrics = msg.get("tokens").map(|t| StepMetrics {
        input_tokens: t.get("input").and_then(Value::as_u64),
        cache_read_tokens: t.get("cached").and_then(Value::as_u64),
        output_tokens: t.get("output").and_then(Value::as_u64),
    });

    if text.is_empty() && thinking.is_none() && actions.is_empty() {
        return None;
    }

    Some(AtifStep {
        step_id: ctx.alloc_step_id(),
        source,
        timestamp,
        model,
        thinking,
        content: extract_text_content_blocks(&text),
        actions,
        compaction: None,
        metrics,
        extensions: Map::new(),
    })
}
