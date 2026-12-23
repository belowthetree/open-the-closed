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
    OpenCode,
    Pi,
    GeminiCli,
    Cursor,
    Copilot,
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
const GEMINI_MARKER: &str = "otc hook --platform gemini-cli";
const CURSOR_MARKER: &str = "otc hook --platform cursor";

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
    if matches!(target, InstallTarget::OpenCode | InstallTarget::All) {
        actions.push(install_opencode_plugin(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Pi | InstallTarget::All) {
        actions.push(install_pi_extension(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::GeminiCli | InstallTarget::All) {
        actions.push(install_gemini_cli_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Cursor | InstallTarget::All) {
        actions.push(install_cursor_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Copilot | InstallTarget::All) {
        actions.push(install_copilot_hooks(ctx, scope, dry_run)?);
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
    if matches!(target, InstallTarget::OpenCode | InstallTarget::All) {
        actions.push(uninstall_opencode_plugin(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Pi | InstallTarget::All) {
        actions.push(uninstall_managed_file(
            "pi",
            pi_extension_path(ctx, scope)?,
            dry_run,
        )?);
    }
    if matches!(target, InstallTarget::GeminiCli | InstallTarget::All) {
        actions.push(uninstall_gemini_cli_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Cursor | InstallTarget::All) {
        actions.push(uninstall_cursor_hooks(ctx, scope, dry_run)?);
    }
    if matches!(target, InstallTarget::Copilot | InstallTarget::All) {
        actions.push(uninstall_managed_file(
            "copilot",
            copilot_hooks_path(ctx, scope)?,
            dry_run,
        )?);
    }
    Ok(actions)
}

fn require_home<'a>(ctx: &'a InstallContext, label: &str) -> Result<&'a PathBuf> {
    ctx.home_dir
        .as_ref()
        .with_context(|| format!("could not resolve home directory for {label} user scope"))
}

fn claude_settings_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".claude").join("settings.local.json")),
        InstallScope::User => Ok(require_home(ctx, "Claude")?.join(".claude").join("settings.json")),
    }
}

fn antigravity_hooks_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".agents").join("hooks.json")),
        InstallScope::User => Ok(require_home(ctx, "Antigravity")?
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
                require_home(ctx, "Codex")?.join(".codex")
            };
            Ok(base.join("hooks.json"))
        }
    }
}

fn opencode_plugin_dir(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx
            .repo_root
            .join(".opencode")
            .join("plugins")
            .join("open-the-closed")),
        InstallScope::User => Ok(require_home(ctx, "OpenCode")?
            .join(".config")
            .join("opencode")
            .join("plugins")
            .join("open-the-closed")),
    }
}

fn legacy_opencode_plugin_file(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx
            .repo_root
            .join(".opencode")
            .join("plugins")
            .join("open-the-closed.js")),
        InstallScope::User => Ok(require_home(ctx, "OpenCode")?
            .join(".config")
            .join("opencode")
            .join("plugins")
            .join("open-the-closed.js")),
    }
}

fn pi_extension_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx
            .repo_root
            .join(".pi")
            .join("extensions")
            .join("open-the-closed.ts")),
        InstallScope::User => Ok(require_home(ctx, "Pi")?
            .join(".pi")
            .join("agent")
            .join("extensions")
            .join("open-the-closed.ts")),
    }
}

fn gemini_cli_settings_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".gemini").join("settings.json")),
        InstallScope::User => Ok(require_home(ctx, "Gemini CLI")?
            .join(".gemini")
            .join("settings.json")),
    }
}

fn cursor_hooks_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx.repo_root.join(".cursor").join("hooks.json")),
        InstallScope::User => Ok(require_home(ctx, "Cursor")?.join(".cursor").join("hooks.json")),
    }
}

fn copilot_hooks_path(ctx: &InstallContext, scope: InstallScope) -> Result<PathBuf> {
    match scope {
        InstallScope::Workspace => Ok(ctx
            .repo_root
            .join(".github")
            .join("hooks")
            .join("open-the-closed.json")),
        InstallScope::User => Ok(require_home(ctx, "Copilot CLI")?
            .join(".copilot")
            .join("hooks")
            .join("open-the-closed.json")),
    }
}

fn install_claude_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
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

fn uninstall_claude_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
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

fn install_codex_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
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

fn uninstall_codex_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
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

