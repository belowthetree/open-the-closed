use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::Utc;
use otc_adapters::{
    make_compaction_step, parse_hook_stdin, parse_transcript_lines, parse_transcript_snapshot,
    render_hook_stdout, resolve_transcript_path, NormalizedHookInput, ParseContext, Platform,
};
use otc_atif::{
    AgentInfo, AtifExtension, AtifHeader, AtifRecord, AtifStep, ContentBlock, ATIF_SCHEMA_VERSION,
};
use otc_git::{
    collect_git_snapshot, commit_files_to_orphan_branch, find_repo_root, stage_path, GitContext,
};
use otc_redact::{RedactionReport, Redactor};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use sha2::{Digest, Sha256};

use crate::config::{
    load_config, load_global_config, state_dir, trajectories_dir, GlobalConfig, OtcConfig,
    StorageFormat, WorkflowMode,
};
use crate::init::{init_repository, InitOptions};
use crate::lock::SessionLock;
use crate::watermark::{load_watermark, save_watermark, SubagentRecord, Watermark};
use crate::{atomic_write_bytes, sanitize_id_for_filename, OTC_VERSION};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub schema_version: String,
    pub session_id: String,
    pub platform: Platform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_version: Option<String>,
    pub otc_version: String,
    pub models_used: Vec<String>,
    pub started_at: String,
    pub updated_at: String,
    pub turn_count: u64,
    pub step_count: u64,
    pub token_summary: TokenSummary,
    pub storage: StorageMeta,
    pub git: GitContext,
    pub subagents: Vec<SubagentRecord>,
    pub redaction: RedactionMeta,
    pub outcome_signals: OutcomeSignals,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TokenSummary {
    pub input_tokens: u64,
    pub cache_read_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageMeta {
    pub format: StorageFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atif_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_file: Option<String>,
    pub blob_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionMeta {
    pub engine_version: String,
    pub total_redactions: u64,
    pub counts_by_category: BTreeMap<String, u64>,
    pub quarantined: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OutcomeSignals {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_test_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_test_exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_build_exit_code: Option<i32>,
}

pub(crate) fn load_or_auto_init_config_with_global(
    repo_root: &Path,
    global_cfg: &GlobalConfig,
) -> Result<Option<OtcConfig>> {
    if !global_cfg.allows_repo(repo_root) {
        return Ok(None);
    }
    if let Some(cfg) = load_config(repo_root)? {
        return Ok(Some(cfg));
    }
    if !global_cfg.auto_init {
        return Ok(None);
    }
    init_repository(
        repo_root,
        &InitOptions {
            license: global_cfg.default_license.clone(),
            format: global_cfg.default_format,
            workflow: global_cfg.default_workflow,
        },
    )?;
    load_config(repo_root)
}

pub(crate) fn load_or_auto_init_config(repo_root: &Path) -> Result<Option<OtcConfig>> {
    let global_cfg = load_global_config();
    load_or_auto_init_config_with_global(repo_root, &global_cfg)
}

/// Entry point invoked by `otc hook`. Always returns the platform-compliant stdout string.
pub fn handle_hook(platform: Platform, event_override: Option<&str>, stdin_str: &str) -> &'static str {
    let fallback_event = event_override.unwrap_or("Stop");
    if std::env::var("OTC_DISABLE").ok().as_deref() == Some("1") {
        return render_hook_stdout(platform, fallback_event);
    }

    let parsed = match parse_hook_stdin(platform, event_override, stdin_str) {
        Ok(input) => input,
        Err(err) => {
            log_best_effort(None, &format!("failed to parse {} hook stdin: {err:#}", platform.as_str()));
            return render_hook_stdout(platform, fallback_event);
        }
    };

    let stdout = render_hook_stdout(platform, &parsed.event);

    let Some(repo_root) = find_repo_root(&parsed.cwd) else {
        return stdout;
    };

    if state_dir(&repo_root).join("paused").exists() {
        return stdout;
    }

    let cfg = match load_or_auto_init_config(&repo_root) {
        Ok(Some(c)) => c,
        Ok(None) => return stdout,
        Err(err) => {
            log_best_effort(Some(&repo_root), &format!("failed to load/init config: {err:#}"));
            return stdout;
        }
    };

    if !cfg.enabled || !cfg.platforms.is_enabled(platform) {
        return stdout;
    }

    if let Err(err) = process_hook_event(&repo_root, &cfg, &parsed) {
        log_best_effort(
            Some(&repo_root),
            &format!(
                "hook sync failed ({} / {} / {}): {err:#}",
                platform.as_str(),
                parsed.event,
                parsed.session_id
            ),
        );
    }

    stdout
}

pub fn process_hook_event(
    repo_root: &Path,
    cfg: &OtcConfig,
    input: &NormalizedHookInput,
) -> Result<()> {
    let st_dir = state_dir(repo_root);
    let Some(_guard) = SessionLock::try_acquire(&st_dir, &input.session_id, Duration::from_millis(150)) else {
        return Ok(());
    };

    let mut wm = load_watermark(&st_dir, &input.session_id).unwrap_or_else(|| {
        let git = collect_git_snapshot(repo_root, None);
        Watermark::new(&input.session_id, input.platform, git.head_commit)
    });

    if let Some(m) = &input.model_name {
        if !m.is_empty() && !wm.models_used.contains(m) {
            wm.models_used.push(m.clone());
        }
    }

    let is_compaction = input.event.eq_ignore_ascii_case("PreCompact")
        || input.event.eq_ignore_ascii_case("PreCompress")
        || input.event.eq_ignore_ascii_case("session_before_compact")
        || input.event.eq_ignore_ascii_case("session.compacted");

    if input.event.eq_ignore_ascii_case("SubagentStop") {
        if cfg.privacy.include_subagents {
            if let (Some(agent_id), Some(sub_path)) =
                (&input.agent_id, &input.agent_transcript_path)
            {
                let sub_rec = sync_subagent_transcript(
                    repo_root,
                    cfg,
                    &mut wm,
                    input.platform,
                    agent_id,
                    None,
                    sub_path,
                )?;
                if let Some(rec) = sub_rec {
                    if !wm.subagents.iter().any(|s| s.id == rec.id) {
                        wm.subagents.push(rec);
                    }
                }
            }
        }
        save_watermark(&st_dir, &input.session_id, &wm)?;
        write_meta_json(repo_root, cfg, &wm)?;
        return Ok(());
    }

    if let Some(doc) = &input.inline_transcript {
        sync_snapshot_doc(repo_root, cfg, &mut wm, doc, is_compaction)?;
    } else if let Some(raw_tp) = &input.transcript_path {
        let tp = resolve_transcript_path(input.platform, raw_tp);
        if input.platform == Platform::Claude && input.event.eq_ignore_ascii_case("Stop") {
            wait_for_flush_lag(&tp, wm.byte_offset, Duration::from_millis(250));
        }
        if tp.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            if tp.exists() {
                if let Ok(raw) = fs::read_to_string(&tp) {
                    if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) {
                        wm.source_path = Some(tp.clone());
                        sync_snapshot_doc(repo_root, cfg, &mut wm, &doc, is_compaction)?;
                    }
                }
            }
        } else {
            sync_main_transcript(repo_root, cfg, &mut wm, &tp, is_compaction)?;
        }
    } else if is_compaction {
        let step = make_compaction_step(wm.next_step_id, "pre_compact", None);
        wm.next_step_id += 1;
        append_atif_steps(repo_root, cfg, &mut wm, vec![step], &[], None)?;
    } else if input.event.eq_ignore_ascii_case("SessionStart") && !cfg.filters.ignore_empty_sessions
    {
        ensure_session_header(repo_root, cfg, &mut wm)?;
    }

    if (wm.header_written || !cfg.filters.ignore_empty_sessions) && model_allowed(cfg, &wm) {
        write_meta_json(repo_root, cfg, &wm)?;
        if cfg.storage.workflow == WorkflowMode::AutoStage && !wm.quarantined {
            let session_dir = trajectories_dir(repo_root).join(&wm.session_rel_dir);
            let _ = stage_path(repo_root, &session_dir);
        } else if cfg.storage.workflow == WorkflowMode::OrphanBranch && !wm.quarantined {
            commit_session_to_orphan_branch(repo_root, cfg, &wm)?;
        }
    }

    save_watermark(&st_dir, &input.session_id, &wm)?;
    Ok(())
}

