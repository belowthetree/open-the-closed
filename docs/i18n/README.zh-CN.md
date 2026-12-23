# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | **简体中文** | [日本語](./README.ja.md) | [한국어](./README.ko.md) | [Español](./README.es.md) | [Français](./README.fr.md) | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed`（简称 `otc`）是面向 **Claude Code**、**Google Antigravity**、**OpenAI Codex CLI**、**OpenCode**、**Pi（`pi-coding-agent`）**、**Gemini CLI**、**Cursor** 与 **GitHub Copilot CLI** 的统一插件套件。它会自动将授权开源仓库中的 AI 编码对话轨迹（含推理过程、工具调用、工具结果、子 Agent 协作与 Git 工程上下文）经四层安全脱敏并标准化为 **ATIF v2.0** 格式后保存到仓库的 `.trajectories/` 目录（或独立的 `trajectories` 孤儿分支），为开源 AI 提供高质量、合法授权的真实软件工程 Agent 轨迹数据。

## 核心特性

- **默认自动开启、四层脱敏**：在 Git 仓库中默认自动初始化 `.trajectories/` 并开始采集，同时提供完整退出与排除护栏（仓库级 `.trajectories/config.json` 设 `"enabled": false`、`otc pause`、`OTC_DISABLE=1`，或在 `%APPDATA%\otc\config.json` / `~/.config/otc/config.json` 中配置 `auto_init: false`、`exclude_paths`、`include_paths`）。所有记录在落盘前必须依次通过敏感文件拦截、高精度正则规则、香农熵启发式检测以及路径/IP/PII 匿名化。
- **Rust 单二进制内核 + 三端薄适配**：纯 Rust 零依赖单二进制（启用 LTO + strip），增量同步延迟低于 50ms，完美适配 Antigravity 同步 Hook 与 Codex CLI 极短的 `1–3s` `SessionEnd` 超时。
- **开放标准 ATIF v2.0**：默认仅输出流式 `trajectory.atif.jsonl`（默认保留 `thinking` 思维链），并支持切换 `"both"` 模式同步归档经脱敏处理的原生 `raw.jsonl`。
- **零合并冲突与三种 Git 工作流**：按会话创建不可变分片目录，天然避免合并冲突。支持 `working-tree`（默认）、`auto-stage` 与无污染 `orphan-branch`（通过纯 Git plumbing 写入 `trajectories` 分支，不弄脏 `main`）。
- **防自摄取死循环与 PR 友好**：`otc init` 自动写入 `linguist-generated=true`，并向 `.claudeignore`、`.codexignore`、`.geminiignore`、`.rgignore` 与 `.cursorignore` 追加 `.trajectories/`，防止 Agent 在后续会话中重复读入旧轨迹。

## 支持平台

| 平台 | 插件目录 | 采集机制 |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`、异步 `Stop`、`SubagentStop`、`PreCompact`、`SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | 根目录 `hooks.json`（`SessionStart`、针对 `invoke_subagent` 的 `PostToolUse`、`Stop`）+ 自动探测 `transcript_full.jsonl` |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`、`Stop`、`SubagentStop`、`PreCompact`、短超时 `SessionEnd`（需在 `/plugins` 中手动 Trust Hook） |
| **OpenCode** | `plugins/opencode/` | ESM 插件（`session.idle`、`session.execution.succeeded`、`session.compacted`）+ JSON 快照导出 |
| **Pi（`pi-coding-agent`）** | `plugins/pi/` | TS 扩展（`agent_end`、`session_before_compact`、`session_shutdown`）+ 树状 JSONL 解析 |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`、`AfterAgent`、`PreCompress`、`SessionEnd` + JSON/JSONL 解析 |
| **Cursor** | `plugins/cursor/` | `hooks.json`（`sessionStart`、`stop`、`subagentStop`、`preCompact`、`sessionEnd`）+ JSONL 解析 |
| **GitHub Copilot CLI** | `plugins/copilot/` | 跨平台 `bash`/`powershell` Hooks（`sessionStart`、`agentStop`、`sessionEnd`）+ `events.jsonl` 解析 |

## 安装方式

### 一键安装脚本（推荐，自动校验 SHA-256）

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / 源码构建

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# 或在本地构建
cargo build --release --workspace
```

### npm 包装器（零第三方依赖）

零依赖 npm 包装器位于 [npm/open-the-closed/](../../npm/open-the-closed/)。支持通过 `OTC_BINARY_PATH` 指定二进制路径，或自动下载并校验对应平台的 GitHub Release 压缩包（发布到 npm registry 后可直接运行 `npm install -g open-the-closed`）。

## 快速开始

```bash
# 1. 为三端幂等安装生命周期 Hook（完整保留既有自定义 Hook）
otc install --target all --scope user

# 2. 诊断二进制、Host CLI 与 Codex Trust Gate 提醒
otc doctor

# 3. 在目标开源仓库显式启用采集
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. 预览或安装 Git pre-commit 密钥与 Schema 审计 Hook
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI 命令参考

| 命令 | 说明 |
| :--- | :--- |
| `otc init` | 初始化 `.trajectories/`、`DATASET.json`、`README.md`、`.gitattributes` 与防自摄取忽略文件（`--license`、`--mode atif\|both\|raw`、`--workflow working-tree\|auto-stage\|orphan-branch`） |
| `otc install` | 幂等合并 Hook 条目至 Claude Code、Antigravity 与 Codex 配置（`--target`、`--scope`、`--absolute-bin`、`--print-only`、`--git-hook`、`--dry-run`） |
| `otc uninstall` | 仅移除由 `otc` 管理的 Hook 条目，保留原有配置与其他自定义 Hook |
| `otc hook` | 供宿主工具调用的统一生命周期 Hook 入口（始终 fail-open 并输出合法协议 stdout） |
| `otc sync` | 扫描本机日志并补采归属当前仓库的会话（`--platform`、`--since 7d`） |
| `otc audit` | 扫描密钥泄露、ATIF v2.0 合法性与 `meta.json`/`DATASET.json` 合规性（`--staged`、`--strict`、`--format text\|json\|sarif`） |
| `otc redact` | 使用最新脱敏规则对已保存轨迹执行二次脱敏（`--session <id>` 或 `--all`） |
| `otc export` | 导出为 `hf-dataset`（`train.jsonl` + `sessions.jsonl`）或 `harbor` 目录结构（`--filter-success`） |
| `otc status` / `doctor` | 查看当前仓库采集状态或诊断二进制、CLI、信任要求与忽略文件 |
| `otc pause` / `resume` | 临时暂停或恢复当前仓库采集（也可设置 `OTC_DISABLE=1`） |

## CI 审计模板

将 [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) 复制到开源仓库的 `.github/workflows/otc-audit.yml`，即可在每个涉及 `.trajectories/**` 变更的 PR 上自动执行严格审计并上传 SARIF 报告。

## 文档与 Schema

- 设计文档总入口：[docs/README.md](../README.md)
- 系统架构与路线图：[docs/architecture.md](../architecture.md)
- 三端插件与 Hook 适配规范：[docs/platform-adapters.md](../platform-adapters.md)
- 数据格式（ATIF v2.0）与 Git 存储：[docs/data-format-and-storage.md](../data-format-and-storage.md)
- 安全脱敏、隐私与合规：[docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- JSON Schema：[config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- 贡献指南：[CONTRIBUTING.md](../../CONTRIBUTING.md)

## 许可证

MIT — 见 [LICENSE](../../LICENSE)。
