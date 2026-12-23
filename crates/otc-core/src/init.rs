use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::atomic_write_bytes;
use crate::config::{config_path, trajectories_dir, OtcConfig, StorageFormat, WorkflowMode};
use crate::OTC_VERSION;

const IGNORE_FILES: &[&str] = &[
    ".claudeignore",
    ".codexignore",
    ".geminiignore",
    ".rgignore",
    ".cursorignore",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetManifest {
    pub spec_version: String,
    pub dataset_id: String,
    pub license: String,
    pub ai_training_consent: AiTrainingConsent,
    pub attribution: AttributionInfo,
    pub redaction_policy: RedactionPolicyInfo,
    pub data_provenance: DataProvenanceInfo,
    pub takedown_contact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTrainingConsent {
    pub allowed: bool,
    pub permitted_uses: Vec<String>,
    pub requires_attribution: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttributionInfo {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionPolicyInfo {
    pub engine: String,
    pub engine_version: String,
    pub layers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataProvenanceInfo {
    pub collection_mode: String,
    pub contributor_consent_statement: String,
    pub formats: Vec<String>,
}

pub struct InitOptions {
    pub license: String,
    pub format: StorageFormat,
    pub workflow: WorkflowMode,
}

pub fn init_repository(repo_root: &Path, opts: &InitOptions) -> Result<Vec<String>> {
    let dir = trajectories_dir(repo_root);
    fs::create_dir_all(dir.join("sessions"))?;

    let mut created = Vec::new();
    let repo_name = repo_root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repository");

    let cfg_file = config_path(repo_root);
    if !cfg_file.exists() {
        let mut cfg = OtcConfig::default();
        cfg.storage.format = opts.format;
        cfg.storage.workflow = opts.workflow;
        atomic_write_bytes(&cfg_file, &serde_json::to_vec_pretty(&cfg)?)?;
        created.push(".trajectories/config.json".to_string());
    }

    let dataset_path = dir.join("DATASET.json");
    if !dataset_path.exists() {
        let remote = otc_git::collect_git_snapshot(repo_root, None)
            .remote_url
            .unwrap_or_else(|| format!("https://github.com/<org>/{repo_name}"));
        let dataset_id = remote
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches(".git")
            .to_string()
            + "/trajectories";

        let formats = match opts.format {
            StorageFormat::Atif => vec!["ATIF-v2.0".to_string()],
            StorageFormat::Both => vec!["ATIF-v2.0".to_string(), "raw-jsonl".to_string()],
            StorageFormat::Raw => vec!["raw-jsonl".to_string()],
        };

        let manifest = DatasetManifest {
            spec_version: "1.0.0".to_string(),
            dataset_id,
            license: opts.license.clone(),
            ai_training_consent: AiTrainingConsent {
                allowed: true,
                permitted_uses: vec![
                    "sft".to_string(),
                    "rl".to_string(),
                    "evaluation".to_string(),
                    "research".to_string(),
                ],
                requires_attribution: true,
            },
            attribution: AttributionInfo {
                name: format!("{repo_name} contributors"),
                url: remote.trim_end_matches(".git").to_string(),
            },
            redaction_policy: RedactionPolicyInfo {
                engine: "open-the-closed".to_string(),
                engine_version: OTC_VERSION.to_string(),
                layers: vec![
                    "sensitive_files".to_string(),
                    "regex_rules".to_string(),
                    "entropy_heuristic".to_string(),
                    "path_pii_anonymization".to_string(),
                ],
            },
            data_provenance: DataProvenanceInfo {
                collection_mode: "opt-in-repository".to_string(),
                contributor_consent_statement:
                    "See CONTRIBUTING.md for contributor trajectory licensing terms.".to_string(),
                formats,
            },
            takedown_contact: "security@example.org".to_string(),
        };
        atomic_write_bytes(&dataset_path, &serde_json::to_vec_pretty(&manifest)?)?;
        created.push(".trajectories/DATASET.json".to_string());
    }

    let readme_path = dir.join("README.md");
    if !readme_path.exists() {
        let lower_license = opts.license.to_ascii_lowercase();
        let readme = format!(
            "---\nlicense: {lower_license}\ntask_categories:\n  - text-generation\ntags:\n  - agent-trajectories\n  - atif-v2\n  - software-engineering\n  - open-the-closed\npretty_name: {repo_name} Agent Trajectories\n---\n\n# {repo_name} Agent Trajectories\n\nThis directory contains sanitized AI coding agent trajectories recorded with `open-the-closed` in **ATIF v2.0** format.\nSee [`DATASET.json`](./DATASET.json) for machine-readable licensing, AI training consent, and redaction policy metadata.\n"
        );
        atomic_write_bytes(&readme_path, readme.as_bytes())?;
        created.push(".trajectories/README.md".to_string());
    }

    let gitattributes_path = dir.join(".gitattributes");
    if !gitattributes_path.exists() {
        let ga = "sessions/** linguist-generated=true\nsessions/**/*.jsonl text eol=lf\nsessions/**/blobs/** binary\n";
        atomic_write_bytes(&gitattributes_path, ga.as_bytes())?;
        created.push(".trajectories/.gitattributes".to_string());
    }

    let gitignore_path = dir.join(".gitignore");
    if !gitignore_path.exists() {
        atomic_write_bytes(&gitignore_path, b".state/\n")?;
        created.push(".trajectories/.gitignore".to_string());
    }

    for ignore_name in IGNORE_FILES {
        let p = repo_root.join(ignore_name);
        if append_ignore_entry(&p, ".trajectories/")? {
            created.push((*ignore_name).to_string());
        }
    }

    Ok(created)
}

fn append_ignore_entry(path: &Path, entry: &str) -> Result<bool> {
    let existing = if path.exists() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    if existing.lines().any(|l| l.trim() == entry || l.trim() == ".trajectories") {
        return Ok(false);
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(entry);
    updated.push('\n');
    atomic_write_bytes(path, updated.as_bytes())?;
    Ok(true)
}