pub fn sync_transcript_file(
    repo_root: &Path,
    cfg: &OtcConfig,
    platform: Platform,
    session_id: &str,
    raw_transcript_path: &Path,
) -> Result<bool> {
    let st_dir = state_dir(repo_root);
    let Some(_guard) = SessionLock::try_acquire(&st_dir, session_id, Duration::from_millis(200)) else {
        return Ok(false);
    };

    let mut wm = load_watermark(&st_dir, session_id).unwrap_or_else(|| {
        let git = collect_git_snapshot(repo_root, None);
        Watermark::new(session_id, platform, git.head_commit)
    });

    let tp = resolve_transcript_path(platform, raw_transcript_path);
    if tp.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        if !tp.exists() {
            return Ok(false);
        }
        let raw = fs::read_to_string(&tp)?;
        let doc: serde_json::Value = serde_json::from_str(&raw)?;
        let prev_steps = wm.snapshot_step_count;
        wm.source_path = Some(tp);
        sync_snapshot_doc(repo_root, cfg, &mut wm, &doc, false)?;
        let changed = wm.snapshot_step_count != prev_steps;
        if changed && wm.header_written && model_allowed(cfg, &wm) {
            write_meta_json(repo_root, cfg, &wm)?;
            if cfg.storage.workflow == WorkflowMode::OrphanBranch && !wm.quarantined {
                commit_session_to_orphan_branch(repo_root, cfg, &wm)?;
            }
        }
        save_watermark(&st_dir, session_id, &wm)?;
        return Ok(changed);
    }
    let prev_offset = wm.byte_offset;
    sync_main_transcript(repo_root, cfg, &mut wm, &tp, false)?;
    let changed = wm.byte_offset != prev_offset;
    if changed && wm.header_written && model_allowed(cfg, &wm) {
        write_meta_json(repo_root, cfg, &wm)?;
        if cfg.storage.workflow == WorkflowMode::OrphanBranch && !wm.quarantined {
            commit_session_to_orphan_branch(repo_root, cfg, &wm)?;
        }
    }
    save_watermark(&st_dir, session_id, &wm)?;
    Ok(changed)
}

