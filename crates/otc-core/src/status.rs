use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::config::{load_config, state_dir, trajectories_dir};

#[derive(Debug, Clone, Serialize)]
pub struct RepoStatus {
    pub repo_root: String,
    pub initialized: bool,
    pub enabled: bool,
    pub paused: bool,
    pub storage_format: Option<String>,
    pub workflow: Option<String>,
    pub session_count: usize,
    pub quarantined_count: usize,
}

pub fn get_status(repo_root: &Path) -> RepoStatus {
    let cfg = load_config(repo_root).ok().flatten();
    let paused = state_dir(repo_root).join("paused").exists();
    let session_count = count_meta_files(&trajectories_dir(repo_root).join("sessions"));
    let quarantined_count = count_entries(&state_dir(repo_root).join("quarantine"));

    RepoStatus {
        repo_root: repo_root.to_string_lossy().into_owned(),
        initialized: cfg.is_some(),
        enabled: cfg.as_ref().is_some_and(|c| c.enabled),
        paused,
        storage_format: cfg.as_ref().map(|c| format!("{:?}", c.storage.format).to_ascii_lowercase()),
        workflow: cfg.as_ref().map(|c| format!("{:?}", c.storage.workflow).to_ascii_lowercase()),
        session_count,
        quarantined_count,
    }
}

fn count_meta_files(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let mut count = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            count += count_meta_files(&p);
        } else if p.file_name().and_then(|s| s.to_str()) == Some("meta.json") {
            count += 1;
        }
    }
    count
}

fn count_entries(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|it| it.flatten().count())
        .unwrap_or(0)
}