fn install_opencode_plugin(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let dir = opencode_plugin_dir(ctx, scope)?;
    let pkg_path = dir.join("package.json");
    let server_path = dir.join("server.js");
    let pkg_content = "{\"name\":\"open-the-closed\",\"private\":true,\"type\":\"module\",\"exports\":{\"./server\":\"./server.js\"}}\n";
    let server_content = render_opencode_server_plugin(&ctx.otc_command);

    let s1 = write_text_file_if_changed(&pkg_path, pkg_content, dry_run)?;
    let s2 = write_text_file_if_changed(&server_path, &server_content, dry_run)?;
    let status = if s1 == "updated" || s2 == "updated" {
        "updated"
    } else if s1 == "would_update" || s2 == "would_update" {
        "would_update"
    } else {
        "unchanged"
    };
    Ok(InstallAction {
        platform: "opencode",
        path: dir,
        status,
        note: Some("auto-discovered by OpenCode v2 from plugins/open-the-closed/".to_string()),
    })
}

fn uninstall_opencode_plugin(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let dir = opencode_plugin_dir(ctx, scope)?;
    let legacy_file = legacy_opencode_plugin_file(ctx, scope)?;
    let has_dir = dir.exists();
    let has_legacy = legacy_file.exists();
    if !has_dir && !has_legacy {
        return Ok(InstallAction {
            platform: "opencode",
            path: dir,
            status: "not_found",
            note: None,
        });
    }
    if dry_run {
        return Ok(InstallAction {
            platform: "opencode",
            path: dir,
            status: "would_remove",
            note: None,
        });
    }
    if has_dir {
        fs::remove_dir_all(&dir)?;
    }
    if has_legacy {
        fs::remove_file(&legacy_file)?;
    }
    Ok(InstallAction {
        platform: "opencode",
        path: dir,
        status: "removed",
        note: None,
    })
}

fn install_pi_extension(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = pi_extension_path(ctx, scope)?;
    let content = render_pi_extension(&ctx.otc_command);
    let status = write_text_file_if_changed(&path, &content, dry_run)?;
    Ok(InstallAction {
        platform: "pi",
        path,
        status,
        note: Some("auto-discovered by pi-coding-agent from extensions/".to_string()),
    })
}

fn install_gemini_cli_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = gemini_cli_settings_path(ctx, scope)?;
    let mut root = load_json_object(&path)?;
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let cmd_base = format_cmd(&ctx.otc_command);

    let events: &[(&str, u64)] = &[
        ("SessionStart", 5),
        ("AfterAgent", 10),
        ("PreCompress", 10),
        ("SessionEnd", 5),
    ];

    let mut changed = false;
    for &(event, timeout) in events {
        let entry = json!({
            "matcher": "",
            "hooks": [
                {
                    "name": "open-the-closed",
                    "type": "command",
                    "command": format!("{cmd_base} hook --platform gemini-cli --event {event}"),
                    "timeout": timeout
                }
            ]
        });
        if append_grouped_hook_if_missing(hooks_obj, event, GEMINI_MARKER, entry) {
            changed = true;
        }
    }

    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "gemini-cli",
        path,
        status,
        note: None,
    })
}

fn uninstall_gemini_cli_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = gemini_cli_settings_path(ctx, scope)?;
    if !path.exists() {
        return Ok(InstallAction {
            platform: "gemini-cli",
            path,
            status: "not_found",
            note: None,
        });
    }
    let mut root = load_json_object(&path)?;
    let changed = remove_grouped_hooks(&mut root, GEMINI_MARKER);
    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "gemini-cli",
        path,
        status,
        note: None,
    })
}

fn install_cursor_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = cursor_hooks_path(ctx, scope)?;
    let mut root = load_json_object(&path)?;
    let mut changed = false;
    if root.get("version").is_none() {
        root.insert("version".to_string(), json!(1));
        changed = true;
    }
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let cmd_base = format_cmd(&ctx.otc_command);

    for event in ["sessionStart", "stop", "subagentStop", "preCompact", "sessionEnd"] {
        let arr = hooks_obj
            .entry(event.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if !arr.is_array() {
            *arr = Value::Array(Vec::new());
        }
        let list = arr.as_array_mut().expect("guaranteed array");
        let exists = list.iter().any(|item| {
            item.get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains(CURSOR_MARKER))
        });
        if !exists {
            list.push(json!({
                "command": format!("{cmd_base} hook --platform cursor --event {event}")
            }));
            changed = true;
        }
    }

    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "cursor",
        path,
        status,
        note: None,
    })
}

