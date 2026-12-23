# 安全脱敏、隐私保护与开源数据合规

将真实 AI 编码对话轨迹提交到公开开源仓库，天然伴随凭证泄露与合规风险。本文档定义 `open-the-closed`（`otc`）的威胁模型、四层纵深脱敏引擎、显式启用与退出护栏、CI 审计门禁，以及面向开源 AI 公司的机器可读许可与合规机制。

---

## 1. 威胁模型与安全原则

### 五类核心风险

| 风险类别 | 典型场景 | 潜在后果 |
| :--- | :--- | :--- |
| **凭证 / API Key 泄露** | 对话或终端报错中出现 OpenAI/Anthropic/AWS/GitHub Token、JWT、数据库连接串 | 账号被盗用、云资源被恶意消费、供应链被接管 |
| **敏感文件全文泄露** | Agent 执行 `Read`/`read_file`/`cat .env` 或读取私钥文件，结果完整进入工具输出 | 生产环境密钥与配置整体外泄 |
| **本机隐私与内网拓扑暴露** | 绝对路径泄露系统用户名、Git remote URL 内嵌 PAT、内网 IP/主机名、私人邮箱 | 社工攻击面扩大、企业内部网络结构暴露 |
| **非授权仓库误采集** | 开发者全局安装了插件，但在私有/商业仓库工作时发生静默落盘 | 商业机密泄露、违反雇主保密协议 |
| **数据授权模糊与条款冲突** | 缺少机器可读的 AI 训练授权声明，或未顾及贡献者同意与上游模型条款 | 开源 AI 公司无法合法使用数据，引发版权或 ToS 纠纷 |

### 四项安全底线原则

1. **落盘前必脱敏（Redact-Before-Write）**：原始未脱敏内容绝不写入 `.trajectories/sessions/` 或任何可被 Git 追踪的路径。
2. **仓库显式启用（Explicit Opt-in）**：未初始化 `.trajectories/config.json` 且 `"enabled": true` 的仓库一律零写入。
3. **可审计可复验（Auditable & Verifiable）**：脱敏结果支持 `otc audit` 在本地 `pre-commit` 与 GitHub Actions CI 中执行独立二次扫描。
4. **宁严勿漏（Fail-Safe）**：遇到规则无法确认安全边界的高置信度敏感内容时，优先扩大屏蔽范围或移入隔离区，而非放行。

---

## 2. 四层纵深脱敏引擎（4-Layer Redaction Pipeline）

所有待写入 ATIF v2.0 与 `raw.jsonl` 的文本、工具参数、工具输出、错误消息与元数据均依次流经以下四层管道：

```mermaid
flowchart LR
    IN["原始事件流"] --> L1["Layer 1\n结构化与敏感文件拦截"]
    L1 --> L2["Layer 2\n高精度规则正则库"]
    L2 --> L3["Layer 3\n熵值 + 上下文启发式"]
    L3 --> L4["Layer 4\n路径 / 网络 / PII 匿名化"]
    L4 --> Q{"严格模式\n边界不确定?"}
    Q -->|"否 (安全)"| OUT["写入 .trajectories/sessions/"]
    Q -->|"是 (高风险)"| QR["移入 .state/quarantine/ 并告警"]
```

### Layer 1：结构化与敏感路径拦截

在解析工具调用参数与对应输出时进行语义级整块替换：
- **敏感文件读取拦截**：检查 `read_file`/`Read`/`view_file` 参数或 `shell_command`（如 `cat`、`type`、`Get-Content`、`sed`、`head`）的目标路径。若匹配 `privacy.sensitive_file_globs`（默认涵盖 `.env*`、`*.pem`、`*.key`、`*.p12`、`id_rsa*`、`*credentials*`、`.aws/*`、`.npmrc`、`.netrc`、`kubeconfig`），将该工具的**整块输出结果**替换为：
  ```text
  [REDACTED:SENSITIVE_FILE path=<basename>]
  ```
- **环境变量命令输出过滤**：识别 `env`、`printenv`、`export -p`、`Get-ChildItem Env:`、`set` 等命令输出，按敏感键名模式（`*_KEY`、`*_SECRET`、`*_TOKEN`、`*_PASSWORD`、`*_DSN`、`*_CREDENTIAL*`）保留键名、抹除值：
  ```text
  OPENAI_API_KEY=[REDACTED:ENV_SECRET]
  ```

### Layer 2：高精度规则正则库

