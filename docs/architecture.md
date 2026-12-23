# 系统总体架构与技术实现方案

本文档阐述 `open-the-closed`（简称 `otc`）的整体架构、核心技术选型论证、并发与可靠性设计、CLI 命令体系、Monorepo 仓库规划以及分阶段实施路线图。

---

## 1. 总体系统架构

系统采用**「三端薄适配层 + 统一核心引擎单二进制 + 仓库内零冲突存储」**的分层架构。所有平台专属的生命周期协议差异在适配层消化，核心管线保持平台无关且可独立测试。

```mermaid
flowchart TD
    subgraph Hosts["宿主层 (AI 编码工具)"]
        CC["Claude Code"]
        AGY["Antigravity (CLI / App / IDE)"]
        CDX["OpenAI Codex CLI"]
    end

    subgraph Adapters["薄适配层 (声明式原生插件 + Lifecycle Hooks)"]
        CCA["plugins/claude-code\n(.claude-plugin/plugin.json + hooks/hooks.json)"]
        AGYA["plugins/antigravity\n(plugin.json + hooks.json)"]
        CDXA["plugins/codex\n(plugin.json + hooks/hooks.json)"]
    end

    subgraph Core["核心引擎层 (otc 单二进制)"]
        EN["1. Event Normalizer\n(统一 camelCase / snake_case Payload)"]
        SG["2. Opt-in & Scope Guard\n(校验 config.json 与 OTC_DISABLE=1)"]
        WM["3. Transcript Reader & Watermark Engine\n(增量字节偏移 + 文件锁 + Flush 等待)"]
        SR["4. Subagent Graph Resolver\n(主/子 Agent 关联发现与采集)"]
        GC["5. Git Context Collector\n(commit / branch / diff_stat / remote)"]
        RD["6. 4-Layer Redaction Engine\n(文件拦截 -> 正则 -> 熵检测 -> 匿名化)"]
        SZ["7. Dual-Format Serializer\n(ATIF v2.0 + 可选 raw.jsonl + Blob 外置)"]
    end

    subgraph Storage["存储与分发层 (开源代码仓库)"]
        TR[".trajectories/sessions/YYYY/MM/...\n(meta.json + trajectory.atif.jsonl + subagents/)"]
        META[".trajectories/DATASET.json\nREADME.md + .gitattributes + config.json"]
        CI["otc audit (pre-commit / GitHub Actions)\n& otc export (Hugging Face / Parquet)"]
    end

    CC -->|"stdin JSON"| CCA
    AGY -->|"stdin JSON"| AGYA
    CDX -->|"stdin JSON"| CDXA

    CCA -->|"otc hook --platform claude"| EN
    AGYA -->|"otc hook --platform antigravity"| EN
    CDXA -->|"otc hook --platform codex"| EN

    EN --> SG --> WM
    WM --> SR
    WM --> GC
    SR --> RD
    GC --> RD
    RD --> SZ

    SZ --> TR
    META -.->|"策略与授权约束"| SG
    TR --> CI

    EN -.->|"合规 stdout JSON + exit 0"| CCA
    EN -.->|"合规 stdout JSON + exit 0"| AGYA
    EN -.->|"合规 stdout JSON + exit 0"| CDXA
```

### 核心管线职责划分

| 管线模块 | 职责说明 |
| :--- | :--- |
| **Event Normalizer** | 解析各平台 `stdin` JSON（Claude Code / Codex 为 `snake_case`，Antigravity 为 `camelCase` protojson），转换为统一的内部 `HookEvent` 结构，并在出口按各平台严格 Schema 返回合法放行 JSON。 |
| **Opt-in & Scope Guard** | 检查 `OTC_DISABLE=1`、临时暂停标记，以及自 `cwd` 向上查找到仓库根目录是否存在 `.trajectories/config.json` 且 `"enabled": true`。未启用时立即短路返回（目标 `< 5ms`）。 |
| **Transcript Reader & Watermark Engine** | 读取各平台本地 JSONL 对话日志，基于 `.trajectories/.state/watermarks/<session_id>.json` 记录的字节偏移量仅消费新增行；支持有界 Flush Lag 等待与原子文件锁。 |
| **Subagent Graph Resolver** | 根据各平台机制发现子 Agent 轨迹文件（如 Claude Code 的 `agent_transcript_path`、Antigravity 的 `invoke_subagent` 返回 ID + 本地目录探测），维护父子关联图。 |
| **Git Context Collector** | 在 `SessionStart` 记录 `base_commit`，后续同步更新 `branch`、`head_commit`、`commits_created[]`、`diff_stat` 与剥离凭证后的 `remote_url`。 |
| **4-Layer Redaction Engine** | 在数据写入 `.trajectories/sessions/` **之前**强制执行四层纵深脱敏（详情见 [security-privacy-and-compliance.md](./security-privacy-and-compliance.md)）。 |
| **Dual-Format Serializer** | 将脱敏后的事件序列化为 ATIF v2.0 `trajectory.atif.jsonl` 与可选脱敏原生 `raw.jsonl`，超出内联阈值的大输出外置到内容寻址 `blobs/sha256/`，并更新 `meta.json`。 |

