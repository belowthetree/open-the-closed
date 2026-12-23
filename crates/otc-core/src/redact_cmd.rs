use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;
use otc_redact::{RedactionReport, RedactionState, Redactor};
use serde::Serialize;
use serde_json::Value;

use crate::config::{load_config, trajectories_dir, OtcConfig};
use crate::pipeline::SessionMeta;
use crate::{atomic_write_bytes, OTC_VERSION};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ReRedactSummary {
    pub sessions_processed: usize,
    pub files_rewritten: usize,
    pub new_redactions: u64,
}

pub fn re_redact_sessions(repo_root: &Path, session_filter: Option<&str>) -> Result<ReRedactSummary> {
    let cfg = load_config(repo_root)?.unwrap_or_else(OtcConfig::default);
    let redactor = Redactor::new(cfg.privacy.to_redaction_config(repo_root));
    let sessions_root = trajectories_dir(repo_root).join("sessions");

    let mut summary = ReRedactSummary::default();
    if !sessions_root.is_dir() {
        return Ok(summary);
    }

    let mut meta_files = Vec::new();
    collect_meta_files(&sessions_root, &mut meta_files);

    for meta_path in meta_files {
        let Some(session_dir) = meta_path.parent() else {
            continue;
        };
        let dir_name = session_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let raw_meta = fs::read_to_string(&meta_path)?;
        let mut meta: SessionMeta = serde_json::from_str(&raw_meta)?;

        if let Some(filter) = session_filter {
            if !meta.session_id.contains(filter) && !dir_name.contains(filter) {
                continue;
            }
        }

        let mut red_state = RedactionState::with_salt(format!("re-redact-{}", meta.session_id));
        let mut report = RedactionReport::default();

        let mut targets = Vec::new();
        collect_redact_targets(session_dir, &mut targets);

        for target in targets {
            let original = fs::read_to_string(&target)?;
            let updated = if target.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                redact_jsonl_preserving_structure(&original, &redactor, &mut red_state, &mut report)
            } else {
                redactor.redact_text(&original, &mut red_state, &mut report)
            };
            if updated != original {
                atomic_write_bytes(&target, updated.as_bytes())?;
                summary.files_rewritten += 1;
            }
        }

        meta.redaction.engine_version = OTC_VERSION.to_string();
        meta.redaction.total_redactions += report.total_redactions;
        for (cat, count) in &report.counts_by_category {
            *meta.redaction.counts_by_category.entry(cat.clone()).or_insert(0) += count;
        }
        meta.updated_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        atomic_write_bytes(&meta_path, &serde_json::to_vec_pretty(&meta)?)?;

        summary.sessions_processed += 1;
        summary.new_redactions += report.total_redactions;
    }

    Ok(summary)
}

fn redact_jsonl_preserving_structure(
    content: &str,
    redactor: &Redactor,
    state: &mut RedactionState,
    report: &mut RedactionReport,
) -> String {
    let mut out = String::with_capacity(content.len());
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(val) => {
                let redacted = redactor.redact_value(&val, state, report);
                out.push_str(&serde_json::to_string(&redacted).unwrap_or_else(|_| line.to_string()));
            }
            Err(_) => {
                out.push_str(&redactor.redact_text(line, state, report));
            }
        }
        out.push('\n');
    }
    out
}

fn collect_meta_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_meta_files(&p, out);
        } else if p.file_name().and_then(|s| s.to_str()) == Some("meta.json") {
            out.push(p);
        }
    }
}

fn collect_redact_targets(session_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(session_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_redact_targets(&p, out);
        } else if p.is_file() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == "meta.json" {
                continue;
            }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext == "jsonl" || ext == "txt" {
                out.push(p);
            }
        }
    }
}