pub fn sync_snapshot_value(
    repo_root: &Path,
    cfg: &OtcConfig,
    platform: Platform,
    session_id: &str,
    doc: &serde_json::Value,
) -> Result<bool> {
    let st_dir = state_dir(repo_root);
    let Some(_guard) = SessionLock::try_acquire(&st_dir, session_id, Duration::from_millis(200)) else {
        return Ok(false);
    };
    let mut wm = load_watermark(&st_dir, session_id).unwrap_or_else(|| {
        let git = collect_git_snapshot(repo_root, None);
        Watermark::new(session_id, platform, git.head_commit)
    });
    let prev = wm.snapshot_step_count;
    sync_snapshot_doc(repo_root, cfg, &mut wm, doc, false)?;
    let changed = wm.snapshot_step_count != prev;
    if changed && wm.header_written && model_allowed(cfg, &wm) {
        write_meta_json(repo_root, cfg, &wm)?;
        if cfg.storage.workflow == WorkflowMode::OrphanBranch && !wm.quarantined {
            commit_session_to_orphan_branch(repo_root, cfg, &wm)?;
        }
    }
    save_watermark(&st_dir, session_id, &wm)?;
    Ok(changed)
}

fn sync_snapshot_doc(
    repo_root: &Path,
    cfg: &OtcConfig,
    wm: &mut Watermark,
    doc: &serde_json::Value,
    append_compaction: bool,
) -> Result<()> {
    let batch = parse_transcript_snapshot(wm.platform, doc, cfg.privacy.include_thinking);
    let total_steps = batch.steps.len();
    if total_steps < wm.snapshot_step_count {
        wm.snapshot_step_count = 0;
    }

    let mut delta_steps: Vec<AtifStep> = batch.steps.into_iter().skip(wm.snapshot_step_count).collect();
    if delta_steps.is_empty() && !append_compaction {
        return Ok(());
    }

    for step in &mut delta_steps {
        step.step_id = wm.next_step_id;
        wm.next_step_id += 1;
        if step.source == otc_atif::StepSource::User {
            wm.turn_count += 1;
        }
        if let Some(m) = &step.model {
            if !m.is_empty() && !wm.models_used.contains(m) {
                wm.models_used.push(m.clone());
            }
        }
        if let Some(metrics) = &step.metrics {
            wm.token_summary.input_tokens =
                Some(wm.token_summary.input_tokens.unwrap_or(0) + metrics.input_tokens.unwrap_or(0));
            wm.token_summary.cache_read_tokens = Some(
                wm.token_summary.cache_read_tokens.unwrap_or(0)
                    + metrics.cache_read_tokens.unwrap_or(0),
            );
            wm.token_summary.output_tokens = Some(
                wm.token_summary.output_tokens.unwrap_or(0) + metrics.output_tokens.unwrap_or(0),
            );
        }
    }
    if append_compaction {
        delta_steps.push(make_compaction_step(wm.next_step_id, "pre_compact", None));
        wm.next_step_id += 1;
    }

    for m in batch.models_used {
        if !wm.models_used.contains(&m) {
            wm.models_used.push(m);
        }
    }
    if batch.last_test_command.is_some() {
        wm.last_test_command = batch.last_test_command;
    }
    if batch.last_test_exit_code.is_some() {
        wm.last_test_exit_code = batch.last_test_exit_code;
    }
    if batch.last_build_exit_code.is_some() {
        wm.last_build_exit_code = batch.last_build_exit_code;
    }
    wm.snapshot_step_count = total_steps;
    wm.updated_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    if delta_steps.is_empty() && cfg.filters.ignore_empty_sessions && !wm.header_written {
        return Ok(());
    }
    if !model_allowed(cfg, wm) {
        return Ok(());
    }

    let raw_slice = if matches!(cfg.storage.format, StorageFormat::Both | StorageFormat::Raw) {
        vec![serde_json::to_string(doc)?]
    } else {
        Vec::new()
    };
    append_atif_steps(repo_root, cfg, wm, delta_steps, &raw_slice, None)
}