---

## 2. 技术选型与论证

因为 Antigravity 的生命周期 Hook 当前为**同步阻塞执行**，且 Codex CLI 的 `SessionEnd` Hook 超时极短（默认 `1s`、最大 `3s`），核心引擎的**冷启动延迟**与**跨平台零依赖分发**是决定插件体验的核心约束。

| 评估维度 | Rust（推荐） | Go | TypeScript (Node.js) | Python |
| :--- | :--- | :--- | :--- | :--- |
| **冷启动耗时** | **极快（< 15ms）** | 快（15–40ms） | 较慢（80–250ms） | 较慢（40–150ms） |
| **跨平台零依赖** | **单二进制（Win/macOS/Linux），无运行时依赖** | 单二进制，无运行时依赖 | 依赖用户 Node.js 版本与包管理器 | 依赖 Python 版本与虚拟环境，Windows 易冲突 |
| **正则与脱敏吞吐** | **`regex`（线性时间保证，防 ReDoS）+ 高吞吐** | 标准库 `regexp`（RE2 线性时间，吞吐略低） | V8 正则存在 ReDoS 风险，需额外库 | 大文件吞吐与内存效率偏弱 |
| **文件锁与原子 I/O** | **成熟（`fs2`/`fd-lock`、`tempfile`）** | 成熟，跨平台细节需封装 | 跨平台 `flock` 生态碎片化 | 跨平台 `msvcrt`/`fcntl` 需自行抽象 |
| **包体积与内存** | **小（约 3–8MB 裁剪后），峰值内存极低** | 中等（约 8–15MB） | 运行时内存占用高 | 解释器内存占用中等 |
| **开发效率与生态** | 中（`serde`、`clap`、`gix`/`git2` 极其稳固） | 高 | 极高 | 高 |

### 明确推荐方案：Rust 核心单二进制 + 多渠道分发

- **核心引擎 `otc`**：采用 **Rust**（edition 2024/2021）实现，编译为覆盖 `x86_64/aarch64` Linux、macOS 与 Windows 的零依赖单二进制，规避开发者环境缺少 `bash`、`jq`、特定 Python 或 Node 版本导致 Hook 崩溃的问题。
- **分发渠道**：
  1. **GitHub Releases** 预编译静态二进制（附 SHA-256 校验和与安装脚本）。
  2. **npm 包装器**（参考 Biome / esbuild 模式）：发布 `open-the-closed` 元包及各平台可选原生依赖包，支持 `npm install -g open-the-closed` 或 `npx open-the-closed`。
  3. **系统包管理器**：Homebrew Formula（macOS/Linux）、Scoop / WinGet（Windows）与 `cargo install open-the-closed`。
- **原生插件层**：`plugins/claude-code/`、`plugins/antigravity/`、`plugins/codex/` 仅保存声明式 Manifest、`hooks.json` 与可选 Skill 文档，统一调用 `otc hook --platform <name>`。

---

## 3. 关键非功能与可靠性设计

### 3.1 增量同步与水位线（Watermark）

为避免长会话（数十 MB）在每轮 `Stop` 时全量重解析与重脱敏，本地状态目录（已列入 `.gitignore`）维护每个会话的同步水位线：