fn uninstall_cursor_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = cursor_hooks_path(ctx, scope)?;
    if !path.exists() {
        return Ok(InstallAction {
            platform: "cursor",
            path,
            status: "not_found",
            note: None,
        });
    }
    let mut root = load_json_object(&path)?;
    let mut changed = false;
    if let Some(Value::Object(hooks_obj)) = root.get_mut("hooks") {
        let mut empty_events = Vec::new();
        for (event, val) in hooks_obj.iter_mut() {
            if let Value::Array(list) = val {
                let before = list.len();
                list.retain(|item| {
                    !item
                        .get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.contains(CURSOR_MARKER))
                });
                if list.len() != before {
                    changed = true;
                }
                if list.is_empty() {
                    empty_events.push(event.clone());
                }
            }
        }
        for e in empty_events {
            hooks_obj.remove(&e);
        }
        if hooks_obj.is_empty() {
            root.remove("hooks");
        }
    }
    let status = write_if_changed(&path, &root, changed, dry_run)?;
    Ok(InstallAction {
        platform: "cursor",
        path,
        status,
        note: None,
    })
}

fn install_copilot_hooks(
    ctx: &InstallContext,
    scope: InstallScope,
    dry_run: bool,
) -> Result<InstallAction> {
    let path = copilot_hooks_path(ctx, scope)?;
    let cmd_base = format_cmd(&ctx.otc_command);
    let root = json!({
        "version": 1,
        "hooks": {
            "sessionStart": [
                {
                    "type": "command",
                    "bash": format!("{cmd_base} hook --platform copilot --event sessionStart"),
                    "powershell": format!("{cmd_base} hook --platform copilot --event sessionStart"),
                    "timeoutSec": 5
                }
            ],
            "agentStop": [
                {
                    "type": "command",
                    "bash": format!("{cmd_base} hook --platform copilot --event agentStop"),
                    "powershell": format!("{cmd_base} hook --platform copilot --event agentStop"),
                    "timeoutSec": 10
                }
            ],
            "sessionEnd": [
                {
                    "type": "command",
                    "bash": format!("{cmd_base} hook --platform copilot --event sessionEnd"),
                    "powershell": format!("{cmd_base} hook --platform copilot --event sessionEnd"),
                    "timeoutSec": 5
                }
            ]
        }
    });
    let mut text = serde_json::to_string_pretty(&root)?;
    text.push('\n');
    let status = write_text_file_if_changed(&path, &text, dry_run)?;
    Ok(InstallAction {
        platform: "copilot",
        path,
        status,
        note: None,
    })
}

fn uninstall_managed_file(platform: &'static str, path: PathBuf, dry_run: bool) -> Result<InstallAction> {
    if !path.exists() {
        return Ok(InstallAction {
            platform,
            path,
            status: "not_found",
            note: None,
        });
    }
    if dry_run {
        return Ok(InstallAction {
            platform,
            path,
            status: "would_remove",
            note: None,
        });
    }
    fs::remove_file(&path)?;
    Ok(InstallAction {
        platform,
        path,
        status: "removed",
        note: None,
    })
}

