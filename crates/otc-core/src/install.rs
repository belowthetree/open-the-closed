use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Map, Value};

use crate::atomic_write_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallTarget {
    Claude,
    Antigravity,
    Codex,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallScope {
    User,
    Workspace,
}

#[derive(Debug, Clone)]
pub struct InstallContext {
    pub repo_root: PathBuf,
    pub home_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    pub otc_command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallAction {
    pub platform: &'static str,
    pub path: PathBuf,
    pub status: &'static str,
    pub note: Option<String>,
}

const CLAUDE_MARKER: &str = "otc hook --platform claude";
const CODEX_MARKER: &str = "otc hook --platform codex";

pub fn install_hooks(
    ctx: &InstallContext,
    target: InstallTarget,
    scope: InstallScope,
    dry_run: bool,
) -> Result<Vec<InstallAction>> {
    let mut actions = Vec::new();
    if matches!(target, InstallTarget::Claude | InstallTarget::All) {
        actions.push(install_claude_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Antigravity | InstallTarget::All) {
        actions.push(install_antigravity_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Codex | InstallTarget::All) {
        actions.push(install_codex_hooks(ctx, scope, dry_run)?);
    }
    Ok(actions)
}

pub fn uninstall_hooks(
    ctx: &InstallContext,
    target: InstallTarget,
    scope: InstallScope,
    dry_run: bool,
) -> Result<Vec<InstallAction>> {
    let mut actions = Vec::new();
    if matches!(target, InstallTarget::Claude | InstallTarget::All) {
        actions.push(uninstall_claude_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Antigravity | InstallTarget::All) {
        actions.push(uninstall_antigravity_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Codex | InstallTarget::All) {
        actions.push(uninstall_codex_hooks(ctx, scope, dry_run)?);
    }
    Ok(actions)
}

fn claude_settings_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".claude").join("settings.local.json")),
        InstallScope::User => Ok(ctx
            .home_dir
            .as_ref()
            .context("could not resolve home directory for Claude user scope")?
            .join(".claude")
            .join("settings.json")),
    }
}

fn antigravity_hooks_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".agents").join("hooks.json")),
        InstallScope::User => Ok(ctx
            .home_dir
            .as_ref()
            .context("could not resolve home directory for Antigravity user scope")?
            .join(".gemini")
            .join("config")
            .join("hooks.json")),
    }
}

fn codex_hooks_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".codex").join("hooks.json")),
        InstallScope::User => {
            let base = if let Some(ch) = &ctx.codex_home {
                ch.clone()
            } else {
                ctx.home_dir
                    .as_ref()
                    .context("could not resolve home directory for Codex user scope")?
                    .join(".codex")
            };
            Ok(base.join("hooks.json"))
        }
    }
}

fn install_claude_hooks(ctx: &InstallContext, scope: InstallScope, dry_run: bool) -> Result<InstallAction> {
    let path = claude_settings_path(ctx, scope)?;
    let mut root = load_json_object(&path)?;
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let cmd_base = format_cmd(&ctx.otc_command);

    let events: &[(&str, bool, u64)] = &[
        ("SessionStart", false, 5),
        ("Stop", true, 15),
        ("SubagentStop", true, 15),
        ("PreCompact", true, 15),
        ("SessionEnd", false, 5),
    ];

    let mut changed = false;
    for &(event, is_async, timeout) in events {
        let mut handler = json!({
            "type": "command",
            "command": format!("{cmd_base} hook --platform claude --event {event}"),
            "timeout": timeout
        });
        if is_async {
            handler
                .as_object_mut()
                .expect("handler object")
                .insert("async".to_string(), Value::Bool(true));
        }
        let entry = json!({ "hooks": [handler] });
        if append_grouped_hook_if_missing(hooks_obj, event, CLAUDE_MARKER, entry) {
            changed = true;
        }
    }

    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "claude-code",
        path,
        status,
        note: None,
    })
}

fn uninstall_claude_hooks(ctx: &InstallContext, scope: InstallScope, dry_run: bool) -> Result<InstallAction> {
    let path = claude_settings_path(ctx, scope)?;
    if !path.exists() {
        return Ok(InstallAction {
            platform: "claude-code",
            path,
            status: "not_found",
            note: None,
        });
    }
    let mut root = load_json_object(&path)?;
    let changed = remove_grouped_hooks(&mut root, CLAUDE_MARKER);
    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "claude-code",
        path,
        status,
        note: None,
    })
}