- **路径**：`.trajectories/.state/watermarks/<session_id>.json`
- **关键字段**：
  - `source_path`：源原生 Transcript 的绝对路径
  - `source_identity`：Unix 下 `dev:inode`，Windows 下文件卷序列号与文件索引（用于检测文件被替换或轮转）
  - `byte_offset`：已成功处理并落盘的源 JSONL 字节偏移量
  - `line_count`：已处理行数
  - `mtime_ms`：上次同步时的文件修改时间
  - `next_step_id`：ATIF v2.0 下一个连续 `step_id`
  - `synced_subagents`：已采集的子 Agent ID 及各自水位线映射
  - `last_redaction_salt` / `placeholder_map`：单会话内敏感值 → `[REDACTED:<TYPE>#N]` 的一致性映射（仅保存 SHA-256 加盐摘要，不落盘原始密钥明文，且整个 `.state/` 不入库）

**增量策略**：每次触发 Hook 时，`seek(byte_offset)` 仅读取新增完整行（遇到末尾未闭合换行符的半行则保留偏移待下次读取），实现 `O(delta)` 耗时，常态控制在 **50ms 以内**。若检测到 `file_len < byte_offset` 或 `source_identity` 变更（如源日志被压缩/重建），自动回退到安全重建并做步骤去重。

### 3.2 并发控制与原子写入

三端 Hook（例如 Claude Code 的并发 `async` Hook 或 `Stop` + `SubagentStop` 同时触发、Codex 的并发 Hook 模型）可能同时操作同一会话目录：

1. **会话级文件锁**：在 `.trajectories/.state/locks/<session_id>.lock` 获取独占建议锁（advisory file lock）。Hook 路径下采用有界等待（如最多 `150ms`）；若锁仍被另一同步任务持有且当前为非强制 `Stop`，可直接跳过本轮或交由持锁方在释放前检查是否产生新偏移。
2. **原子替换写入**：
   - 更新 `meta.json`、水位线文件时，必须写入同目录临时文件 `.<name>.tmp.<pid>` → `fsync` → 原子 `rename` 覆盖目标文件。
   - 追加 `trajectory.atif.jsonl` / `raw.jsonl` 时，采用先构建完整字节缓冲区、确保末尾 `\n` 完整后再单次写入并记录新 `byte_offset`；遇到半行写入中断可在下次同步前按最后有效换行符截断恢复。

### 3.3 防丢失与兜底补采

- **主策略（不依赖 `SessionEnd`）**：在每一轮 `Stop` Hook 即完成增量落盘，确保即使遭遇终端强杀（`SIGKILL`）、断电、IDE 崩溃或平台无 `SessionEnd` 事件（如 Antigravity），历史对话也仅最多丢失最后未完成的半轮输出。
- **兜底扫描器（`otc sync`）**：支持手动运行或挂载到 Git `pre-commit` Hook。扫描本机三端默认会话目录（`~/.claude/projects/`、`<appDataDir>/brain/`、`~/.codex/sessions/`），提取 `cwd` / `workspacePaths` 归属当前仓库根目录的会话，与 `.trajectories/.state/watermarks/` 对比后补采漏同步或存在增量的会话。

### 3.4 延迟落盘处理（Flush Lag）

针对 Claude Code 等宿主中 `transcript_path` 异步刷盘可能略滞后于 `Stop` Hook 触发的情况：

1. `otc hook` 读取当前文件末尾并与 `byte_offset` 比对；
2. 若文件无新增字节或缺失本轮 `last_assistant_message`，进入有界轮询（默认最多等待 `250ms`，每 `50ms` 探测一次 `len` 与 `mtime`）；
3. 若超时仍未刷盘，不阻塞也不报错，仅记录 debug 日志，依靠下一轮 `Stop`、`PreCompact`、`SessionEnd` 或 `otc sync` 达到最终一致性；
4. 若某平台 `Stop` 事件的 `SessionEnd` 留给收尾时间极短（如 Codex 的 `1–3s`），禁用等待探测或将上限压至 `50ms`。

### 3.5 严格静默与永不阻塞宿主

`otc hook` 遵循**绝对 fail-open** 原则：
- 内部任何解析异常、磁盘权限错误、Git 命令超时或锁竞争，均只写入 `.trajectories/.state/otc.log`（自动滚动，上限 5MB）。
- 始终向 `stdout` 输出宿主协议规定的合法放行 JSON（或 Codex `Stop` 所需的空输出），并以退出码 `0` 结束，绝不打断开发者的正常 AI 编码会话。
- （注：安全隔离与阻断仅发生在**仓库提交门禁 `otc audit`** 或严格模式拒写 `.trajectories/sessions/` 的逻辑中，而非阻断用户对话本身。）

---

## 4. CLI 命令体系设计

