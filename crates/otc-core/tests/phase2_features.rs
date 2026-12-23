use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use otc_adapters::Platform;
use otc_core::audit::run_audit;
use otc_core::config::{config_path, load_config, trajectories_dir, StorageFormat, WorkflowMode};
use otc_core::export::{export_sessions, ExportFormat};
use otc_core::init::{init_repository, InitOptions};
use otc_core::pipeline::{handle_hook, SessionMeta};
use otc_core::redact_cmd::re_redact_sessions;
use tempfile::TempDir;

fn init_git_repo(repo: &Path) {
    run_git(repo, &["init", "-b", "main"]);
    run_git(repo, &["config", "user.email", "dev@example.com"]);
    run_git(repo, &["config", "user.name", "Dev"]);
    fs::write(repo.join("README.md"), "# demo\n").unwrap();
    run_git(repo, &["add", "README.md"]);
    run_git(repo, &["commit", "-m", "init"]);
}

fn run_git(repo: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn find_meta_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(d: &Path, acc: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(d) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, acc);
            } else if p.file_name().and_then(|s| s.to_str()) == Some("meta.json") {
                acc.push(p);
            }
        }
    }
    walk(dir, &mut out);
    out.sort();
    out
}

#[test]
fn orphan_branch_workflow_commits_redacted_atif_without_dirtying_main() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    init_git_repo(repo);

    init_repository(
        repo,
        &InitOptions {
            license: "CC-BY-4.0".to_string(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::OrphanBranch,
        },
    )
    .unwrap();

    let transcript = tmp.path().join("orphan_cc.jsonl");
    let fake_key = ["ghp", "_", "ABCDEFGHIJKLMNOPQRSTUVWXYZ1234"].concat();
    let content = format!(
        "{}\n{}\n",
        serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "sessionId": "orphan-1",
            "timestamp": "2026-12-23T05:00:00Z",
            "cwd": repo,
            "message": { "role": "user", "content": format!("Check token {fake_key}") }
        }),
        serde_json::json!({
            "type": "assistant",
            "uuid": "a1",
            "parentUuid": "u1",
            "sessionId": "orphan-1",
            "timestamp": "2026-12-23T05:00:01Z",
            "message": {
                "model": "claude-sonnet-4",
                "content": [{ "type": "text", "text": "Done." }]
            }
        })
    );
    fs::write(&transcript, &content).unwrap();

    let payload = serde_json::json!({
        "session_id": "orphan-1",
        "transcript_path": transcript,
        "cwd": repo,
        "hook_event_name": "Stop"
    })
    .to_string();

    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &payload), "{}");

    // Main working tree must NOT have any session files under .trajectories/sessions/.
    let local_sessions = find_meta_files(&trajectories_dir(repo).join("sessions"));
    assert!(local_sessions.is_empty());

    // Orphan branch `trajectories` must contain redacted ATIF + meta.json.
    let tree = run_git(repo, &["ls-tree", "-r", "--name-only", "trajectories"]);
    let atif_rel = tree
        .lines()
        .find(|l| l.ends_with("trajectory.atif.jsonl"))
        .expect("trajectory.atif.jsonl must exist on trajectories branch");
    assert!(tree.lines().any(|l| l.ends_with("meta.json")));

    let atif_body = run_git(repo, &["show", &format!("trajectories:{atif_rel}")]);
    assert!(!atif_body.contains(&fake_key));
    assert!(atif_body.contains("[REDACTED:GITHUB_TOKEN#1]"));
}

#[test]
fn retroactive_redact_and_sarif_audit_flow() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    init_git_repo(repo);

    init_repository(
        repo,
        &InitOptions {
            license: "CC-BY-4.0".to_string(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::WorkingTree,
        },
    )
    .unwrap();

    let transcript = tmp.path().join("clean_cc.jsonl");
    fs::write(
        &transcript,
        serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "sessionId": "redact-1",
            "timestamp": "2026-12-23T05:00:00Z",
            "cwd": repo,
            "message": { "role": "user", "content": "hello world" }
        })
        .to_string()
            + "\n",
    )
    .unwrap();

    let payload = serde_json::json!({
        "session_id": "redact-1",
        "transcript_path": transcript,
        "cwd": repo,
        "hook_event_name": "Stop"
    })
    .to_string();
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &payload), "{}");

    // Inject a leaked token into saved trajectory to simulate an older ruleset miss.
    let meta_path = find_meta_files(&trajectories_dir(repo).join("sessions"))[0].clone();
    let atif_path = meta_path.parent().unwrap().join("trajectory.atif.jsonl");
    let leaked_tok = ["glpat", "-", "1234567890abcdefghij1234"].concat();
    let injected = fs::read_to_string(&atif_path)
        .unwrap()
        .replace("hello world", &format!("hello {leaked_tok}"));
    fs::write(&atif_path, injected).unwrap();

    let report_before = run_audit(repo, false).unwrap();
    assert!(report_before.has_blocking_findings(true));
    let sarif = report_before.to_sarif_json();
    assert_eq!(sarif["version"], "2.1.0");
    assert!(!sarif["runs"][0]["results"].as_array().unwrap().is_empty());

    let summary = re_redact_sessions(repo, None).unwrap();
    assert_eq!(summary.sessions_processed, 1);
    assert!(summary.files_rewritten >= 1);
    assert!(summary.new_redactions >= 1);

    let report_after = run_audit(repo, false).unwrap();
    assert!(
        !report_after.has_blocking_findings(true),
        "expected clean audit after re-redact, got {:?}",
        report_after.findings
    );
}

