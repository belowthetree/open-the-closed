use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};
use otc_adapters::{render_hook_stdout, Platform};
use otc_core::audit::run_audit;
use otc_core::config::{state_dir, StorageFormat, WorkflowMode};
use otc_core::doctor::run_doctor;
use otc_core::export::{export_sessions, ExportFormat};
use otc_core::init::{init_repository, InitOptions};
use otc_core::install::{install_hooks, uninstall_hooks, InstallContext, InstallScope, InstallTarget};
use otc_core::pipeline::handle_hook;
use otc_core::redact_cmd::re_redact_sessions;
use otc_core::status::get_status;
use otc_core::sync::{parse_duration_str, sync_repo_sessions};
use otc_git::{find_repo_root, install_pre_commit_hook};

#[derive(Parser)]
#[command(
    name = "otc",
    version,
    about = "Capture, sanitize, and store AI coding agent trajectories in .trajectories/"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize .trajectories/ and opt in the current repository
    Init {
        #[arg(long, default_value = "CC-BY-4.0")]
        license: String,
        #[arg(long, value_enum, default_value_t = ModeArg::Atif)]
        mode: ModeArg,
        #[arg(long, value_enum, default_value_t = WorkflowArg::WorkingTree)]
        workflow: WorkflowArg,
    },
    /// Install native plugins/hooks for Claude Code, Antigravity, and Codex
    Install {
        #[arg(long, value_enum, default_value_t = TargetArg::All)]
        target: TargetArg,
        #[arg(long, value_enum, default_value_t = ScopeArg::User)]
        scope: ScopeArg,
        #[arg(long)]
        absolute_bin: bool,
        #[arg(long)]
        print_only: bool,
        #[arg(long)]
        git_hook: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove otc-managed hook entries while preserving other hooks and settings
    Uninstall {
        #[arg(long, value_enum, default_value_t = TargetArg::All)]
        target: TargetArg,
        #[arg(long, value_enum, default_value_t = ScopeArg::User)]
        scope: ScopeArg,
        #[arg(long)]
        dry_run: bool,
    },
    /// Lifecycle hook entry point invoked by host agent tools (always fails open)
    Hook {
        #[arg(long)]
        platform: String,
        #[arg(long)]
        event: Option<String>,
    },
    /// Scan local agent logs and backfill sessions belonging to this repository
    Sync {
        #[arg(long, default_value = "all")]
        platform: String,
        #[arg(long)]
        since: Option<String>,
    },
    /// Audit .trajectories/ for secrets, ATIF v2.0 schema, and compliance manifests
    Audit {
        #[arg(long)]
        staged: bool,
        #[arg(long)]
        strict: bool,
        #[arg(long, value_enum, default_value_t = AuditFormatArg::Text)]
        format: AuditFormatArg,
    },
    /// Retroactively re-redact saved sessions using the latest rules and config
    Redact {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Export saved trajectories to Hugging Face dataset or Harbor layout
    Export {
        #[arg(long, value_enum, default_value_t = ExportFormatArg::HfDataset)]
        format: ExportFormatArg,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        filter_success: bool,
    },
    /// Show repository trajectory status
    Status,
    /// Diagnose otc binary, host CLIs, trust requirements, and repository config
    Doctor,
    /// Temporarily pause trajectory capture for this repository
    Pause,
    /// Resume trajectory capture for this repository
    Resume,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    Atif,
    Both,
    Raw,
}

impl From<ModeArg> for StorageFormat {
    fn from(v: ModeArg) -> Self {
        match v {
            ModeArg::Atif => Self::Atif,
            ModeArg::Both => Self::Both,
            ModeArg::Raw => Self::Raw,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum WorkflowArg {
    WorkingTree,
    AutoStage,
    OrphanBranch,
}

impl From<WorkflowArg> for WorkflowMode {
    fn from(v: WorkflowArg) -> Self {
        match v {
            WorkflowArg::WorkingTree => Self::WorkingTree,
            WorkflowArg::AutoStage => Self::AutoStage,
            WorkflowArg::OrphanBranch => Self::OrphanBranch,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum TargetArg {
    Claude,
    Antigravity,
    Codex,
    Opencode,
    Pi,
    GeminiCli,
    Cursor,
    Copilot,
    All,
}

impl From<TargetArg> for InstallTarget {
    fn from(v: TargetArg) -> Self {
        match v {
            TargetArg::Claude => Self::Claude,
            TargetArg::Antigravity => Self::Antigravity,
            TargetArg::Codex => Self::Codex,
            TargetArg::Opencode => Self::OpenCode,
            TargetArg::Pi => Self::Pi,
            TargetArg::GeminiCli => Self::GeminiCli,
            TargetArg::Cursor => Self::Cursor,
            TargetArg::Copilot => Self::Copilot,
            TargetArg::All => Self::All,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ScopeArg {
    User,
    Workspace,
}

impl From<ScopeArg> for InstallScope {
    fn from(v: ScopeArg) -> Self {
        match v {
            ScopeArg::User => Self::User,
            ScopeArg::Workspace => Self::Workspace,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum AuditFormatArg {
    Text,
    Json,
    Sarif,
}

#[derive(Clone, Copy, ValueEnum)]
enum ExportFormatArg {
    HfDataset,
    Harbor,
}

impl From<ExportFormatArg> for ExportFormat {
    fn from(v: ExportFormatArg) -> Self {
        match v {
            ExportFormatArg::HfDataset => Self::HfDataset,
            ExportFormatArg::Harbor => Self::Harbor,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    // Hook path must never emit errors or non-zero exit codes that disrupt host agent turns.
    if let Commands::Hook { platform, event } = cli.command {
        let mut stdin_buf = String::new();
        let _ = io::stdin().read_to_string(&mut stdin_buf);
        let plat = Platform::parse_flag(&platform).unwrap_or(Platform::Claude);
        let out = std::panic::catch_unwind(|| handle_hook(plat, event.as_deref(), &stdin_buf))
            .unwrap_or_else(|_| render_hook_stdout(plat, event.as_deref().unwrap_or("Stop")));
        if !out.is_empty() {
            println!("{out}");
        }
        return ExitCode::SUCCESS;
    }

    match run_non_hook(cli.command) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run_non_hook(cmd: Commands) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let repo_root = find_repo_root(&cwd).unwrap_or_else(|| cwd.clone());

    match cmd {
        Commands::Hook { .. } => unreachable!(),
        Commands::Init {
            license,
            mode,
            workflow,
        } => {
            let created = init_repository(
                &repo_root,
                &InitOptions {
                    license,
                    format: mode.into(),
                    workflow: workflow.into(),
                },
            )?;
            println!("Initialized open-the-closed in {}", repo_root.display());
            if created.is_empty() {
                println!("All configuration files already exist.");
            } else {
                for item in created {
                    println!("  + {item}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Install {
            target,
            scope,
            absolute_bin,
            print_only,
            git_hook,
            dry_run,
        } => {
            if !print_only {
                let otc_command = if absolute_bin {
                    std::env::current_exe()?.to_string_lossy().into_owned()
                } else {
                    "otc".to_string()
                };
                let ctx = InstallContext {
                    repo_root: repo_root.clone(),
                    home_dir: dirs::home_dir(),
                    codex_home: std::env::var_os("CODEX_HOME").map(PathBuf::from),
                    otc_command,
                };
                let actions = install_hooks(&ctx, target.into(), scope.into(), dry_run)?;
                for act in actions {
                    println!("[{}] {}: {}", act.status, act.platform, act.path.display());
                    if let Some(note) = act.note {
                        println!("    note: {note}");
                    }
                }
            }
            print_install_instructions(target, scope, dry_run, &repo_root);
            if git_hook {
                let msg = install_pre_commit_hook(&repo_root, dry_run)
                    .map_err(anyhow::Error::msg)?;
                println!("  Git pre-commit hook: {msg}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Uninstall {
            target,
            scope,
            dry_run,
        } => {
            let ctx = InstallContext {
                repo_root: repo_root.clone(),
                home_dir: dirs::home_dir(),
                codex_home: std::env::var_os("CODEX_HOME").map(PathBuf::from),
                otc_command: "otc".to_string(),
            };
            let actions = uninstall_hooks(&ctx, target.into(), scope.into(), dry_run)?;
            for act in actions {
                println!("[{}] {}: {}", act.status, act.platform, act.path.display());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Sync { platform, since } => {
            let filter = if platform.eq_ignore_ascii_case("all") {
                None
            } else {
                match Platform::parse_flag(&platform) {
                    Some(p) => Some(p),
                    None => bail!("unknown platform: {platform}"),
                }
            };
            let since_dur = match since {
                Some(raw) => Some(parse_duration_str(&raw)?),
                None => None,
            };
            let summary = sync_repo_sessions(&repo_root, filter, since_dur)?;
            println!(
                "Scanned {} transcript(s), synced {} session(s).",
                summary.scanned_files, summary.synced_sessions
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Audit {
            staged,
            strict,
            format,
        } => {
            let report = run_audit(&repo_root, staged)?;
            match format {
                AuditFormatArg::Json => {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                }
                AuditFormatArg::Sarif => {
                    println!("{}", serde_json::to_string_pretty(&report.to_sarif_json())?);
                }
                AuditFormatArg::Text => {
                    println!(
                        "Audited {} file(s), {} finding(s).",
                        report.files_scanned,
                        report.findings.len()
                    );
                    for f in &report.findings {
                        println!(
                            "  [{}] {}:{} ({}) {}",
                            f.severity.to_ascii_uppercase(),
                            f.file,
                            f.line,
                            f.rule,
                            f.message
                        );
                    }
                }
            }
            if report.has_blocking_findings(strict) {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        Commands::Redact { session, all } => {
            if session.is_none() && !all {
                bail!("specify either --session <id> or --all");
            }
            let summary = re_redact_sessions(&repo_root, session.as_deref())?;
            println!(
                "Processed {} session(s), rewrote {} file(s), applied {} new redaction(s).",
                summary.sessions_processed, summary.files_rewritten, summary.new_redactions
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Export {
            format,
            out,
            filter_success,
        } => {
            let summary = export_sessions(&repo_root, &out, format.into(), filter_success)?;
            println!(
                "Exported {} session(s) (skipped {}) to {}",
                summary.exported_sessions, summary.skipped_sessions, summary.output_dir
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Status => {
            let status = get_status(&repo_root);
            println!("{}", serde_json::to_string_pretty(&status)?);
            Ok(ExitCode::SUCCESS)
        }
        Commands::Doctor => {
            let items = run_doctor(Some(&repo_root));
            for item in items {
                let badge = if item.ok { "OK" } else { "WARN" };
                println!("[{badge}] {}: {}", item.label, item.detail);
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Pause => {
            let p = state_dir(&repo_root).join("paused");
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&p, b"paused\n")?;
            println!("Paused trajectory capture for {}", repo_root.display());
            Ok(ExitCode::SUCCESS)
        }
        Commands::Resume => {
            let p = state_dir(&repo_root).join("paused");
            if p.exists() {
                fs::remove_file(&p)?;
            }
            println!("Resumed trajectory capture for {}", repo_root.display());
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn print_install_instructions(target: TargetArg, scope: ScopeArg, dry_run: bool, repo_root: &Path) {
    let prefix = if dry_run { "[dry-run] " } else { "" };
    let scope_label = match scope {
        ScopeArg::User => "user",
        ScopeArg::Workspace => "workspace",
    };
    let repo_url = "https://github.com/belowthetree/open-the-closed";

    println!("{prefix}Plugin installation commands ({scope_label} scope):");
    if matches!(target, TargetArg::Claude | TargetArg::All) {
        println!("  Claude Code:");
        println!("    /plugin marketplace add belowthetree/open-the-closed");
        println!("    /plugin install open-the-closed");
    }
    if matches!(target, TargetArg::Antigravity | TargetArg::All) {
        println!("  Antigravity:");
        match scope {
            ScopeArg::User => println!("    agy plugin install {repo_url}/tree/main/plugins/antigravity"),
            ScopeArg::Workspace => println!("    # Commit .agents/plugins.json referencing plugins/antigravity in {}", repo_root.display()),
        }
    }
    if matches!(target, TargetArg::Codex | TargetArg::All) {
        println!("  Codex CLI:");
        println!("    # Add .agents/plugins/marketplace.json or install from {repo_url}");
        println!("    # Then open /plugins inside Codex CLI and explicitly Trust the hooks.");
    }
    if matches!(target, TargetArg::Opencode | TargetArg::All) {
        println!("  OpenCode:");
        println!("    # Installed OpenCode v2 plugin is auto-loaded from plugins/open-the-closed/");
    }
    if matches!(target, TargetArg::Pi | TargetArg::All) {
        println!("  Pi (pi-coding-agent):");
        println!("    # Installed TS extension is auto-loaded from extensions/open-the-closed.ts");
    }
    if matches!(target, TargetArg::GeminiCli | TargetArg::All) {
        println!("  Gemini CLI:");
        println!("    # Hooks merged into settings.json (or install plugins/gemini-cli extension)");
    }
    if matches!(target, TargetArg::Cursor | TargetArg::All) {
        println!("  Cursor:");
        println!("    # Hooks merged into .cursor/hooks.json or ~/.cursor/hooks.json");
    }
    if matches!(target, TargetArg::Copilot | TargetArg::All) {
        println!("  GitHub Copilot CLI:");
        println!("    # Hooks written to .github/hooks/open-the-closed.json or ~/.copilot/hooks/open-the-closed.json");
    }
}
