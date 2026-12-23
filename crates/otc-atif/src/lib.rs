use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const ATIF_SCHEMA_VERSION: &str = "ATIF-v2.0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "record_type", rename_all = "snake_case")]
pub enum AtifRecord {
    Header(AtifHeader),
    Step(AtifStep),
    Extension(AtifExtension),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AtifHeader {
    pub schema_version: String,
    pub session_id: String,
    pub agent: AgentInfo,
    pub cwd: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extensions: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AtifStep {
    pub step_id: u64,
    pub source: StepSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content: Vec<ContentBlock>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<AtifAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<CompactionInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<StepMetrics>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extensions: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepSource {
    User,
    Agent,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    MediaOmitted {
        mime: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u64>,
        placeholder: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AtifAction {
    pub action_id: String,
    pub canonical_name: String,
    pub raw_name: String,
    #[serde(default = "default_executor")]
    pub executor: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_blob_ref: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

fn default_executor() -> String {
    "harness".to_string()
}

fn default_status() -> String {
    "ok".to_string()
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StepMetrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompactionInfo {
    pub trigger: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AtifExtension {
    pub namespace: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtifValidationSummary {
    pub total_lines: usize,
    pub step_count: usize,
    pub extension_count: usize,
    pub schema_version: String,
}

pub fn canonical_tool_name(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "bash" | "run_command" | "shell" | "local_shell" | "exec_command" | "powershell" => {
            "shell_command"
        }
        "read" | "read_file" | "view_file" => "read_file",
        "edit" | "multiedit" | "edit_file" | "apply_patch" | "replace_file_content" => "edit_file",
        "write" | "write_file" | "write_to_file" => "write_file",
        "grep" | "glob" | "grep_search" | "find_by_name" | "list_dir" => "search_files",
        "webfetch" | "websearch" | "search_web" | "fetch_url" => "web_access",
        "task" | "agent" | "invoke_subagent" => "invoke_subagent",
        _ => "custom_tool",
    }
}

pub fn validate_atif_jsonl(content: &str) -> Result<AtifValidationSummary, Vec<String>> {
    let mut errors = Vec::new();
    let mut saw_header = false;
    let mut schema_version = String::new();
    let mut last_step_id: Option<u64> = None;
    let mut total_lines = 0usize;
    let mut step_count = 0usize;
    let mut extension_count = 0usize;

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        total_lines += 1;
        let line_no = idx + 1;

        let record: AtifRecord = match serde_json::from_str(trimmed) {
            Ok(rec) => rec,
            Err(err) => {
                errors.push(format!("line {line_no}: invalid ATIF record JSON: {err}"));
                continue;
            }
        };

        if total_lines == 1 {
            match &record {
                AtifRecord::Header(header) => {
                    saw_header = true;
                    schema_version = header.schema_version.clone();
                    if header.schema_version != ATIF_SCHEMA_VERSION {
                        errors.push(format!(
                            "line {line_no}: expected schema_version {ATIF_SCHEMA_VERSION}, got {}",
                            header.schema_version
                        ));
                    }
                    if header.session_id.trim().is_empty() {
                        errors.push(format!("line {line_no}: header session_id is empty"));
                    }
                }
                _ => {
                    errors.push(format!("line {line_no}: first record must be header"));
                }
            }
            continue;
        }

        match record {
            AtifRecord::Header(_) => {
                errors.push(format!("line {line_no}: duplicate header record"));
            }
            AtifRecord::Step(step) => {
                step_count += 1;
                if step.step_id == 0 {
                    errors.push(format!("line {line_no}: step_id must be >= 1"));
                }
                if let Some(prev) = last_step_id {
                    if step.step_id <= prev {
                        errors.push(format!(
                            "line {line_no}: step_id {} is not strictly increasing after {prev}",
                            step.step_id
                        ));
                    }
                }
                last_step_id = Some(step.step_id);
            }
            AtifRecord::Extension(ext) => {
                extension_count += 1;
                if ext.namespace.trim().is_empty() {
                    errors.push(format!("line {line_no}: extension namespace is empty"));
                }
            }
        }
    }

    if total_lines == 0 {
        errors.push("empty ATIF JSONL content".to_string());
    } else if !saw_header {
        errors.push("missing ATIF header record".to_string());
    }

    if errors.is_empty() {
        Ok(AtifValidationSummary {
            total_lines,
            step_count,
            extension_count,
            schema_version,
        })
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_tool_names_normalize_across_platforms() {
        assert_eq!(canonical_tool_name("Bash"), "shell_command");
        assert_eq!(canonical_tool_name("run_command"), "shell_command");
        assert_eq!(canonical_tool_name("local_shell"), "shell_command");
        assert_eq!(canonical_tool_name("Read"), "read_file");
        assert_eq!(canonical_tool_name("view_file"), "read_file");
        assert_eq!(canonical_tool_name("apply_patch"), "edit_file");
        assert_eq!(canonical_tool_name("MultiEdit"), "edit_file");
        assert_eq!(canonical_tool_name("write_file"), "write_file");
        assert_eq!(canonical_tool_name("grep_search"), "search_files");
        assert_eq!(canonical_tool_name("search_web"), "web_access");
        assert_eq!(canonical_tool_name("invoke_subagent"), "invoke_subagent");
        assert_eq!(canonical_tool_name("custom_xyz"), "custom_tool");
    }

    #[test]
    fn validates_well_formed_atif_jsonl() {
        let header = AtifRecord::Header(AtifHeader {
            schema_version: ATIF_SCHEMA_VERSION.to_string(),
            session_id: "sess-1".to_string(),
            agent: AgentInfo {
                name: "claude-code".to_string(),
                version: Some("1.0".to_string()),
            },
            cwd: "$WORKSPACE".to_string(),
            created_at: "2026-12-23T04:38:40Z".to_string(),
            extensions: Map::new(),
        });
        let step1 = AtifRecord::Step(AtifStep {
            step_id: 1,
            source: StepSource::User,
            timestamp: Some("2026-12-23T04:38:40Z".to_string()),
            model: None,
            thinking: None,
            content: vec![ContentBlock::Text {
                text: "hello".to_string(),
            }],
            actions: vec![],
            compaction: None,
            metrics: None,
            extensions: Map::new(),
        });
        let step2 = AtifRecord::Step(AtifStep {
            step_id: 2,
            source: StepSource::Agent,
            timestamp: Some("2026-12-23T04:38:42Z".to_string()),
            model: Some("test-model".to_string()),
            thinking: Some("plan".to_string()),
            content: vec![ContentBlock::Text {
                text: "done".to_string(),
            }],
            actions: vec![AtifAction {
                action_id: "a1".to_string(),
                canonical_name: "shell_command".to_string(),
                raw_name: "Bash".to_string(),
                executor: "sandbox".to_string(),
                args: json!({"command": "echo hi"}),
                output: Some("hi".to_string()),
                output_blob_ref: None,
                truncated: false,
                exit_code: Some(0),
                status: "ok".to_string(),
                duration_ms: Some(12),
            }],
            compaction: None,
            metrics: Some(StepMetrics {
                input_tokens: Some(10),
                cache_read_tokens: Some(0),
                output_tokens: Some(5),
            }),
            extensions: Map::new(),
        });
        let ext = AtifRecord::Extension(AtifExtension {
            namespace: "io.open-the-closed.git_context".to_string(),
            data: json!({"branch": "main"}),
        });

        let payload = [header, step1, step2, ext]
            .into_iter()
            .map(|r| serde_json::to_string(&r).unwrap())
            .collect::<Vec<_>>()
            .join("\n");

        let summary = validate_atif_jsonl(&payload).expect("should validate");
        assert_eq!(summary.total_lines, 4);
        assert_eq!(summary.step_count, 2);
        assert_eq!(summary.extension_count, 1);
        assert_eq!(summary.schema_version, ATIF_SCHEMA_VERSION);
    }

    #[test]
    fn rejects_invalid_header_and_non_monotonic_steps() {
        let bad_first = r#"{"record_type":"step","step_id":1,"source":"user"}"#;
        let errs = validate_atif_jsonl(bad_first).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("first record must be header")));

        let dup_step = concat!(
            r#"{"record_type":"header","schema_version":"ATIF-v2.0","session_id":"s","agent":{"name":"codex"},"cwd":"$WORKSPACE","created_at":"2026-12-23T00:00:00Z"}"#,
            "\n",
            r#"{"record_type":"step","step_id":2,"source":"user"}"#,
            "\n",
            r#"{"record_type":"step","step_id":2,"source":"agent"}"#,
        );
        let errs = validate_atif_jsonl(dup_step).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("not strictly increasing")));
    }
}
