# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)

`open-the-closed`（简称 `otc`）是面向 **Claude Code**、**Google Antigravity** 与 **OpenAI Codex CLI** 的统一插件套件。它将授权开源仓库中的 AI 编码对话轨迹（含推理过程、工具调用、工具结果、子 Agent 协作与 Git 工程上下文）经四层安全脱敏与 **ATIF v2.0** 标准化后自动保存到仓库的 `.trajectories/` 目录（或独立 `trajectories` 孤儿分支），为开源 AI 公司与研究机构提供高质量、合法授权的真实软件工程 Agent 轨迹数据。

## 核心特性

- **显式启用、零误泄露**：仅在存在 `.trajectories/config.json` 且 `"enabled": true` 的仓库中自动采集；落盘前强制执行四层脱敏管线。
- **三端薄适配 + Rust 单二进制内核**：纯 Rust 零依赖单二进制（LTO + strip），低冷启动延迟，兼容 Antigravity 同步 Hook 与 Codex `1–3s` `SessionEnd` 超时。
- **开放标准 ATIF v2.0**：默认仅输出 ATIF v2.0 流式 `trajectory.atif.jsonl`（默认保留 `thinking`），可按需切换为 `"both"` 同时保存脱敏原生 `raw.jsonl`。
- **零合并冲突与三种 Git 工作流**：支持 `working-tree`（默认）、`auto-stage` 与无污染 `orphan-branch`（通过纯 Git plumbing 写入 `trajectories` 分支）。
- **防自摄取死循环**：`otc init` 自动注入 `linguist-generated=true` 与 `.claudeignore`/`.codexignore`/`.geminiignore`/`.rgignore`/`.cursorignore`。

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

### 通过 Cargo / 源码构建

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# 或本地构建
cargo build --release --workspace
```

### 通过 npm 包装器（零第三方依赖）

包装器源码位于 [npm/open-the-closed/](./npm/open-the-closed/)，支持通过 `OTC_BINARY_PATH` 覆盖二进制路径或自动拉取 GitHub Release 对应平台包（发布至 npm registry 后可直接使用 `npm install -g open-the-closed`）。

## 快速开始

```bash
# 1. 为三端幂等安装生命周期 Hook（默认写入用户级配置，保留既有自定义 Hook）
otc install --target all --scope user

# 2. 诊断安装状态（含 Codex Trust Gate 提示）
otc doctor

# 3. 在目标开源仓库显式启用轨迹采集
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. 安装提交前敏感信息与 Schema 审计 Hook
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI 命令总览

| 命令 | 说明 |
| :--- | :--- |
| `otc init` | 初始化 `.trajectories/`、`DATASET.json`、`README.md`、`.gitattributes` 与防自摄取 ignore 文件（支持 `--license`、`--mode atif\|both\|raw`、`--workflow working-tree\|auto-stage\|orphan-branch`） |
| `otc install` | 幂等、非破坏性写入三端 Hook 配置（支持 `--target`、`--scope`、`--absolute-bin`、`--print-only`、`--git-hook`、`--dry-run`） |
| `otc uninstall` | 精准移除 `otc` 管理的 Hook 条目，完整保留既有配置与其他 Hook |
| `otc hook` | 供三端生命周期 Hook 调用的统一入口（永远 fail-open 并输出合法协议 JSON） |
| `otc sync` | 兜底扫描本机三端日志并补采归属当前仓库的会话（支持 `--platform`、`--since 7d`） |
| `otc audit` | 扫描密钥泄露、ATIF v2.0 与 `meta.json`/`DATASET.json`（支持 `--staged`、`--strict`、`--format text\|json\|sarif`） |
| `otc redact` | 使用最新脱敏规则原地二次脱敏历史会话（`--session <id>` 或 `--all`） |
| `otc export` | 导出为 `hf-dataset`（`train.jsonl` + `sessions.jsonl`）或 `harbor` 目录（支持 `--filter-success`） |
| `otc status` / `doctor` | 查看当前仓库状态或诊断二进制、CLI、Trust 提示与 ignore 文件 |
| `otc pause` / `resume` | 临时暂停或恢复当前仓库采集（也可设置环境变量 `OTC_DISABLE=1`） |

## 目标开源仓库 CI 审计模板

可将 [templates/github-actions/otc-audit.yml](./templates/github-actions/otc-audit.yml) 复制到你的开源仓库 `.github/workflows/otc-audit.yml`，在每个包含 `.trajectories/**` 变更的 PR 上自动执行严格审计并上传 SARIF 报告。

## 文档与 Schema

- 总入口：[docs/README.md](./docs/README.md)
- 系统架构与路线图：[docs/architecture.md](./docs/architecture.md)
- 三端插件与 Hook 适配规范：[docs/platform-adapters.md](./docs/platform-adapters.md)
- 数据格式（ATIF v2.0）与存储规范：[docs/data-format-and-storage.md](./docs/data-format-and-storage.md)
- 安全脱敏、隐私与开源合规：[docs/security-privacy-and-compliance.md](./docs/security-privacy-and-compliance.md)
- JSON Schemas：[schemas/config.schema.json](./schemas/config.schema.json) · [schemas/meta.schema.json](./schemas/meta.schema.json) · [schemas/dataset.schema.json](./schemas/dataset.schema.json)
- 贡献指南：[CONTRIBUTING.md](./CONTRIBUTING.md)

## License

MIT — 见 [LICENSE](./LICENSE)。
