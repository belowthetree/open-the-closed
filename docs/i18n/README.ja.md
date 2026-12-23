# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | **日本語** | [한국어](./README.ko.md) | [Español](./README.es.md) | [Français](./README.fr.md) | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed`（略称 `otc`）は、**Claude Code**、**Google Antigravity**、**OpenAI Codex CLI**、**OpenCode**、**Pi（`pi-coding-agent`）**、**Gemini CLI**、**Cursor**、**GitHub Copilot CLI** 向けの統合プラグインスイートです。推論トレース、ツール呼び出し、ツール出力、サブエージェントの関連グラフ、Git コンテキストを含む AI コーディングの会話軌跡を自動でサニタイズし、**ATIF v2.0** 形式でリポジトリの `.trajectories/` ディレクトリ（または独立した `trajectories` オーファンブランチ）へ保存します。これにより、オープンソース AI 向けに高品質で適切にライセンスされた実務ソフトウェア開発の軌跡データを提供します。

## 主な特徴

- **既定で自動有効化と 4 層サニタイズ**: Git リポジトリで `.trajectories/` を自動初期化して記録を開始します。オプトアウト/除外手段も完備（`.trajectories/config.json` の `"enabled": false`、`otc pause`、`OTC_DISABLE=1`、および `%APPDATA%\otc\config.json` / `~/.config/otc/config.json` の `auto_init: false`・`exclude_paths`・`include_paths`）。書き込み前に機密ファイル遮断、高精度正規表現、シャノンエントロピー検出、パス/IP/PII の匿名化を順に適用します。
- **単一 Rust バイナリ + 薄型ネイティブアダプター**: 外部依存ゼロの Rust コア（LTO + strip）により、50ms 未満の差分同期レイテンシを実現し、Antigravity の同期フックや Codex CLI の `1–3秒` という短い `SessionEnd` タイムアウトに対応します。
- **オープン標準 ATIF v2.0**: 既定でストリーミング形式の `trajectory.atif.jsonl` のみを保存し（`thinking` は既定で保持）、`"both"` モードでサニタイズ済みのネイティブ `raw.jsonl` も併用保存できます。
- **コンフリクトフリーな Git 保存と 3 種のワークフロー**: セッションごとの不変ディレクトリ構成でマージ競合を回避します。`working-tree`（既定）、`auto-stage`、`orphan-branch`（純粋な Git plumbing で `trajectories` ブランチへ書き込み、`main` を汚さない）をサポートします。
- **再帰取り込み防止と PR 配慮**: `otc init` は `linguist-generated=true` を自動設定し、`.claudeignore`・`.codexignore`・`.geminiignore`・`.rgignore`・`.cursorignore` に `.trajectories/` を追記して過去ログの再取り込みを防ぎます。

## 対応プラットフォーム

| プラットフォーム | プラグインディレクトリ | 取得メカニズム |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`、非同期 `Stop`、`SubagentStop`、`PreCompact`、`SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | ルート `hooks.json`（`SessionStart`、`invoke_subagent` 対象の `PostToolUse`、`Stop`）+ `transcript_full.jsonl` 自動検出 |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`、`Stop`、`SubagentStop`、`PreCompact`、短タイムアウト `SessionEnd`（`/plugins` でフックを Trust してください） |
| **OpenCode** | `plugins/opencode/` | ESM プラグイン（`session.idle`、`session.execution.succeeded`、`session.compacted`）+ スナップショット出力 |
| **Pi（`pi-coding-agent`）** | `plugins/pi/` | TS 拡張（`agent_end`、`session_before_compact`、`session_shutdown`）+ ツリー JSONL 解析 |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`、`AfterAgent`、`PreCompress`、`SessionEnd` + JSON/JSONL 解析 |
| **Cursor** | `plugins/cursor/` | `hooks.json`（`sessionStart`、`stop`、`subagentStop`、`preCompact`、`sessionEnd`）+ JSONL 解析 |
| **GitHub Copilot CLI** | `plugins/copilot/` | クロスプラットフォーム `bash`/`powershell` フック（`sessionStart`、`agentStop`、`sessionEnd`）+ `events.jsonl` 解析 |

