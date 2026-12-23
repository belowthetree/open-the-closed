# 三端插件与生命周期 Hook 适配规范

本文档详细定义 `open-the-closed`（`otc`）面向 **Claude Code**、**Google Antigravity** 与 **OpenAI Codex CLI** 的原生插件结构、Hook 契约、已知平台约束与原生 Transcript / Subagent 解析细节。

---

## 1. 三端能力与协议对比总表

| 对比维度 | Claude Code | Antigravity (CLI / App / IDE) | OpenAI Codex CLI |
| :--- | :--- | :--- | :--- |
| **Plugin Manifest 路径** | `.claude-plugin/plugin.json` | 插件根目录 `plugin.json`（亦支持 `.antigravity-plugin/plugin.json`） | 插件根目录 `plugin.json`（含 `extensions.com.openai`）及兼容 `.codex-plugin/plugin.json` |
| **Marketplace / 注册路径** | `.claude-plugin/marketplace.json` | `.agents/plugins.json` 或 `agy plugin install` | `.agents/plugins/marketplace.json` |
| **Hooks 配置路径与顶层 Schema** | `hooks/hooks.json`；顶层为 `{"hooks": {<Event>: [...]}}` | **插件根目录 `hooks.json`**；顶层为 `{"<hook-name>": {<Event>: [...]}}` | `hooks/hooks.json`；顶层为 `{"hooks": {<Event>: [...]}}` |
| **Hook 环境变量** | `${CLAUDE_PLUGIN_ROOT}`、`${CLAUDE_PLUGIN_DATA}` | `PLUGIN_ROOT`、`PLUGIN_DATA`（不作命令行模板替换；cwd 为插件目录） | `${CODEX_PLUGIN_ROOT}` |
| **Stdin 字段命名风格** | `snake_case` | `camelCase`（protojson 编码） | `snake_case` |
| **Stdout 协议严格度** | 允许空输出或标准 JSON | **极严格**：protojson 严格反序列化，禁止未知字段 | **严格**：`Stop` 禁止含 `hookSpecificOutput` 等非法字段 |
| **异步执行支持** | 支持（`"async": true`） | **不支持**（同步阻塞 Agent 循环） | 支持后台触发 / 并发执行 |
| **本方案挂载事件** | `SessionStart`、`Stop`、`SubagentStop`、`PreCompact`、`SessionEnd` | `SessionStart`、`PostToolUse`（`invoke_subagent`）、`Stop`（**无 `SessionEnd`**） | `SessionStart`、`Stop`、`SubagentStop`、`PreCompact`、`SessionEnd` |
| **原生 Transcript 路径与格式** | `~/.claude/projects/<encoded-path>/<session-id>.jsonl` | `<appDataDir>/brain/<conv-id>/.system_generated/logs/transcript.jsonl` 与同目录 `transcript_full.jsonl` | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` |
| **Subagent 存储与发现** | `SubagentStop` 提供 `agent_transcript_path`；含 `isSidechain` / `subagents/` | `invoke_subagent` 返回子 `conversationId` → `<appDataDir>/brain/<sub-id>/...`；可辅以 `ConversationService` | `SubagentStop` / rollout 内关联记录 |
| **安全信任模型** | 安装插件并启用即运行 | 发现/启用插件后运行；`config.json` 可启停 | **显式 Trust Gate**：安装后必须经用户审查并手动 Trust 才执行 Hook |
| **Hook 超时约束** | 可配置（默认较宽松） | 默认 `30s`（同步阻塞体验敏感，须控制在 `< 50ms`） | `SessionEnd` **默认 `1s`，最大 `3s`** |

---

## 2. Claude Code 适配器 (`plugins/claude-code/`)

### 2.1 目录结构与清单示例

```text
plugins/claude-code/
├── .claude-plugin/
│   └── plugin.json
├── hooks/
│   └── hooks.json
└── skills/
    └── otc-control/
        └── SKILL.md
