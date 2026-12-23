use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;
use otc_adapters::{PendingAction, Platform};
use otc_atif::StepMetrics;
use otc_redact::{RedactionReport, RedactionState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{atomic_write_bytes, sanitize_id_for_filename};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Watermark {
    pub session_id: String,
    pub platform: Platform,
    #[serde(default)]
    pub source_path: Option<PathBuf>,
    #[serde(default)]
    pub byte_offset: u64,
    #[serde(default)]
    pub line_count: u64,
    #[serde(default)]
    pub snapshot_step_count: usize,
    #[serde(default = "default_next_step")]
    pub next_step_id: u64,
    pub session_rel_dir: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub base_commit: Option<String>,
    #[serde(default)]
    pub header_written: bool,
    #[serde(default)]
    pub turn_count: u64,
    #[serde(default)]
    pub step_count: u64,
    #[serde(default)]
    pub blob_count: u64,
    #[serde(default)]
    pub models_used: Vec<String>,
    #[serde(default)]
    pub token_summary: StepMetrics,
    #[serde(default)]
    pub pending_actions: BTreeMap<String, PendingAction>,
    #[serde(default)]
    pub pending_order: Vec<String>,
    #[serde(default)]
    pub redaction_state: RedactionState,
    #[serde(default)]
    pub redaction_report: RedactionReport,
    #[serde(default)]
    pub quarantined: bool,
    #[serde(default)]
    pub subagents: Vec<SubagentRecord>,
    #[serde(default)]
    pub last_test_command: Option<String>,
    #[serde(default)]
    pub last_test_exit_code: Option<i32>,
    #[serde(default)]
    pub last_build_exit_code: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubagentRecord {
    pub id: String,
    pub parent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub atif_file: String,
}

fn default_next_step() -> u64 {
    1
}

impl Watermark {
    pub fn new(session_id: &str, platform: Platform, base_commit: Option<String>) -> Self {
        let now = Utc::now();
        let iso = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let short_id: String = sanitize_id_for_filename(session_id)
            .chars()
            .take(8)
            .collect();
        let rel_dir = format!(
            "sessions/{}/{}/{}_{}_{}",
            now.format("%Y"),
            now.format("%m"),
            platform.as_str(),
            now.format("%Y%m%dT%H%M%SZ"),
            short_id
        );

        let mut salt_hasher = Sha256::new();
        salt_hasher.update(session_id.as_bytes());
        salt_hasher.update(now.to_rfc3339().as_bytes());
        salt_hasher.update(std::process::id().to_le_bytes());
        let salt = hex::encode(salt_hasher.finalize());

        Self {
            session_id: session_id.to_string(),
            platform,
            source_path: None,
            byte_offset: 0,
            line_count: 0,
            snapshot_step_count: 0,
            next_step_id: 1,
            session_rel_dir: rel_dir,
            created_at: iso.clone(),
            updated_at: iso,
            base_commit,
            header_written: false,
            turn_count: 0,
            step_count: 0,
            blob_count: 0,
            models_used: Vec::new(),
            token_summary: StepMetrics {
                input_tokens: Some(0),
                cache_read_tokens: Some(0),
                output_tokens: Some(0),
            },
            pending_actions: BTreeMap::new(),
            pending_order: Vec::new(),
            redaction_state: RedactionState::with_salt(salt),
            redaction_report: RedactionReport::default(),
            quarantined: false,
            subagents: Vec::new(),
            last_test_command: None,
            last_test_exit_code: None,
            last_build_exit_code: None,
        }
    }
}

pub fn watermark_path(state_dir: &Path, key: &str) -> PathBuf {
    state_dir
        .join("watermarks")
        .join(format!("{}.json", sanitize_id_for_filename(key)))
}

pub fn load_watermark(state_dir: &Path, key: &str) -> Option<Watermark> {
    let path = watermark_path(state_dir, key);
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_watermark(state_dir: &Path, key: &str, wm: &Watermark) -> Result<()> {
    let path = watermark_path(state_dir, key);
    let bytes = serde_json::to_vec_pretty(wm)?;
    atomic_write_bytes(&path, &bytes)
}