## インストール

### ワンラインインストーラー（推奨・SHA-256 検証付き）

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / ソースからビルド

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# またはローカルビルド
cargo build --release --workspace
```

### npm ラッパー（依存パッケージゼロ）

ゼロ依存の npm ラッパーは [npm/open-the-closed/](../../npm/open-the-closed/) にあります。`OTC_BINARY_PATH` によるバイナリ指定や、SHA-256 検証付きの GitHub Release 自動ダウンロードに対応しています（npm レジストリ公開後は `npm install -g open-the-closed` で導入可能です）。

## クイックスタート

```bash
# 1. 3 つのツールすべてにフックを冪等インストール（既存のカスタムフックを保持）
otc install --target all --scope user

# 2. インストール状態、CLI、Codex Trust Gate の注意を確認
otc doctor

# 3. 対象のオープンソースリポジトリで取得を有効化
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Git pre-commit 監査フックのプレビューまたはインストール
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI リファレンス

| コマンド | 説明 |
| :--- | :--- |
| `otc init` | `.trajectories/`、`DATASET.json`、`README.md`、`.gitattributes`、検索除外ファイルを初期化（`--license`、`--mode atif\|both\|raw`、`--workflow working-tree\|auto-stage\|orphan-branch`） |
| `otc install` | Claude Code / Antigravity / Codex 設定へフックを冪等マージ（`--target`、`--scope`、`--absolute-bin`、`--print-only`、`--git-hook`、`--dry-run`） |
| `otc uninstall` | 既存設定やカスタムフックを残したまま、`otc` が管理するフックのみを削除 |
| `otc hook` | ホストツールから呼ばれる統合ライフサイクルフック入口（常に fail-open で正規の stdout を出力） |
| `otc sync` | ローカルログからこのリポジトリに属するセッションを補完取得（`--platform`、`--since 7d`） |
| `otc audit` | 機密情報漏洩、ATIF v2.0 妥当性、`meta.json`/`DATASET.json` 準拠を検査（`--staged`、`--strict`、`--format text\|json\|sarif`） |
| `otc redact` | 最新ルールで保存済み軌跡を再サニタイズ（`--session <id>` または `--all`） |
| `otc export` | `hf-dataset`（`train.jsonl` + `sessions.jsonl`）または `harbor` 形式へエクスポート（`--filter-success`） |
| `otc status` / `doctor` | リポジトリの取得状況確認やバイナリ・CLI・Trust 要件・除外ファイルの診断 |
| `otc pause` / `resume` | リポジトリの取得を一時停止・再開（`OTC_DISABLE=1` でも無効化可能） |

## CI 監査テンプレート

[templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) をリポジトリの `.github/workflows/otc-audit.yml` にコピーすると、`.trajectories/**` を変更するすべての PR で厳格監査と SARIF レポートアップロードを実行できます。

## ドキュメントとスキーマ

> `docs/` 配下の詳細設計ドキュメントは現在中国語で記載されています。

- 設計ドキュメント一覧：[docs/README.md](../README.md)
- アーキテクチャとロードマップ：[docs/architecture.md](../architecture.md)
- プラットフォームアダプター仕様：[docs/platform-adapters.md](../platform-adapters.md)
- データ形式（ATIF v2.0）と Git 保存：[docs/data-format-and-storage.md](../data-format-and-storage.md)
- セキュリティ・プライバシー・コンプライアンス：[docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- JSON スキーマ：[config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- コントリビュートガイド：[CONTRIBUTING.md](../../CONTRIBUTING.md)

## ライセンス

MIT — [LICENSE](../../LICENSE) を参照してください。