fn install_antigravity_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = antigravity_hooks_path(ctx, scope)?;
    let mut root = load_json_object(&path)?;
    let cmd_base = format_cmd(&ctx.otc_command);

    let desired = json!({
        "SessionStart": [
            {
                "type": "command",
                "command": format!("{cmd_base} hook --platform antigravity --event SessionStart"),
                "timeout": 5
            }
        ],
        "PostToolUse": [
            {
                "matcher": "invoke_subagent",
                "hooks": [
                    {
                        "type": "command",
                        "command": format!("{cmd_base} hook --platform antigravity --event PostToolUse"),
                        "timeout": 5
                    }
                ]
            }
        ],
        "Stop": [
            {
                "type": "command",
                "command": format!("{cmd_base} hook --platform antigravity --event Stop"),
                "timeout": 10
            }
        ]
    });

    let changed = root.get("open-the-closed") != Some(&desired);
    if changed {
        root.insert("open-the-closed".to_string(), desired);
    }

    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "antigravity",
        path,
        status,
        note: None,
    })
}

fn uninstall_antigravity_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = antigravity_hooks_path(ctx, scope)?;
    if !path.exists() {
        return Ok(InstallAction {
            platform: "antigravity",
            path,
            status: "not_found",
            note: None,
        });
    }
    let mut root = load_json_object(&path)?;
    let changed = root.remove("open-the-closed").is_some();
    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "antigravity",
        path,
        status,
        note: None,
    })
}

fn install_codex_hooks(ctx: &InstallContext, scope: InstallScope, dry_run: bool) -> Result<InstallAction> {
    let path = codex_hooks_path(ctx, scope)?;
    let mut root = load_json_object(&path)?;
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let cmd_base = format_cmd(&ctx.otc_command);

    let events: &[(&str, u64)] = &[
        ("SessionStart", 5),
        ("Stop", 10),
        ("SubagentStop", 10),
        ("PreCompact", 10),
        ("SessionEnd", 3),
    ];

    let mut changed = false;
    for &(event, timeout) in events {
        let entry = json!({
            "hooks": [
                {
                    "type": "command",
                    "command": format!("{cmd_base} hook --platform codex --event {event}"),
                    "timeout": timeout
                }
            ]
        });
        if append_grouped_hook_if_missing(hooks_obj, event, CODEX_MARKER, entry) {
            changed = true;
        }
    }

    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "codex",
        path,
        status,
        note: Some("review and Trust the installed hooks inside Codex CLI (/plugins)".to_string()),
    })
}

fn uninstall_codex_hooks(ctx: &InstallContext, scope: InstallScope, dry_run: bool) -> Result<InstallAction> {
    let path = codex_hooks_path(ctx, scope)?;
    if !path.exists() {
        return Ok(InstallAction {
            platform: "codex",
            path,
            status: "not_found",
            note: None,
        });
    }
    let mut root = load_json_object(&path)?;
    let changed = remove_grouped_hooks(&mut root, CODEX_MARKER);
    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "codex",
        path,
        status,
        note: None,
    })
}

fn load_json_object(path: &Path) -> Result<Map<String, Value>> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let val: Value = serde_json::from_str(&raw)
        .with_context(|| format!("invalid JSON in {}", path.display()))?;
    match val {
        Value::Object(map) => Ok(map),
        _ => anyhow::bail!("expected top-level JSON object in {}", path.display()),
    }
}

fn ensure_object_field<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let entry = map.entry(key.to_string()).or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("guaranteed object")
}

fn append_grouped_hook_if_missing(
    hooks_obj: &mut Map<String, Value>,
    event: &str,
    marker: &str,
    new_entry: Value,
) -> bool {
    let arr = hooks_obj
        .entry(event.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !arr.is_array() {
        *arr = Value::Array(Vec::new());
    }
    let list = arr.as_array_mut().expect("guaranteed array");
    let exists = list.iter().any(|item| entry_contains_marker(item, marker));
    if exists {
        false
    } else {
        list.push(new_entry);
        true
    }
}

fn remove_grouped_hooks(root: &mut Map<String, Value>, marker: &str) -> bool {
    let Some(Value::Object(hooks_obj)) = root.get_mut("hooks") else {
        return false;
    };
    let mut changed = false;
    let mut empty_events = Vec::new();
    for (event, val) in hooks_obj.iter_mut() {
        if let Value::Array(list) = val {
            let before = list.len();
            list.retain(|item| !entry_contains_marker(item, marker));
            if list.len() != before {
                changed = true;
            }
            if list.is_empty() {
                empty_events.push(event.clone());
            }
        }
    }
    for event in empty_events {
        hooks_obj.remove(&event);
    }
    if hooks_obj.is_empty() {
        root.remove("hooks");
    }
    changed
}

fn entry_contains_marker(entry: &Value, marker: &str) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|handlers| {
            handlers.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|cmd| cmd.contains(marker))
            })
        })
}