#[test]
fn export_hf_and_harbor_filters_by_test_success() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    init_git_repo(repo);

    init_repository(
        repo,
        &InitOptions {
            license: "CC-BY-4.0".to_string(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::WorkingTree,
        },
    )
    .unwrap();

    // Session 1: passing test (exit_code 0)
    let pass_log = tmp.path().join("pass.jsonl");
    fs::write(
        &pass_log,
        format!(
            "{}\n{}\n{}\n",
            serde_json::json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"run tests"}),
            serde_json::json!({"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-4-neon","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"cargo test\""}}]}),
            serde_json::json!({"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","exit_code":0,"content":"ok"})
        ),
    )
    .unwrap();
    handle_hook(
        Platform::Antigravity,
        Some("Stop"),
        &serde_json::json!({
            "conversationId": "pass-1",
            "workspacePaths": [repo],
            "transcriptPath": pass_log,
            "hookEventName": "Stop",
            "cwd": repo
        })
        .to_string(),
    );

    // Session 2: failing test (exit_code 1)
    let fail_log = tmp.path().join("fail.jsonl");
    fs::write(
        &fail_log,
        format!(
            "{}\n{}\n{}\n",
            serde_json::json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"run tests"}),
            serde_json::json!({"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-4-neon","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"cargo test\""}}]}),
            serde_json::json!({"step_index":2,"source":"MODEL","type":"GENERIC","status":"ERROR","exit_code":1,"content":"failed"})
        ),
    )
    .unwrap();
    handle_hook(
        Platform::Antigravity,
        Some("Stop"),
        &serde_json::json!({
            "conversationId": "fail-1",
            "workspacePaths": [repo],
            "transcriptPath": fail_log,
            "hookEventName": "Stop",
            "cwd": repo
        })
        .to_string(),
    );

    let hf_out = tmp.path().join("hf-export");
    let hf_sum = export_sessions(repo, &hf_out, ExportFormat::HfDataset, true).unwrap();
    assert_eq!(hf_sum.exported_sessions, 1);
    assert_eq!(hf_sum.skipped_sessions, 1);
    assert!(hf_out.join("train.jsonl").exists());
    assert!(hf_out.join("sessions.jsonl").exists());
    assert!(hf_out.join("DATASET.json").exists());
    assert!(hf_out.join("README.md").exists());

    let harbor_out = tmp.path().join("harbor-export");
    let harbor_sum = export_sessions(repo, &harbor_out, ExportFormat::Harbor, false).unwrap();
    assert_eq!(harbor_sum.exported_sessions, 2);
}

