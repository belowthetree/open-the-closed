use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffStat {
    pub files_changed: u64,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<String>,
    #[serde(default)]
    pub commits_created: Vec<String>,
    #[serde(default)]
    pub diff_stat: DiffStat,
}

fn url_cred_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(https?://)[^/@\s]+@").expect("url credential regex must compile")
    })
}

pub fn sanitize_remote_url(raw: &str) -> String {
    url_cred_regex().replace_all(raw.trim(), "$1").into_owned()
}

pub fn find_repo_root(cwd: &Path) -> Option<PathBuf> {
    if let Some(out) = run_git(cwd, &["rev-parse", "--show-toplevel"]) {
        let trimmed = out.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }

    let mut cur = cwd.to_path_buf();
    loop {
        if cur.join(".git").exists() || cur.join(".trajectories").join("config.json").exists() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

pub fn collect_git_snapshot(repo_root: &Path, base_commit: Option<&str>) -> GitContext {
    let remote_url = run_git(repo_root, &["remote", "get-url", "origin"])
        .map(|u| sanitize_remote_url(&u))
        .filter(|s| !s.is_empty());

    let branch = run_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");

    let head_commit = run_git(repo_root, &["rev-parse", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let effective_base = base_commit
        .map(String::from)
        .or_else(|| head_commit.clone());

    let commits_created = match (&effective_base, &head_commit) {
        (Some(base), Some(head)) if base != head => {
            let range = format!("{base}..{head}");
            run_git(repo_root, &["rev-list", "--max-count=50", &range])
                .map(|out| {
                    out.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(String::from)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };

    let diff_stat = effective_base
        .as_deref()
        .and_then(|base| {
            run_git(
                repo_root,
                &["diff", "--shortstat", base, "--", ".", ":(exclude).trajectories"],
            )
        })
        .map(|s| parse_shortstat(&s))
        .unwrap_or_default();

    GitContext {
        remote_url,
        branch,
        base_commit: effective_base,
        head_commit,
        commits_created,
        diff_stat,
    }
}

pub fn list_staged_files(repo_root: &Path) -> Result<Vec<PathBuf>, String> {
    let out = run_git_checked(
        repo_root,
        &["diff", "--cached", "--name-only", "--diff-filter=ACMR"],
    )?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect())
}

pub fn stage_path(repo_root: &Path, path: &Path) -> Result<(), String> {
    let rel = path
        .strip_prefix(repo_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    run_git_checked(repo_root, &["add", "--", &rel]).map(|_| ())
}

fn parse_shortstat(line: &str) -> DiffStat {
    static FILES_RE: OnceLock<Regex> = OnceLock::new();
    static INS_RE: OnceLock<Regex> = OnceLock::new();
    static DEL_RE: OnceLock<Regex> = OnceLock::new();
    let files_re = FILES_RE.get_or_init(|| Regex::new(r"(\d+)\s+file").unwrap());
    let ins_re = INS_RE.get_or_init(|| Regex::new(r"(\d+)\s+insertion").unwrap());
    let del_re = DEL_RE.get_or_init(|| Regex::new(r"(\d+)\s+deletion").unwrap());

    DiffStat {
        files_changed: files_re
            .captures(line)
            .and_then(|c| c[1].parse().ok())
            .unwrap_or(0),
        insertions: ins_re
            .captures(line)
            .and_then(|c| c[1].parse().ok())
            .unwrap_or(0),
        deletions: del_re
            .captures(line)
            .and_then(|c| c[1].parse().ok())
            .unwrap_or(0),
    }
}

fn run_git(repo_root: &Path, args: &[&str]) -> Option<String> {
    run_git_checked(repo_root, args).ok()
}

fn run_git_checked(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to spawn git: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_credentials_from_remote_url() {
        assert_eq!(
            sanitize_remote_url("https://alice:ghp_secret@github.com/belowthetree/open-the-closed.git"),
            "https://github.com/belowthetree/open-the-closed.git"
        );
        assert_eq!(
            sanitize_remote_url("https://github.com/belowthetree/open-the-closed.git"),
            "https://github.com/belowthetree/open-the-closed.git"
        );
    }

    #[test]
    fn parses_git_shortstat() {
        let stat = parse_shortstat(" 3 files changed, 24 insertions(+), 5 deletions(-)");
        assert_eq!(
            stat,
            DiffStat {
                files_changed: 3,
                insertions: 24,
                deletions: 5,
            }
        );
    }
}