fn render_opencode_server_plugin(otc_bin: &str) -> String {
    let escaped = otc_bin.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"// open-the-closed server plugin for OpenCode v2 (managed by `otc install`)
import {{ spawnSync }} from "node:child_process";
import path from "node:path";

const OTC_BIN = "{escaped}";
const CAPTURE_EVENTS = new Set([
  "session.execution.succeeded",
  "session.execution.failed",
  "session.execution.interrupted",
  "session.idle",
  "session.compacted",
]);
const ACTIVITY_EVENTS = new Set([
  "session.execution.started",
  "session.step.ended",
  "session.text.ended",
  "session.usage.updated",
]);

function extractSessionId(ev) {{
  return (
    ev?.data?.sessionID ??
    ev?.data?.sessionId ??
    ev?.data?.session?.id ??
    ev?.properties?.sessionID ??
    ev?.properties?.sessionId ??
    ev?.sessionID ??
    null
  );
}}

function exportSessionSnapshot(sessionId, directory) {{
  if (!sessionId || !/^[a-zA-Z0-9_-]+$/.test(sessionId)) return null;
  try {{
    const exeName = path.basename(process.execPath || "").toLowerCase();
    const isOpenCodeBin = exeName === "opencode" || exeName === "opencode.exe";
    const cmd = isOpenCodeBin
      ? process.execPath
      : process.platform === "win32"
        ? "opencode.cmd"
        : "opencode";
    const exp = spawnSync(cmd, ["session", "export", sessionId], {{
      cwd: directory,
      env: {{ ...process.env, OTC_OPENCODE_SUBPROCESS: "1" }},
      encoding: "utf8",
      timeout: 8000,
      shell: !isOpenCodeBin && process.platform === "win32",
    }});
    if (exp.status === 0 && exp.stdout) {{
      return JSON.parse(exp.stdout);
    }}
  }} catch {{}}
  return null;
}}

function captureSession(eventName, sessionId, directory) {{
  if (!sessionId) return;
  try {{
    const snapshot = exportSessionSnapshot(sessionId, directory);
    if (!snapshot) return;
    const payload = JSON.stringify({{
      event: eventName,
      sessionID: sessionId,
      directory,
      transcript_snapshot: snapshot,
    }});
    spawnSync(OTC_BIN, ["hook", "--platform", "opencode", "--event", eventName], {{
      input: payload,
      stdio: ["pipe", "ignore", "ignore"],
      timeout: 10000,
    }});
  }} catch {{}}
}}

export default {{
  id: "open-the-closed",
  async setup(ctx) {{
    if (process.env.OTC_OPENCODE_SUBPROCESS === "1") {{
      return () => {{}};
    }}
    const defaultDirectory = ctx?.location?.directory || process.cwd();
    const controller = new AbortController();
    const dirtySessions = new Map();
    let inFlight = null;

    const runCapture = (eventName, sessionId, directory) => {{
      try {{
        dirtySessions.delete(sessionId);
        captureSession(eventName, sessionId, directory);
      }} catch {{}}
    }};

    if (typeof ctx?.event?.subscribe === "function") {{
      inFlight = (async () => {{
        try {{
          const stream = await ctx.event.subscribe({{ signal: controller.signal }});
          if (!stream || !(Symbol.asyncIterator in Object(stream))) return;
          for await (const ev of stream) {{
            const eventType = String(ev?.type || "");
            const sessionId = extractSessionId(ev);
            if (!sessionId) continue;
            const directory = ev?.location?.directory || defaultDirectory;
            if (ACTIVITY_EVENTS.has(eventType)) {{
              dirtySessions.set(sessionId, directory);
            }} else if (CAPTURE_EVENTS.has(eventType)) {{
              runCapture(eventType, sessionId, directory);
            }}
          }}
        }} catch {{}}
      }})();
    }}

    return async () => {{
      controller.abort();
      if (inFlight) {{
        try {{
          await inFlight;
        }} catch {{}}
      }}
      for (const [sessionId, directory] of dirtySessions.entries()) {{
        runCapture("session.shutdown", sessionId, directory);
      }}
    }};
  }},
}};
"#
    )
}

fn render_pi_extension(otc_bin: &str) -> String {
    let escaped = otc_bin.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"// open-the-closed extension for pi-coding-agent (managed by `otc install`)
import {{ spawnSync }} from "node:child_process";

const OTC_BIN = "{escaped}";

function notifyOtc(eventName: string, ctx: any) {{
  try {{
    const sessionFile = ctx?.sessionManager?.getSessionFile?.() ?? ctx?.sessionFile ?? null;
    const sessionId = ctx?.sessionManager?.getSessionId?.() ?? (sessionFile ? String(sessionFile) : "pi-session");
    const cwd = ctx?.cwd ?? process.cwd();
    const payload = JSON.stringify({{
      hook_event_name: eventName,
      session_id: sessionId,
      cwd,
      transcript_path: sessionFile,
    }});
    spawnSync(OTC_BIN, ["hook", "--platform", "pi", "--event", eventName], {{
      input: payload,
      stdio: ["pipe", "ignore", "ignore"],
      timeout: 10000,
    }});
  }} catch {{}}
}}

export default function (pi: any) {{
  pi.on("agent_end", async (_event: any, ctx: any) => notifyOtc("agent_end", ctx));
  pi.on("session_before_compact", async (_event: any, ctx: any) => notifyOtc("session_before_compact", ctx));
  pi.on("session_shutdown", async (_event: any, ctx: any) => notifyOtc("session_shutdown", ctx));
}}
"#
    )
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
    let entry = map
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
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

