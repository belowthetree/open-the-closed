use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionConfig {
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
    #[serde(default)]
    pub workspace_root: Option<String>,
    #[serde(default)]
    pub home_dir: Option<String>,
}

fn default_true() -> bool {
    true
}

pub fn default_sensitive_file_globs() -> Vec<String> {
    vec![
        ".env*",
        "*.pem",
        "*.key",
        "*.p12",
        "id_rsa*",
        "*credentials*",
        ".aws/*",
        ".npmrc",
        ".netrc",
        "kubeconfig",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

impl Default for RedactionConfig {
    fn default() -> Self {
        Self {
            anonymize_home_paths: true,
            anonymize_emails: false,
            anonymize_private_ips: true,
            strict_quarantine: false,
            sensitive_file_globs: default_sensitive_file_globs(),
            extra_redaction_patterns: Vec::new(),
            allowlist_patterns: Vec::new(),
            workspace_root: None,
            home_dir: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionState {
    pub salt: String,
    #[serde(default)]
    pub category_counters: BTreeMap<String, u64>,
    #[serde(default)]
    pub token_map: HashMap<String, String>,
}

impl Default for RedactionState {
    fn default() -> Self {
        Self::with_salt("otc-session-default-salt".to_string())
    }
}

impl RedactionState {
    pub fn with_salt(salt: String) -> Self {
        Self {
            salt,
            category_counters: BTreeMap::new(),
            token_map: HashMap::new(),
        }
    }

    pub fn placeholder_for(&mut self, category: &str, raw_value: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.salt.as_bytes());
        hasher.update(b"\0");
        hasher.update(category.as_bytes());
        hasher.update(b"\0");
        hasher.update(raw_value.as_bytes());
        let digest = hex::encode(hasher.finalize());

        if let Some(existing) = self.token_map.get(&digest) {
            return existing.clone();
        }
        let counter = self
            .category_counters
            .entry(category.to_ascii_lowercase())
            .or_insert(0);
        *counter += 1;
        let label = format!("[REDACTED:{category}#{counter}]");
        self.token_map.insert(digest, label.clone());
        label
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RedactionReport {
    pub total_redactions: u64,
    pub counts_by_category: BTreeMap<String, u64>,
    pub quarantine_triggered: bool,
    pub quarantine_reasons: Vec<String>,
}

impl RedactionReport {
    pub fn record(&mut self, category: &str) {
        self.total_redactions += 1;
        *self
            .counts_by_category
            .entry(category.to_ascii_lowercase())
            .or_insert(0) += 1;
    }

    pub fn merge(&mut self, other: &RedactionReport) {
        self.total_redactions += other.total_redactions;
        for (k, v) in &other.counts_by_category {
            *self.counts_by_category.entry(k.clone()).or_insert(0) += v;
        }
        if other.quarantine_triggered {
            self.quarantine_triggered = true;
            self.quarantine_reasons.extend(other.quarantine_reasons.iter().cloned());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditFinding {
    pub file: String,
    pub line: usize,
    pub rule: String,
    pub severity: String,
    pub message: String,
}

struct Rule {
    name: &'static str,
    category: &'static str,
    regex: Regex,
}

fn builtin_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let defs: &[(&'static str, &'static str, &'static str)] = &[
            (
                "pem_private_key",
                "PRIVATE_KEY",
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            ),
            ("anthropic_api_key", "API_KEY", r"sk-ant-[A-Za-z0-9\-_]{16,}"),
            ("openai_api_key", "API_KEY", r"sk-(?:proj-|svcacct-)?[A-Za-z0-9\-_]{20,}"),
            ("aws_access_key", "AWS_KEY", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            ("google_api_key", "API_KEY", r"\bAIza[0-9A-Za-z\-_]{35}\b"),
            (
                "github_token",
                "GITHUB_TOKEN",
                r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{22,})\b",
            ),
            ("gitlab_token", "GITLAB_TOKEN", r"\bglpat-[A-Za-z0-9\-_]{20,}\b"),
            ("slack_token", "SLACK_TOKEN", r"\bxox[baprs]-[A-Za-z0-9\-]{10,}\b"),
            ("stripe_key", "STRIPE_KEY", r"\b(?:sk|rk)_(?:live|test)_[0-9A-Za-z]{16,}\b"),
            (
                "jwt_token",
                "JWT",
                r"\beyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\b",
            ),
            (
                "auth_bearer_header",
                "AUTH_TOKEN",
                r"(?i)(Authorization\s*[:=]\s*(?:Bearer|Basic)\s+)([A-Za-z0-9\-._~+/=]{12,})",
            ),
            (
                "url_embedded_credentials",
                "URL_CREDENTIAL",
                r"((?:https?|postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis(?:s)?)://)([^:@/\s]+:[^@/\s]+)@",
            ),
        ];
        defs.iter()
            .map(|(name, category, pattern)| Rule {
                name,
                category,
                regex: Regex::new(pattern).expect("builtin redaction regex must compile"),
            })
            .collect()
    })
}

fn entropy_context_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(secret|token|password|passwd|api_?key|private_?key|access_?key|auth_?token)(["']?\s*[:=]\s*["']?)([A-Za-z0-9+/=_\-]{20,})"#,
        )
        .expect("entropy context regex must compile")
    })
}

fn env_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?im)^([A-Z_][A-Z0-9_]*(?:_KEY|_SECRET|_TOKEN|_PASSWORD|_DSN|_CREDENTIAL|_CREDENTIALS|APIKEY))\s*=\s*(.+)$",
        )
        .expect("env line regex must compile")
    })
}

