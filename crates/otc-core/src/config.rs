use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use otc_adapters::Platform;
use otc_redact::{default_sensitive_file_globs, RedactionConfig};
use serde::{Deserialize, Serialize};

pub const CONFIG_SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/belowthetree/open-the-closed/main/schemas/config.schema.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StorageFormat {
    #[default]
    Atif,
    Both,
    Raw,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowMode {
    #[default]
    WorkingTree,
    AutoStage,
    OrphanBranch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformToggle {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for PlatformToggle {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlatformsConfig {
    #[serde(rename = "claude-code", default)]
    pub claude_code: PlatformToggle,
    #[serde(default)]
    pub antigravity: PlatformToggle,
    #[serde(default)]
    pub codex: PlatformToggle,
}

impl PlatformsConfig {
    pub fn is_enabled(&self, platform: Platform) -> bool {
        match platform {
            Platform::Claude => self.claude_code.enabled,
            Platform::Antigravity => self.antigravity.enabled,
            Platform::Codex => self.codex.enabled,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageConfig {
    #[serde(default = "default_storage_dir")]
    pub dir: String,
    #[serde(default)]
    pub format: StorageFormat,
    #[serde(default)]
    pub workflow: WorkflowMode,
    #[serde(default = "default_compress")]
    pub compress: String,
    #[serde(default = "default_max_inline")]
    pub max_inline_output_bytes: usize,
    #[serde(default = "default_true")]
    pub externalize_large_blobs: bool,
    #[serde(default = "default_true")]
    pub omit_binary_media: bool,
    #[serde(default)]
    pub git_lfs_threshold_bytes: u64,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            dir: default_storage_dir(),
            format: StorageFormat::Atif,
            workflow: WorkflowMode::WorkingTree,
            compress: default_compress(),
            max_inline_output_bytes: default_max_inline(),
            externalize_large_blobs: true,
            omit_binary_media: true,
            git_lfs_threshold_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacyConfig {
    #[serde(default = "default_true")]
    pub include_thinking: bool,
    #[serde(default = "default_true")]
    pub include_subagents: bool,
    #[serde(default = "default_true")]
    pub anonymize_home_paths: bool,
    #[serde(default)]
    pub anonymize_emails: bool,
    #[serde(default = "default_true")]
    pub anonymize_private_ips: bool,
    #[serde(default)]
    pub strict_quarantine: bool,
    #[serde(default = "default_sensitive_file_globs")]
    pub sensitive_file_globs: Vec<String>,
    #[serde(default)]
    pub extra_redaction_patterns: Vec<String>,
    #[serde(default)]
    pub allowlist_patterns: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            include_thinking: true,
            include_subagents: true,
            anonymize_home_paths: true,
            anonymize_emails: false,
            anonymize_private_ips: true,
            strict_quarantine: false,
            sensitive_file_globs: default_sensitive_file_globs(),
            extra_redaction_patterns: Vec::new(),
            allowlist_patterns: Vec::new(),
        }
    }
}

impl PrivacyConfig {
    pub fn to_redaction_config(&self, workspace_root: &Path) -> RedactionConfig {
        RedactionConfig {
            anonymize_home_paths: self.anonymize_home_paths,
            anonymize_emails: self.anonymize_emails,
            anonymize_private_ips: self.anonymize_private_ips,
            strict_quarantine: self.strict_quarantine,
            sensitive_file_globs: self.sensitive_file_globs.clone(),
            extra_redaction_patterns: self.extra_redaction_patterns.clone(),
            allowlist_patterns: self.allowlist_patterns.clone(),
            workspace_root: Some(workspace_root.to_string_lossy().into_owned()),
            home_dir: dirs::home_dir().map(|p| p.to_string_lossy().into_owned()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FiltersConfig {
    #[serde(default)]
    pub allowed_models: Vec<String>,
    #[serde(default = "default_true")]
    pub ignore_empty_sessions: bool,
}

impl Default for FiltersConfig {
    fn default() -> Self {
        Self {
            allowed_models: Vec::new(),
            ignore_empty_sessions: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OtcConfig {
    #[serde(rename = "$schema", default = "default_schema_url")]
    pub schema: String,
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub platforms: PlatformsConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub privacy: PrivacyConfig,
    #[serde(default)]
    pub filters: FiltersConfig,
}

impl Default for OtcConfig {
    fn default() -> Self {
        Self {
            schema: default_schema_url(),
            schema_version: default_schema_version(),
            enabled: true,
            platforms: PlatformsConfig::default(),
            storage: StorageConfig::default(),
            privacy: PrivacyConfig::default(),
            filters: FiltersConfig::default(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_storage_dir() -> String {
    ".trajectories".to_string()
}

fn default_compress() -> String {
    "none".to_string()
}

fn default_max_inline() -> usize {
    65536
}

fn default_schema_url() -> String {
    CONFIG_SCHEMA_URL.to_string()
}

fn default_schema_version() -> String {
    "1.0.0".to_string()
}

pub fn trajectories_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(".trajectories")
}

pub fn config_path(repo_root: &Path) -> PathBuf {
    trajectories_dir(repo_root).join("config.json")
}

pub fn state_dir(repo_root: &Path) -> PathBuf {
    trajectories_dir(repo_root).join(".state")
}

pub fn load_config(repo_root: &Path) -> Result<Option<OtcConfig>> {
    let path = config_path(repo_root);
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("failed to read config at {}", path.display()))?;
    let cfg: OtcConfig = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse config at {}", path.display()))?;
    Ok(Some(cfg))
}
