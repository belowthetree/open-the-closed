use std::path::Path;

use crate::config::{global_config_path, load_config, load_global_config};

#[derive(Debug, Clone)]
pub struct DiagnosticItem {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

pub fn run_doctor(repo_root: Option<&Path>) -> Vec<DiagnosticItem> {
    let mut items = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        items.push(DiagnosticItem {
            label: "otc binary".to_string(),
            ok: true,
            detail: exe.to_string_lossy().into_owned(),
        });
    }

    let in_path = which_exists("otc");
    items.push(DiagnosticItem {
        label: "otc in PATH".to_string(),
        ok: in_path,
        detail: if in_path {
            "found on PATH".to_string()
        } else {
            "not found on PATH; add target/release or install location to PATH".to_string()
        },
    });

    for (name, bin) in [
        ("Claude Code CLI", "claude"),
        ("Antigravity CLI", "agy"),
        ("Codex CLI", "codex"),
        ("OpenCode CLI", "opencode"),
        ("Pi CLI", "pi"),
        ("Gemini CLI", "gemini"),
        ("Cursor CLI", "cursor"),
        ("GitHub Copilot CLI", "copilot"),
    ] {
        let present = which_exists(bin);
        items.push(DiagnosticItem {
            label: name.to_string(),
            ok: present,
            detail: if present {
                format!("{bin} detected")
            } else {
                format!("{bin} not found in PATH (optional)")
            },
        });
    }

    items.push(DiagnosticItem {
        label: "Codex Trust Gate".to_string(),
        ok: true,
        detail: "reminder: after enabling the Codex plugin, review and Trust its hooks inside Codex CLI (/plugins)".to_string(),
    });

    let global_cfg = load_global_config();
    let global_path_desc = global_config_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(default)".to_string());
    items.push(DiagnosticItem {
        label: "global auto_init".to_string(),
        ok: true,
        detail: format!(
            "auto_init={}, license={}, format={:?}, workflow={:?}, config={}",
            global_cfg.auto_init,
            global_cfg.default_license,
            global_cfg.default_format,
            global_cfg.default_workflow,
            global_path_desc
        ),
    });

    if let Some(root) = repo_root {
        match load_config(root) {
            Ok(Some(cfg)) => items.push(DiagnosticItem {
                label: "repository config".to_string(),
                ok: cfg.enabled,
                detail: format!(
                    "enabled={}, format={:?}, workflow={:?}",
                    cfg.enabled, cfg.storage.format, cfg.storage.workflow
                ),
            }),
            Ok(None) => {
                let will_auto_init = global_cfg.auto_init && global_cfg.allows_repo(root);
                items.push(DiagnosticItem {
                    label: "repository config".to_string(),
                    ok: will_auto_init,
                    detail: if will_auto_init {
                        "not initialized yet (will auto-initialize on next hook or `otc sync`)"
                            .to_string()
                    } else {
                        "not initialized and auto-init disabled/excluded for this repo".to_string()
                    },
                });
            }
            Err(err) => items.push(DiagnosticItem {
                label: "repository config".to_string(),
                ok: false,
                detail: err.to_string(),
            }),
        }

        let ignore_ok = [".claudeignore", ".codexignore", ".geminiignore", ".rgignore"]
            .iter()
            .all(|f| root.join(f).exists());
        items.push(DiagnosticItem {
            label: "agent search ignore files".to_string(),
            ok: ignore_ok,
            detail: if ignore_ok {
                "all ignore files present".to_string()
            } else {
                "some ignore files missing (run `otc init` to prevent self-ingestion loops)".to_string()
            },
        });
    }

    items
}

fn which_exists(cmd: &str) -> bool {
    let checker = if cfg!(windows) { "where" } else { "which" };
    std::process::Command::new(checker)
        .arg(cmd)
        .output()
        .is_ok_and(|o| o.status.success())
}