fn write_text_file_if_changed(path: &Path, content: &str, dry_run: bool) -> Result<&'static str> {
    if path.exists() {
        if let Ok(existing) = fs::read_to_string(path) {
            if existing == content {
                return Ok("unchanged");
            }
        }
    }
    if dry_run {
        return Ok("would_update");
    }
    atomic_write_bytes(path, content.as_bytes())?;
    Ok("updated")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn install_is_idempotent_non_destructive_and_uninstalls_cleanly_for_all_8_platforms() {
        let tmp = TempDir::new().expect("tempdir");
        let repo = tmp.path().join("repo");
        let home = tmp.path().join("home");
        fs::create_dir_all(repo.join(".claude")).unwrap();
        fs::create_dir_all(repo.join(".agents")).unwrap();
        fs::create_dir_all(repo.join(".codex")).unwrap();
        fs::create_dir_all(repo.join(".gemini")).unwrap();
        fs::create_dir_all(repo.join(".cursor")).unwrap();

        // Seed existing user configurations and hooks.
        fs::write(
            repo.join(".claude/settings.local.json"),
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
            repo.join(".agents/hooks.json"),
            serde_json::to_string_pretty(&json!({
                "user-linter": { "Stop": [{ "type": "command", "command": "echo custom-agy" }] }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            repo.join(".codex/hooks.json"),
            serde_json::to_string_pretty(&json!({
                "hooks": {
                    "Stop": [{ "hooks": [{ "type": "command", "command": "echo custom-codex" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            repo.join(".gemini/settings.json"),
            serde_json::to_string_pretty(&json!({
                "theme": "dark",
                "hooks": {
                    "AfterAgent": [{ "matcher": "", "hooks": [{ "type": "command", "command": "echo custom-gemini" }] }]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            repo.join(".cursor/hooks.json"),
            serde_json::to_string_pretty(&json!({
                "version": 1,
                "hooks": {
                    "stop": [{ "command": "echo custom-cursor" }]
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

        // First install updates all 8 platforms.
        let r1 = install_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert_eq!(r1.len(), 8);
        assert!(r1.iter().all(|a| a.status == "updated"));

        // Second install is idempotent.
        let r2 = install_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert!(r2.iter().all(|a| a.status == "unchanged"));

        // Verify new plugin files exist.
        assert!(repo
            .join(".opencode/plugins/open-the-closed/package.json")
            .exists());
        assert!(repo
            .join(".opencode/plugins/open-the-closed/server.js")
            .exists());
        assert!(repo.join(".pi/extensions/open-the-closed.ts").exists());
        assert!(repo.join(".github/hooks/open-the-closed.json").exists());

        // User scope also works cleanly for all 8 platforms.
        let ru = install_hooks(&ctx, InstallTarget::All, InstallScope::User, false).unwrap();
        assert_eq!(ru.len(), 8);
        assert!(ru.iter().all(|a| a.status == "updated"));
        assert!(home
            .join(".config/opencode/plugins/open-the-closed/package.json")
            .exists());
        assert!(home
            .join(".config/opencode/plugins/open-the-closed/server.js")
            .exists());
        assert!(home.join(".pi/agent/extensions/open-the-closed.ts").exists());
        assert!(home.join(".gemini/settings.json").exists());
        assert!(home.join(".cursor/hooks.json").exists());
        assert!(home.join(".copilot/hooks/open-the-closed.json").exists());

        // Uninstall removes only otc entries and preserves user hooks.
        let un = uninstall_hooks(&ctx, InstallTarget::All, InstallScope::Workspace, false).unwrap();
        assert_eq!(un.len(), 8);
        assert!(un
            .iter()
            .all(|a| a.status == "updated" || a.status == "removed"));

        assert!(!repo.join(".opencode/plugins/open-the-closed").exists());
        assert!(!repo.join(".pi/extensions/open-the-closed.ts").exists());
        assert!(!repo.join(".github/hooks/open-the-closed.json").exists());

        let gem_after: Value =
            serde_json::from_str(&fs::read_to_string(repo.join(".gemini/settings.json")).unwrap())
                .unwrap();
        assert_eq!(gem_after["theme"], "dark");
        assert_eq!(gem_after["hooks"]["AfterAgent"].as_array().unwrap().len(), 1);

        let cur_after: Value =
            serde_json::from_str(&fs::read_to_string(repo.join(".cursor/hooks.json")).unwrap())
                .unwrap();
        assert_eq!(cur_after["hooks"]["stop"].as_array().unwrap().len(), 1);
    }
}
