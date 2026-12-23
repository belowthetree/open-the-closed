# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | [한국어](./README.ko.md) | [Español](./README.es.md) | [Français](./README.fr.md) | [Deutsch](./README.de.md) | **Português** | [Русский](./README.ru.md)

`open-the-closed` (`otc`) é uma suíte unificada de plugins para **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor** e **GitHub Copilot CLI**. Ela higieniza automaticamente trajetórias de conversas de programação com IA—incluindo raciocínio, chamadas de ferramentas, saídas, grafos de subagentes e contexto Git—e as salva em **ATIF v2.0** no diretório `.trajectories/` do repositório (ou em uma branch órfã `trajectories`), oferecendo dados de engenharia de software de alta qualidade e com licença clara para IA open source.

## Principais recursos

- **Auto-inicialização por padrão e redação em 4 camadas**: Inicializa automaticamente `.trajectories/` e captura em repositórios Git, com proteções completas de desativação (`"enabled": false` em `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1`, ou `auto_init: false` / `exclude_paths` / `include_paths` em `%APPDATA%\otc\config.json` ou `~/.config/otc/config.json`). Cada registro passa por bloqueio de arquivos sensíveis, regras regex de alta precisão, heurística de entropia de Shannon e anonimização de caminhos/IP/PII antes de ir para o disco.
- **Binário único em Rust + adaptadores leves**: Núcleo Rust sem dependências externas (LTO + strip) com latência de sincronização incremental abaixo de 50ms—ideal para os hooks síncronos do Antigravity e o timeout curto de `1–3s` do `SessionEnd` no Codex CLI.
- **Padrão aberto ATIF v2.0**: Armazena `trajectory.atif.jsonl` em streaming por padrão (`thinking` habilitado por padrão), com modo opcional `"both"` para arquivar `raw.jsonl` nativo higienizado.
- **Armazenamento Git sem conflitos e três fluxos**: Diretórios imutáveis por sessão evitam conflitos de merge. Suporta `working-tree` (padrão), `auto-stage` e `orphan-branch` (grava na branch `trajectories` usando Git plumbing puro sem sujar `main`).
- **Prevenção de recursão e PRs limpos**: `otc init` configura `linguist-generated=true` e adiciona `.trajectories/` ao `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore` e `.cursorignore` para impedir que agentes leiam novamente trajetórias antigas.

## Plataformas suportadas

| Plataforma | Diretório do plugin | Mecanismo de captura |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, `Stop` assíncrono, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | `hooks.json` na raiz (`SessionStart`, `PostToolUse` para `invoke_subagent`, `Stop`) + detecção de `transcript_full.jsonl` |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` de timeout curto (confie nos hooks em `/plugins`) |
| **OpenCode** | `plugins/opencode/` | Plugin ESM (`session.idle`, `session.execution.succeeded`, `session.compacted`) + exportação de snapshot |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | Extensão TS (`agent_end`, `session_before_compact`, `session_shutdown`) + parser JSONL em árvore |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + parser JSON/JSONL |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + parser JSONL |
| **GitHub Copilot CLI** | `plugins/copilot/` | Hooks multiplataforma `bash`/`powershell` (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` |

## Instalação

### Instalador em uma linha (recomendado, verificado por SHA-256)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Compilar do código-fonte

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# Ou compile localmente
cargo build --release --workspace
```

### Wrapper npm (zero dependências)

O wrapper npm sem dependências está em [npm/open-the-closed/](../../npm/open-the-closed/). Suporta `OTC_BINARY_PATH` e download automático da release correspondente no GitHub com verificação SHA-256 (após publicação no npm: `npm install -g open-the-closed`).

## Início rápido

```bash
# 1. Instalar hooks de forma idempotente nas três ferramentas (preserva hooks personalizados)
otc install --target all --scope user

# 2. Verificar instalação, CLIs e o aviso do Trust Gate do Codex
otc doctor

# 3. Habilitar a captura no seu repositório open source
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Visualizar ou instalar o hook Git pre-commit de auditoria
otc install --target all --scope workspace --git-hook --dry-run
```

## Referência da CLI

| Comando | Descrição |
| :--- | :--- |
| `otc init` | Inicializa `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` e arquivos de exclusão (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Mescla hooks de forma idempotente em Claude Code, Antigravity e Codex (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Remove apenas os hooks gerenciados pelo `otc`, preservando demais configurações e hooks |
| `otc hook` | Ponto de entrada unificado de hooks de ciclo de vida (sempre fail-open com stdout válido) |
| `otc sync` | Completa sessões do repositório atual a partir de logs locais (`--platform`, `--since 7d`) |
| `otc audit` | Verifica vazamento de segredos e conformidade com ATIF v2.0, `meta.json` e `DATASET.json` (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Re-higieniza trajetórias salvas usando as regras mais recentes (`--session <id>` ou `--all`) |
| `otc export` | Exporta para `hf-dataset` (`train.jsonl` + `sessions.jsonl`) ou layout `harbor` (`--filter-success`) |
| `otc status` / `doctor` | Mostra o status da captura ou diagnostica binários, CLIs, requisitos de confiança e ignore files |
| `otc pause` / `resume` | Pausa ou retoma temporariamente a captura no repositório atual (ou defina `OTC_DISABLE=1`) |

## Modelo de auditoria CI

Copie [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) para `.github/workflows/otc-audit.yml` no seu repositório para executar auditorias rigorosas e enviar relatórios SARIF em todo PR que altere `.trajectories/**`.

## Documentação e schemas

> Os documentos detalhados de arquitetura em `docs/` estão atualmente escritos em chinês.

- Índice da documentação: [docs/README.md](../README.md)
- Arquitetura e roadmap: [docs/architecture.md](../architecture.md)
- Especificação dos adaptadores: [docs/platform-adapters.md](../platform-adapters.md)
- Formato de dados (ATIF v2.0) e Git: [docs/data-format-and-storage.md](../data-format-and-storage.md)
- Segurança, privacidade e conformidade: [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- Schemas JSON: [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- Guia de contribuição: [CONTRIBUTING.md](../../CONTRIBUTING.md)

## Licença

MIT — veja [LICENSE](../../LICENSE).
