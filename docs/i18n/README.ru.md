# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | [한국어](./README.ko.md) | [Español](./README.es.md) | [Français](./README.fr.md) | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | **Русский**

`open-the-closed` (`otc`) — единый набор плагинов для **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor** и **GitHub Copilot CLI**. Он автоматически очищает траектории диалогов с ИИ-агентами — включая рассуждения, вызовы инструментов, их результаты, графы субагентов и контекст Git — и сохраняет их в формате **ATIF v2.0** в каталоге `.trajectories/` репозитория (или в изолированной orphan-ветке `trajectories`), предоставляя качественные и юридически чистые данные для открытого ИИ.

## Ключевые возможности

- **Автоинициализация по умолчанию и 4-уровневая очистка**: Автоматически инициализирует `.trajectories/` и запускает сбор в Git-репозиториях, сохраняя полные механизмы отключения (`"enabled": false` в `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1`, либо `auto_init: false` / `exclude_paths` / `include_paths` в `%APPDATA%\otc\config.json` или `~/.config/otc/config.json`). Каждая запись перед записью на диск проходит блокировку чувствительных файлов, точные regex-правила, эвристику энтропии Шеннона и анонимизацию путей/IP/PII.
- **Один бинарник Rust + тонкие адаптеры**: Ядро на Rust без внешних зависимостей (LTO + strip) с инкрементальной синхронизацией быстрее 50 мс — рассчитано на синхронные хуки Antigravity и короткий таймаут `1–3 с` для `SessionEnd` в Codex CLI.
- **Открытый стандарт ATIF v2.0**: По умолчанию сохраняется только потоковый `trajectory.atif.jsonl` (с сохранённым `thinking`); режим `"both"` позволяет дополнительно архивировать очищенный нативный `raw.jsonl`.
- **Хранение в Git без конфликтов и три рабочих процесса**: Неизменяемые каталоги на каждую сессию исключают конфликты слияния. Поддерживаются `working-tree` (по умолчанию), `auto-stage` и `orphan-branch` (запись в ветку `trajectories` через чистый Git plumbing без загрязнения `main`).
- **Защита от рекурсии и аккуратные PR**: `otc init` задаёт `linguist-generated=true` и добавляет `.trajectories/` в `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore` и `.cursorignore`, чтобы агенты не перечитывали старые траектории.

## Поддерживаемые платформы

| Платформа | Каталог плагина | Механизм захвата |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, асинхронный `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | Корневой `hooks.json` (`SessionStart`, `PostToolUse` для `invoke_subagent`, `Stop`) + обнаружение `transcript_full.jsonl` |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` с коротким таймаутом (подтвердите доверие хукам в `/plugins`) |
| **OpenCode** | `plugins/opencode/` | ESM-плагин (`session.idle`, `session.execution.succeeded`, `session.compacted`) + экспорт снимков |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | TS-расширение (`agent_end`, `session_before_compact`, `session_shutdown`) + парсер древовидного JSONL |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + парсер JSON/JSONL |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + парсер JSONL |
| **GitHub Copilot CLI** | `plugins/copilot/` | Кроссплатформенные хуки `bash`/`powershell` (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` |

## Установка

### Установщик в одну строку (рекомендуется, проверка SHA-256)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Сборка из исходников

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# Или локальная сборка
cargo build --release --workspace
```

### Обёртка npm (без зависимостей)

Обёртка npm без сторонних зависимостей находится в [npm/open-the-closed/](../../npm/open-the-closed/). Поддерживает `OTC_BINARY_PATH` и автоматическую загрузку архива GitHub Release с проверкой SHA-256 (после публикации в npm: `npm install -g open-the-closed`).

## Быстрый старт

```bash
# 1. Идемпотентно установить хуки для всех трёх инструментов (сохраняет существующие хуки)
otc install --target all --scope user

# 2. Проверить установку, доступность CLI и напоминание о Codex Trust Gate
otc doctor

# 3. Включить сбор в вашем open-source репозитории
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Предпросмотр или установка Git pre-commit хука аудита
otc install --target all --scope workspace --git-hook --dry-run
```

## Справочник CLI

| Команда | Описание |
| :--- | :--- |
| `otc init` | Инициализирует `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` и файлы исключений (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Идемпотентно добавляет хуки в конфигурации Claude Code, Antigravity и Codex (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Удаляет только хуки, управляемые `otc`, сохраняя остальные настройки и пользовательские хуки |
| `otc hook` | Единая точка входа для хуков жизненного цикла (всегда fail-open с валидным stdout) |
| `otc sync` | Догружает сессии текущего репозитория из локальных журналов (`--platform`, `--since 7d`) |
| `otc audit` | Ищет утечки секретов и проверяет ATIF v2.0, `meta.json` и `DATASET.json` (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Повторно очищает сохранённые траектории по актуальным правилам (`--session <id>` или `--all`) |
| `otc export` | Экспортирует в формат `hf-dataset` (`train.jsonl` + `sessions.jsonl`) или `harbor` (`--filter-success`) |
| `otc status` / `doctor` | Показывает статус сбора или диагностирует бинарники, CLI, доверие и файлы исключений |
| `otc pause` / `resume` | Временно приостанавливает или возобновляет сбор для репозитория (или задайте `OTC_DISABLE=1`) |

## Шаблон аудита CI

Скопируйте [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) в `.github/workflows/otc-audit.yml` вашего репозитория для строгого аудита и загрузки отчётов SARIF в каждом PR с изменениями в `.trajectories/**`.

## Документация и схемы

> Подробная проектная документация в каталоге `docs/` в настоящее время написана на китайском языке.

- Оглавление документации: [docs/README.md](../README.md)
- Архитектура и дорожная карта: [docs/architecture.md](../architecture.md)
- Спецификация адаптеров платформ: [docs/platform-adapters.md](../platform-adapters.md)
- Формат данных (ATIF v2.0) и Git: [docs/data-format-and-storage.md](../data-format-and-storage.md)
- Безопасность, приватность и соответствие: [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- JSON-схемы: [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- Руководство участника: [CONTRIBUTING.md](../../CONTRIBUTING.md)

## Лицензия

MIT — см. [LICENSE](../../LICENSE).
