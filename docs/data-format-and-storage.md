# 数据格式、Git 仓库存储与开源数据集规范

本文档定义 `open-the-closed`（`otc`）在目标开源仓库中的存储布局、**ATIF v2.0** 标准化数据格式、三端原生事件映射、Git 工程上下文元数据、防 Agent 自摄取死循环策略、仓库体积治理以及三种 Git 工作流。

---

## 1. 仓库内目录布局（零合并冲突设计）

默认在开源仓库根目录下创建 `.trajectories/`：

```text
<repo-root>/
└── .trajectories/
    ├── config.json                                     # 仓库级采集、脱敏与体积策略（入库）
    ├── DATASET.json                                    # 面向开源 AI 公司的机器可读许可与授权声明（入库）
    ├── LICENSE                                         # 数据集许可全文（如 CC-BY-4.0，入库）
    ├── README.md                                       # 兼容 Hugging Face Dataset Card 的说明文档（入库）
    ├── .gitattributes                                  # 标记 linguist-generated=true（入库）
    ├── .gitignore                                      # 忽略 .state/ 临时运行状态（入库）
    ├── .state/                                         # 仅本地状态，已被 .gitignore 忽略
    │   ├── watermarks/<session_id>.json                # 增量字节偏移与水位线
    │   ├── locks/<session_id>.lock                     # 并发建议锁
    │   ├── quarantine/                                 # 严格模式下暂存的疑似敏感轨迹
    │   └── otc.log                                     # Hook 静默运行错误日志
    └── sessions/
        └── 2026/
            └── 12/
                └── claude-code_20261223T043840Z_a1b2c3d4/
                    ├── meta.json                       # 会话摘要、Git 上下文、脱敏统计与结果信号
                    ├── trajectory.atif.jsonl           # ATIF v2.0 主轨迹（默认消费格式）
                    ├── raw.jsonl                       # 可选：经脱敏后的平台原生 JSONL（format=both|raw）
                    ├── blobs/
                    │   └── sha256/
                    │       └── <hash>.txt              # 可选：超长工具输出的内容寻址外置文件
                    └── subagents/
                        └── <subagent-id>.atif.jsonl    # 子 Agent 独立 ATIF v2.0 轨迹
```

> [!IMPORTANT]
> **严禁将全局汇总 `index.jsonl` 提交至 Git**
> 在多开发者、多分支并行的开源仓库中，如果所有 PR 都追加写入同一个全局 `index.jsonl` 文件，必然产生高频且难以自动化解决的合并冲突。本设计采用**每会话不可变分片目录**（按 `YYYY/MM/<platform>_<UTC时间戳>_<short-id>` 命名），实现天然零合并冲突；全局汇总索引由开源消费方或 CI 通过 `otc export` 按需生成。

---

## 2. 双格式策略与 ATIF v2.0 标准化规范

### 2.1 格式选型：为什么选择 ATIF v2.0

**ATIF（Agent Trajectory Interchange Format）v2.0** 是 Harbor、Google、NVIDIA NeMo、OpenHands 等开源评测与训练生态逐步收敛的统一轨迹规范。相比各家私有的 JSONL 或单体大 JSON，ATIF v2.0 具备：
- **双模式流式 NDJSON**：一行一条 `AtifRecord` 包络，崩溃不毁全文件，天然适配 `otc` 的增量水位线追加写入。
- **统一的 Action 合并与规范名**：将 `tool_use` 与 `tool_result` 合并到同一步骤的 `actions[]`，并通过 canonical catalog 将不同工具名（如 `Bash`/`run_command`/`shell`）归一化为 `shell_command`。
- **原生多模态与上下文工程语义**：内置 `Step.content[]`、`Step.compaction`、`subagent_trajectories`/父子链接、`blobs/sha256/...` 外置大对象与逆域名扩展（extensions）。

通过 `config.json` 的 `storage.format` 支持三种输出模式：
- `"atif"`（**默认**）：仅输出 `trajectory.atif.jsonl`（与 `subagents/*.atif.jsonl`），体积最小、最适合大多数开源仓库。
- `"both"`：同时输出 `trajectory.atif.jsonl` 与脱敏后的原生 `raw.jsonl`，适合需要保留 100% 平台原始细节的研究项目。
- `"raw"`：仅输出脱敏后的原生 `raw.jsonl`。

### 2.2 `trajectory.atif.jsonl` 行结构示例