| 命令 | 关键参数与说明 |
| :--- | :--- |
| `otc init` | 初始化当前仓库：`--license <SPDX>`（默认 `CC-BY-4.0`）、`--mode <atif\|both\|raw>`（默认 `atif`）、`--workflow <working-tree\|auto-stage\|orphan-branch>`（默认 `working-tree`）。自动创建 `.trajectories/config.json`、`DATASET.json`、`README.md`、`.gitattributes`、`.gitignore` 并向 `.claudeignore` 等检索忽略文件注入规则。 |
| `otc install` | 安装三端插件与 Hook 配置：`--target <claude\|antigravity\|codex\|all>`、`--scope <user\|workspace>`。支持 `--dry-run` 预览将修改的配置文件。 |
| `otc hook` | 由各平台生命周期 Hook 内部调用：`--platform <claude\|antigravity\|codex>`、可选 `--event <name>`。从 `stdin` 读取宿主 payload，向 `stdout` 输出严格合规 JSON。 |
| `otc sync` | 兜底扫描并补采历史或漏采会话：`--since <duration>`（如 `7d`、`30d`）、`--platform <all\|claude\|antigravity\|codex>`、`--session <id>`。 |
| `otc audit` | 审计仓库轨迹的敏感信息泄露、Schema 合规性与 `DATASET.json` 完整性：`--strict`（任何告警即非零退出）、`--staged`（仅扫描 Git 暂存区，适配 `pre-commit`）、`--format <text\|json\|sarif>`。 |
| `otc redact` | 当脱敏规则升级或发现误漏时，对已保存的历史轨迹执行原地二次脱敏重写：`<session-id>` 或 `--all`，同步更新 `meta.json` 中的 `redaction.engine_version` 与统计计数。 |
| `otc status` | 查看当前仓库采集状态、启用模式、已同步会话数、最近一次同步时间与孤立/隔离区告警数。 |
| `otc doctor` | 全量环境自检：检查 `otc` 二进制路径与版本、三端插件/Hook 注册是否生效、Antigravity `hooks.json` 位置校验、Codex Hook 是否已获用户 Trust、仓库 ignore 规则是否完整。 |
| `otc export` | 将 `.trajectories/sessions/` 导出为开源训练/评测生态标准格式：`--format <parquet\|hf-dataset\|harbor>`、`--out <dir>`、`--filter-success`。 |
| `otc pause` / `otc resume` | 临时暂停或恢复当前会话/当前仓库的轨迹采集（写入本地 `.state/` 标记或提示设置 `OTC_DISABLE=1`）。 |

---

## 5. 项目 Monorepo 目录规划

为避免三个平台对 `plugin.json`、`hooks.json` 路径及 Schema 的冲突，每个平台的原生插件包必须独立隔离在 `plugins/<platform>/` 下，再由仓库根目录各自的 Marketplace / Registry 声明引用。

```text
open-the-closed/
├── Cargo.toml                           # Rust Workspace 根配置
├── Cargo.lock
├── crates/
│   ├── otc-cli/                         # CLI 入口 (clap)、install/init/doctor/hook 子命令
│   ├── otc-core/                        # 管线编排、Watermark 状态机、文件锁、配置加载
│   ├── otc-adapters/                    # claude.rs / antigravity.rs / codex.rs 协议与解析器
│   ├── otc-atif/                        # ATIF v2.0 数据结构、校验器与流式序列化器
│   ├── otc-redact/                      # 四层脱敏引擎、内置规则集、熵检测、审计扫描器
│   └── otc-git/                         # Git 上下文采集、orphan-branch 提交、pre-commit 集成
├── plugins/
│   ├── claude-code/
│   │   ├── .claude-plugin/
│   │   │   └── plugin.json              # Claude Code 插件元数据
│   │   ├── hooks/
│   │   │   └── hooks.json               # Claude Code 生命周期 Hook（snake_case + async）
│   │   └── skills/
│   │       └── otc-control/SKILL.md     # 可选：引导用户查询状态/暂停/审计的 Skill
│   ├── antigravity/
│   │   ├── plugin.json                  # Antigravity 原生插件 Manifest
│   │   └── hooks.json                   # 必须在插件根目录（camelCase + 扁平/分组格式）
│   └── codex/
│       ├── plugin.json                  # Portable Agent Plugins Manifest (含 extensions.com.openai)
│       ├── .codex-plugin/
│       │   └── plugin.json              # 兼容旧版 Codex 布局
│       └── hooks/
│           └── hooks.json               # Codex 生命周期 Hook（Trust Gate + 短超时适配）
├── .claude-plugin/
│   └── marketplace.json                 # Claude Code Marketplace 清单，指向 plugins/claude-code
├── .agents/
│   ├── plugins.json                     # Antigravity 工作区插件注册配置
│   └── plugins/
│       └── marketplace.json             # Codex 仓库级 Marketplace 清单，指向 plugins/codex
├── npm/                                 # npm 多平台预编译二进制包装器
├── schemas/
│   ├── config.schema.json               # .trajectories/config.json JSON Schema
│   ├── meta.schema.json                 # 会话 meta.json JSON Schema
│   └── dataset.schema.json              # .trajectories/DATASET.json JSON Schema
├── docs/                                # 本套技术设计文档
└── tests/
    ├── fixtures/                        # 三端脱敏真实样本（golden tests 输入与预期输出）
    └── redteam-secrets/                 # 脱敏引擎红队测试语料（假 API Key / 私钥 / 边界样本）
```

