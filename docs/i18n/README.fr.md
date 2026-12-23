# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | [한국어](./README.ko.md) | [Español](./README.es.md) | **Français** | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed` (`otc`) est une suite de plugins unifiée pour **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi (`pi-coding-agent`)**, **Gemini CLI**, **Cursor** et **GitHub Copilot CLI**. Elle nettoie automatiquement les trajectoires de conversation de codage IA—traces de raisonnement, appels d’outils, sorties, graphes de sous-agents et contexte Git—et les enregistre au format **ATIF v2.0** dans le répertoire `.trajectories/` du dépôt (ou dans une branche orpheline `trajectories`), fournissant ainsi des données d’agents de haute qualité et clairement licenciées pour l’IA open source.

## Fonctionnalités clés

- **Auto-initialisation par défaut et masquage en 4 couches** : Initialise automatiquement `.trajectories/` et enregistre dans les dépôts Git, avec des garde-fous complets (`"enabled": false` dans `.trajectories/config.json`, `otc pause`, `OTC_DISABLE=1`, ou `auto_init: false` / `exclude_paths` / `include_paths` dans `%APPDATA%\otc\config.json` ou `~/.config/otc/config.json`). Chaque enregistrement passe par le blocage de fichiers sensibles, des règles regex de haute précision, une heuristique d’entropie de Shannon et l’anonymisation des chemins/IP/PII avant toute écriture sur disque.
- **Binaire Rust unique + adaptateurs natifs légers** : Cœur Rust sans dépendances externes (LTO + strip) offrant une synchronisation incrémentale inférieure à 50ms, adaptée aux hooks synchrones d’Antigravity et au délai court de `1–3s` de `SessionEnd` dans Codex CLI.
- **Standard ouvert ATIF v2.0** : Enregistre par défaut `trajectory.atif.jsonl` en streaming (`thinking` activé par défaut), avec un mode optionnel `"both"` pour archiver `raw.jsonl` natif nettoyé.
- **Stockage Git sans conflit et trois workflows** : Des répertoires immuables par session évitent les conflits de fusion. Prend en charge `working-tree` (par défaut), `auto-stage` et `orphan-branch` (écrit sur la branche `trajectories` via Git plumbing pur sans salir `main`).
- **Anti-récursion et hygiène des PR** : `otc init` configure `linguist-generated=true` et ajoute `.trajectories/` dans `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore` et `.cursorignore` pour empêcher les agents de réingérer d’anciennes trajectoires.

## Plateformes prises en charge

| Plateforme | Répertoire du plugin | Mécanisme de capture |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, `Stop` asynchrone, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | `hooks.json` à la racine (`SessionStart`, `PostToolUse` pour `invoke_subagent`, `Stop`) + détection de `transcript_full.jsonl` |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` à délai court (pensez à approuver les hooks dans `/plugins`) |
| **OpenCode** | `plugins/opencode/` | Plugin ESM (`session.idle`, `session.execution.succeeded`, `session.compacted`) + export d’instantanés |
| **Pi (`pi-coding-agent`)** | `plugins/pi/` | Extension TS (`agent_end`, `session_before_compact`, `session_shutdown`) + parseur JSONL en arbre |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + parseur JSON/JSONL |
| **Cursor** | `plugins/cursor/` | `hooks.json` (`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + parseur JSONL |
| **GitHub Copilot CLI** | `plugins/copilot/` | Hooks multiplateformes `bash`/`powershell` (`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` |

## Installation

### Installateur en une ligne (recommandé, vérifié par SHA-256)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / Compiler depuis les sources

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# Ou compiler localement
cargo build --release --workspace
```

### Wrapper npm (zéro dépendance)

Le wrapper npm sans dépendance se trouve dans [npm/open-the-closed/](../../npm/open-the-closed/). Il permet de définir `OTC_BINARY_PATH` ou de télécharger automatiquement l’archive GitHub Release correspondante avec vérification SHA-256 (une fois publié sur npm : `npm install -g open-the-closed`).

## Démarrage rapide

```bash
# 1. Installer les hooks de façon idempotente pour les trois outils (préserve les hooks existants)
otc install --target all --scope user

# 2. Vérifier l’installation, les CLI et le rappel Codex Trust Gate
otc doctor

# 3. Activer la capture dans votre dépôt open source
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Prévisualiser ou installer le hook Git pre-commit d’audit
otc install --target all --scope workspace --git-hook --dry-run
```

## Référence CLI

| Commande | Description |
| :--- | :--- |
| `otc init` | Initialise `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` et les fichiers d’exclusion (`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Fusionne les hooks de manière idempotente dans Claude Code, Antigravity et Codex (`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | Supprime uniquement les hooks gérés par `otc` tout en préservant les autres configurations |
| `otc hook` | Point d’entrée unifié pour les hooks de cycle de vie (toujours fail-open avec sortie stdout conforme) |
| `otc sync` | Récupère les sessions du dépôt courant depuis les journaux locaux (`--platform`, `--since 7d`) |
| `otc audit` | Détecte les secrets exposés et vérifie ATIF v2.0, `meta.json` et `DATASET.json` (`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | Nettoie rétroactivement les trajectoires enregistrées avec les règles les plus récentes (`--session <id>` ou `--all`) |
| `otc export` | Exporte au format `hf-dataset` (`train.jsonl` + `sessions.jsonl`) ou `harbor` (`--filter-success`) |
| `otc status` / `doctor` | Affiche l’état de capture ou diagnostique binaires, CLI, exigences de confiance et fichiers d’exclusion |
| `otc pause` / `resume` | Suspend ou reprend temporairement la capture pour le dépôt courant (ou utilisez `OTC_DISABLE=1`) |

## Modèle d’audit CI

Copiez [templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml) vers `.github/workflows/otc-audit.yml` dans votre dépôt afin d’exécuter des audits stricts et de publier des rapports SARIF à chaque PR modifiant `.trajectories/**`.

## Documentation et schémas

> Les documents de conception détaillés dans `docs/` sont actuellement rédigés en chinois.

- Index de la documentation : [docs/README.md](../README.md)
- Architecture et feuille de route : [docs/architecture.md](../architecture.md)
- Spécification des adaptateurs : [docs/platform-adapters.md](../platform-adapters.md)
- Format de données (ATIF v2.0) et Git : [docs/data-format-and-storage.md](../data-format-and-storage.md)
- Sécurité, confidentialité et conformité : [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- Schémas JSON : [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- Guide de contribution : [CONTRIBUTING.md](../../CONTRIBUTING.md)

## Licence

MIT — voir [LICENSE](../../LICENSE).