fn private_ip_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b",
        )
        .expect("private ip regex must compile")
    })
}

fn email_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b")
            .expect("email regex must compile")
    })
}

fn unix_home_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:/Users/[A-Za-z0-9._\-]+|/home/[A-Za-z0-9._\-]+)")
            .expect("unix home regex must compile")
    })
}

fn win_home_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[A-Z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)[A-Za-z0-9._\-]+")
            .expect("windows home regex must compile")
    })
}

fn uuid_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
            .expect("uuid regex must compile")
    })
}

fn pem_begin_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----")
            .expect("pem begin regex must compile")
    })
}

fn unclosed_pem_body_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?:\\r\\n|\\n|\r?\n)?(?:[A-Za-z0-9+/=_\-]+(?:\\r\\n|\\n|\r?\n)?)*",
        )
        .expect("unclosed pem body regex must compile")
    })
}

fn redacted_marker_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[REDACTED:[A-Z_]+(?:#\d+|\s+path=[^\]]+)?\]")
            .expect("redacted marker regex must compile")
    })
}

pub struct Redactor {
    config: RedactionConfig,
    sensitive_globs: GlobSet,
    extra_rules: Vec<Regex>,
    allowlist: Vec<Regex>,
}

impl Redactor {
    pub fn new(config: RedactionConfig) -> Self {
        let mut builder = GlobSetBuilder::new();
        for pat in &config.sensitive_file_globs {
            if let Ok(glob) = Glob::new(pat) {
                builder.add(glob);
            }
        }
        let sensitive_globs = builder.build().unwrap_or_else(|_| GlobSet::empty());

        let extra_rules = config
            .extra_redaction_patterns
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();
        let allowlist = config
            .allowlist_patterns
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();

        Self {
            config,
            sensitive_globs,
            extra_rules,
            allowlist,
        }
    }

    pub fn is_allowlisted(&self, value: &str) -> bool {
        if value.contains("[REDACTED:") {
            return true;
        }
        self.allowlist.iter().any(|re| re.is_match(value))
    }