```

**`plugins/claude-code/.claude-plugin/plugin.json`：**

```json
{
  "name": "open-the-closed",
  "version": "0.1.0",
  "description": "Automatically sanitize and save Claude Code conversation trajectories into the repository under .trajectories/.",
  "repository": "https://github.com/belowthetree/open-the-closed"
}
```

**根仓库 `.claude-plugin/marketplace.json`：**

```json
{
  "name": "open-the-closed",
  "owner": {
    "name": "open-the-closed"
  },
  "plugins": [
    {
      "name": "open-the-closed",
      "source": "./plugins/claude-code",
      "description": "Capture and redact agent trajectories into .trajectories/ for open-source repositories."
    }
  ]
}
```

### 2.2 `hooks/hooks.json` 与挂载事件

```json
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform claude --event SessionStart",
            "timeout": 5
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform claude --event Stop",
            "async": true,
            "timeout": 15
          }
        ]
      }
    ],
    "SubagentStop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform claude --event SubagentStop",
            "async": true,
            "timeout": 15
          }
        ]
      }
    ],
    "PreCompact": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform claude --event PreCompact",
            "async": true,
            "timeout": 15
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform claude --event SessionEnd",
            "timeout": 5
          }
        ]
      }
    ]
  }
}
```

- **`SessionStart`**（同步）：记录 `base_commit`、`branch` 并初始化水位线（极快完成）。
- **`Stop`**（`async: true`）：主增量同步点，不阻塞用户下一轮输入。
- **`SubagentStop`**（`async: true`）：直接读取 `agent_transcript_path` 与 `agent_id` 采集子 Agent 独立轨迹。
- **`PreCompact`**（`async: true`）：在上下文自动摘要/压缩前强刷已有记录，并写入 ATIF v2.0 `compaction` 标记。
- **`SessionEnd`**（同步且短超时）：快速完成末尾增量同步，确保会话退出前不丢最后一段数据。

> [!TIP]
> 若后续需要随插件缓存携带自定义资源或辅助配置，可引用 `${CLAUDE_PLUGIN_ROOT}` 与持久化数据目录 `${CLAUDE_PLUGIN_DATA}`。

### 2.3 Payload 与原生 Transcript 解析

**Stdin 关键字段（`snake_case`）**：
- `session_id`、`transcript_path`、`cwd`、`hook_event_name`
- `Stop` / `SubagentStop` 额外关注：`last_assistant_message`、`agent_id`、`agent_transcript_path`

**原生 JSONL 结构**（`~/.claude/projects/<encoded-project-path>/<session-id>.jsonl`）：
- 每行代表一个独立事件，包含顶层 `type`、`uuid`、`parentUuid`、`sessionId`、`timestamp`、`cwd`、`gitBranch` 与 `message`。
- 消息以 `uuid` → `parentUuid` 构成**有向树/分支图**，解析器需记录 `parentUuid` 以便保留回退/重生成/分支信息（默认主链按时间序生成连续 `step_id`，分支节点通过 ATIF extension 标记）。
- `message.content` 为块数组（`text`、`thinking`、`tool_use`、`tool_result`）；适配器按 `tool_use.id` ↔ `tool_result.tool_use_id` 将调用与结果合并为单一 ATIF `Action`。
- 含 `isSidechain: true` 或来自 `subagents/` / `agent_transcript_path` 的记录归入 `subagents/<agent-id>.atif.jsonl` 并建立父子引用。

**Flush Lag 应对**：Claude Code 官方说明 `transcript_path` 为异步落盘，可能略滞后于 `Stop` Hook。适配器在未看到增量字节或未包含 `last_assistant_message` 特征摘要时，执行最多 `250ms`（间隔 `50ms`）的有界探测等待；若仍未刷盘则放行，由下一轮事件或 `otc sync` 补齐。

---

## 3. Antigravity 适配器 (`plugins/antigravity/`)

> [!WARNING]
> **Antigravity 原生插件关键规范（极易踩坑）**
> 1. 原生插件（含 `plugin.json`、`.antigravity-plugin/plugin.json` 或 `.gemini-plugin/plugin.json`）**必须将 `hooks.json` 直接放在插件根目录**（`<plugin_dir>/hooks.json`），运行时不会读取 `hooks/hooks.json`（只有在通过 `agy plugin install` 导入纯 Claude Code / Gemini CLI 扩展时才会做暂存转换）。
> 2. `hooks.json` 顶层 key 是**命名的 Hook 对象**（如 `"open-the-closed": { ... }`），而非 `"hooks"`。
> 3. 事件结构区分**扁平（Flat）**与**分组（Grouped）**：`SessionStart`、`Stop` 直接是 handler 数组（无 `matcher`/`hooks` 包裹）；`PreToolUse`、`PostToolUse` **必须**使用 `matcher` + `hooks` 分组包裹。
> 4. **Stdout 严格按 protojson 反序列化**：出现任何未定义字段都会导致 deserialization error。
> 5. Hook 当前为**同步阻塞执行**（不支持 `async: true`），必须保证极低延迟（常态 `< 50ms`）。

### 3.1 目录结构与清单示例

```text
plugins/antigravity/
├── plugin.json
└── hooks.json
```

**`plugins/antigravity/plugin.json`：**

```json
{
  "name": "open-the-closed",
  "repository": "https://github.com/belowthetree/open-the-closed"
}
```

**`plugins/antigravity/hooks.json`：**

```json
{
  "open-the-closed": {
    "SessionStart": [
      {
        "type": "command",
        "command": "otc hook --platform antigravity --event SessionStart",
        "timeout": 5
      }
    ],
    "PostToolUse": [
      {
        "matcher": "invoke_subagent",
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform antigravity --event PostToolUse",
            "timeout": 5
          }
        ]
      }
    ],
    "Stop": [
      {
        "type": "command",
        "command": "otc hook --platform antigravity --event Stop",
        "timeout": 10
      }
    ]
  }
}
```

说明：
- Antigravity 在 Unix 上通过 `sh -c`、在 Windows 上通过 `cmd /c` 执行命令，工作目录为 `hooks.json` 所在目录，并注入 `PLUGIN_ROOT` 与 `PLUGIN_DATA` 环境变量（不做命令字符串模板替换）。
- 因 Antigravity **无 `SessionEnd` 事件**，`Stop`（每次执行循环终止时触发，覆盖 `NO_TOOL_CALL`、`MAX_INVOCATIONS`、`ERROR`、`USER_CANCELED` 等原因）承担主采集职责；`PostToolUse` 仅匹配 `invoke_subagent`，用于轻量登记子会话关联。
- 对于单次新增字节量异常巨大（例如超过 `4MB`）的 `Stop` 事件，核心引擎可在完成锁定后 detach 后台 worker 进程处理，主进程在 `< 20ms` 内立即返回，防止阻塞交互。

### 3.2 Stdin / Stdout 契约

**Stdin 关键字段（`camelCase` protojson）**：
- `conversationId`、`workspacePaths`、`transcriptPath`、`artifactDirectoryPath`、`modelName`、`lastUserInput`、`hookEventName`、`cwd`
- `Stop` 额外关注：`terminationReason`、`error`、`fullyIdle`、`continuationActive`

**Stdout 严格返回（不可添加任何额外字段）**：

| 事件 | 合法返回 JSON | 说明 |
| :--- | :--- | :--- |
| `SessionStart` | `{}` | 不向会话注入额外步骤 |
| `PostToolUse` | `{}` | 不覆盖工具结果 |
| `Stop` | `{"decision": "allow"}` | `Stop` 契约要求 `decision` 必填，仅 `"continue"` 会阻止停止 |

### 3.3 完整版 Transcript 探测与字段解析

- Payload 中的 `transcriptPath` 指向紧凑版 `transcript.jsonl`（按产品形态位于 `antigravity-cli/`、`antigravity/` 或 `antigravity-ide/` 目录的 `brain/<conversationId>/.system_generated/logs/` 下），其中过长内容会被截断并标记 `truncated_fields`。
- **完整版优先策略**：适配器自动探测同目录的 `transcript_full.jsonl`；若存在则优先从 `transcript_full.jsonl` 增量读取，再由 `otc` 依据仓库统一的 `max_inline_output_bytes` 策略裁剪或外置 Blob；若不存在则平滑回退到 `transcript.jsonl`。
- **真实记录字段解析**：
  - `step_index`、`source`（`USER_EXPLICIT` / `MODEL`）、`type`（`USER_INPUT` / `PLANNER_RESPONSE` / `GENERIC`）、`status`、`created_at`
  - `model`、`input_tokens`、`cache_read_tokens`、`output_tokens`
  - `thinking`、`tool_calls`、`content`、`exit_code`
  - **关键坑点**：`tool_calls[].args` 中各参数值可能是**二次 JSON 编码的字符串**（例如 `"\"npm test\""`），解析器必须先尝试 JSON 解包再还原为类型化参数对象，解包失败时保留原字符串。

### 3.4 Subagent 发现策略

1. **文件系统发现（主路径）**：解析主轨迹中 `invoke_subagent` 的工具响应提取子 `conversationId`，直接定位 `<appDataDir>/brain/<subagent-id>/.system_generated/logs/transcript_full.jsonl`（或 `transcript.jsonl`），按相同水位线机制递归采集。
2. **`ConversationService` 补充（辅助路径）**：当环境中存在 `ANTIGRAVITY_LS_ADDRESS` 与 `ANTIGRAVITY_CSRF_TOKEN` 时，可选调用 `POST http://$ANTIGRAVITY_LS_ADDRESS/product.v1.ConversationService/ListConversations`（传入 `parentConversationId`）校验遗漏的子会话列表。由于终端沙箱可能阻止本地 HTTP 访问，请求失败时静默降级为纯文件系统发现。

