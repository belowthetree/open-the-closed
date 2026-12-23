# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)

**English** | [简体中文](./docs/i18n/README.zh-CN.md) | [日本語](./docs/i18n/README.ja.md) | [한국어](./docs/i18n/README.ko.md) | [Español](./docs/i18n/README.es.md) | [Français](./docs/i18n/README.fr.md) | [Deutsch](./docs/i18n/README.de.md) | [Português](./docs/i18n/README.pt-BR.md) | [Русский](./docs/i18n/README.ru.md)

`open-the-closed` (`otc`) is a unified plugin suite for **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor**, and **GitHub Copilot CLI**. It automatically sanitizes AI coding conversation trajectories—including reasoning traces, tool calls, tool outputs, subagent graphs, and Git context—and saves them as **ATIF v2.0** inside the repository's `.trajectories/` directory (or an isolated `trajectories` orphan branch), providing high-quality, properly licensed software engineering agent trajectories for open-source AI.

## Key Features

- **Auto-Init by Default & Four-Layer Redaction**: Automatically initializes `.trajectories/` and captures inside Git repositories, with full opt-out guardrails (`"enabled": false` in `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1`, or `auto_init: false` / `exclude_paths` / `include_paths` in `%APPDATA%\otc\config.json` or `~/.config/otc/config.json`). Every record passes through sensitive-file blocking, high-precision regex rules, Shannon-entropy heuristics, and path/IP/PII anonymization before touching disk.
- **Single Rust Binary + Thin Native Adapters**: Zero-dependency Rust core (LTO + strip) with sub-50ms incremental sync latency—designed for Antigravity's synchronous hooks and Codex CLI's `1–3s` `SessionEnd` timeout.
- **Open Standard ATIF v2.0**: Stores streaming `trajectory.atif.jsonl` by default (keeping `thinking` enabled by default), with optional `"both"` mode to archive redacted native `raw.jsonl`.
- **Conflict-Free Git Storage & Three Workflows**: Per-session immutable directories avoid merge conflicts. Supports `working-tree` (default), `auto-stage`, and `orphan-branch` (writes to a `trajectories` branch via pure Git plumbing without dirtying `main`).
- **Anti-Recursion & PR Hygiene**: `otc init` automatically configures `linguist-generated=true` and appends `.trajectories/` to `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore`, and `.cursorignore` to prevent agents from re-ingesting old trajectories.

## Supported Platforms

| Platform | Plugin Directory | Capture Mechanism |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, async `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | Root `hooks.json` (`SessionStart`, `PostToolUse` for `invoke_subagent`, `Stop`) + `transcript_full.jsonl` discovery |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, short-timeout `SessionEnd` (remember to Trust hooks in `/plugins`) |
| **OpenCode** | `plugins/opencode/` | ESM plugin (`session.idle`, `session.execution.succeeded`, `session.compacted`) + snapshot export |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | TS extension (`agent_end`, `session_before_compact`, `session_shutdown`) + tree JSONL parser |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + JSON/JSONL transcript parser |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + JSONL parser |
| **GitHub Copilot CLI** | `plugins/copilot/` | Cross-platform `bash`/`powershell` hooks (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` parser |

## Installation

### One-Line Installer (Recommended, SHA-256 Verified)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Build from Source

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# Or build locally
cargo build --release --workspace
```

### npm Wrapper (Zero Dependencies)

The zero-dependency npm wrapper lives in [npm/open-the-closed/](./npm/open-the-closed/). It supports overriding the binary via `OTC_BINARY_PATH` or fetching the matching GitHub Release archive with SHA-256 verification (once published to the npm registry, install with `npm install -g open-the-closed`).

## Quick Start

```bash
# 1. Idempotently install hooks for all three tools (preserves existing custom hooks)
otc install --target all --scope user

# 2. Verify installation, CLI availability, and Codex Trust Gate reminder
otc doctor

# 3. Opt in your open-source repository
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Preview or install the Git pre-commit secret & schema audit hook
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI Reference

| Command | Description |
| :--- | :--- |
| `otc init` | Initialize `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes`, and search ignore files (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Idempotently merge hook entries into Claude Code, Antigravity, and Codex configs (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Remove only `otc`-managed hook entries while preserving all existing settings and custom hooks |
| `otc hook` | Unified lifecycle hook entrypoint invoked by host tools (always fails open with valid protocol stdout) |
| `otc sync` | Backfill sessions belonging to the current repository from local logs (`--platform`, `--since 7d`) |
| `otc audit` | Scan for leaked secrets, ATIF v2.0 validity, and `meta.json`/`DATASET.json` compliance (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Retroactively re-redact saved trajectories using the latest rules (`--session <id>` or `--all`) |
| `otc export` | Export trajectories to `hf-dataset` (`train.jsonl` + `sessions.jsonl`) or `harbor` layout (`--filter-success`) |
| `otc status` / `doctor` | Inspect repository capture status or diagnose binaries, CLIs, trust requirements, and ignore files |
| `otc pause` / `resume` | Temporarily pause or resume capture for the current repository (or set `OTC_DISABLE=1`) |

## CI Audit Template

Copy [templates/github-actions/otc-audit.yml](./templates/github-actions/otc-audit.yml) into your open-source repository's `.github/workflows/otc-audit.yml` to run strict audits and upload SARIF reports on every PR touching `.trajectories/**`.

## Documentation & Schemas

> Detailed architecture design documents under `docs/` are currently written in Chinese.

- Design docs index: [docs/README.md](./docs/README.md)
- Architecture & roadmap: [docs/architecture.md](./docs/architecture.md)
- Platform adapters specification: [docs/platform-adapters.md](./docs/platform-adapters.md)
- Data format (ATIF v2.0) & Git storage: [docs/data-format-and-storage.md](./docs/data-format-and-storage.md)
- Security, privacy & compliance: [docs/security-privacy-and-compliance.md](./docs/security-privacy-and-compliance.md)
- JSON Schemas: [config.schema.json](./schemas/config.schema.json) · [meta.schema.json](./schemas/meta.schema.json) · [dataset.schema.json](./schemas/dataset.schema.json)
- Contributing guide: [CONTRIBUTING.md](./CONTRIBUTING.md)

## License

MIT — see [LICENSE](./LICENSE).