    pub fn is_sensitive_path(&self, raw_path: &str) -> bool {
        let normalized = raw_path
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .replace('\\', "/");
        if normalized.is_empty() {
            return false;
        }
        if self.sensitive_globs.is_match(&normalized) {
            return true;
        }
        if let Some(base) = Path::new(&normalized).file_name().and_then(|s| s.to_str()) {
            if self.sensitive_globs.is_match(base) {
                return true;
            }
        }
        false
    }

    pub fn redact_tool_output_if_sensitive(
        &self,
        canonical_name: &str,
        args: &Value,
        output: &str,
        state: &mut RedactionState,
        report: &mut RedactionReport,
    ) -> String {
        if let Some(path) = extract_sensitive_file_target(canonical_name, args, self) {
            let normalized = path.replace('\\', "/");
            let base = Path::new(&normalized)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("sensitive_file");
            report.record("sensitive_file");
            return format!("[REDACTED:SENSITIVE_FILE path={base}]");
        }

        let processed = if canonical_name == "shell_command" && is_env_dump_command(args) {
            let replaced = env_line_regex().replace_all(output, |caps: &Captures| {
                let key = &caps[1];
                let val = &caps[2];
                if self.is_allowlisted(val) {
                    return caps[0].to_string();
                }
                report.record("env_secret");
                let _ = state.placeholder_for("ENV_SECRET", val);
                format!("{key}=[REDACTED:ENV_SECRET]")
            });
            replaced.into_owned()
        } else {
            output.to_string()
        };

        self.redact_text(&processed, state, report)
    }

