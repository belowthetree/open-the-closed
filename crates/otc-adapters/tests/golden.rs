use otc_adapters::{parse_transcript_lines, parse_transcript_snapshot, ParseContext, Platform};
use otc_atif::StepSource;

#[test]
fn golden_claude_fixture_parses_thinking_tool_merge_and_usage() {
    let raw = include_str!("../../../tests/fixtures/claude_session.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Claude, &lines, &mut ctx);

    assert_eq!(batch.steps.len(), 2);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(batch.steps[1].source, StepSource::Agent);
    assert_eq!(
        batch.steps[1].thinking.as_deref(),
        Some("Let me inspect the middleware first.")
    );
    assert_eq!(batch.steps[1].actions.len(), 1);
    assert_eq!(batch.steps[1].actions[0].canonical_name, "shell_command");
    assert_eq!(
        batch.steps[1].actions[0].output.as_deref(),
        Some("PASS auth.test.ts")
    );
    assert_eq!(
        batch.steps[1]
            .extensions
            .get("io.anthropic.parent_uuid")
            .and_then(|v| v.as_str()),
        Some("u1")
    );
    assert_eq!(batch.token_summary.input_tokens, Some(120));
    assert_eq!(batch.token_summary.cache_read_tokens, Some(40));
    assert_eq!(batch.token_summary.output_tokens, Some(30));
    assert_eq!(batch.last_test_command.as_deref(), Some("npm test"));
}

#[test]
fn golden_antigravity_fixture_decodes_double_encoded_args() {
    let raw = include_str!("../../../tests/fixtures/antigravity_transcript_full.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Antigravity, &lines, &mut ctx);

    assert_eq!(batch.steps.len(), 2);
    assert_eq!(batch.steps[1].actions.len(), 1);
    let action = &batch.steps[1].actions[0];
    assert_eq!(action.canonical_name, "shell_command");
    assert_eq!(
        action.args.get("CommandLine").and_then(|v| v.as_str()),
        Some("cargo test")
    );
    assert_eq!(action.exit_code, Some(0));
    assert_eq!(action.status, "ok");
    assert_eq!(batch.last_test_exit_code, Some(0));
}

#[test]
fn golden_codex_fixture_merges_call_and_preserves_unknown_events() {
    let raw = include_str!("../../../tests/fixtures/codex_rollout.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Codex, &lines, &mut ctx);

    assert_eq!(batch.models_used, vec!["gpt-5".to_string()]);
    assert_eq!(batch.steps.len(), 3);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(batch.steps[1].actions.len(), 1);
    assert_eq!(batch.steps[1].actions[0].canonical_name, "shell_command");
    assert_eq!(
        batch.steps[1].actions[0].output.as_deref(),
        Some("nothing to commit")
    );
    assert!(batch.steps[2]
        .extensions
        .contains_key("x.com.openai.codex_raw_event"));
}

#[test]
fn golden_opencode_snapshot_parses_reasoning_tool_and_tokens() {
    let raw = include_str!("../../../tests/fixtures/opencode_export.json");
    let doc: serde_json::Value = serde_json::from_str(raw).unwrap();
    let batch = parse_transcript_snapshot(Platform::OpenCode, &doc, true);

    assert_eq!(batch.steps.len(), 2);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(batch.steps[1].thinking.as_deref(), Some("Running tests first."));
    assert_eq!(batch.steps[1].actions.len(), 1);
    assert_eq!(batch.steps[1].actions[0].canonical_name, "shell_command");
    assert_eq!(batch.steps[1].actions[0].exit_code, Some(0));
    assert_eq!(batch.token_summary.input_tokens, Some(100));
    assert_eq!(batch.token_summary.cache_read_tokens, Some(20));
    assert_eq!(batch.token_summary.output_tokens, Some(30));
}

#[test]
fn golden_opencode_v2_snapshot_parses_reasoning_text_model_and_skips_noise() {
    use otc_atif::ContentBlock;

    let raw = include_str!("../../../tests/fixtures/opencode_v2_export.json");
    let doc: serde_json::Value = serde_json::from_str(raw).unwrap();
    let batch = parse_transcript_snapshot(Platform::OpenCode, &doc, true);

    assert_eq!(batch.steps.len(), 2);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(
        batch.steps[0].content[0],
        ContentBlock::Text {
            text: "Reply with only: opencode-probe-ok".to_string()
        }
    );
    assert_eq!(batch.steps[1].source, StepSource::Agent);
    assert_eq!(batch.steps[1].model.as_deref(), Some("mock-model"));
    assert_eq!(
        batch.steps[1].thinking.as_deref(),
        Some("Thinking through the request.")
    );
    assert_eq!(
        batch.steps[1].content[0],
        ContentBlock::Text {
            text: "opencode-probe-ok".to_string()
        }
    );
    assert_eq!(
        batch.steps[1]
            .extensions
            .get("ai.opencode.agent")
            .and_then(|v| v.as_str()),
        Some("build")
    );
    assert_eq!(batch.token_summary.input_tokens, Some(15));
    assert_eq!(batch.token_summary.output_tokens, Some(9));
}

#[test]
fn golden_pi_fixture_preserves_tree_ids_tool_merge_and_compaction() {
    let raw = include_str!("../../../tests/fixtures/pi_session.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Pi, &lines, &mut ctx);

    assert_eq!(batch.steps.len(), 3);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(batch.steps[1].thinking.as_deref(), Some("Inspect README first."));
    assert_eq!(batch.steps[1].actions[0].canonical_name, "read_file");
    assert_eq!(batch.steps[1].actions[0].output.as_deref(), Some("# hello"));
    assert_eq!(
        batch.steps[1].extensions.get("dev.pi.parent_id").and_then(|v| v.as_str()),
        Some("e1")
    );
    assert!(batch.steps[2].compaction.is_some());
}

#[test]
fn golden_gemini_cli_snapshot_parses_thoughts_tool_and_tokens() {
    let raw = include_str!("../../../tests/fixtures/gemini_cli_session.json");
    let doc: serde_json::Value = serde_json::from_str(raw).unwrap();
    let batch = parse_transcript_snapshot(Platform::GeminiCli, &doc, true);

    assert_eq!(batch.steps.len(), 2);
    assert_eq!(batch.steps[1].thinking.as_deref(), Some("Plan: Run build command"));
    assert_eq!(batch.steps[1].actions[0].canonical_name, "shell_command");
    assert_eq!(batch.token_summary.cache_read_tokens, Some(15));
}

#[test]
fn golden_cursor_fixture_merges_tool_and_preserves_unknown() {
    let raw = include_str!("../../../tests/fixtures/cursor_transcript.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Cursor, &lines, &mut ctx);

    assert_eq!(batch.steps.len(), 3);
    assert_eq!(batch.steps[1].actions[0].canonical_name, "read_file");
    assert_eq!(batch.steps[1].actions[0].output.as_deref(), Some("[workspace]"));
    assert!(batch.steps[2].extensions.contains_key("x.com.cursor.raw_event"));
}

#[test]
fn golden_copilot_fixture_pairs_tool_start_and_complete() {
    let raw = include_str!("../../../tests/fixtures/copilot_events.jsonl");
    let lines: Vec<String> = raw.lines().map(String::from).collect();
    let mut ctx = ParseContext::new(1, true);
    let batch = parse_transcript_lines(Platform::Copilot, &lines, &mut ctx);

    assert_eq!(batch.steps.len(), 4);
    assert_eq!(batch.steps[0].source, StepSource::User);
    assert_eq!(batch.steps[1].thinking.as_deref(), Some("Use shell to inspect."));
    assert_eq!(batch.steps[2].actions[0].canonical_name, "shell_command");
    assert_eq!(batch.steps[2].actions[0].output.as_deref(), Some("README.md"));
    assert_eq!(batch.steps[3].model.as_deref(), Some("gpt-5"));
}