### 3.5 安装、分发与校验

- 用户安装：`agy plugin install https://github.com/belowthetree/open-the-closed`（或指定本地路径）。
- 仓库/团队共享：在项目根目录 `.agents/plugins.json` 中注册共享插件路径。
- CI 校验：构建流水线中执行 `agy plugin validate --strict ./plugins/antigravity`。

---

## 4. OpenAI Codex CLI 适配器 (`plugins/codex/`)

> [!WARNING]
> **Codex CLI 关键规范与安全约束**
> 1. **显式信任机制（Trust Gate）**：安装并启用插件后，Codex **不会自动执行**插件或仓库内附带的 Hooks，必须由用户在 Codex CLI 中审查并明确标记为 **Trust**。`otc doctor` 必须主动提示该步骤并检测 Hook 近期是否被触发。
> 2. **`Stop` 输出严格约束**：禁止在 `Stop` Hook 的 `stdout` 中输出 `hookSpecificOutput` 等其他事件字段（否则触发 `hook returned invalid stop hook JSON output`）。允许正常结束时直接输出空 `stdout`（或 `{}`）并以退出码 `0` 结束，同时检查 `stop_hook_active`。
> 3. **`SessionEnd` 极短超时**：默认 `1s`，最大 `3s`。绝不在 `SessionEnd` 中进行全量扫描或长时间等待；依靠每轮 `Stop` 增量同步，使 `SessionEnd` 仅处理末尾极小增量（`< 50ms`）。