#[test]
fn discovers_claude_subagents_and_enforces_allowed_models() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    init_git_repo(repo);

    init_repository(
        repo,
        &InitOptions {
            license: "CC-BY-4.0".to_string(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::WorkingTree,
        },
    )
    .unwrap();

    // Restrict allowed models to claude-sonnet-4 only.
    let mut cfg = load_config(repo).unwrap().unwrap();
    cfg.filters.allowed_models = vec!["claude-sonnet-4".to_string()];
    fs::write(config_path(repo), serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();

    let logs_dir = tmp.path().join("cc_logs");
    let sub_dir = logs_dir.join("parent-1").join("subagents");
    fs::create_dir_all(&sub_dir).unwrap();

    let parent_log = logs_dir.join("parent-1.jsonl");
    fs::write(
        &parent_log,
        format!(
            "{}\n{}\n",
            serde_json::json!({"type":"user","uuid":"u1","sessionId":"parent-1","cwd":repo,"message":{"role":"user","content":"Delegate"}}),
            serde_json::json!({"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":"parent-1","message":{"model":"claude-sonnet-4","content":[{"type":"text","text":"Working"}]}})
        ),
    )
    .unwrap();
    fs::write(
        sub_dir.join("agent-a.jsonl"),
        serde_json::json!({"type":"user","uuid":"su1","sessionId":"agent-a","cwd":repo,"message":{"role":"user","content":"Subtask"}}).to_string() + "\n",
    )
    .unwrap();

    handle_hook(
        Platform::Claude,
        Some("Stop"),
        &serde_json::json!({
            "session_id": "parent-1",
            "transcript_path": parent_log,
            "cwd": repo,
            "hook_event_name": "Stop"
        })
        .to_string(),
    );

    // Disallowed model session must be skipped.
    let blocked_log = logs_dir.join("blocked-1.jsonl");
    fs::write(
        &blocked_log,
        serde_json::json!({"type":"assistant","uuid":"b1","sessionId":"blocked-1","message":{"model":"disallowed-model","content":[{"type":"text","text":"Skip me"}]}}).to_string() + "\n",
    )
    .unwrap();
    handle_hook(
        Platform::Claude,
        Some("Stop"),
        &serde_json::json!({
            "session_id": "blocked-1",
            "transcript_path": blocked_log,
            "cwd": repo,
            "hook_event_name": "Stop"
        })
        .to_string(),
    );

    let metas = find_meta_files(&trajectories_dir(repo).join("sessions"));
    assert_eq!(metas.len(), 1, "only allowed model session should be saved");
    let meta: SessionMeta = serde_json::from_str(&fs::read_to_string(&metas[0]).unwrap()).unwrap();
    assert_eq!(meta.session_id, "parent-1");
    assert_eq!(meta.subagents.len(), 1);
    assert!(metas[0].parent().unwrap().join(&meta.subagents[0].atif_file).exists());
}

#[test]
fn incremental_sync_delta_stays_fast_on_long_sessions() {
    let tmp = TempDir::new().expect("tempdir");
    let repo = tmp.path();
    init_git_repo(repo);

    init_repository(
        repo,
        &InitOptions {
            license: "CC-BY-4.0".to_string(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::WorkingTree,
        },
    )
    .unwrap();

    let transcript = tmp.path().join("long_cc.jsonl");
    let mut initial = String::new();
    for i in 0..200u32 {
        initial.push_str(
            &serde_json::json!({
                "type": "user",
                "uuid": format!("u{i}"),
                "sessionId": "long-1",
                "timestamp": "2026-12-23T05:00:00Z",
                "cwd": repo,
                "message": { "role": "user", "content": format!("Turn {i} prompt") }
            })
            .to_string(),
        );
        initial.push('\n');
        initial.push_str(
            &serde_json::json!({
                "type": "assistant",
                "uuid": format!("a{i}"),
                "parentUuid": format!("u{i}"),
                "sessionId": "long-1",
                "timestamp": "2026-12-23T05:00:01Z",
                "message": {
                    "model": "claude-sonnet-4",
                    "content": [{ "type": "text", "text": format!("Turn {i} reply") }]
                }
            })
            .to_string(),
        );
        initial.push('\n');
    }
    fs::write(&transcript, &initial).unwrap();

    let payload = serde_json::json!({
        "session_id": "long-1",
        "transcript_path": transcript,
        "cwd": repo,
        "hook_event_name": "Stop"
    })
    .to_string();

    // Prime initial watermark.
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &payload), "{}");

    // Append a single new turn and measure delta sync latency.
    let mut appended = initial;
    appended.push_str(
        &serde_json::json!({
            "type": "user",
            "uuid": "u200",
            "sessionId": "long-1",
            "timestamp": "2026-12-23T05:05:00Z",
            "cwd": repo,
            "message": { "role": "user", "content": "Final delta turn" }
        })
        .to_string(),
    );
    appended.push('\n');
    fs::write(&transcript, &appended).unwrap();

    let start = std::time::Instant::now();
    assert_eq!(handle_hook(Platform::Claude, Some("Stop"), &payload), "{}");
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_secs() < 5,
        "delta sync took unexpectedly long: {elapsed:?}"
    );

    let metas = find_meta_files(&trajectories_dir(repo).join("sessions"));
    assert_eq!(metas.len(), 1);
    let meta: SessionMeta = serde_json::from_str(&fs::read_to_string(&metas[0]).unwrap()).unwrap();
    assert_eq!(meta.step_count, 401);
}