    pub fn redact_value(
        &self,
        value: &Value,
        state: &mut RedactionState,
        report: &mut RedactionReport,
    ) -> Value {
        match value {
            Value::String(s) => Value::String(self.redact_text(s, state, report)),
            Value::Array(arr) => Value::Array(
                arr.iter()
                    .map(|v| self.redact_value(v, state, report))
                    .collect(),
            ),
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), self.redact_value(v, state, report));
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }

    pub fn redact_text(
        &self,
        input: &str,
        state: &mut RedactionState,
        report: &mut RedactionReport,
    ) -> String {
        let mut text = input.to_string();

        // Layer 2: Built-in high-precision rules.
        for rule in builtin_rules() {
            let replaced = match rule.name {
                "auth_bearer_header" | "url_embedded_credentials" => {
                    rule.regex.replace_all(&text, |caps: &Captures| {
                        let prefix = &caps[1];
                        let secret = &caps[2];
                        if self.is_allowlisted(secret) {
                            return caps[0].to_string();
                        }
                        report.record(rule.category);
                        let ph = state.placeholder_for(rule.category, secret);
                        if rule.name == "url_embedded_credentials" {
                            format!("{prefix}{ph}@")
                        } else {
                            format!("{prefix}{ph}")
                        }
                    })
                }
                _ => rule.regex.replace_all(&text, |caps: &Captures| {
                    let matched = &caps[0];
                    if self.is_allowlisted(matched) {
                        return matched.to_string();
                    }
                    report.record(rule.category);
                    state.placeholder_for(rule.category, matched)
                }),
            };
            text = replaced.into_owned();
        }

        // Extra repository-defined patterns.
        for re in &self.extra_rules {
            let replaced = re.replace_all(&text, |caps: &Captures| {
                let matched = &caps[0];
                if self.is_allowlisted(matched) {
                    return matched.to_string();
                }
                report.record("custom_secret");
                state.placeholder_for("CUSTOM_SECRET", matched)
            });
            text = replaced.into_owned();
        }

        // Any PEM private key header that survived Layer 2 (complete BEGIN..END replacement) is unclosed.
        let mut saw_unclosed_pem = false;
        let replaced_unclosed = unclosed_pem_body_regex().replace_all(&text, |caps: &Captures| {
            let matched = &caps[0];
            if self.is_allowlisted(matched) {
                return matched.to_string();
            }
            saw_unclosed_pem = true;
            report.record("private_key");
            state.placeholder_for("PRIVATE_KEY", matched)
        });
        text = replaced_unclosed.into_owned();
        if saw_unclosed_pem && self.config.strict_quarantine {
            report.quarantine_triggered = true;
            report
                .quarantine_reasons
                .push("unclosed PEM private key header detected".to_string());
        }

        // Layer 3: Entropy + sensitive keyword context heuristic.
        let replaced = entropy_context_regex().replace_all(&text, |caps: &Captures| {
            let kw = &caps[1];
            let sep = &caps[2];
            let candidate = &caps[3];
            if self.is_allowlisted(candidate)
                || uuid_regex().is_match(candidate)
                || !looks_high_entropy_secret(candidate)
            {
                return caps[0].to_string();
            }
            report.record("high_entropy_secret");
            let ph = state.placeholder_for("HIGH_ENTROPY_SECRET", candidate);
            format!("{kw}{sep}{ph}")
        });
        text = replaced.into_owned();

        // Layer 4: Workspace & home path, private IPs, and optional email anonymization.
        if let Some(ws) = &self.config.workspace_root {
            if !ws.trim().is_empty() {
                text = replace_path_variants(&text, ws, "$WORKSPACE", report, "workspace_path");
            }
        }
        if self.config.anonymize_home_paths {
            if let Some(home) = &self.config.home_dir {
                if !home.trim().is_empty() {
                    text = replace_path_variants(&text, home, "$HOME", report, "home_path");
                }
            }
            let r1 = win_home_regex().replace_all(&text, |caps: &Captures| {
                if caps[0].contains("$HOME") {
                    return caps[0].to_string();
                }
                report.record("home_path");
                "$HOME".to_string()
            });
            text = r1.into_owned();
            let r2 = unix_home_regex().replace_all(&text, |caps: &Captures| {
                if caps[0].contains("$HOME") {
                    return caps[0].to_string();
                }
                report.record("home_path");
                "$HOME".to_string()
            });
            text = r2.into_owned();
        }
        if self.config.anonymize_private_ips {
            let r = private_ip_regex().replace_all(&text, |caps: &Captures| {
                let ip = &caps[0];
                if self.is_allowlisted(ip) {
                    return ip.to_string();
                }
                report.record("private_ip");
                state.placeholder_for("PRIVATE_IP", ip)
            });
            text = r.into_owned();
        }
        if self.config.anonymize_emails {
            let r = email_regex().replace_all(&text, |caps: &Captures| {
                let mail = &caps[0];
                if self.is_allowlisted(mail) {
                    return mail.to_string();
                }
                report.record("email");
                state.placeholder_for("EMAIL", mail)
            });
            text = r.into_owned();
        }

        text
    }

    pub fn scan_text_for_leaks(&self, file: &str, text: &str) -> Vec<AuditFinding> {
        let mut findings = Vec::new();
        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let scrubbed = redacted_marker_regex().replace_all(raw_line, "");

            for rule in builtin_rules() {
                let mut hit = false;
                for caps in rule.regex.captures_iter(&scrubbed) {
                    let candidate = match rule.name {
                        "auth_bearer_header" | "url_embedded_credentials" => {
                            caps.get(2).map(|m| m.as_str()).unwrap_or(&caps[0])
                        }
                        _ => &caps[0],
                    };
                    if !self.is_allowlisted(candidate) {
                        hit = true;
                        break;
                    }
                }
                if hit {
                    findings.push(AuditFinding {
                        file: file.to_string(),
                        line: line_no,
                        rule: rule.name.to_string(),
                        severity: "high".to_string(),
                        message: format!("potential {} detected", rule.category),
                    });
                }
            }

            if pem_begin_regex()
                .find_iter(&scrubbed)
                .any(|m| !self.is_allowlisted(m.as_str()))
            {
                findings.push(AuditFinding {
                    file: file.to_string(),
                    line: line_no,
                    rule: "unclosed_pem_header".to_string(),
                    severity: "high".to_string(),
                    message: "PEM private key header detected".to_string(),
                });
            }

            for caps in entropy_context_regex().captures_iter(&scrubbed) {
                let candidate = &caps[3];
                if !self.is_allowlisted(candidate)
                    && !uuid_regex().is_match(candidate)
                    && looks_high_entropy_secret(candidate)
                {
                    findings.push(AuditFinding {
                        file: file.to_string(),
                        line: line_no,
                        rule: "high_entropy_secret".to_string(),
                        severity: "medium".to_string(),
                        message: "high-entropy value near sensitive keyword".to_string(),
                    });
                }
            }
        }
        findings
    }
}