内置精选且兼容 **Gitleaks / TruffleHog** 的线性时间正则规则集（由 Rust `regex` 保证零 ReDoS 风险），覆盖：
- AI 与云厂商密钥：OpenAI、Anthropic、Google / GCP、AWS（Access Key / Secret Key）、Azure
- 代码托管与 SaaS Token：GitHub / GitLab PAT、Stripe、Slack、Twilio
- 通用密码学与协议凭证：JWT、PEM 私钥块（`-----BEGIN ... PRIVATE KEY-----` 跨行匹配）、HTTP `Authorization: Bearer/Basic`、URL 内嵌账密（`https://user:pass@host`）、常见数据库连接串（Postgres/MySQL/MongoDB/Redis）
- 支持通过 `config.json` 配置 `extra_redaction_patterns`（仓库自定义规则）与 `allowlist_patterns`（精准放行单测中的已知假密钥，如 `sk-test-fake-example`）。

### Layer 3：高熵值 + 上下文启发式检测

针对自定义内部密钥或未收录格式：
- 在敏感关键词上下文窗口（`secret`、`token`、`password`、`passwd`、`api_key`、`private_key`、`access_key`、`auth`）附近提取候选长字符串（例如长度 `>= 20`）；
- 分别按 Base64 / URL-safe / Hex 字符集计算 **Shannon Entropy（香农熵）**；
- 超过阈值且排除常见非敏感对象（如 Git Commit SHA-1、UUID、已识别的依赖锁文件完整性哈希）时执行脱敏。

### Layer 4：路径、网络与个人身份（PII）匿名化

- **路径规范化**：将本机用户目录（`C:\Users\<name>`、`/Users/<name>`、`/home/<name>`）统一替换为 `$HOME`，仓库根绝对路径替换为 `$WORKSPACE`。
- **Git URL 凭证剥离**：`https://user:token@github.com/org/repo.git` → `https://github.com/org/repo.git`。
- **可选匿名化项**：`anonymize_private_ips`（默认开启，RFC 1918 私网地址替换）、`anonymize_emails`（默认关闭，因开源 Commit 作者邮箱通常本身公开，开启后替换为 `[REDACTED:EMAIL#N]`）、可选主机名脱敏。

### 保结构可追溯占位符设计

- 默认采用**单会话内一致性短 ID 占位符**：`[REDACTED:<TYPE>#<N>]`（例如 `[REDACTED:API_KEY#1]`、`[REDACTED:ENV_SECRET#2]`）。
- **设计价值**：
  - 同一密钥在多轮调试对话中始终映射为同一个 `#1`，完整保留因果指代关系，便于开源模型学习「发现变量配置错误并修复」的逻辑。
  - **禁止跨库无盐哈希指纹**，杜绝跨仓库关联攻击与弱口令彩虹表反推；映射表仅以加盐摘要保存在已被 `.gitignore` 忽略的 `.state/watermarks/` 中。

### 严格模式与隔离区（Strict / Quarantine）

当 `privacy.strict_quarantine` 设为 `true` 时，若检测到高置信度私钥块或规则引擎判定输出结构损坏无法确认已完整覆盖敏感边界：
- 该次同步数据暂写入 `.trajectories/.state/quarantine/<session_id>/`，不写入 `.trajectories/sessions/`；
- 在 `.state/otc.log` 与 `otc status` / `otc audit` 中输出醒目告警，待开发者人工复核后通过 `otc redact` 清理再释放。

---

## 3. 默认显式启用与退出护栏（Opt-In / Opt-Out Guardrails）

1. **Opt-in 默认关闭**：全局安装 Claude Code / Antigravity / Codex 插件后，未存在 `.trajectories/config.json` 或 `"enabled": false` 的仓库**绝对不产生任何写入**，也不会创建 `.trajectories/` 目录。
2. **环境变量一键熔断**：设置 `OTC_DISABLE=1` 时，当前 Shell 会话下的所有 Hook 均立即返回放行并跳过采集。
3. **命令级临时暂停**：执行 `otc pause` / `otc resume` 可在不修改仓库 `config.json` 的前提下暂停当前会话或当前仓库的本地采集。
4. **个人敏感目录过滤**：敏感路径清单支持开发者在仓库配置或全局用户配置 `~/.config/otc/config.json` 中追加只严不松的全局黑名单（仓库配置不能放宽用户全局黑名单）。

---

## 4. 提交前校验与 CI 门禁

### 4.1 本地 Git `pre-commit` Hook

推荐在开源仓库中接入 `otc audit --staged --strict`（支持原生 `.git/hooks/pre-commit`、Husky 或 pre-commit framework）：

```bash
#!/bin/sh
# .git/hooks/pre-commit
if command -v otc >/dev/null 2>&1; then
  otc audit --staged --strict || exit 1
fi
```

`otc audit` 会对即将提交的 `.trajectories/` 文件执行：
1. 独立二次密钥与高熵扫描（防止人工编辑或旧版引擎漏网）。
2. ATIF v2.0 与 `meta.json` JSON Schema 校验。
3. `DATASET.json` 必填合规字段完整性校验。
4. 检测到未通过项时以非零退出码阻断提交，并支持 `--format sarif` 输出供 IDE/代码托管平台标注行号。