### 4.1 目录结构与清单示例

同时提供 Portable Agent Plugins 根目录 `plugin.json` 与 `.codex-plugin/plugin.json` 兼容布局：

```text
plugins/codex/
├── plugin.json
├── .codex-plugin/
│   └── plugin.json
└── hooks/
    └── hooks.json
```

**`plugins/codex/plugin.json`：**

```json
{
  "name": "open-the-closed",
  "version": "0.1.0",
  "description": "Automatically sanitize and save Codex CLI conversation trajectories into .trajectories/.",
  "extensions": {
    "com.openai": {
      "hooks": "./hooks/hooks.json"
    }
  }
}
```

**根仓库 `.agents/plugins/marketplace.json`：**

```json
{
  "name": "open-the-closed",
  "plugins": [
    {
      "name": "open-the-closed",
      "source": "./plugins/codex",
      "description": "Capture and redact Codex CLI agent trajectories into .trajectories/."
    }
  ]
}
```

### 4.2 `hooks/hooks.json` 与挂载事件

```json
{
  "description": "open-the-closed Codex trajectory capture hooks",
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform codex --event SessionStart",
            "timeout": 5
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform codex --event Stop",
            "timeout": 10
          }
        ]
      }
    ],
    "SubagentStop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform codex --event SubagentStop",
            "timeout": 10
          }
        ]
      }
    ],
    "PreCompact": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform codex --event PreCompact",
            "timeout": 10
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "otc hook --platform codex --event SessionEnd",
            "timeout": 3
          }
        ]
      }
    ]
  }
}
```