fn extract_sensitive_file_target(
    canonical_name: &str,
    args: &Value,
    redactor: &Redactor,
) -> Option<String> {
    if canonical_name == "read_file" {
        for key in ["file_path", "path", "Path", "AbsolutePath", "target_file"] {
            if let Some(p) = args.get(key).and_then(Value::as_str) {
                if redactor.is_sensitive_path(p) {
                    return Some(p.to_string());
                }
            }
        }
        return None;
    }

    if canonical_name == "shell_command" {
        let cmd = extract_command_string(args)?;
        let lower = cmd.to_ascii_lowercase();
        let reads_file = ["cat ", "type ", "get-content ", "gc ", "head ", "tail ", "sed "]
            .iter()
            .any(|p| lower.contains(p));
        if reads_file {
            for token in cmd.split_whitespace() {
                if token.starts_with('-') {
                    continue;
                }
                if redactor.is_sensitive_path(token) {
                    return Some(token.to_string());
                }
            }
        }
    }

    None
}

fn is_env_dump_command(args: &Value) -> bool {
    let Some(cmd) = extract_command_string(args) else {
        return false;
    };
    let trimmed = cmd.trim().to_ascii_lowercase();
    trimmed == "env"
        || trimmed == "printenv"
        || trimmed == "set"
        || trimmed.starts_with("env ")
        || trimmed.starts_with("printenv ")
        || trimmed.starts_with("export -p")
        || trimmed.contains("get-childitem env:")
        || trimmed.contains("gci env:")
}

fn extract_command_string(args: &Value) -> Option<&str> {
    if let Some(s) = args.as_str() {
        return Some(s);
    }
    for key in ["command", "CommandLine", "cmd"] {
        if let Some(s) = args.get(key).and_then(Value::as_str) {
            return Some(s);
        }
    }
    None
}

fn replace_path_variants(
    text: &str,
    raw_root: &str,
    replacement: &str,
    report: &mut RedactionReport,
    category: &str,
) -> String {
    let clean = raw_root.trim_end_matches(['/', '\\']);
    if clean.is_empty() {
        return text.to_string();
    }
    let variants = [
        clean.replace('/', "\\\\"),
        clean.replace('/', "\\"),
        clean.replace('\\', "/"),
        clean.to_string(),
    ];
    let mut out = text.to_string();
    for v in variants {
        if v.len() >= 3 && out.contains(&v) {
            let count = out.matches(&v).count() as u64;
            out = out.replace(&v, replacement);
            for _ in 0..count {
                report.record(category);
            }
        }
    }
    out
}

pub fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut freq: HashMap<char, usize> = HashMap::new();
    let mut total = 0usize;
    for ch in s.chars() {
        *freq.entry(ch).or_insert(0) += 1;
        total += 1;
    }
    let len = total as f64;
    freq.values().fold(0.0, |acc, &count| {
        let p = count as f64 / len;
        acc - p * p.log2()
    })
}