### 4.2 GitHub Actions 审计 Workflow 模板

在目标开源仓库添加 `.github/workflows/otc-audit.yml`：

```yaml
name: OTC Trajectory Audit

on:
  pull_request:
    paths:
      - ".trajectories/**"
  push:
    branches: [main]
    paths:
      - ".trajectories/**"

jobs:
  audit:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Install otc
        run: npm install -g open-the-closed
      - name: Run strict trajectory audit
        run: otc audit --strict --format sarif > otc-audit.sarif || (cat otc-audit.sarif && exit 1)
      - name: Upload SARIF report
        if: always()
        uses: github/codeql-action/upload-sarif@v3
        with:
          sarif_file: otc-audit.sarif
```

---

## 5. 面向开源 AI 公司的许可、合规与发现机制

### 5.1 机器可读数据声明 (`.trajectories/DATASET.json`)

```json
{
  "spec_version": "1.0.0",
  "dataset_id": "github.com/<org>/<repo>/trajectories",
  "license": "CC-BY-4.0",
  "ai_training_consent": {
    "allowed": true,
    "permitted_uses": ["sft", "rl", "evaluation", "research"],
    "requires_attribution": true
  },
  "attribution": {
    "name": "<org>/<repo> contributors",
    "url": "https://github.com/<org>/<repo>"
  },
  "redaction_policy": {
    "engine": "open-the-closed",
    "engine_version": "0.1.0",
    "layers": ["sensitive_files", "regex_rules", "entropy_heuristic", "path_pii_anonymization"]
  },
  "data_provenance": {
    "collection_mode": "opt-in-repository",
    "contributor_consent_statement": "See CONTRIBUTING.md for contributor trajectory licensing terms.",
    "formats": ["ATIF-v2.0"]
  },
  "takedown_contact": "security@example.org"
}
```

推荐开源数据许可证：`CC-BY-4.0`（署名即可自由使用与训练，最常用）、`CC0-1.0`（公有领域）或 `Apache-2.0`。

### 5.2 Hugging Face Dataset Card 兼容文档 (`.trajectories/README.md`)

`otc init` 生成的 `.trajectories/README.md` 顶部包含标准 YAML Frontmatter，使开源 AI 公司、研究爬虫与 Dataset 聚合工具可直接解析授权协议与数据结构：

```markdown
---
license: cc-by-4.0
task_categories:
  - text-generation
tags:
  - agent-trajectories
  - atif-v2
  - software-engineering
  - open-the-closed
pretty_name: <repo> Agent Trajectories
---

# <repo> Agent Trajectories

This directory contains sanitized AI coding agent trajectories recorded with `open-the-closed` in **ATIF v2.0** format.
See [`DATASET.json`](./DATASET.json) for machine-readable licensing, AI training consent, and redaction policy metadata.
```

### 5.3 贡献者告知与协作规范

建议仓库维护者在开源项目中配套以下两项声明：
1. **`CONTRIBUTING.md` 补充条款**：明确告知贡献者——提交包含 `.trajectories/` 变更的 PR 即表示其同意按 `DATASET.json` 中声明的数据协议（如 `CC-BY-4.0`）开源相应对话轨迹并允许 AI 训练与评测使用；不希望提交某次对话的贡献者可删除对应分片目录或设置 `OTC_DISABLE=1`。
2. **PR 模板勾选框**：
   ```markdown
   - [ ] 若本次 PR 包含 `.trajectories/` 变更，我已运行 `otc audit --staged --strict` 并确认不含密钥、隐私信息或未授权第三方内容。
   ```

### 5.4 上游模型服务条款（ToS）与合规提示

> [!IMPORTANT]
> 不同模型提供商的服务条款对公开分发其模型输出（尤其是完整思维链 `thinking` / reasoning trace）及用于训练其他模型存在差异化限制。本工具本身仅提供本地采集、脱敏与格式化能力，不构成法律意见。

仓库维护者可利用 `config.json` 中的细粒度开关实现自主合规控制：
- `privacy.include_thinking: false`：仅公开用户提示、工具调用/观察结果与最终助手回复，不公开原始推理/思维链字段。
- `storage.format: "atif"`：不保留平台原生 `raw.jsonl`。
- `filters.allowed_models` / `platforms.<name>.enabled`：按组织与法务审查结论，仅采集允许公开再分发数据的平台与模型会话。
- 发现已提交的历史轨迹存在误泄或撤下诉求时，提供 `otc redact` 清理指引并结合 Git 历史重写工具（如 `git filter-repo`）与密钥轮换（Key Rotation）流程处置。
