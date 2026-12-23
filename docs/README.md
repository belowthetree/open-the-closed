# open-the-closed 设计文档

`open-the-closed`（简称 `otc`）是面向 **Claude Code**、**Google Antigravity** 与 **OpenAI Codex CLI** 的统一插件套件。它将开发者在授权开源仓库中的 AI 编码对话轨迹（含推理过程、工具调用、工具结果、子 Agent 协作与 Git 工程上下文）经**安全脱敏**与**开放标准归一化**后自动保存到当前工作目录（默认 `.trajectories/`），作为代码仓库的一部分随代码与 PR 一同演进，为开源 AI 公司与研究机构提供高质量、可溯源、合法授权的真实软件工程 Agent 轨迹数据。

---

## 核心设计原则

1. **显式启用、零误泄露（Opt-in First & Fail-Safe Redaction）**
   全局安装插件后不会在任意仓库静默采集数据；仅当目标仓库存在 `.trajectories/config.json` 且 `"enabled": true` 时才会启动采集。所有数据在落盘到工作区之前必须经过四层脱敏管线，宁严勿漏。
2. **统一内核 + 薄适配层（Single Core Engine + Thin Native Adapters）**
   三端插件目录仅包含纯声明式 Manifest、Hook 配置与极薄的命令入口，将事件归一化、增量读取、子 Agent 解析、Git 上下文采集、脱敏与序列化全部收敛到跨平台零依赖单二进制 `otc`。
3. **开放标准 + 无损归档（ATIF v2.0 Canonical + Optional Raw Archive）**
   默认输出 **ATIF v2.0（Agent Trajectory Interchange Format）** 流式/归档 JSONL 作为开源生态消费主格式，同时支持按需保留经脱敏处理后的平台原生 `raw.jsonl`，兼顾跨平台统一训练与细节溯源。
4. **Git 友好与零合并冲突（Per-Session Immutable Sharding & `linguist-generated`）**
   每个会话落盘为 `.trajectories/sessions/YYYY/MM/<platform>_<YYYYMMDDTHHMMSSZ>_<short-id>/` 下的独立分片目录，严禁将全局汇总 `index.jsonl` 提交至 Git，避免多分支/多贡献者并发 PR 冲突；默认配置 `linguist-generated=true` 优化 PR 审查体验。
5. **低延迟非阻塞与防丢失（Incremental Watermark Sync + Fallback Sweep）**
   基于字节偏移水位线实现 `O(delta)` 增量同步，单次 Hook 目标耗时 `< 50ms`；每轮 `Stop` 持续增量落盘，不把可靠性寄托在单一的 `SessionEnd` 事件上，并辅以 `otc sync` 兜底补采扫描。
6. **明确开源数据授权（Machine-Readable License & AI Training Consent）**
   通过 `.trajectories/DATASET.json` 与兼容 Hugging Face Dataset Card 的 `.trajectories/README.md` 声明 SPDX 数据许可、AI 训练授权范围（SFT / RL / Evaluation）、脱敏策略与撤下联系方式，使开源 AI 机构能够合规发现与消费数据。

---

## 文档导航

| 文档 | 目标读者 | 核心内容 |
| :--- | :--- | :--- |
| [architecture.md](./architecture.md) | 核心开发、架构师 | 总体系统架构图、技术选型（Rust 单二进制论证）、增量水位线与原子并发控制、CLI 命令体系、Monorepo 目录规划、分阶段路线图与测试验证矩阵 |
| [platform-adapters.md](./platform-adapters.md) | 插件开发、集成工程师 | Claude Code / Antigravity / Codex 三端能力与协议对比总表、各端 Manifest/Hooks 配置规范、已知限制与坑点、原生 Transcript 与 Subagent 解析细节 |
| [data-format-and-storage.md](./data-format-and-storage.md) | 数据工程、仓库维护者 | `.trajectories/` 零冲突目录布局、ATIF v2.0 行结构与三端字段映射、`meta.json` Git 上下文、防 Agent 自摄取死循环、体积治理与三种 Git 工作流 |
| [security-privacy-and-compliance.md](./security-privacy-and-compliance.md) | 安全审核、法务与开源维护者 | 威胁模型、四层纵深脱敏引擎、Opt-in/Opt-out 护栏、`pre-commit` 与 GitHub Actions CI 审计门禁、`DATASET.json` / Dataset Card 合规声明与供应商条款提示 |

---

## 快速体验流程预览（目标 UX）

以下流程展示项目落地后，仓库维护者与贡献者的典型端到端使用体验：

```bash
# 1. 安装核心引擎 CLI（支持预编译二进制、npm 包装器、Homebrew、Scoop 或 Cargo）
npm install -g open-the-closed
# 或: cargo install open-the-closed

# 2. 一键安装三端原生插件与 Hook（或按平台单独指定 --target claude|antigravity|codex）
otc install --target all --scope user

# 3. 检查三端 Hook 是否就绪、Codex 是否已完成信任（Trust）确认
otc doctor

# 4. 在开源仓库根目录显式启用轨迹采集（生成 config.json、DATASET.json、.gitattributes 及 ignore 规则）
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode both --workflow working-tree

# 5. 正常使用 Claude Code / Antigravity / Codex 协作开发
#    每轮响应结束与会话结束时，轨迹会自动增量脱敏并写入 .trajectories/sessions/...

# 6. 提交前执行敏感信息与 Schema 审计（建议接入 Git pre-commit 与 CI）
otc audit --staged --strict

# 7. 若有会话因异常中断或离线未触发 Hook，执行兜底补采
otc sync --since 7d --platform all
```

> [!NOTE]
> 以上 `otc` 命令与目录结构为本设计方案的目标规格，当前仓库仅包含 `docs/` 设计文档，尚未开始代码实现。
