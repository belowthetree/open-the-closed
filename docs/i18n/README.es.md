# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | [한국어](./README.ko.md) | **Español** | [Français](./README.fr.md) | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed` (`otc`) es un conjunto unificado de plugins para **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor** y **GitHub Copilot CLI**. Desinfecta automáticamente las trayectorias de conversación de programación con IA—incluyendo trazas de razonamiento, llamadas a herramientas, resultados, grafos de subagentes y contexto Git—y las guarda en formato **ATIF v2.0** dentro del directorio `.trajectories/` del repositorio (o en una rama huérfana `trajectories`), ofreciendo datos de alta calidad y con licencia clara para la IA de código abierto.

## Características principales

- **Auto-inicialización por defecto y redacción en 4 capas**: Inicializa automáticamente `.trajectories/` y captura en repositorios Git, con mecanismos completos de exclusión (`"enabled": false` en `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1`, o `auto_init: false` / `exclude_paths` / `include_paths` en `%APPDATA%\otc\config.json` o `~/.config/otc/config.json`). Cada registro pasa por bloqueo de archivos sensibles, expresiones regulares de alta precisión, heurística de entropía de Shannon y anonimización de rutas/IP/PII antes de escribirse en disco.
- **Binario único en Rust + adaptadores ligeros**: Núcleo en Rust sin dependencias externas (LTO + strip) con latencia de sincronización incremental inferior a 50ms, pensado para los hooks síncronos de Antigravity y el tiempo límite corto de `1–3s` de `SessionEnd` en Codex CLI.
- **Estándar abierto ATIF v2.0**: Almacena `trajectory.atif.jsonl` en streaming por defecto (manteniendo `thinking` habilitado por defecto), con modo opcional `"both"` para conservar `raw.jsonl` nativo ya desinfectado.
- **Almacenamiento Git sin conflictos y tres flujos**: Los directorios inmutables por sesión evitan conflictos de fusión. Admite `working-tree` (por defecto), `auto-stage` y `orphan-branch` (escribe en la rama `trajectories` mediante Git plumbing puro sin ensuciar `main`).
- **Prevención de recursión e higiene de PR**: `otc init` configura `linguist-generated=true` y añade `.trajectories/` a `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore` y `.cursorignore` para evitar que los agentes reingieran trayectorias antiguas.

## Plataformas compatibles

| Plataforma | Directorio del plugin | Mecanismo de captura |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, `Stop` asíncrono, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | `hooks.json` en la raíz (`SessionStart`, `PostToolUse` para `invoke_subagent`, `Stop`) + detección de `transcript_full.jsonl` |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` con timeout corto (recuerda confiar en los hooks en `/plugins`) |
| **OpenCode** | `plugins/opencode/` | Plugin ESM (`session.idle`, `session.execution.succeeded`, `session.compacted`) + exportación de instantáneas |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | Extensión TS (`agent_end`, `session_before_compact`, `session_shutdown`) + JSONL en árbol |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + analizador JSON/JSONL |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + analizador JSONL |
| **GitHub Copilot CLI** | `plugins/copilot/` | Hooks multiplataforma `bash`/`powershell` (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` |

## Instalación

### Instalador en una línea (recomendado, verificado con SHA-256)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Compilar desde el código fuente

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# O compilar localmente
cargo build --release --workspace
```

### Paquete npm envoltorio (sin dependencias)

El envoltorio de npm sin dependencias está en [npm/open-the-closed/](../../npm/open-the-closed/). Permite sobrescribir el binario con `OTC_BINARY_PATH` o descargar automáticamente la versión correspondiente de GitHub Releases verificando SHA-256 (una vez publicado en npm: `npm install -g open-the-closed`).

## Inicio rápido

```bash
# 1. Instalar hooks de forma idempotente para las tres herramientas (conserva hooks previos)
otc install --target all --scope user

# 2. Verificar instalación, CLI y recordatorio de Trust Gate en Codex
otc doctor

# 3. Activar la captura en tu repositorio de código abierto
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Previsualizar o instalar el hook Git pre-commit de auditoría
otc install --target all --scope workspace --git-hook --dry-run
```

## Referencia de la CLI

| Comando | Descripción |
| :--- | :--- |
| `otc init` | Inicializa `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` y archivos de exclusión (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Combina hooks de forma idempotente en Claude Code, Antigravity y Codex (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Elimina solo los hooks gestionados por `otc`, preservando el resto de la configuración |
| `otc hook` | Punto de entrada unificado para hooks de ciclo de vida (siempre fail-open con salida stdout válida) |
| `otc sync` | Recupera sesiones del repositorio actual desde logs locales (`--platform`, `--since 7d`) |
| `otc audit` | Busca secretos filtrados y valida ATIF v2.0, `meta.json` y `DATASET.json` (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Vuelve a desinfectar trayectorias guardadas con las reglas más recientes (`--session <id>` o `--all`) |
| `otc export` | Exporta al formato `hf-dataset` (`train.jsonl` + `sessions.jsonl`) o `harbor` (`--filter-success`) |
| `otc status` / `doctor` | Muestra el estado de captura o diagnostica binarios, CLIs, confianza y archivos de exclusión |
| `otc pause` / `resume` | Pausa o reanuda temporalmente la captura en el repositorio actual (o define `OTC_DISABLE=1`) |

## Plantilla de auditoría CI

Copia [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) a `.github/workflows/otc-audit.yml` en tu repositorio para ejecutar auditorías estrictas y subir informes SARIF en cada PR que modifique `.trajectories/**`.

## Documentación y esquemas

> Los documentos detallados de diseño en `docs/` están redactados actualmente en chino.

- Índice de documentación: [docs/README.md](../README.md)
- Arquitectura y hoja de ruta: [docs/architecture.md](../architecture.md)
- Especificación de adaptadores: [docs/platform-adapters.md](../platform-adapters.md)
- Formato de datos (ATIF v2.0) y Git: [docs/data-format-and-storage.md](../data-format-and-storage.md)
- Seguridad, privacidad y cumplimiento: [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- Esquemas JSON: [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- Guía de contribución: [CONTRIBUTING.md](../../CONTRIBUTING.md)

## Licencia

MIT — consulta [LICENSE](../../LICENSE).