fn sync_main_transcript(
    repo_root: &Path,
    cfg: &OtcConfig,
    wm: &mut Watermark,
    transcript_path: &Path,
    append_compaction: bool,
) -> Result<()> {
    if !transcript_path.exists() {
        return Ok(());
    }

    let meta = fs::metadata(transcript_path)?;
    let file_len = meta.len();
    if file_len < wm.byte_offset {
        // Source log rotated or truncated; reset offset safely.
        wm.byte_offset = 0;
        wm.line_count = 0;
    }

    let (new_lines, new_offset) = read_complete_lines_from(transcript_path, wm.byte_offset)?;
    if new_lines.is_empty() && !append_compaction {
        return Ok(());
    }

    wm.source_path = Some(transcript_path.to_path_buf());

    let mut ctx = ParseContext::new(wm.next_step_id, cfg.privacy.include_thinking);
    ctx.pending_actions = wm.pending_actions.clone();
    ctx.pending_order = wm.pending_order.clone();

    let mut batch = parse_transcript_lines(wm.platform, &new_lines, &mut ctx);
    if append_compaction {
        let comp = make_compaction_step(ctx.alloc_step_id(), "pre_compact", None);
        batch.steps.push(comp);
        batch.next_step_id = ctx.next_step_id;
    }

    wm.pending_actions = ctx.pending_actions;
    wm.pending_order = ctx.pending_order;
    wm.next_step_id = batch.next_step_id;
    wm.byte_offset = new_offset;
    wm.line_count += new_lines.len() as u64;
    wm.turn_count += batch.turn_delta;
    for m in batch.models_used {
        if !wm.models_used.contains(&m) {
            wm.models_used.push(m);
        }
    }
    if let Some(in_tok) = batch.token_summary.input_tokens {
        wm.token_summary.input_tokens = Some(wm.token_summary.input_tokens.unwrap_or(0) + in_tok);
    }
    if let Some(cache_tok) = batch.token_summary.cache_read_tokens {
        wm.token_summary.cache_read_tokens =
            Some(wm.token_summary.cache_read_tokens.unwrap_or(0) + cache_tok);
    }
    if let Some(out_tok) = batch.token_summary.output_tokens {
        wm.token_summary.output_tokens = Some(wm.token_summary.output_tokens.unwrap_or(0) + out_tok);
    }
    if batch.last_test_command.is_some() {
        wm.last_test_command = batch.last_test_command;
    }
    if batch.last_test_exit_code.is_some() {
        wm.last_test_exit_code = batch.last_test_exit_code;
    }
    if batch.last_build_exit_code.is_some() {
        wm.last_build_exit_code = batch.last_build_exit_code;
    }
    wm.updated_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    if batch.steps.is_empty() && cfg.filters.ignore_empty_sessions && !wm.header_written {
        return Ok(());
    }

    if !model_allowed(cfg, wm) {
        return Ok(());
    }

    append_atif_steps(
        repo_root,
        cfg,
        wm,
        batch.steps,
        &new_lines,
        Some(transcript_path),
    )?;

    if cfg.privacy.include_subagents {
        // Refresh any previously discovered subagents (handles async/delayed subagent completion).
        let existing_subs = wm.subagents.clone();
        for existing in existing_subs {
            let candidate = if wm.platform == Platform::Antigravity {
                guess_antigravity_subagent_log(transcript_path, &existing.id)
            } else if wm.platform == Platform::Claude {
                guess_claude_subagent_log(transcript_path, &wm.session_id, &existing.id)
            } else {
                None
            };
            if let Some(p) = candidate {
                let _ = sync_subagent_transcript(
                    repo_root,
                    cfg,
                    wm,
                    wm.platform,
                    &existing.id,
                    existing.role.as_deref(),
                    &p,
                )?;
            }
        }

        // Discover new Claude Code subagent logs under <transcript_dir>/<session_id>/subagents/*.jsonl.
        if wm.platform == Platform::Claude {
            for (agent_id, sub_path) in discover_claude_subagent_logs(transcript_path, &wm.session_id)
            {
                if let Some(rec) = sync_subagent_transcript(
                    repo_root,
                    cfg,
                    wm,
                    wm.platform,
                    &agent_id,
                    None,
                    &sub_path,
                )? {
                    if !wm.subagents.iter().any(|s| s.id == rec.id) {
                        wm.subagents.push(rec);
                    }
                }
            }
        }

        for sub in batch.discovered_subagents {
            let discovered_path = sub
                .transcript_path
                .or_else(|| guess_antigravity_subagent_log(transcript_path, &sub.id));
            if let Some(p) = discovered_path {
                if let Some(rec) = sync_subagent_transcript(
                    repo_root,
                    cfg,
                    wm,
                    wm.platform,
                    &sub.id,
                    sub.role.as_deref(),
                    &p,
                )? {
                    if !wm.subagents.iter().any(|s| s.id == rec.id) {
                        wm.subagents.push(rec);
                    }
                }
            }
        }
    }

    Ok(())
}

