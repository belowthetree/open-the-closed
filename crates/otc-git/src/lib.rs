use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

pub fn commit_files_to_orphan_branch(
    repo_root: &Path,
    branch: &str,
    files: &[(String, Vec<u8>)],
    commit_message: &str,
) -> Result<String, String> {
    if files.is_empty() {
        return Err("no files provided for orphan branch commit".to_string());
    }

    let tmp_dir = tempfile::TempDir::new().map_err(|e| format!("failed to create tempdir: {e}"))?;
    let index_path = tmp_dir.path().join("index"); // Must NOT exist beforehand.
    let ref_name = format!("refs/heads/{branch}");

    let parent_oid = run_git(repo_root, &["rev-parse", "--verify", &ref_name])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(parent) = &parent_oid {
        run_git_with_env(repo_root, &["read-tree", parent], &[("GIT_INDEX_FILE", index_path.as_os_str())])?;
    }

    for (rel_path, content) in files {
        let normalized = rel_path.replace('\\', "/").trim_start_matches('/').to_string();
        if normalized.is_empty() {
            continue;
        }
        let oid = hash_object_bytes(repo_root, content)?;
        let cacheinfo = format!("100644,{oid},{normalized}");
        run_git_with_env(
            repo_root,
            &["update-index", "--add", "--cacheinfo", &cacheinfo],
            &[("GIT_INDEX_FILE", index_path.as_os_str())],
        )?;
    }

    let tree_oid = run_git_with_env(
        repo_root,
        &["write-tree"],
        &[("GIT_INDEX_FILE", index_path.as_os_str())],
    )?
    .trim()
    .to_string();

    let mut commit_args = vec!["commit-tree", &tree_oid];
    if let Some(parent) = &parent_oid {
        commit_args.push("-p");
        commit_args.push(parent);
    }
    commit_args.push("-m");
    commit_args.push(commit_message);

    let has_user_name = run_git(repo_root, &["config", "--get", "user.name"])
        .is_some_and(|s| !s.trim().is_empty());
    let has_user_email = run_git(repo_root, &["config", "--get", "user.email"])
        .is_some_and(|s| !s.trim().is_empty());

    let new_oid = if has_user_name && has_user_email {
        run_git_checked(repo_root, &commit_args)?
    } else {
        let name = std::ffi::OsStr::new("open-the-closed");
        let email = std::ffi::OsStr::new("otc@users.noreply.github.com");
        run_git_with_env(
            repo_root,
            &commit_args,
            &[
                ("GIT_AUTHOR_NAME", name),
                ("GIT_AUTHOR_EMAIL", email),
                ("GIT_COMMITTER_NAME", name),
                ("GIT_COMMITTER_EMAIL", email),
            ],
        )?
    }
    .trim()
    .to_string();

    match parent_oid {
        Some(parent) => {
            run_git_checked(repo_root, &["update-ref", &ref_name, &new_oid, &parent])?;
        }
        None => {
            run_git_checked(repo_root, &["update-ref", &ref_name, &new_oid])?;
        }
    }

    Ok(new_oid)
}

pub fn install_pre_commit_hook(repo_root: &Path, dry_run: bool) -> Result<String, String> {
    let hooks_dir = repo_root.join(".git").join("hooks");
    let hook_path = hooks_dir.join("pre-commit");
    let snippet = "# open-the-closed audit\nif command -v otc >/dev/null 2>&1; then\n  otc audit --staged --strict || exit 1\nfi\n";

    let existing = if hook_path.exists() {
        fs::read_to_string(&hook_path).map_err(|e| format!("failed to read pre-commit hook: {e}"))?
    } else {
        String::new()
    };

    if existing.contains("otc audit --staged") {
        return Ok(format!("already installed in {}", hook_path.display()));
    }

    let updated = if existing.is_empty() {
        format!("#!/bin/sh\n{snippet}")
    } else {
        let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
        format!("{existing}{sep}{snippet}")
    };

    if dry_run {
        return Ok(format!("[dry-run] would update {}", hook_path.display()));
    }

    fs::create_dir_all(&hooks_dir).map_err(|e| format!("failed to create hooks dir: {e}"))?;
    fs::write(&hook_path, updated).map_err(|e| format!("failed to write pre-commit hook: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&hook_path)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&hook_path, perms).map_err(|e| e.to_string())?;
    }
    Ok(format!("installed pre-commit hook at {}", hook_path.display()))
}

fn hash_object_bytes(repo_root: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["hash-object", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git hash-object: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(bytes)
            .map_err(|e| format!("failed to write to git hash-object stdin: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait on git hash-object: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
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
    run_git_with_env(repo_root, args, &[])
}

fn run_git_with_env(
    repo_root: &Path,
    args: &[&str],
    envs: &[(&str, &std::ffi::OsStr)],
) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo_root).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd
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
    use tempfile::TempDir;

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

    #[test]
    fn commits_and_appends_to_orphan_branch_without_touching_main_worktree() {
        let tmp = TempDir::new().expect("tempdir");
        let repo = tmp.path();
        run_git_checked(repo, &["init", "-b", "main"]).unwrap();
        run_git_checked(repo, &["config", "user.name", "Test"]).unwrap();
        run_git_checked(repo, &["config", "user.email", "test@example.com"]).unwrap();
        fs::write(repo.join("README.md"), "# main\n").unwrap();
        run_git_checked(repo, &["add", "README.md"]).unwrap();
        run_git_checked(repo, &["commit", "-m", "init"]).unwrap();

        let c1 = commit_files_to_orphan_branch(
            repo,
            "trajectories",
            &[(".trajectories/sessions/s1/meta.json".to_string(), b"{\"v\":1}\n".to_vec())],
            "otc: sync s1",
        )
        .expect("first orphan commit");
        let c2 = commit_files_to_orphan_branch(
            repo,
            "trajectories",
            &[(".trajectories/sessions/s2/meta.json".to_string(), b"{\"v\":2}\n".to_vec())],
            "otc: sync s2",
        )
        .expect("second orphan commit");
        assert_ne!(c1, c2);

        let tree = run_git_checked(repo, &["ls-tree", "-r", "--name-only", "trajectories"]).unwrap();
        assert!(tree.contains(".trajectories/sessions/s1/meta.json"));
        assert!(tree.contains(".trajectories/sessions/s2/meta.json"));
        assert!(!repo.join(".trajectories").exists(), "main worktree must remain untouched");

        let status = run_git_checked(repo, &["status", "--porcelain"]).unwrap();
        assert!(status.trim().is_empty(), "main worktree must remain clean");
    }
}
