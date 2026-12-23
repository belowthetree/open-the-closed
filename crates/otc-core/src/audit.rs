use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use otc_atif::validate_atif_jsonl;
use otc_git::list_staged_files;
use otc_redact::{AuditFinding, Redactor};
use serde::{Deserialize, Serialize};

use crate::config::{load_config, trajectories_dir, OtcConfig};
use crate::init::DatasetManifest;
use crate::pipeline::SessionMeta;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub files_scanned: usize,
    pub findings: Vec<AuditFinding>,
}

impl AuditReport {
    pub fn has_blocking_findings(&self, strict: bool) -> bool {
        if strict {
            !self.findings.is_empty()
        } else {
            self.findings.iter().any(|f| f.severity == "high")
        }
    }

    pub fn to_sarif_json(&self) -> serde_json::Value {
        let results: Vec<serde_json::Value> = self
            .findings
            .iter()
            .map(|f| {
                let level = match f.severity.as_str() {
                    "high" => "error",
                    "medium" => "warning",
                    _ => "note",
                };
                serde_json::json!({
                    "ruleId": f.rule,
                    "level": level,
                    "message": { "text": f.message },
                    "locations": [
                        {
                            "physicalLocation": {
                                "artifactLocation": { "uri": f.file },
                                "region": { "startLine": f.line.max(1) }
                            }
                        }
                    ]
                })
            })
            .collect();

        serde_json::json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [
                {
                    "tool": {
                        "driver": {
                            "name": "open-the-closed",
                            "informationUri": "https://github.com/belowthetree/open-the-closed",
                            "version": crate::OTC_VERSION
                        }
                    },
                    "results": results
                }
            ]
        })
    }
}

pub fn run_audit(repo_root: &Path, staged_only: bool) -> Result<AuditReport> {
    let cfg = load_config(repo_root)?.unwrap_or_else(OtcConfig::default);
    let redactor = Redactor::new(cfg.privacy.to_redaction_config(repo_root));
    let mut findings = Vec::new();
    let mut files_scanned = 0usize;

    let files: Vec<PathBuf> = if staged_only {
        list_staged_files(repo_root)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                let s = p.to_string_lossy().replace('\\', "/");
                s.starts_with(".trajectories/") && !s.starts_with(".trajectories/.state/")
            })
            .map(|p| repo_root.join(p))
            .collect()
    } else {
        collect_trajectory_files(&trajectories_dir(repo_root))
    };

    let dataset_path = trajectories_dir(repo_root).join("DATASET.json");
    if dataset_path.exists() {
        files_scanned += 1;
        let rel = ".trajectories/DATASET.json";
        match fs::read_to_string(&dataset_path) {
            Ok(raw) => {
                if let Err(err) = serde_json::from_str::<DatasetManifest>(&raw) {
                    findings.push(AuditFinding {
                        file: rel.to_string(),
                        line: 1,
                        rule: "dataset_manifest_schema".to_string(),
                        severity: "high".to_string(),
                        message: format!("invalid DATASET.json: {err}"),
                    });
                }
            }
            Err(err) => findings.push(AuditFinding {
                file: rel.to_string(),
                line: 1,
                rule: "dataset_manifest_unreadable".to_string(),
                severity: "high".to_string(),
                message: err.to_string(),
            }),
        }
    } else if !staged_only {
        findings.push(AuditFinding {
            file: ".trajectories/DATASET.json".to_string(),
            line: 1,
            rule: "dataset_manifest_missing".to_string(),
            severity: "medium".to_string(),
            message: "missing DATASET.json compliance manifest".to_string(),
        });
    }

    for file in files {
        let rel = file
            .strip_prefix(repo_root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if rel == ".trajectories/DATASET.json" {
            continue;
        }
        if !file.is_file() {
            continue;
        }
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        files_scanned += 1;

        if rel.ends_with(".atif.jsonl") {
            if let Err(errs) = validate_atif_jsonl(&content) {
                for e in errs {
                    findings.push(AuditFinding {
                        file: rel.clone(),
                        line: 1,
                        rule: "atif_schema".to_string(),
                        severity: "high".to_string(),
                        message: e,
                    });
                }
            }
        } else if rel.ends_with("/meta.json") {
            if let Err(err) = serde_json::from_str::<SessionMeta>(&content) {
                findings.push(AuditFinding {
                    file: rel.clone(),
                    line: 1,
                    rule: "meta_schema".to_string(),
                    severity: "high".to_string(),
                    message: format!("invalid meta.json: {err}"),
                });
            }
        }

        if rel.ends_with(".jsonl") || rel.ends_with(".json") || rel.ends_with(".txt") {
            findings.extend(redactor.scan_text_for_leaks(&rel, &content));
        }
    }

    Ok(AuditReport {
        files_scanned,
        findings,
    })
}

fn collect_trajectory_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let sessions_dir = dir.join("sessions");
    if !sessions_dir.exists() {
        return out;
    }
    walk(&sessions_dir, &mut out);
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}