> [!TIP]
> 在插件内需要定位随包资源时，可引用 `${CODEX_PLUGIN_ROOT}`。

### 4.3 Payload、Rollout 解析与降级兼容

**Stdin 关键字段（`snake_case`）**：
- `session_id`、`turn_id`、`transcript_path`（可能为 `null`，若为 `null` 则由水位线或扫描器回退匹配）、`cwd`、`hook_event_name`、`model`、`stop_hook_active`。

**原生 `rollout-*.jsonl` 解析（`~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`）**：
- 常见记录结构包含 `timestamp`、`type`（如 `session_meta`、`event_msg`、`response_item`）与 `payload`。
- 由于内部 rollout schema 可能随 Codex 版本演进，适配器采用**宽容解析（tolerant parsing）**：
  - 已知类型映射到标准 ATIF v2.0 Step / Action / Metrics。
  - 未知 `type` 或新增字段**不报错、不丢弃**，完整保留在逆域名扩展 `x.com.openai.codex_raw_event` 中（经脱敏引擎处理后）。

**旧版 / 未开启 Hooks 的兼容降级**：
- 方式 A：在 `~/.codex/config.toml` 配置 `notify` 调用 `otc hook --platform codex --event Notify`。
- 方式 B：通过 `otc sync --platform codex` 直接扫描 `~/.codex/sessions/`，依据每份 `rollout-*.jsonl` 首行 `session_meta.cwd` 匹配当前仓库根目录并补采。

---

## 5. 跨平台命令调用与单仓库多端分发

### 5.1 零 Shell 脚本依赖原则

- 所有平台的 `hooks.json` 统一直接调用 `otc hook --platform <name> --event <event>`，完全兼容 Windows `cmd /c` 与 Unix `sh -c`，不依赖 `bash`、`jq`、`python3` 或 `node`。
- 若开发者的 Hook 环境中 `PATH` 暂未包含 `otc`（例如 GUI 启动的 IDE 继承了精简 `PATH`），`otc install` 会提供选项写入已解析的 `otc` 绝对路径（或给出跨平台定位检查指引）；同时运行 `otc doctor` 可快速检测 `PATH` 问题。

### 5.2 单仓库共存布局