```jsonl
{"record_type":"header","schema_version":"ATIF-v2.0","session_id":"a1b2c3d4-5678-9abc-def0-111111111111","agent":{"name":"claude-code","version":"1.x"},"cwd":"$WORKSPACE","created_at":"2026-12-23T04:38:40Z","extensions":{"io.open-the-closed.meta_ref":"meta.json"}}
{"record_type":"step","step_id":1,"source":"user","timestamp":"2026-12-23T04:38:40Z","content":[{"type":"text","text":"修复登录接口在空 token 下的 500 报错并补充单测"}]}
{"record_type":"step","step_id":2,"source":"agent","timestamp":"2026-12-23T04:38:43Z","model":"claude-sonnet-4","thinking":"先查看认证中间件代码与相关测试。","content":[{"type":"text","text":"我先检查认证中间件和现有测试。"}],"actions":[{"action_id":"toolu_01","canonical_name":"read_file","raw_name":"Read","executor":"harness","args":{"file_path":"$WORKSPACE/src/auth/middleware.ts"},"output":"[FILE CONTENT ...]","status":"ok","duration_ms":42}],"metrics":{"input_tokens":12400,"cache_read_tokens":8192,"output_tokens":310}}
{"record_type":"step","step_id":3,"source":"agent","timestamp":"2026-12-23T04:38:51Z","model":"claude-sonnet-4","actions":[{"action_id":"toolu_02","canonical_name":"shell_command","raw_name":"Bash","executor":"sandbox","args":{"command":"npm test -- auth"},"output":"PASS src/auth/middleware.test.ts","exit_code":0,"status":"ok","duration_ms":1840}]}
{"record_type":"step","step_id":4,"source":"system","timestamp":"2026-12-23T04:45:12Z","compaction":{"trigger":"pre_compact","reason":"context_window_limit","summary_ref":"step_5"}}
{"record_type":"extension","namespace":"io.open-the-closed.git_context","data":{"branch":"fix/auth-empty-token","base_commit":"c0ffee123","head_commit":"deadbeef4","files_changed":2,"insertions":24,"deletions":5}}
```

### 2.3 三端原生事件 → ATIF v2.0 精确字段映射表

| 语义概念 | Claude Code (`*.jsonl`) | Antigravity (`transcript[_full].jsonl`) | Codex CLI (`rollout-*.jsonl`) | ATIF v2.0 映射 |
| :--- | :--- | :--- | :--- | :--- |
| **用户输入** | `type: "user"` 文本消息 | `source: "USER_EXPLICIT"`, `type: "USER_INPUT"` | `event_msg` (`UserPromptSubmit`) / user item | `step` (`source: "user"`, `content[].type: "text"`) |
| **推理 / 思考** | `message.content[].type == "thinking"` | `thinking` | `reasoning` / summary 项（若存在） | `step.thinking`（受 `privacy.include_thinking` 控制） |
| **助手回复文本** | `message.content[].type == "text"` | `content`（`type: "PLANNER_RESPONSE"`） | `response_item` 文本块 | `step.content[].type: "text"` |
| **工具调用与结果关联** | `tool_use.id` ↔ `tool_result.tool_use_id` | `tool_calls[]` ↔ 后续 `GENERIC` step（按顺序/step_index 配对；参数需处理二次 JSON 编码） | `function_call` ↔ `function_call_output`（`call_id`） | 合并为 `step.actions[]`（含 `args`、`output`、`exit_code`、`status`） |
| **Shell 命令归一化** | `Bash` | `run_command` | `shell` / `local_shell` / `exec_command` | `canonical_name: "shell_command"` |
| **文件读取归一化** | `Read` | `read_file` / `view_file` | `read_file` / shell `cat` | `canonical_name: "read_file"` |
| **文件编辑/写入归一化** | `Edit` / `Write` / `MultiEdit` | `edit_file` / `write_file` | `apply_patch` / `write_file` | `canonical_name: "edit_file"` / `"write_file"` |
| **Token 统计** | `message.usage` | `input_tokens`, `cache_read_tokens`, `output_tokens` | `token_count` / usage 事件 | `step.metrics` |
| **上下文压缩** | `PreCompact` Hook / compact 标记 | 若后续版本输出则映射，否则留空 | `PreCompact` / `PostCompact` 标记 | `step.compaction` |
| **子 Agent 关联** | `agent_transcript_path` / `isSidechain` | `invoke_subagent` 返回 `conversationId` | `SubagentStop` / rollout 子会话引用 | `subagents/<id>.atif.jsonl` + `meta.json.subagents[]` |