---

## 6. 分阶段实施路线图与验证策略

### 分阶段里程碑

| 阶段 | 核心交付物 | 退出标准（DoD） |
| :--- | :--- | :--- |
| **Phase 1：MVP** | Rust Workspace 骨架、`otc-core` 增量水位线与原子锁、`otc-redact` 基础规则正则与路径匿名化、`otc-atif` ATIF v2.0 序列化、三端 `SessionStart`/`Stop` 适配、`otc init`/`install`/`audit`/`doctor` | 在 Windows/macOS/Linux 上可端到端完成三端对话落盘，单次增量 Hook P95 `< 50ms`，golden tests 全绿 |
| **Phase 2：完整性** | 三端 Subagent 图谱递归发现与采集、Claude/Codex 的 `SubagentStop`/`PreCompact`/`SessionEnd` 全事件接入、`otc-git` commit/diff_stat/outcome_signals 关联、`otc sync` 兜底补采 | 长会话压缩、子 Agent 嵌套、进程中断补采均不丢步、不产生重复 `step_id` |
| **Phase 3：企业级安全与合规** | 四层脱敏引擎强化（兼容 Gitleaks 精选规则库、Shannon 熵检测、敏感文件全文拦截、quarantine 隔离区）、GitHub Actions 审计模板、`orphan-branch` 工作流、`.claudeignore`/`.codexignore`/`.geminiignore`/`.rgignore` 自动注入 | 红队密钥测试集检出率 ≥ 99%（高精度规则 100%），误报率可控且支持 allowlist；`otc audit --staged --strict` 可稳定拦截提交 |
| **Phase 4：开源生态与分发** | npm/Homebrew/Scoop/GitHub Releases 自动化发版、三端 Marketplace 提交发布、`otc export`（Hugging Face / Parquet / Harbor 互通）、可选 CI 汇总索引生成器 | 外部开源项目可通过 3 条命令完成接入并导出符合 Harbor / Hugging Face 规范的数据集包 |

### 测试与验证矩阵

1. **三端 Golden Tests（黄金测试）**：基于脱敏后的真实 Claude Code、Antigravity（含 `transcript_full.jsonl` 与二次编码 `tool_calls.args`）、Codex（`rollout-*.jsonl`）样本，逐行校验生成的 ATIF v2.0 与 `meta.json` 稳定性。
2. **协议合规契约测试**：针对三端 Hook 的 `stdin`/`stdout` 做严格反序列化测试（尤其验证 Antigravity `protojson` 不含任何未知字段，以及 Codex `Stop` 不含 `hookSpecificOutput`）。
3. **脱敏红队与模糊测试（Secret Fuzzing）**：构造包含多行 PEM 私钥、Base64/Hex 编码 Token、跨行环境变量输出、URL 账密、`.env` 读取结果的对抗样本，确保 Layer 1–4 在落盘前拦截且 `otc audit` 无漏检。
4. **跨平台与并发压测**：在 Windows（`cmd /c`）、macOS 与 Linux（`sh -c`）上模拟多子进程并发触发同一会话的 `Stop`/`SubagentStop` Hook，验证零 JSONL 半行损坏、零锁死与单次增量同步延迟 `< 50ms`（基准测试覆盖 1MB/10MB/50MB 历史日志）。
