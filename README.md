# open-the-closed

`open-the-closed`（简称 `otc`）是面向 **Claude Code**、**Google Antigravity** 与 **OpenAI Codex CLI** 的统一插件套件。它将授权开源仓库中的 AI 编码对话轨迹（含推理过程、工具调用、工具结果、子 Agent 协作与 Git 工程上下文）经安全脱敏与 **ATIF v2.0** 标准化后自动保存到仓库的 `.trajectories/` 目录中，为开源 AI 公司与研究机构提供高质量、合法授权的真实软件工程 Agent 轨迹数据。

## 核心特性

- **显式启用、零误泄露**：仅在存在 `.trajectories/config.json` 且 `"enabled": true` 的仓库中自动采集；落盘前强制执行四层脱敏管线。
- **三端薄适配 + Rust 单二进制内核**：跨平台零依赖单二进制 `otc`，低冷启动延迟（兼容 Antigravity 同步 Hook 与 Codex 1–3s `SessionEnd` 超时）。
- **开放标准 ATIF v2.0**：默认仅输出 ATIF v2.0 流式 `trajectory.atif.jsonl`（默认保留 `thinking`），可按需切换为 `"both"` 同时保存脱敏原生 `raw.jsonl`。
- **零合并冲突存储**：每会话独立不可变目录 `.trajectories/sessions/YYYY/MM/<platform>_<UTC>_<short-id>/`，默认注入 `linguist-generated=true` 与 Agent 检索忽略规则。

## 快速开始

### 构建与安装

```bash
cargo build --release --workspace
# 可执行文件位于 target/release/otc (Windows: target\release\otc.exe)
```

### 启用仓库采集

```bash
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree
otc install --target all --scope user
otc doctor
```

### 审计与补采

```bash
otc audit --staged --strict
otc sync --since 7d --platform all
```

## 文档

详细架构、三端适配规范、数据格式与合规设计见 [docs/README.md](./docs/README.md)。

- [docs/architecture.md](./docs/architecture.md)
- [docs/platform-adapters.md](./docs/platform-adapters.md)
- [docs/data-format-and-storage.md](./docs/data-format-and-storage.md)
- [docs/security-privacy-and-compliance.md](./docs/security-privacy-and-compliance.md)

## License

MIT — 见 [LICENSE](./LICENSE)。
