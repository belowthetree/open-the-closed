use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use otc_atif::AtifRecord;
use serde::Serialize;

use crate::atomic_write_bytes;
use crate::config::trajectories_dir;
use crate::pipeline::SessionMeta;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    HfDataset,
    Harbor,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExportSummary {
    pub exported_sessions: usize,
    pub skipped_sessions: usize,
    pub output_dir: String,
}

pub fn export_sessions(
    repo_root: &Path,
    out_dir: &Path,
    format: ExportFormat,
    filter_success: bool,
) -> Result<ExportSummary> {
    let traj_root = trajectories_dir(repo_root);
    let sessions_root = traj_root.join("sessions");
    fs::create_dir_all(out_dir)?;

    let mut summary = ExportSummary {
        output_dir: out_dir.to_string_lossy().into_owned(),
        ..Default::default()
    };

    if !sessions_root.is_dir() {
        return Ok(summary);
    }

    let mut meta_files = Vec::new();
    collect_meta_files(&sessions_root, &mut meta_files);
    meta_files.sort();

    match format {
        ExportFormat::HfDataset => {
            let mut train_buf = String::new();
            let mut sessions_buf = String::new();

            for meta_path in meta_files {
                let Some(session_dir) = meta_path.parent() else {
                    continue;
                };
                let meta: SessionMeta = serde_json::from_str(&fs::read_to_string(&meta_path)?)?;
                if filter_success && meta.outcome_signals.last_test_exit_code != Some(0) {
                    summary.skipped_sessions += 1;
                    continue;
                }

                sessions_buf.push_str(&serde_json::to_string(&meta)?);
                sessions_buf.push('\n');

                let atif_path = session_dir.join("trajectory.atif.jsonl");
                let mut steps = Vec::new();
                if atif_path.is_file() {
                    let raw = fs::read_to_string(&atif_path)?;
                    for line in raw.lines() {
                        if let Ok(AtifRecord::Step(step)) = serde_json::from_str::<AtifRecord>(line) {
                            steps.push(step);
                        }
                    }
                }

                let row = serde_json::json!({
                    "session_id": meta.session_id,
                    "platform": meta.platform,
                    "models_used": meta.models_used,
                    "git": meta.git,
                    "outcome_signals": meta.outcome_signals,
                    "steps": steps,
                });
                train_buf.push_str(&serde_json::to_string(&row)?);
                train_buf.push('\n');
                summary.exported_sessions += 1;
            }

            atomic_write_bytes(&out_dir.join("train.jsonl"), train_buf.as_bytes())?;
            atomic_write_bytes(&out_dir.join("sessions.jsonl"), sessions_buf.as_bytes())?;

            for name in ["DATASET.json", "README.md"] {
                let src = traj_root.join(name);
                if src.is_file() {
                    fs::copy(&src, out_dir.join(name))?;
                }
            }
        }
        ExportFormat::Harbor => {
            for meta_path in meta_files {
                let Some(session_dir) = meta_path.parent() else {
                    continue;
                };
                let meta: SessionMeta = serde_json::from_str(&fs::read_to_string(&meta_path)?)?;
                if filter_success && meta.outcome_signals.last_test_exit_code != Some(0) {
                    summary.skipped_sessions += 1;
                    continue;
                }
                let dir_name = session_dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&meta.session_id);
                let target_root = out_dir.join(dir_name);
                let agent_dir = target_root.join("agent");
                fs::create_dir_all(&agent_dir)?;

                fs::copy(&meta_path, target_root.join("meta.json"))?;
                let atif_path = session_dir.join("trajectory.atif.jsonl");
                if atif_path.is_file() {
                    fs::copy(&atif_path, agent_dir.join("trajectory.atif.jsonl"))?;
                }
                summary.exported_sessions += 1;
            }
        }
    }

    Ok(summary)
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