> [!NOTE]
> 对于所有三端特有但 ATIF 核心未覆盖的字段（如 Claude Code 的 `parentUuid` 分支图信息、Codex 未知新增 rollout `type`），均在**脱敏后**无损保留在 `extensions` 字段内，不因 Schema 升级丢失数据。

---

## 3. 会话元数据与 Git 工程上下文 (`meta.json`)

`meta.json` 提供对开源代码模型筛选、去重与奖励信号（Outcome Signal）构建最具价值的摘要信息：

```json
{
  "schema_version": "1.0.0",
  "session_id": "a1b2c3d4-5678-9abc-def0-111111111111",
  "platform": "claude-code",
  "platform_version": "1.x",
  "otc_version": "0.1.0",
  "models_used": ["claude-sonnet-4"],
  "started_at": "2026-12-23T04:38:40Z",
  "updated_at": "2026-12-23T04:46:02Z",
  "turn_count": 4,
  "step_count": 18,
  "token_summary": {
    "input_tokens": 48200,
    "cache_read_tokens": 31000,
    "output_tokens": 2150
  },
  "storage": {
    "format": "both",
    "atif_file": "trajectory.atif.jsonl",
    "raw_file": "raw.jsonl",
    "blob_count": 1
  },
  "git": {
    "remote_url": "https://github.com/example/repo.git",
    "branch": "fix/auth-empty-token",
    "base_commit": "c0ffee1234567890",
    "head_commit": "deadbeef45678901",
    "commits_created": ["deadbeef45678901"],
    "diff_stat": {
      "files_changed": 2,
      "insertions": 24,
      "deletions": 5
    }
  },
  "subagents": [
    {
      "id": "sub-7890",
      "parent_id": "a1b2c3d4-5678-9abc-def0-111111111111",
      "role": "Codebase Researcher",
      "atif_file": "subagents/sub-7890.atif.jsonl"
    }
  ],
  "redaction": {
    "engine_version": "0.1.0",
    "total_redactions": 3,
    "counts_by_category": {
      "api_key": 1,
      "home_path": 2
    },
    "quarantined": false
  },
  "outcome_signals": {
    "last_test_command": "npm test -- auth",
    "last_test_exit_code": 0,
    "last_build_exit_code": null
  }
}
```

- `git.remote_url` 必须先剥离内嵌凭证（如 `https://user:ghp_xxx@github.com/...` → `https://github.com/...`）。
- `redaction` 仅记录规则类别与命中次数，**绝不保存原始敏感值或其无盐哈希**。
- `outcome_signals` 自动从近期执行的测试/构建类 `shell_command` 中提取最后一次退出码，方便开源 AI 公司在海量轨迹中快速筛选「成功修复 / 测试通过」的高信号 SFT 与 RL 轨迹。

---

## 4. 防 Agent 自摄取死循环与仓库体积治理

### 4.1 防 Agent 自摄取死循环（关键工程坑点）

因为 `.trajectories/` 需要提交到代码仓库，**不能**把它加入根目录 `.gitignore`。但这会引发一个严重的递归污染隐患：
> 当 Agent 在新会话中调用全局搜索（如 `rg` / `grep` / 文件浏览）时，会搜到旧会话保存的 `.trajectories/` 文本，将这些历史对话读入上下文，随后又把这些读入内容再次保存到新会话轨迹中，导致上下文污染与仓库体积指数级膨胀。

**解决方案**：`otc init` 默认自动向以下 Agent/搜索工具忽略文件幂等追加 `.trajectories/`：
- `.claudeignore`
- `.codexignore`
- `.geminiignore`
- `.rgignore`
- `.cursorignore`

同时建议在代码索引/文档检索配置中排除 `.trajectories/`。

### 4.2 Git PR 体验优化

`otc init` 自动生成 `.trajectories/.gitattributes`：

```gitattributes
sessions/** linguist-generated=true
sessions/**/*.jsonl text eol=lf
sessions/**/blobs/** binary
```

- `linguist-generated=true` 可让 GitHub / GitLab 在 PR Diff 界面默认折叠轨迹文件变更，同时避免 JSONL 被计入仓库编程语言占比。
- 若仓库体积较大且维护者启用 Git LFS，可在配置中开启 LFS 模式并附加 `sessions/**/*.jsonl.zst filter=lfs diff=lfs merge=lfs -text`。