fn ensure_session_header(repo_root: &Path, cfg: &OtcConfig, wm: &mut Watermark) -> Result<()> {
    if wm.header_written {
        return Ok(());
    }
    let session_dir = target_session_dir(repo_root, cfg, wm);
    fs::create_dir_all(&session_dir)?;

    if matches!(cfg.storage.format, StorageFormat::Atif | StorageFormat::Both) {
        let mut ext = Map::new();
        ext.insert(
            "io.open-the-closed.meta_ref".to_string(),
            serde_json::Value::String("meta.json".to_string()),
        );
        let header = AtifRecord::Header(AtifHeader {
            schema_version: ATIF_SCHEMA_VERSION.to_string(),
            session_id: wm.session_id.clone(),
            agent: AgentInfo {
                name: wm.platform.as_str().to_string(),
                version: None,
            },
            cwd: "$WORKSPACE".to_string(),
            created_at: wm.created_at.clone(),
            extensions: ext,
        });
        let atif_path = session_dir.join("trajectory.atif.jsonl");
        let mut file = OpenOptions::new().create(true).append(true).open(&atif_path)?;
        writeln!(file, "{}", serde_json::to_string(&header)?)?;
        file.sync_all()?;
    }

    wm.header_written = true;
    Ok(())
}

fn append_atif_steps(
    repo_root: &Path,
    cfg: &OtcConfig,
    wm: &mut Watermark,
    mut steps: Vec<AtifStep>,
    raw_lines: &[String],
    _source: Option<&Path>,
) -> Result<()> {
    let redactor = Redactor::new(cfg.privacy.to_redaction_config(repo_root));
    let mut batch_report = RedactionReport::default();
    let mut pending_blobs: Vec<(String, Vec<u8>)> = Vec::new();

    for step in &mut steps {
        redact_and_trim_step(
            step,
            &redactor,
            &mut wm.redaction_state,
            &mut batch_report,
            cfg,
            &mut pending_blobs,
        );
    }

    let redacted_raw: Vec<String> = if matches!(cfg.storage.format, StorageFormat::Both | StorageFormat::Raw)
    {
        raw_lines
            .iter()
            .map(|l| redactor.redact_text(l, &mut wm.redaction_state, &mut batch_report))
            .collect()
    } else {
        Vec::new()
    };

    wm.redaction_report.merge(&batch_report);
    if batch_report.quarantine_triggered {
        wm.quarantined = true;
    }

    let session_dir = target_session_dir(repo_root, cfg, wm);
    fs::create_dir_all(&session_dir)?;

    if !pending_blobs.is_empty() {
        let blobs_dir = session_dir.join("blobs").join("sha256");
        for (name, bytes) in pending_blobs {
            let blob_path = blobs_dir.join(name);
            if !blob_path.exists()
                && fs::create_dir_all(&blobs_dir).is_ok()
                && atomic_write_bytes(&blob_path, &bytes).is_ok()
            {
                wm.blob_count += 1;
            }
        }
    }

    ensure_session_header(repo_root, cfg, wm)?;

    if matches!(cfg.storage.format, StorageFormat::Atif | StorageFormat::Both) && !steps.is_empty() {
        let atif_path = session_dir.join("trajectory.atif.jsonl");
        let mut buf = String::new();
        for step in steps {
            wm.step_count += 1;
            let rec = AtifRecord::Step(step);
            buf.push_str(&serde_json::to_string(&rec)?);
            buf.push('\n');
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&atif_path)?;
        file.write_all(buf.as_bytes())?;
        file.sync_all()?;
    }

    if matches!(cfg.storage.format, StorageFormat::Both | StorageFormat::Raw)
        && !redacted_raw.is_empty()
    {
        let raw_path = session_dir.join("raw.jsonl");
        let mut buf = String::new();
        for line in redacted_raw {
            buf.push_str(&line);
            buf.push('\n');
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&raw_path)?;
        file.write_all(buf.as_bytes())?;
        file.sync_all()?;
    }

    Ok(())
}

