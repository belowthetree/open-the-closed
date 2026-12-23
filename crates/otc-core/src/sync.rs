use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{bail, Result};
use otc_adapters::Platform;
use serde_json::Value;

use crate::pipeline::{load_or_auto_init_config, sync_transcript_file};

#[derive(Debug, Default)]
pub struct SyncSummary {
    pub scanned_files: usize,
    pub synced_sessions: usize,
}

pub fn parse_duration_str(raw: &str) -> Result<Duration> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() < 2 {
        bail!("invalid duration '{raw}'; expected e.g. 7d, 24h, or 30m");
    }
    let (num_str, unit) = s.split_at(s.len() - 1);
    let num: u64 = num_str
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid numeric duration '{raw}'"))?;
    let secs = match unit {
        "d" => num.saturating_mul(86_400),
        "h" => num.saturating_mul(3_600),
        "m" => num.saturating_mul(60),
        "s" => num,
        _ => bail!("invalid duration unit in '{raw}'; use d, h, m, or s"),
    };
    Ok(Duration::from_secs(secs))
}

pub fn sync_repo_sessions(
    repo_root: &Path,
    platform_filter: Option<Platform>,
    since: Option<Duration>,
) -> Result<SyncSummary> {
    let Some(cfg) = load_or_auto_init_config(repo_root)? else {
        return Ok(SyncSummary::default());
    };
    if !cfg.enabled {
        return Ok(SyncSummary::default());
    }

    let cutoff = since.and_then(|d| SystemTime::now().checked_sub(d));
    let mut summary = SyncSummary::default();
    let Some(home) = dirs::home_dir() else {
        return Ok(summary);
    };

    let targets = [Platform::Claude, Platform::Antigravity, Platform::Codex];
    for plat in targets {
        if platform_filter.is_some_and(|f| f != plat) || !cfg.platforms.is_enabled(plat) {
            continue;
        }
        let candidates = discover_candidate_logs(&home, plat);
        for (session_id, log_path) in candidates {
            if let Some(min_time) = cutoff {
                let mtime = fs::metadata(&log_path).and_then(|m| m.modified()).ok();
                if mtime.is_some_and(|t| t < min_time) {
                    continue;
                }
            }
            summary.scanned_files += 1;
            if transcript_belongs_to_repo(&log_path, repo_root)
                && sync_transcript_file(repo_root, &cfg, plat, &session_id, &log_path)?
            {
                summary.synced_sessions += 1;
            }
        }
    }

    Ok(summary)
}

fn discover_candidate_logs(home: &Path, platform: Platform) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    match platform {
        Platform::Claude => {
            let root = home.join(".claude").join("projects");
            walk_jsonl(&root, 3, &mut |path| {
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if !name.is_empty() {
                    found.push((name.to_string(), path.to_path_buf()));
                }
            });
        }
        Platform::Codex => {
            let root = home.join(".codex").join("sessions");
            walk_jsonl(&root, 5, &mut |path| {
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if name.starts_with("rollout-") {
                    found.push((name.to_string(), path.to_path_buf()));
                }
            });
        }
        Platform::Antigravity => {
            for product in ["antigravity-cli", "antigravity", "antigravity-ide"] {
                let root = home.join(".gemini").join(product).join("brain");
                let Ok(entries) = fs::read_dir(&root) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let conv_dir = entry.path();
                    if !conv_dir.is_dir() {
                        continue;
                    }
                    let id = entry.file_name().to_string_lossy().into_owned();
                    let logs = conv_dir.join(".system_generated").join("logs");
                    let full = logs.join("transcript_full.jsonl");
                    let compact = logs.join("transcript.jsonl");
                    if full.exists() {
                        found.push((id, full));
                    } else if compact.exists() {
                        found.push((id, compact));
                    }
                }
            }
        }
    }
    found
}

fn walk_jsonl(dir: &Path, max_depth: usize, cb: &mut impl FnMut(&Path)) {
    if max_depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_jsonl(&p, max_depth - 1, cb);
        } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
            cb(&p);
        }
    }
}

fn transcript_belongs_to_repo(log_path: &Path, repo_root: &Path) -> bool {
    let target = normalize_path_cmp(repo_root);
    let Ok(file) = File::open(log_path) else {
        return false;
    };
    let reader = BufReader::new(file);
    for line in reader.lines().take(50).flatten() {
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(cwd) = val.get("cwd").and_then(Value::as_str) {
            if normalize_path_cmp(Path::new(cwd)).starts_with(&target) {
                return true;
            }
        }
        if let Some(cwd) = val
            .get("payload")
            .and_then(|p| p.get("cwd"))
            .and_then(Value::as_str)
        {
            if normalize_path_cmp(Path::new(cwd)).starts_with(&target) {
                return true;
            }
        }
        if let Some(content) = val.get("content").and_then(Value::as_str) {
            if fold_slashes_for_cmp(content).contains(&target) {
                return true;
            }
        }
        if fold_slashes_for_cmp(&line).contains(&target) {
            return true;
        }
    }
    false
}

fn fold_slashes_for_cmp(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_slash = false;
    for ch in raw.chars() {
        if ch == '\\' || ch == '/' {
            if !prev_slash {
                out.push('/');
                prev_slash = true;
            }
        } else {
            prev_slash = false;
            out.push(if cfg!(windows) {
                ch.to_ascii_lowercase()
            } else {
                ch
            });
        }
    }
    out
}

fn normalize_path_cmp(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let trimmed = s.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_double_escaped_windows_paths_in_antigravity_logs() {
        let dir = std::env::temp_dir().join(format!("otc-sync-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("transcript_full.jsonl");
        let line = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{"name":"read_file","args":{"Path":"\"E:\\\\Project\\\\open-the-closed\\\\README.md\""}}]}"#;
        fs::write(&log, format!("{line}\n")).unwrap();

        let repo = Path::new(r"E:\Project\open-the-closed");
        let matched = transcript_belongs_to_repo(&log, repo);
        let _ = fs::remove_dir_all(&dir);

        if cfg!(windows) {
            assert!(matched, "should match double-escaped Windows path");
        } else {
            let folded = fold_slashes_for_cmp(line);
            assert!(folded.contains("Project/open-the-closed"));
        }
    }
}