### 4.3 体积与大对象控制策略

| 策略项 | 默认行为 | 说明 |
| :--- | :--- | :--- |
| **单条工具输出内联上限** | `64 KB`（`65536` bytes） | 超过阈值时在内联 `output` 中截断并附加 `truncated: true` 与原文长度；可选开启外置到 `blobs/sha256/<hash>.txt` 实现跨步/跨会话去重。 |
| **二进制 / 图片 / Base64** | **默认剔除并保留占位符** | 替换为 `[OMITTED:BINARY_IMAGE mime=image/png bytes=128400]`，避免截图或二进制日志快速撑爆 Git 历史；可通过配置显式开启保存。 |
| **压缩归档模式** | 默认关闭（明文 `.jsonl`） | 明文 JSONL 便于 PR 肉眼审阅与 `git diff`；对高频超大仓库，可开启 `storage.compress: "zstd"` 生成 `.jsonl.zst`（压缩比通常可达 5–10×），代价是丧失直接网页端 Diff 阅览体验。 |

---

## 5. 三种 Git 工作流模式

| 模式 | 默认 | 机制说明 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **`working-tree`** | **是（推荐）** | 仅写入工作目录 `.trajectories/sessions/...`，不自动执行 `git commit`。开发者在提交代码前自行审查（或经 `pre-commit` 审计）后随常规 PR 一并提交。 | 大多数开源项目：轨迹与代码修改天然绑定在同一 PR/Commit，审阅透明、零意外提交。 |
| **`auto-stage`** | 否 | 写入并完成脱敏审计后自动执行 `git add .trajectories/sessions/<session-dir>`。仍需用户或 CI 执行 `git commit`。 | 高度自动化的个人开源库或评测沙箱流水线。 |
| **`orphan-branch`** | 否 | 通过独立 Git worktree 或底层 Git 对象（`hash-object`/`mktree`/`commit-tree`）将轨迹提交到孤儿分支 `trajectories`（或 `refs/notes/trajectories`），保持 `main` 分支工作区与提交历史完全干净，同时数据仍随 `git push origin trajectories` 托管在仓库中。 | 希望公开贡献轨迹数据、但不希望 `main` 分支体积增大或影响源码 release tarball 的大型开源仓库。 |

---

## 6. 仓库级配置文件 Schema (`.trajectories/config.json`)

```json
{
  "$schema": "https://raw.githubusercontent.com/belowthetree/open-the-closed/main/schemas/config.schema.json",
  "schema_version": "1.0.0",
  "enabled": true,
  "platforms": {
    "claude-code": { "enabled": true },
    "antigravity": { "enabled": true },
    "codex": { "enabled": true }
  },
  "storage": {
    "dir": ".trajectories",
    "format": "atif",
    "workflow": "working-tree",
    "compress": "none",
    "max_inline_output_bytes": 65536,
    "externalize_large_blobs": true,
    "omit_binary_media": true,
    "git_lfs_threshold_bytes": 0
  },
  "privacy": {
    "include_thinking": true,
    "include_subagents": true,
    "anonymize_home_paths": true,
    "anonymize_emails": false,
    "anonymize_private_ips": true,
    "strict_quarantine": false,
    "sensitive_file_globs": [
      ".env*",
      "*.pem",
      "*.key",
      "*.p12",
      "id_rsa*",
      "*credentials*",
      ".aws/*",
      ".npmrc",
      ".netrc",
      "kubeconfig"
    ],
    "extra_redaction_patterns": [],
    "allowlist_patterns": []
  },
  "filters": {
    "allowed_models": [],
    "ignore_empty_sessions": true
  }
}
```

关键字段说明：
- `enabled`：显式开关；缺失或为 `false` 时，全局插件绝不落盘任何数据。
- `storage.format`：`"atif"` | `"both"` | `"raw"`。
- `storage.workflow`：`"working-tree"` | `"auto-stage"` | `"orphan-branch"`。
- `storage.compress`：`"none"` | `"zstd"`。
- `privacy.strict_quarantine`：开启后，一旦检测到高置信度私钥/凭证且无法确定边界安全时，暂存至 `.state/quarantine/` 并告警，暂不写入可提交目录。
- `privacy.include_thinking` & `filters.allowed_models`：供仓库维护者按自身合规策略控制是否公开思维链或仅收录特定模型轨迹。