fn sync_subagent_transcript(
    repo_root: &Path,
    cfg: &OtcConfig,
    parent_wm: &mut Watermark,
    platform: Platform,
    agent_id: &str,
    role: Option<&str>,
    raw_sub_path: &Path,
) -> Result<Option<SubagentRecord>> {
    let sub_path = resolve_transcript_path(platform, raw_sub_path);
    if !sub_path.exists() {
        return Ok(None);
    }
    let st_dir = state_dir(repo_root);
    let sub_key = format!("{}__sub__{}", parent_wm.session_id, agent_id);
    let mut sub_wm = load_watermark(&st_dir, &sub_key)
        .unwrap_or_else(|| Watermark::new(&sub_key, platform, parent_wm.base_commit.clone()));

    let (new_lines, new_offset) = read_complete_lines_from(&sub_path, sub_wm.byte_offset)?;
    if new_lines.is_empty() && sub_wm.header_written {
        return Ok(Some(SubagentRecord {
            id: agent_id.to_string(),
            parent_id: parent_wm.session_id.clone(),
            role: role.map(String::from),
            atif_file: format!("subagents/{}.atif.jsonl", sanitize_id_for_filename(agent_id)),
        }));
    }

    let mut ctx = ParseContext::new(sub_wm.next_step_id, cfg.privacy.include_thinking);
    ctx.pending_actions = sub_wm.pending_actions.clone();
    ctx.pending_order = sub_wm.pending_order.clone();
    let batch = parse_transcript_lines(platform, &new_lines, &mut ctx);
    sub_wm.pending_actions = ctx.pending_actions;
    sub_wm.pending_order = ctx.pending_order;
    sub_wm.next_step_id = batch.next_step_id;
    sub_wm.byte_offset = new_offset;

    let redactor = Redactor::new(cfg.privacy.to_redaction_config(repo_root));
    let mut report = RedactionReport::default();
    let parent_dir = target_session_dir(repo_root, cfg, parent_wm);
    let sub_dir = parent_dir.join("subagents");
    fs::create_dir_all(&sub_dir)?;
    let safe_sub = sanitize_id_for_filename(agent_id);
    let sub_file = sub_dir.join(format!("{safe_sub}.atif.jsonl"));
    let blobs_dir = parent_dir.join("blobs").join("sha256");
    let mut pending_blobs: Vec<(String, Vec<u8>)> = Vec::new();

    let mut buf = String::new();
    if !sub_wm.header_written {
        let mut ext = Map::new();
        ext.insert(
            "io.open-the-closed.parent_session_id".to_string(),
            serde_json::Value::String(parent_wm.session_id.clone()),
        );
        if let Some(r) = role {
            ext.insert(
                "io.open-the-closed.role".to_string(),
                serde_json::Value::String(r.to_string()),
            );
        }
        let header = AtifRecord::Header(AtifHeader {
            schema_version: ATIF_SCHEMA_VERSION.to_string(),
            session_id: agent_id.to_string(),
            agent: AgentInfo {
                name: platform.as_str().to_string(),
                version: None,
            },
            cwd: "$WORKSPACE".to_string(),
            created_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            extensions: ext,
        });
        buf.push_str(&serde_json::to_string(&header)?);
        buf.push('\n');
        sub_wm.header_written = true;
    }

    for mut step in batch.steps {
        redact_and_trim_step(
            &mut step,
            &redactor,
            &mut parent_wm.redaction_state,
            &mut report,
            cfg,
            &mut pending_blobs,
        );
        buf.push_str(&serde_json::to_string(&AtifRecord::Step(step))?);
        buf.push('\n');
    }

    for (name, bytes) in pending_blobs {
        let blob_path = blobs_dir.join(name);
        if !blob_path.exists()
            && fs::create_dir_all(&blobs_dir).is_ok()
            && atomic_write_bytes(&blob_path, &bytes).is_ok()
        {
            parent_wm.blob_count += 1;
        }
    }

    parent_wm.redaction_report.merge(&report);
    let mut file = OpenOptions::new().create(true).append(true).open(&sub_file)?;
    file.write_all(buf.as_bytes())?;
    file.sync_all()?;

    save_watermark(&st_dir, &sub_key, &sub_wm)?;

    Ok(Some(SubagentRecord {
        id: agent_id.to_string(),
        parent_id: parent_wm.session_id.clone(),
        role: role.map(String::from),
        atif_file: format!("subagents/{safe_sub}.atif.jsonl"),
    }))
}

