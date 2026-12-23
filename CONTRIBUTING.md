# 参与贡献

感谢你对 `open-the-closed`（`otc`）的贡献！

## 本地开发环境与常用验证命令

前置依赖：Rust stable（MSRV `1.80+`）、Git，以及可选的 Node.js `>= 18`（用于测试 npm 包装器）。

```bash
# 1. 静态检查（CI 强制零警告）
cargo clippy --workspace --all-targets -- -D warnings

# 2. 运行全部单元、Golden 与端到端集成测试
cargo test --workspace

# 3. 构建 Release 单二进制
cargo build --release --bin otc

# 4. 运行 npm 包装器测试
node --test npm/open-the-closed/test/wrapper.test.mjs

# 5. 官方插件 Manifest 校验（如本机安装了对应 CLI）
agy plugin validate --strict ./plugins/antigravity
claude plugin validate ./plugins/claude-code
claude plugin validate ./.claude-plugin/marketplace.json
```

## 提交规范与安全须知

- **严禁提交真实密钥**：所有脱敏测试用例与 `tests/fixtures/` 样本仅允许使用人工构造的测试假凭证。
- **跨平台兼容**：请保持 `scripts/install.sh` 使用 LF 换行（已通过 `.gitattributes` 约束），且避免在 Hook 命令中引入 `bash` / `jq` / `python` 硬依赖。
- **对话轨迹授权**：本仓库自身默认未启用 `.trajectories/` 采集；若未来的 PR 包含 `.trajectories/` 变更，请在提交前运行 `otc audit --staged --strict` 并确保符合仓库声明的数据许可协议。
