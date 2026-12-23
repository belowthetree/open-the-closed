use otc_adapters::{parse_transcript_lines, ParseContext, Platform};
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
