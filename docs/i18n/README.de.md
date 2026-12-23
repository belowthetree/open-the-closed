# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | [한국어](./README.ko.md) | [Español](./README.es.md) | [Français](./README.fr.md) | **Deutsch** | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed` (`otc`) ist eine einheitliche Plugin-Suite für **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor** und **GitHub Copilot CLI**. Sie bereinigt KI-Coding-Gesprächsverläufe—inklusive Reasoning-Traces, Tool-Aufrufen, Tool-Ausgaben, Subagenten-Graphen und Git-Kontext—automatisch und speichert sie im **ATIF-v2.0**-Format im Verzeichnis `.trajectories/` des Repositorys (oder in einem isolierten `trajectories`-Orphan-Branch), um hochwertige und sauber lizenzierte Agenten-Trajektorien für Open-Source-KI bereitzustellen.

## Hauptfunktionen

- **Standardmäßige Auto-Initialisierung & 4-stufige Bereinigung**: Initialisiert `.trajectories/` automatisch in Git-Repositorys und startet die Erfassung, mit vollständigen Opt-out-Schutzmechanismen (`"enabled": false` in `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1` oder `auto_init: false` / `exclude_paths` / `include_paths` in `%APPDATA%\otc\config.json` bzw. `~/.config/otc/config.json`). Vor dem Schreiben durchläuft jeder Datensatz Schutz vor sensiblen Dateien, präzise Regex-Regeln, Shannon-Entropie-Heuristiken sowie Pfad-/IP-/PII-Anonymisierung.
- **Einzelnes Rust-Binary + schlanke Adapter**: Abhängigkeitsfreier Rust-Kern (LTO + strip) mit inkrementeller Synchronisierung unter 50ms—ausgelegt auf Antigravitys synchrone Hooks und das kurze `1–3s`-Timeout von `SessionEnd` in Codex CLI.
- **Offener Standard ATIF v2.0**: Speichert standardmäßig nur gestreamtes `trajectory.atif.jsonl` (`thinking` standardmäßig aktiviert); mit `"both"` lässt sich zusätzlich bereinigtes natives `raw.jsonl` archivieren.
- **Konfliktfreie Git-Speicherung & drei Workflows**: Unveränderliche Verzeichnisse pro Sitzung verhindern Merge-Konflikte. Unterstützt `working-tree` (Standard), `auto-stage` und `orphan-branch` (schreibt per Git-Plumbing in den Branch `trajectories`, ohne `main` zu verschmutzen).
- **Schutz vor Rekursion & saubere PRs**: `otc init` setzt `linguist-generated=true` und ergänzt `.trajectories/` in `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore` und `.cursorignore`, damit Agenten keine alten Verläufe erneut einlesen.

## Unterstützte Plattformen

| Plattform | Plugin-Verzeichnis | Erfassungsmechanismus |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, asynchrones `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | Root-`hooks.json` (`SessionStart`, `PostToolUse` für `invoke_subagent`, `Stop`) + `transcript_full.jsonl`-Erkennung |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` mit kurzem Timeout (Hooks in `/plugins` vertrauen) |
| **OpenCode** | `plugins/opencode/` | ESM-Plugin (`session.idle`, `session.execution.succeeded`, `session.compacted`) + Snapshot-Export |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | TS-Erweiterung (`agent_end`, `session_before_compact`, `session_shutdown`) + Baum-JSONL-Parser |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + JSON/JSONL-Parser |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + JSONL-Parser |
| **GitHub Copilot CLI** | `plugins/copilot/` | Plattformübergreifende `bash`/`powershell`-Hooks (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` |

## Installation

### Einzeiler-Installer (empfohlen, SHA-256-geprüft)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Aus dem Quellcode bauen

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# Oder lokal kompilieren
cargo build --release --workspace
```

### npm-Wrapper (ohne Abhängigkeiten)

Der abhängigkeitsfreie npm-Wrapper liegt unter [npm/open-the-closed/](../../npm/open-the-closed/). Er unterstützt `OTC_BINARY_PATH` sowie den automatischen SHA-256-geprüften Download des passenden GitHub-Release-Archivs (nach Veröffentlichung auf npm: `npm install -g open-the-closed`).

## Schnellstart

```bash
# 1. Hooks idempotent für alle drei Tools installieren (bestehende Hooks bleiben erhalten)
otc install --target all --scope user

# 2. Installation, CLIs und Codex-Trust-Gate-Hinweis prüfen
otc doctor

# 3. Erfassung im Open-Source-Repository aktivieren
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Git-pre-commit-Audit-Hook testen oder installieren
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI-Referenz

| Befehl | Beschreibung |
| :--- | :--- |
| `otc init` | Initialisiert `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` und Such-Ausschlussdateien (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Führt Hooks idempotent in Claude Code, Antigravity und Codex zusammen (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Entfernt nur von `otc` verwaltete Hook-Einträge und erhält alle übrigen Einstellungen |
| `otc hook` | Einheitlicher Lifecycle-Hook-Einstiegspunkt (immer fail-open mit gültigem stdout) |
| `otc sync` | Synchronisiert fehlende Sitzungen dieses Repositorys aus lokalen Logs nach (`--platform`, `--since 7d`) |
| `otc audit` | Prüft auf geleakte Secrets sowie ATIF-v2.0-, `meta.json`- und `DATASET.json`-Konformität (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Bereinigt gespeicherte Verläufe nachträglich mit den neuesten Regeln (`--session <id>` oder `--all`) |
| `otc export` | Exportiert nach `hf-dataset` (`train.jsonl` + `sessions.jsonl`) oder `harbor` (`--filter-success`) |
| `otc status` / `doctor` | Zeigt den Erfassungsstatus oder diagnostiziert Binaries, CLIs, Vertrauensanforderungen und Ignore-Dateien |
| `otc pause` / `resume` | Pausiert oder setzt die Erfassung für das aktuelle Repository fort (oder `OTC_DISABLE=1` setzen) |

## CI-Audit-Vorlage

Kopiere [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) nach `.github/workflows/otc-audit.yml`, um bei jedem PR mit Änderungen an `.trajectories/**` strenge Audits und SARIF-Uploads auszuführen.

## Dokumentation & Schemas

> Die ausführlichen Architektur- und Design-Dokumente in `docs/` sind derzeit auf Chinesisch verfasst.

- Dokumentationsindex: [docs/README.md](../README.md)
- Architektur & Roadmap: [docs/architecture.md](../architecture.md)
- Plattform-Adapter-Spezifikation: [docs/platform-adapters.md](../platform-adapters.md)
- Datenformat (ATIF v2.0) & Git-Speicherung: [docs/data-format-and-storage.md](../data-format-and-storage.md)
- Sicherheit, Datenschutz & Compliance: [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- JSON-Schemas: [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- Mitwirken: [CONTRIBUTING.md](../../CONTRIBUTING.md)

## Lizenz

MIT — siehe [LICENSE](../../LICENSE).
