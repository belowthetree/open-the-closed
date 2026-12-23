use std::fs;
use std::process::Command;

use otc_adapters::Platform;
use otc_core::audit::run_audit;
use otc_core::config::{config_path, trajectories_dir, OtcConfig};
use otc_core::pipeline::{handle_hook, SessionMeta};
use otc_core::status::get_status;
use tempfile::TempDir;

#[test]
fn end_to_end_auto_init_incremental_redaction_and_audit() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();

    // Initialize a minimal git repo with one commit so git context captures base/head commits.
    run_git(repo, &["init", "-b", "main"]);
    run_git(repo, &["config", "user.email", "dev@example.com"]);
    run_git(repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("README.md"), "# demo\n").unwrap();
    run_git(repo, &["add", "README.md"]);
    run_git(repo, &["commit", "-m", "init"]);

    let transcript = tmp.path().join("claude_session.jsonl");
    let fake_key = ["sk", "-", "proj-", "abcdefghijklmnopqrstuvwx"].concat();
    let round1 = format!(
        "{}\n{}\n",
        serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "sessionId": "e2e-cc-1",
            "timestamp": "2026-12-23T04:00:00Z",
            "cwd": repo,
            "message": { "role": "user", "content": format!("Debug key {fake_key}") }
        }),
        serde_json::json!({
            "type": "assistant",
            "uuid": "a1",
            "parentUuid": "u1",
            "sessionId": "e2e-cc-1",
            "timestamp": "2026-12-23T04:00:02Z",
            "message": {
                "model": "claude-sonnet-4",
                "usage": { "input_tokens": 50, "cache_read_input_tokens": 10, "output_tokens": 20 },
                "content": [
                    { "type": "thinking", "thinking": "Never echo the key." },
                    { "type": "text", "text": "Checking." },
                    { "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "cargo test" } }
                ]
            }
        })
    );
    fs::write(&transcript, &round1).unwrap();

    let hook_payload = serde_json::json!({
        "session_id": "e2e-cc-1",
        "transcript_path": transcript,
        "cwd": repo,
        "hook_event_name": "Stop"
    })
    .to_string();

    // 1. Without manual `otc init`, hook auto-initializes .trajectories/ and syncs round 1.
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &hook_payload), "{}");
    assert!(trajectories_dir(repo).exists());
    assert!(repo.join(".claudeignore").exists());
    assert!(repo.join(".codexignore").exists());
    assert!(repo.join(".geminiignore").exists());
    assert!(repo.join(".rgignore").exists());

    // 2. Duplicate trigger with no new bytes must not duplicate steps.
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &hook_payload), "{}");

    // 3. Round 2 appends tool result and another assistant turn.
    let round2 = format!(
        "{round1}{}\n{}\n",
        serde_json::json!({
            "type": "user",
            "uuid": "u2",
            "parentUuid": "a1",
            "sessionId": "e2e-cc-1",
            "timestamp": "2026-12-23T04:00:05Z",
            "message": {
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "test result: ok" }]
            }
        }),
        serde_json::json!({
            "type": "assistant",
            "uuid": "a2",
            "parentUuid": "u2",
            "sessionId": "e2e-cc-1",
            "timestamp": "2026-12-23T04:00:06Z",
            "message": {
                "model": "claude-sonnet-4",
                "usage": { "input_tokens": 30, "cache_read_input_tokens": 5, "output_tokens": 10 },
                "content": [{ "type": "text", "text": "All tests pass." }]
            }
        })
    );
    fs::write(&transcript, &round2).unwrap();
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &hook_payload), "{}");

    // 4. Inspect saved session files.
    let status = get_status(repo);
    assert_eq!(status.session_count, 1);

    let session_dir = find_first_meta(repo).parent().unwrap().to_path_buf();
    assert!(!session_dir.join("raw.jsonl").exists(), "default mode is atif only");
    let atif_raw = fs::read_to_string(session_dir.join("trajectory.atif.jsonl")).unwrap();
    assert!(!atif_raw.contains(&fake_key), "secret must be redacted before write");
    assert!(atif_raw.contains("[REDACTED:API_KEY#1]"));
    assert!(atif_raw.contains("Never echo the key."), "thinking kept by default");

    let meta: SessionMeta =
        serde_json::from_str(&fs::read_to_string(session_dir.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta.models_used, vec!["claude-sonnet-4".to_string()]);
    assert!(meta.git.base_commit.is_some());
    assert_eq!(meta.git.branch.as_deref(), Some("main"));
    assert!(meta.redaction.total_redactions >= 1);
    assert_eq!(meta.token_summary.input_tokens, 80);

    // 5. Strict audit must pass with zero findings.
    let audit = run_audit(repo, false).unwrap();
    assert!(
        !audit.has_blocking_findings(true),
        "unexpected findings: {:?}",
        audit.findings
    );
}

#[test]
fn explicit_repo_disable_prevents_writes() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    run_git(repo, &["init", "-b", "main"]);

    fs::create_dir_all(trajectories_dir(repo)).unwrap();
    let cfg = OtcConfig {
        enabled: false,
        ..Default::default()
    };
    fs::write(config_path(repo), serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();

    let transcript = tmp.path().join("disabled.jsonl");
    fs::write(
        &transcript,
        serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "sessionId": "disabled-1",
            "timestamp": "2026-12-23T04:00:00Z",
            "cwd": repo,
            "message": { "role": "user", "content": "Do not capture" }
        })
        .to_string()
            + "\n",
    )
    .unwrap();

    let hook_payload = serde_json::json!({
        "session_id": "disabled-1",
        "transcript_path": transcript,
        "cwd": repo,
        "hook_event_name": "Stop"
    })
    .to_string();

    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &hook_payload), "{}");
    assert!(!trajectories_dir(repo).join("sessions").exists());
}

fn find_first_meta(repo: &std::path::Path) -> std::path::PathBuf {
    fn walk(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        for entry in fs::read_dir(dir).ok()?.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Some(hit) = walk(&p) {
                    return Some(hit);
                }
            } else if p.file_name().and_then(|s| s.to_str()) == Some("meta.json") {
                return Some(p);
            }
        }
        None
    }
    walk(&trajectories_dir(repo).join("sessions")).expect("meta.json must exist")
}

fn run_git(repo: &std::path::Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git must run");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}