fn looks_high_entropy_secret(candidate: &str) -> bool {
    if candidate.len() < 20 {
        return false;
    }
    // Skip pure repeated or low-diversity placeholders and lowercase words.
    let is_hex = candidate.chars().all(|c| c.is_ascii_hexdigit());
    let has_upper = candidate.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = candidate.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = candidate.chars().any(|c| c.is_ascii_digit());
    let ent = shannon_entropy(candidate);
    if is_hex {
        // Require high entropy and length != typical 40-char git sha-1 with lowercase-only?
        // Actually git commit hashes are 40 hex chars; avoid false positives on pure hex unless >= 32 and non-40 or entropy > 3.6.
        if candidate.len() == 40 && candidate.chars().all(|c| !c.is_ascii_uppercase()) {
            return false;
        }
        ent >= 3.3 && candidate.len() >= 24
    } else {
        ent >= 3.6 && ((has_upper && has_lower) || (has_digit && (has_upper || has_lower)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layer1_blocks_sensitive_file_output_and_env_secrets() {
        let redactor = Redactor::new(RedactionConfig::default());
        let mut state = RedactionState::with_salt("s1".to_string());
        let mut report = RedactionReport::default();

        let out = redactor.redact_tool_output_if_sensitive(
            "read_file",
            &json!({"file_path": "/repo/.env.production"}),
            "SUPER_SECRET_CONTENT=123",
            &mut state,
            &mut report,
        );
        assert_eq!(out, "[REDACTED:SENSITIVE_FILE path=.env.production]");
        assert_eq!(report.total_redactions, 1);

        let env_out = redactor.redact_tool_output_if_sensitive(
            "shell_command",
            &json!({"command": "env"}),
            "PATH=/usr/bin\nMY_CUSTOM_API_KEY=not-a-real-key-xyz\nLANG=en_US.UTF-8",
            &mut state,
            &mut report,
        );
        assert!(env_out.contains("PATH=/usr/bin"));
        assert!(env_out.contains("MY_CUSTOM_API_KEY=[REDACTED:ENV_SECRET]"));
        assert!(!env_out.contains("not-a-real-key-xyz"));
    }

    #[test]
    fn layer2_redacts_common_credentials_consistently() {
        let redactor = Redactor::new(RedactionConfig::default());
        let mut state = RedactionState::with_salt("s2".to_string());
        let mut report = RedactionReport::default();

        let fake_gh = ["ghp", "_", "1234567890abcdefghijklmnop"].concat();
        let fake_jwt = ["eyJhbGciOiJIUzI1NiJ9", "eyJzdWIiOiIxMjM0NTY3ODkwIn0", "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"].join(".");
        let fake_url = format!("https://{}:{}@example.com/org/repo.git", "alice", "pass1234");
        let input = format!(
            "first={fake_gh} second={fake_gh} jwt={fake_jwt} url={fake_url} auth=\"Authorization: Bearer tok_abcdefghijklmnop\""
        );
        let redacted = redactor.redact_text(&input, &mut state, &mut report);

        assert!(!redacted.contains(&fake_gh));
        assert!(!redacted.contains(&fake_jwt));
        assert!(!redacted.contains("pass1234"));
        assert!(redacted.contains("first=[REDACTED:GITHUB_TOKEN#1]"));
        assert!(redacted.contains("second=[REDACTED:GITHUB_TOKEN#1]"));
        assert!(redacted.contains("[REDACTED:JWT#1]"));
        assert!(redacted.contains("https://[REDACTED:URL_CREDENTIAL#1]@example.com/org/repo.git"));
        assert!(redacted.contains("[REDACTED:AUTH_TOKEN#1]"));
        assert!(redactor.scan_text_for_leaks("t.jsonl", &redacted).is_empty());
    }

    #[test]
    fn layer2_respects_allowlist_and_layer3_catches_high_entropy() {
        let cfg = RedactionConfig {
            allowlist_patterns: vec!["sk-test-allowlisted-0000000000".to_string()],
            ..Default::default()
        };
        let redactor = Redactor::new(cfg);
        let mut state = RedactionState::with_salt("s3".to_string());
        let mut report = RedactionReport::default();

        let fake_secret = ["aB9xK2mP7qR4tW8z", "L3nV6cY1hF5jD0sG"].concat();
        let input = format!(
            "allowed=sk-test-allowlisted-0000000000 internal_secret=\"{fake_secret}\""
        );
        let out = redactor.redact_text(&input, &mut state, &mut report);
        assert!(out.contains("sk-test-allowlisted-0000000000"));
        assert!(!out.contains(&fake_secret));
        assert!(out.contains("[REDACTED:HIGH_ENTROPY_SECRET#1]"));
    }

    #[test]
    fn layer4_anonymizes_workspace_home_and_private_ip() {
        let cfg = RedactionConfig {
            workspace_root: Some(r"E:\Project\demo".to_string()),
            home_dir: Some(r"C:\Users\Alice".to_string()),
            anonymize_emails: true,
            ..Default::default()
        };
        let redactor = Redactor::new(cfg);
        let mut state = RedactionState::with_salt("s4".to_string());
        let mut report = RedactionReport::default();

        let input = r"file=E:\Project\demo\src\main.rs home=C:\Users\Bob\notes.txt ip=192.168.1.42 mail=bob@example.org";
        let out = redactor.redact_text(input, &mut state, &mut report);
        assert!(out.contains(r"file=$WORKSPACE\src\main.rs"));
        assert!(out.contains(r"home=$HOME\notes.txt"));
        assert!(out.contains("[REDACTED:PRIVATE_IP#1]"));
        assert!(out.contains("[REDACTED:EMAIL#1]"));
    }

    #[test]
    fn unclosed_pem_triggers_quarantine_in_strict_mode() {
        let cfg = RedactionConfig {
            strict_quarantine: true,
            ..Default::default()
        };
        let redactor = Redactor::new(cfg);
        let mut state = RedactionState::with_salt("s5".to_string());
        let mut report = RedactionReport::default();

        let input = "leak:\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAtruncated";
        let out = redactor.redact_text(input, &mut state, &mut report);
        assert!(report.quarantine_triggered);
        assert!(!out.contains("MIIEowIBAAKCAQEAtruncated"));
        assert!(out.contains("[REDACTED:PRIVATE_KEY#1]"));
    }

    #[test]
    fn unclosed_pem_detected_even_when_unrelated_end_exists() {
        let cfg = RedactionConfig {
            strict_quarantine: true,
            ..Default::default()
        };
        let redactor = Redactor::new(cfg);
        let mut state = RedactionState::with_salt("s6".to_string());
        let mut report = RedactionReport::default();

        let input_real_nl = "note: END marker earlier\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAtruncated\n\nfn keep_me() {}";
        let out_real = redactor.redact_text(input_real_nl, &mut state, &mut report);
        assert!(report.quarantine_triggered);
        assert!(!out_real.contains("BEGIN RSA PRIVATE KEY"));
        assert!(!out_real.contains("MIIEowIBAAKCAQEAtruncated"));
        assert!(out_real.contains("[REDACTED:PRIVATE_KEY#1]"));
        assert!(out_real.contains("fn keep_me() {}"));
        assert!(redactor.scan_text_for_leaks("real.jsonl", &out_real).is_empty());

        let mut report2 = RedactionReport::default();
        let input_escaped_nl = r#"let s = "END something"; let k = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAtruncated\n"; fn after() {}"#;
        let out_escaped = redactor.redact_text(input_escaped_nl, &mut state, &mut report2);
        assert!(report2.quarantine_triggered);
        assert!(!out_escaped.contains("BEGIN RSA PRIVATE KEY"));
        assert!(!out_escaped.contains("MIIEowIBAAKCAQEAtruncated"));
        assert!(out_escaped.contains("fn after() {}"));
        assert!(redactor
            .scan_text_for_leaks("escaped.jsonl", &out_escaped)
            .is_empty());
    }
}
