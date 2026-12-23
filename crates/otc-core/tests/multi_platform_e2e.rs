use std::fs;
use std::path::Path;
use std::process::Command;

use otc_adapters::Platform;
use otc_core::audit::run_audit;
use otc_core::config::trajectories_dir;
use otc_core::pipeline::{handle_hook, SessionMeta};
use tempfile::TempDir;

fn init_git(repo: &Path) {
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "dev@example.com"][..],
        &["config", "user.name", "Dev"][..],
    ] {
        let out = Command::new("git").arg("-C").arg(repo).args(args).output().unwrap();
        assert!(out.status.success());
    }
    fs::write(repo.join("README.md"), "# multi\n").unwrap();
    let _ = Command::new("git").arg("-C").arg(repo).args(["add", "."]).output().unwrap();
    let _ = Command::new("git").arg("-C").arg(repo).args(["commit", "-m", "init"]).output().unwrap();
}

#[test]
fn multi_platform_snapshots_and_jsonl_end_to_end_pass_strict_audit() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    init_git(repo);

    // 1. OpenCode inline snapshot with two incremental rounds + secret redaction.
    let fake_tok = ["ghp", "_", "ZYXWVUTSRQPONMLKJIHGFEDCBA12"].concat();
    let oc_round1 = serde_json::json!({
        "event": "session.idle",
        "sessionID": "oc-e2e-1",
        "directory": repo,
        "transcript_snapshot": {
            "messages": [
                { "info": { "id": "m1", "role": "user" }, "parts": [{ "type": "text", "text": format!("token {fake_tok}") }] }
            ]
        }
    });
    assert_eq!(handle_hook(Platform::OpenCode, None, &oc_round1.to_string()), "{}");
    // Repeat identical snapshot -> must not duplicate steps.
    assert_eq!(handle_hook(Platform::OpenCode, None, &oc_round1.to_string()), "{}");

    let oc_round2 = serde_json::json!({
        "event": "session.idle",
        "sessionID": "oc-e2e-1",
        "directory": repo,
        "transcript_snapshot": {
            "messages": [
                { "info": { "id": "m1", "role": "user" }, "parts": [{ "type": "text", "text": format!("token {fake_tok}") }] },
                { "info": { "id": "m2", "role": "assistant", "modelID": "claude-sonnet-4" }, "parts": [{ "type": "text", "text": "Sanitized." }] }
            ]
        }
    });
    assert_eq!(handle_hook(Platform::OpenCode, None, &oc_round2.to_string()), "{}");

    // 2. Gemini CLI single .json snapshot (returns {"decision":"allow"} on AfterAgent).
    let gem_file = tmp.path().join("session-gem1.json");
    fs::write(
        &gem_file,
        serde_json::json!({
            "messages": [{ "type": "user", "content": "Hello Gemini" }]
        })
        .to_string(),
    )
    .unwrap();
    let gem_out = handle_hook(
        Platform::GeminiCli,
        Some("AfterAgent"),
        &serde_json::json!({
            "session_id": "gem-e2e-1",
            "cwd": repo,
            "transcript_path": gem_file,
            "hook_event_name": "AfterAgent"
        })
        .to_string(),
    );
    assert_eq!(gem_out, r#"{"decision":"allow"}"#);

    // 3. Pi JSONL tree session.
    let pi_file = tmp.path().join("pi.jsonl");
    fs::write(&pi_file, include_str!("../../../tests/fixtures/pi_session.jsonl")).unwrap();
    assert_eq!(
        handle_hook(
            Platform::Pi,
            Some("agent_end"),
            &serde_json::json!({
                "session_id": "pi-e2e-1",
                "cwd": repo,
                "transcript_path": pi_file,
                "hook_event_name": "agent_end"
            })
            .to_string(),
        ),
        "{}"
    );

    // 4. Cursor JSONL session.
    let cur_file = tmp.path().join("cursor.jsonl");
    fs::write(&cur_file, include_str!("../../../tests/fixtures/cursor_transcript.jsonl")).unwrap();
    assert_eq!(
        handle_hook(
            Platform::Cursor,
            Some("stop"),
            &serde_json::json!({
                "conversation_id": "cur-e2e-1",
                "workspace_roots": [repo],
                "transcript_path": cur_file,
                "hook_event_name": "stop"
            })
            .to_string(),
        ),
        "{}"
    );

    // 5. Copilot CLI events.jsonl session.
    let cop_file = tmp.path().join("events.jsonl");
    fs::write(&cop_file, include_str!("../../../tests/fixtures/copilot_events.jsonl")).unwrap();
    assert_eq!(
        handle_hook(
            Platform::Copilot,
            Some("agentStop"),
            &serde_json::json!({
                "sessionId": "cop-e2e-1",
                "cwd": repo,
                "transcriptPath": cop_file,
                "stopReason": "end_turn"
            })
            .to_string(),
        ),
        "{}"
    );

    // Verify all 5 sessions persisted, OpenCode deduplicated to 2 steps, secret redacted, audit clean.
    let mut metas = Vec::new();
    fn walk(dir: &Path, acc: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, acc);
                } else if p.file_name().and_then(|s| s.to_str()) == Some("meta.json") {
                    acc.push(p);
                }
            }
        }
    }
    walk(&trajectories_dir(repo).join("sessions"), &mut metas);
    assert_eq!(metas.len(), 5, "expected all 5 new platforms persisted");

    let oc_meta_path = metas
        .iter()
        .find(|p| p.to_string_lossy().contains("opencode_"))
        .expect("opencode session dir");
    let oc_meta: SessionMeta = serde_json::from_str(&fs::read_to_string(oc_meta_path).unwrap()).unwrap();
    assert_eq!(oc_meta.step_count, 2, "duplicate snapshot must not duplicate steps");

    let oc_atif = fs::read_to_string(oc_meta_path.parent().unwrap().join("trajectory.atif.jsonl")).unwrap();
    assert!(!oc_atif.contains(&fake_tok));
    assert!(oc_atif.contains("[REDACTED:GITHUB_TOKEN#1]"));

    let audit = run_audit(repo, false).unwrap();
    assert!(
        !audit.has_blocking_findings(true),
        "unexpected audit findings: {:?}",
        audit.findings
    );
}