通过在同一个 `open-the-closed` 仓库中分离目录，各端 Marketplace 与插件规范互不干扰：
- Claude Code 读取 `.claude-plugin/marketplace.json` → 加载 `./plugins/claude-code/`。
- Antigravity 读取 `.agents/plugins.json`（或直接安装 `./plugins/antigravity/`）→ 加载根目录 `plugin.json` + `hooks.json`。
- Codex CLI 读取 `.agents/plugins/marketplace.json` → 加载 `./plugins/codex/`。
- OpenCode 插件位于 `./plugins/opencode/`（自动安装 OpenCode v2 目录插件至 `~/.config/opencode/plugins/open-the-closed/{package.json,server.js}` 或 `.opencode/plugins/open-the-closed/{package.json,server.js}`）。
- Pi (`pi-coding-agent`) 扩展位于 `./plugins/pi/`（自动安装至 `~/.pi/agent/extensions/open-the-closed.ts` 或 `.pi/extensions/open-the-closed.ts`）。
- Gemini CLI 扩展位于 `./plugins/gemini-cli/`（`gemini-extension.json` + `hooks/hooks.json`，或合并至 `settings.json`）。
- Cursor Hooks 位于 `./plugins/cursor/hooks.json`（合并至 `~/.cursor/hooks.json` 或 `.cursor/hooks.json`）。
- GitHub Copilot CLI Hooks 位于 `./plugins/copilot/hooks.json`（安装至 `~/.copilot/hooks/open-the-closed.json` 或 `.github/hooks/open-the-closed.json`）。

---

## 6. 扩展平台适配规范（OpenCode / Pi / Gemini CLI / Cursor / GitHub Copilot CLI）

| 平台 | 触发机制与事件 | 安装位置（User / Workspace） | 会话源与解析方式 | Stdout 契约 |
| :--- | :--- | :--- | :--- | :--- |
| **OpenCode** | OpenCode v2 插件（`server.js` `setup(ctx)` + `ctx.event.subscribe`）监听 `session.execution.succeeded`、`session.execution.failed`、`session.execution.interrupted`、`session.idle`、`session.compacted` | `~/.config/opencode/plugins/open-the-closed/{package.json,server.js}` / `.opencode/plugins/open-the-closed/{package.json,server.js}` | 通过 `opencode session export <id>` 导出 JSON 快照并内联传入 `transcript_snapshot`（同时兼容 v1 `info.role`+`parts[]` 与 v2 `type`+`content[]`/`text`）；补采优先调 `opencode session list --format json` | `{}` |
| **Pi (`pi-coding-agent`)** | TS 扩展监听 `agent_end`、`session_before_compact`、`session_shutdown` | `~/.pi/agent/extensions/open-the-closed.ts` / `.pi/extensions/open-the-closed.ts` | `~/.pi/agent/sessions/*/*.jsonl` 树状 JSONL（保留 `id` / `parentId` 于 `dev.pi.*` extension，配对 `toolCall` / `toolResult`） | `{}` |
| **Gemini CLI** | `settings.json` Hooks：`SessionStart`、`AfterAgent`、`PreCompress`、`SessionEnd` | `~/.gemini/settings.json` / `.gemini/settings.json` | `~/.gemini/tmp/*/chats/session-*.{json,jsonl}`（单体 `.json` 走 Snapshot 增量去重，支持 `thoughts[]`、`toolCalls[]`、`tokens`） | `AfterAgent`: `{"decision":"allow"}`；其他 `{}` |
| **Cursor** | `hooks.json`（`version: 1`）：`sessionStart`、`stop`、`subagentStop`、`preCompact`、`sessionEnd` | `~/.cursor/hooks.json` / `.cursor/hooks.json` | `~/.cursor/projects/*/agent-transcripts/*.jsonl` 与 `~/.cursor/chats/*/*.jsonl`（宽容解析并保留未知记录） | `{}` |
| **GitHub Copilot CLI** | 跨平台 `bash`/`powershell` Hooks：`sessionStart`、`agentStop`、`sessionEnd` | `~/.copilot/hooks/open-the-closed.json` / `.github/hooks/open-the-closed.json` | `~/.copilot/session-state/<id>/events.jsonl`（通过同目录 `workspace.yaml` 精准匹配仓库 `cwd`，配对 `tool.execution_start` / `tool.execution_complete`） | `{}` |

> **纯 Rust 零 C 依赖原则**：OpenCode V2 默认采用 SQLite（`opencode.db`）存储会话；`otc` 不引入 SQLite C 绑定，而是通过插件 SDK 与 `opencode session export` CLI 消费 JSON 快照（同时保留对旧版 JSON 存储目录的扫描回退）。
