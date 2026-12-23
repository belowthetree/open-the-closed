use std::path::PathBuf;

use anyhow::{Context, Result};
use otc_atif::{canonical_tool_name, AtifAction, AtifStep, CompactionInfo, StepMetrics, StepSource};
use serde_json::{Map, Value};

use crate::{
    extract_text_content_blocks, value_to_string_lossy, NormalizedHookInput, ParseBatch,
    ParseContext, Platform,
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
        .unwrap_or_else(|| "session.idle".to_string());
    let session_id = val
        .get("session_id")
        .or_else(|| val.get("sessionID"))
        .or_else(|| val.get("sessionId"))
        .and_then(Value::as_str)
        .context("missing session_id/sessionID in opencode hook payload")?
        .to_string();
    let cwd = val
        .get("cwd")
        .or_else(|| val.get("directory"))
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let inline_transcript = val
        .get("transcript_snapshot")
        .or_else(|| val.get("session"))
        .cloned()
        .filter(|v| !v.is_null());

    Ok(NormalizedHookInput {
        platform: Platform::OpenCode,
        event,
        session_id,
        cwd,
        workspace_paths: Vec::new(),
        transcript_path: val
            .get("transcript_path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        inline_transcript,
        agent_id: None,
        agent_transcript_path: None,
        model_name: val
            .get("model")
            .or_else(|| val.get("modelID"))
            .and_then(Value::as_str)
            .map(String::from),
        last_assistant_message: None,
        termination_reason: None,
        stop_hook_active: false,
    })
}

pub fn parse_snapshot(doc: &Value, ctx: &mut ParseContext) -> ParseBatch {
    let mut batch = ParseBatch::default();

    let session_model = doc
        .get("info")
        .and_then(|i| extract_model_name(i.get("modelID").or_else(|| i.get("model"))));

    let messages: &[Value] = if let Some(arr) = doc.get("messages").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = doc.as_array() {
        arr
    } else {
        return batch;
    };

    for msg in messages {
        if msg.get("info").is_some() || msg.get("parts").is_some() {
            if let Some(step) = parse_v1_message(msg, session_model.as_deref(), ctx) {
                batch.steps.push(step);
            }
        } else if let Some(step) = parse_v2_message(msg, session_model.as_deref(), ctx) {
            batch.steps.push(step);
        }
    }

    batch
}

fn parse_v1_message(
    msg: &Value,
    session_model: Option<&str>,
    ctx: &mut ParseContext,
) -> Option<AtifStep> {
    let info = msg.get("info").unwrap_or(msg);
    let role = info
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or("assistant");
    let source = match role {
        "user" => StepSource::User,
        "system" => StepSource::System,
        _ => StepSource::Agent,
    };
    let model = extract_model_name(info.get("modelID").or_else(|| info.get("model")))
        .or_else(|| (source == StepSource::Agent).then(|| session_model.map(String::from)).flatten());
    let timestamp = extract_timestamp(info.get("time"));
    let metrics = extract_metrics(info.get("tokens"));

    let mut thinking_parts = Vec::new();
    let mut text_parts = Vec::new();
    let mut actions = Vec::new();
    let mut compaction = None;

    if let Some(parts) = msg.get("parts").and_then(Value::as_array) {
        parse_content_blocks(
            parts,
            ctx.include_thinking,
            &mut thinking_parts,
            &mut text_parts,
            &mut actions,
            &mut compaction,
        );
    } else if let Some(content) = msg.get("content").or_else(|| info.get("content")) {
        let txt = value_to_string_lossy(content);
        if !txt.is_empty() {
            text_parts.push(txt);
        }
    }

    if text_parts.is_empty()
        && thinking_parts.is_empty()
        && actions.is_empty()
        && compaction.is_none()
    {
        return None;
    }

    let mut extensions = Map::new();
    if let Some(id) = info.get("id").and_then(Value::as_str) {
        extensions.insert(
            "ai.opencode.message_id".to_string(),
            Value::String(id.to_string()),
        );
    }

    Some(AtifStep {
        step_id: ctx.alloc_step_id(),
        source,
        timestamp,
        model,
        thinking: (!thinking_parts.is_empty()).then(|| thinking_parts.join("\n")),
        content: extract_text_content_blocks(&text_parts.join("\n")),
        actions,
        compaction,
        metrics,
        extensions,
    })
}

fn parse_v2_message(
    msg: &Value,
    session_model: Option<&str>,
    ctx: &mut ParseContext,
) -> Option<AtifStep> {
    let msg_type = msg.get("type").and_then(Value::as_str).unwrap_or("");
    let source = match msg_type {
        "idle" => return None,
        "synthetic" => {
            let notice = msg
                .get("metadata")
                .and_then(|m| m.get("notice"))
                .and_then(Value::as_str);
            if notice == Some("restart") {
                return None;
            }
            StepSource::System
        }
        "user" => StepSource::User,
        "system" => StepSource::System,
        "assistant" => StepSource::Agent,
        _ => {
            // Preserve unknown types only when they carry text.
            if msg
                .get("text")
                .and_then(Value::as_str)
                .map_or(true, str::is_empty)
            {
                return None;
            }
            StepSource::System
        }
    };

    let model = extract_model_name(msg.get("modelID").or_else(|| msg.get("model")))
        .or_else(|| (source == StepSource::Agent).then(|| session_model.map(String::from)).flatten());
    let timestamp = extract_timestamp(msg.get("time"));
    let metrics = extract_metrics(msg.get("tokens"));

    let mut thinking_parts = Vec::new();
    let mut text_parts = Vec::new();
    let mut actions = Vec::new();
    let mut compaction = None;

    if let Some(arr) = msg.get("content").and_then(Value::as_array) {
        parse_content_blocks(
            arr,
            ctx.include_thinking,
            &mut thinking_parts,
            &mut text_parts,
            &mut actions,
            &mut compaction,
        );
    } else if let Some(content) = msg.get("content") {
        let txt = value_to_string_lossy(content);
        if !txt.is_empty() {
            text_parts.push(txt);
        }
    }

    if let Some(text) = msg.get("text").and_then(Value::as_str) {
        if !text.is_empty() {
            text_parts.push(text.to_string());
        }
    }

    if text_parts.is_empty()
        && thinking_parts.is_empty()
        && actions.is_empty()
        && compaction.is_none()
    {
        return None;
    }

    let mut extensions = Map::new();
    if let Some(id) = msg.get("id").and_then(Value::as_str) {
        extensions.insert(
            "ai.opencode.message_id".to_string(),
            Value::String(id.to_string()),
        );
    }
    if let Some(agent) = msg.get("agent").and_then(Value::as_str) {
        extensions.insert(
            "ai.opencode.agent".to_string(),
            Value::String(agent.to_string()),
        );
    }
    if !matches!(msg_type, "user" | "assistant" | "system") && !msg_type.is_empty() {
        extensions.insert(
            "ai.opencode.message_type".to_string(),
            Value::String(msg_type.to_string()),
        );
    }

    Some(AtifStep {
        step_id: ctx.alloc_step_id(),
        source,
        timestamp,
        model,
        thinking: (!thinking_parts.is_empty()).then(|| thinking_parts.join("\n")),
        content: extract_text_content_blocks(&text_parts.join("\n")),
        actions,
        compaction,
        metrics,
        extensions,
    })
}

fn parse_content_blocks(
    blocks: &[Value],
    include_thinking: bool,
    thinking_parts: &mut Vec<String>,
    text_parts: &mut Vec<String>,
    actions: &mut Vec<AtifAction>,
    compaction: &mut Option<CompactionInfo>,
) {
    for (idx, part) in blocks.iter().enumerate() {
        let ptype = part.get("type").and_then(Value::as_str).unwrap_or("");
        match ptype {
            "text" => {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    if !t.is_empty() {
                        text_parts.push(t.to_string());
                    }
                }
            }
            "reasoning" | "thinking" if include_thinking => {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    if !t.is_empty() {
                        thinking_parts.push(t.to_string());
                    }
                }
            }
            "tool" | "tool-invocation" | "tool-call" | "tool_use" => {
                let raw_name = part
                    .get("tool")
                    .or_else(|| part.get("name"))
                    .or_else(|| part.get("toolName"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let action_id = part
                    .get("callID")
                    .or_else(|| part.get("toolCallId"))
                    .or_else(|| part.get("id"))
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| format!("oc_tool_{idx}"));
                let state = part.get("state").unwrap_or(part);
                let args = state
                    .get("input")
                    .or_else(|| part.get("input"))
                    .or_else(|| part.get("args"))
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()));
                let output = state
                    .get("output")
                    .or_else(|| state.get("error"))
                    .or_else(|| part.get("result"))
                    .map(value_to_string_lossy)
                    .filter(|s| !s.is_empty());
                let raw_status = state
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("ok");
                let status = if raw_status.eq_ignore_ascii_case("error")
                    || state.get("error").is_some()
                {
                    "error".to_string()
                } else {
                    "ok".to_string()
                };
                let exit_code = state
                    .get("metadata")
                    .and_then(|m| m.get("exit"))
                    .and_then(Value::as_i64)
                    .map(|v| v as i32);

                actions.push(AtifAction {
                    action_id,
                    canonical_name: canonical_tool_name(&raw_name).to_string(),
                    raw_name,
                    executor: "harness".to_string(),
                    args,
                    output,
                    output_blob_ref: None,
                    truncated: false,
                    exit_code,
                    status,
                    duration_ms: None,
                });
            }
            "tool_result" | "tool-result" => {
                let call_id = part
                    .get("callID")
                    .or_else(|| part.get("toolCallId"))
                    .or_else(|| part.get("tool_use_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let output = part
                    .get("result")
                    .or_else(|| part.get("output"))
                    .or_else(|| part.get("content"))
                    .map(value_to_string_lossy)
                    .filter(|s| !s.is_empty());
                let is_err = part
                    .get("isError")
                    .or_else(|| part.get("is_error"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(existing) = actions.iter_mut().find(|a| !call_id.is_empty() && a.action_id == call_id) {
                    if output.is_some() {
                        existing.output = output;
                    }
                    if is_err {
                        existing.status = "error".to_string();
                    }
                }
            }
            "compaction" => {
                *compaction = Some(CompactionInfo {
                    trigger: "auto".to_string(),
                    reason: part
                        .get("auto")
                        .and_then(Value::as_bool)
                        .map(|b| if b { "context_window_limit" } else { "manual" }.to_string()),
                    summary_ref: None,
                });
            }
            _ => {}
        }
    }
}

fn extract_model_name(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        return (!s.is_empty()).then(|| s.to_string());
    }
    v.get("id")
        .or_else(|| v.get("modelID"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn extract_metrics(val: Option<&Value>) -> Option<StepMetrics> {
    let t = val?;
    Some(StepMetrics {
        input_tokens: t.get("input").and_then(Value::as_u64),
        cache_read_tokens: t
            .get("cache")
            .and_then(|c| c.get("read"))
            .and_then(Value::as_u64),
        output_tokens: t.get("output").and_then(Value::as_u64),
    })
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
        } else {
            let wrapped = Value::Array(vec![val]);
            let sub = parse_snapshot(&wrapped, ctx);
            batch.steps.extend(sub.steps);
        }
    }
    batch
}

fn extract_timestamp(time_val: Option<&Value>) -> Option<String> {
    let tv = time_val?;
    if let Some(s) = tv.as_str() {
        return Some(s.to_string());
    }
    let ms = tv
        .get("created")
        .or_else(|| tv.get("start"))
        .and_then(Value::as_i64)?;
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}