fn redact_and_trim_step(
    step: &mut AtifStep,
    redactor: &Redactor,
    red_state: &mut otc_redact::RedactionState,
    report: &mut RedactionReport,
    cfg: &OtcConfig,
    pending_blobs: &mut Vec<(String, Vec<u8>)>,
) {
    if let Some(thinking) = &step.thinking {
        step.thinking = Some(redactor.redact_text(thinking, red_state, report));
    }

    for block in &mut step.content {
        if let ContentBlock::Text { text } = block {
            let cleaned = omit_inline_base64_images(text, cfg.storage.omit_binary_media);
            *text = redactor.redact_text(&cleaned, red_state, report);
        }
    }

    for action in &mut step.actions {
        action.args = redactor.redact_value(&action.args, red_state, report);
        if let Some(raw_out) = action.output.take() {
            let filtered = redactor.redact_tool_output_if_sensitive(
                &action.canonical_name,
                &action.args,
                &raw_out,
                red_state,
                report,
            );
            let sanitized = omit_inline_base64_images(&filtered, cfg.storage.omit_binary_media);
            let max_bytes = cfg.storage.max_inline_output_bytes;
            if max_bytes > 0 && sanitized.len() > max_bytes {
                if cfg.storage.externalize_large_blobs {
                    let mut hasher = Sha256::new();
                    hasher.update(sanitized.as_bytes());
                    let hash = hex::encode(hasher.finalize());
                    pending_blobs.push((format!("{hash}.txt"), sanitized.as_bytes().to_vec()));
                    action.output_blob_ref = Some(format!("blobs/sha256/{hash}.txt"));
                }
                let cut = floor_char_boundary(&sanitized, max_bytes);
                action.output = Some(format!(
                    "{}\n[TRUNCATED total_bytes={}]",
                    &sanitized[..cut],
                    sanitized.len()
                ));
                action.truncated = true;
            } else {
                action.output = Some(sanitized);
            }
        }
    }

    if !step.extensions.is_empty() {
        let val = serde_json::Value::Object(step.extensions.clone());
        if let serde_json::Value::Object(redacted_map) = redactor.redact_value(&val, red_state, report)
        {
            step.extensions = redacted_map;
        }
    }
}

fn omit_inline_base64_images(text: &str, enabled: bool) -> String {
    if !enabled || !text.contains("data:image/") {
        return text.to_string();
    }
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"data:(image/[a-zA-Z0-9.+\-]+);base64,([A-Za-z0-9+/=]{64,})")
            .expect("base64 image regex must compile")
    });
    re.replace_all(text, |caps: &regex::Captures| {
        let mime = &caps[1];
        let approx_bytes = (caps[2].len() * 3) / 4;
        format!("[OMITTED:BINARY_IMAGE mime={mime} bytes={approx_bytes}]")
    })
    .into_owned()
}

fn floor_char_boundary(s: &str, max_bytes: usize) -> usize {
    if max_bytes >= s.len() {
        return s.len();
    }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn target_session_dir(repo_root: &Path, cfg: &OtcConfig, wm: &Watermark) -> std::path::PathBuf {
    if wm.quarantined {
        state_dir(repo_root)
            .join("quarantine")
            .join(sanitize_id_for_filename(&wm.session_id))
    } else if cfg.storage.workflow == WorkflowMode::OrphanBranch {
        state_dir(repo_root)
            .join("orphan-staging")
            .join(&wm.session_rel_dir)
    } else {
        trajectories_dir(repo_root).join(&wm.session_rel_dir)
    }
}

fn model_allowed(cfg: &OtcConfig, wm: &Watermark) -> bool {
    if cfg.filters.allowed_models.is_empty() || wm.models_used.is_empty() {
        return true;
    }
    wm.models_used.iter().any(|m| {
        cfg.filters
            .allowed_models
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(m))
    })
}

fn commit_session_to_orphan_branch(
    repo_root: &Path,
    cfg: &OtcConfig,
    wm: &Watermark,
) -> Result<()> {
    let staging_dir = target_session_dir(repo_root, cfg, wm);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_files_with_prefix(
        &staging_dir,
        &format!(".trajectories/{}", wm.session_rel_dir),
        &mut files,
    );

    for meta_name in ["DATASET.json", "README.md", "config.json"] {
        let p = trajectories_dir(repo_root).join(meta_name);
        if p.is_file() {
            if let Ok(bytes) = fs::read(&p) {
                files.push((format!(".trajectories/{meta_name}"), bytes));
            }
        }
    }

    if files.is_empty() {
        return Ok(());
    }
    let short: String = sanitize_id_for_filename(&wm.session_id)
        .chars()
        .take(8)
        .collect();
    let msg = format!("otc: sync {} ({short})", wm.platform.as_str());
    commit_files_to_orphan_branch(repo_root, "trajectories", &files, &msg)
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

fn collect_files_with_prefix(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{prefix}/{name}");
        if p.is_dir() {
            collect_files_with_prefix(&p, &rel, out);
        } else if p.is_file() {
            if let Ok(bytes) = fs::read(&p) {
                out.push((rel, bytes));
            }
        }
    }
}