fn format_cmd(bin: &str) -> String {
    if bin.contains(' ') && !bin.starts_with('"') {
        format!("\"{bin}\"")
    } else {
        bin.to_string()
    }
}

fn write_if_changed(
    path: &Path,
    root: &Map<String, Value>,
    changed: bool,
    dry_run: bool,
) -> Result<&'static str> {
    if !changed {
        return Ok("unchanged");
    }
    if dry_run {
        return Ok("would_update");
    }
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(root.clone()))?;
    bytes.push(b'\n');
    atomic_write_bytes(path, &bytes)?;
    Ok("updated")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn install_is_idempotent_non_destructive_and_uninstalls_cleanly() {
        let tmp = TempDir::new().expect("tempdir");
        let repo = tmp.path().join("repo");
        let home = tmp.path().join("home");
        fs::create_dir_all(repo.join(".claude")).unwrap();
        fs::create_dir_all(repo.join(".agents")).unwrap();
        fs::create_dir_all(repo.join(".codex")).unwrap();

        // Seed existing user configurations and hooks.
        fs::write(
            repo.join(".claude").join("settings.local.json"),
            serde_json::to_string_pretty(&json!({
                "model": "sonnet",
                "hooks": {
                    "Stop": [{ "hooks": [{ "type": "command", "command": "echo custom-claude" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            repo.join(".agents").join("hooks.json"),
            serde_json::to_string_pretty(&json!({
                "user-linter": { "Stop": [{ "type": "command", "command": "echo custom-agy" }] }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            repo.join(".codex").join("hooks.json"),
            serde_json::to_string_pretty(&json!({
                "hooks": {
                    "Stop": [{ "hooks": [{ "type": "command", "command": "echo custom-codex" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let ctx = InstallContext {
            repo_root: repo.clone(),
            home_dir: Some(home.clone()),
            codex_home: None,
            otc_command: "otc".to_string(),
        };

        // First install updates all three.
        let r1 = install_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert!(r1.iter().all(|a| a.status == "updated"));

        // Second install is idempotent.
        let r2 = install_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert!(r2.iter().all(|a| a.status == "unchanged"));

        // Verify custom hooks preserved and otc hooks present.
        let cc: Value = serde_json::from_str(&fs::read_to_string(repo.join(".claude/settings.local.json")).unwrap()).unwrap();
        assert_eq!(cc["model"], "sonnet");
        assert_eq!(cc["hooks"]["Stop"].as_array().unwrap().len(), 2);

        let agy: Value = serde_json::from_str(&fs::read_to_string(repo.join(".agents/hooks.json")).unwrap()).unwrap();
        assert!(agy.get("user-linter").is_some());
        assert!(agy.get("open-the-closed").is_some());
        assert!(agy["open-the-closed"]["Stop"][0].get("matcher").is_none());
        assert_eq!(agy["open-the-closed"]["PostToolUse"][0]["matcher"], "invoke_subagent");

        let cdx: Value = serde_json::from_str(&fs::read_to_string(repo.join(".codex/hooks.json")).unwrap()).unwrap();
        assert_eq!(cdx["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(cdx["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 3);

        // User scope also works inside isolated home directory.
        let ru = install_hooks(&ctx, InstallTarget::All, InstallScope::User, false).unwrap();
        assert!(ru.iter().all(|a| a.status == "updated"));
        assert!(home.join(".claude/settings.json").exists());
        assert!(home.join(".gemini/config/hooks.json").exists());
        assert!(home.join(".codex/hooks.json").exists());

        // Uninstall removes only otc entries and preserves user hooks.
        let un = uninstall_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert!(un.iter().all(|a| a.status == "updated"));

        let cc_after: Value = serde_json::from_str(&fs::read_to_string(repo.join(".claude/settings.local.json")).unwrap()).unwrap();
        assert_eq!(cc_after["model"], "sonnet");
        assert_eq!(cc_after["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(cc_after["hooks"]["Stop"][0]["hooks"][0]["command"], "echo custom-claude");

        let agy_after: Value = serde_json::from_str(&fs::read_to_string(repo.join(".agents/hooks.json")).unwrap()).unwrap();
        assert!(agy_after.get("user-linter").is_some());
        assert!(agy_after.get("open-the-closed").is_none());

        let cdx_after: Value = serde_json::from_str(&fs::read_to_string(repo.join(".codex/hooks.json")).unwrap()).unwrap();
        assert_eq!(cdx_after["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(cdx_after["hooks"]["Stop"][0]["hooks"][0]["command"], "echo custom-codex");
    }
}