fn write_meta_json(repo_root: &Path, cfg: &OtcConfig, wm: &Watermark) -> Result<()> {
    let git = collect_git_snapshot(repo_root, wm.base_commit.as_deref());
    let session_dir = target_session_dir(repo_root, cfg, wm);
    fs::create_dir_all(&session_dir)?;

    let meta = SessionMeta {
        schema_version: "1.0.0".to_string(),
        session_id: wm.session_id.clone(),
        platform: wm.platform,
        platform_version: None,
        otc_version: OTC_VERSION.to_string(),
        models_used: wm.models_used.clone(),
        started_at: wm.created_at.clone(),
        updated_at: wm.updated_at.clone(),
        turn_count: wm.turn_count,
        step_count: wm.step_count,
        token_summary: TokenSummary {
            input_tokens: wm.token_summary.input_tokens.unwrap_or(0),
            cache_read_tokens: wm.token_summary.cache_read_tokens.unwrap_or(0),
            output_tokens: wm.token_summary.output_tokens.unwrap_or(0),
        },
        storage: StorageMeta {
            format: cfg.storage.format,
            atif_file: matches!(cfg.storage.format, StorageFormat::Atif | StorageFormat::Both)
                .then(|| "trajectory.atif.jsonl".to_string()),
            raw_file: matches!(cfg.storage.format, StorageFormat::Both | StorageFormat::Raw)
                .then(|| "raw.jsonl".to_string()),
            blob_count: wm.blob_count,
        },
        git: git.clone(),
        subagents: wm.subagents.clone(),
        redaction: RedactionMeta {
            engine_version: OTC_VERSION.to_string(),
            total_redactions: wm.redaction_report.total_redactions,
            counts_by_category: wm.redaction_report.counts_by_category.clone(),
            quarantined: wm.quarantined,
        },
        outcome_signals: OutcomeSignals {
            last_test_command: wm.last_test_command.clone(),
            last_test_exit_code: wm.last_test_exit_code,
            last_build_exit_code: wm.last_build_exit_code,
        },
    };

    let meta_path = session_dir.join("meta.json");
    atomic_write_bytes(&meta_path, &serde_json::to_vec_pretty(&meta)?)?;

    // Emit git context extension snapshot only once per session dir creation? Keep lightweight in meta.json.
    let _ = AtifExtension {
        namespace: "io.open-the-closed.git_context".to_string(),
        data: serde_json::to_value(git)?,
    };
    Ok(())
}

pub fn read_complete_lines_from(path: &Path, offset: u64) -> Result<(Vec<String>, u64)> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    if buf.is_empty() {
        return Ok((Vec::new(), offset));
    }

    let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else {
        return Ok((Vec::new(), offset));
    };

    let complete = &buf[..=last_nl];
    let text = String::from_utf8_lossy(complete);
    let lines = text
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    Ok((lines, offset + (last_nl as u64) + 1))
}

fn wait_for_flush_lag(path: &Path, prev_offset: u64, max_wait: Duration) {
    let deadline = Instant::now() + max_wait;
    while Instant::now() < deadline {
        if let Ok(meta) = fs::metadata(path) {
            if meta.len() > prev_offset {
                return;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn discover_claude_subagent_logs(
    parent_transcript: &Path,
    session_id: &str,
) -> Vec<(String, std::path::PathBuf)> {
    let Some(parent_dir) = parent_transcript.parent() else {
        return Vec::new();
    };
    let sub_dir = parent_dir.join(session_id).join("subagents");
    let Ok(entries) = fs::read_dir(&sub_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
            let id = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("subagent")
                .to_string();
            found.push((id, p));
        }
    }
    found
}

fn guess_claude_subagent_log(
    parent_transcript: &Path,
    session_id: &str,
    agent_id: &str,
) -> Option<std::path::PathBuf> {
    let parent_dir = parent_transcript.parent()?;
    let candidate = parent_dir
        .join(session_id)
        .join("subagents")
        .join(format!("{agent_id}.jsonl"));
    candidate.exists().then_some(candidate)
}

fn guess_antigravity_subagent_log(parent_transcript: &Path, sub_id: &str) -> Option<std::path::PathBuf> {
    // Expected: <appDataDir>/brain/<parent>/.system_generated/logs/transcript[_full].jsonl
    let logs_dir = parent_transcript.parent()?;
    let sys_dir = logs_dir.parent()?;
    let parent_conv_dir = sys_dir.parent()?;
    let brain_dir = parent_conv_dir.parent()?;
    let candidate_dir = brain_dir
        .join(sub_id)
        .join(".system_generated")
        .join("logs");
    let full = candidate_dir.join("transcript_full.jsonl");
    if full.exists() {
        return Some(full);
    }
    let compact = candidate_dir.join("transcript.jsonl");
    compact.exists().then_some(compact)
}

fn log_best_effort(repo_root: Option<&Path>, message: &str) {
    let Some(root) = repo_root else {
        return;
    };
    let dir = state_dir(root);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let log_path = dir.join("otc.log");
    if let Ok(meta) = fs::metadata(&log_path) {
        if meta.len() > 5 * 1024 * 1024 {
            let _ = fs::remove_file(&log_path);
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let _ = writeln!(f, "[{ts}] {message}");
    }
}
