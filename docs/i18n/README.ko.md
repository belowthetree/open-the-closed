# open-the-closed

[![CI](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml/badge.svg)](https://github.com/belowthetree/open-the-closed/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../../LICENSE)

[English](../../README.md) | [简体中文](./README.zh-CN.md) | [日本語](./README.ja.md) | **한국어** | [Español](./README.es.md) | [Français](./README.fr.md) | [Deutsch](./README.de.md) | [Português](./README.pt-BR.md) | [Русский](./README.ru.md)

`open-the-closed`(`otc`)는 **Claude Code**, **Google Antigravity**, **OpenAI Codex CLI**, **OpenCode**, **Pi(`pi-coding-agent`)**, **Gemini CLI**, **Cursor**, **GitHub Copilot CLI**를 위한 통합 플러그인 스위트입니다. 추론 과정, 도구 호출, 도구 출력, 서브에이전트 그래프, Git 컨텍스트가 포함된 AI 코딩 대화 궤적(trajectory)을 자동으로 마스킹하고 **ATIF v2.0** 형식으로 저장소의 `.trajectories/` 디렉터리(또는 독립된 `trajectories` 고아 브랜치)에 기록하여, 오픈소스 AI를 위한 고품질·적법 라이선스의 소프트웨어 엔지니어링 궤적 데이터를 제공합니다.

## 주요 기능

- **기본 자동 초기화 및 4계층 마스킹**: Git 저장소에서 `.trajectories/`를 자동으로 초기화하여 수집을 시작합니다. 완전한 옵트아웃 및 제외 장치(`.trajectories/config.json`의 `"enabled": false`, `otc pause`, `OTC_DISABLE=1`, 또는 `%APPDATA%\otc\config.json` / `~/.config/otc/config.json`의 `auto_init: false`, `exclude_paths`, `include_paths`)를 제공하며, 디스크에 저장하기 전에 민감 파일 차단, 고정밀 정규식 규칙, 섀넌 엔트로피 휴리스틱, 경로/IP/PII 익명화를 순차적으로 수행합니다.
- **단일 Rust 바이너리 + 얇은 네이티브 어댑터**: 외부 의존성 없는 Rust 코어(LTO + strip)로 50ms 미만의 증분 동기화 지연을 제공하며, Antigravity의 동기 훅 및 Codex CLI의 짧은 `1–3s` `SessionEnd` 타임아웃에 맞춰 설계되었습니다.
- **개방형 표준 ATIF v2.0**: 기본적으로 스트리밍 `trajectory.atif.jsonl`만 저장하며(`thinking` 기본 유지), `"both"` 모드로 마스킹된 네이티브 `raw.jsonl`도 함께 보관할 수 있습니다.
- **충돌 없는 Git 저장 및 3가지 워크플로**: 세션별 불변 디렉터리 구조로 병합 충돌을 방지합니다. `working-tree`(기본), `auto-stage`, `orphan-branch`(순수 Git plumbing으로 `trajectories` 브랜치에 커밋하여 `main`을 깨끗하게 유지)를 지원합니다.
- **재귀 수집 방지 및 PR 최적화**: `otc init`은 `linguist-generated=true`를 설정하고 `.claudeignore`, `.codexignore`, `.geminiignore`, `.rgignore`, `.cursorignore`에 `.trajectories/`를 추가해 에이전트가 이전 궤적을 다시 읽어 들이는 일을 막습니다.

## 지원 플랫폼

| 플랫폼 | 플러그인 디렉터리 | 수집 메커니즘 |
| :--- | :--- | :--- |
| **Claude Code** | `plugins/claude-code/` | `SessionStart`, 비동기 `Stop`, `SubagentStop`, `PreCompact`, `SessionEnd` |
| **Google Antigravity** | `plugins/antigravity/` | 루트 `hooks.json`(`SessionStart`, `invoke_subagent`용 `PostToolUse`, `Stop`) + `transcript_full.jsonl` 자동 탐색 |
| **OpenAI Codex CLI** | `plugins/codex/` | `SessionStart`, `Stop`, `SubagentStop`, `PreCompact`, 짧은 타임아웃 `SessionEnd`(`/plugins`에서 훅을 Trust해야 함) |
| **OpenCode** | `plugins/opencode/` | ESM 플러그인(`session.idle`, `session.execution.succeeded`, `session.compacted`) + 스냅샷 내보내기 |
| **Pi(`pi-coding-agent`)** | `plugins/pi/` | TS 확장(`agent_end`, `session_before_compact`, `session_shutdown`) + 트리 JSONL 파서 |
| **Gemini CLI** | `plugins/gemini-cli/` | `SessionStart`, `AfterAgent`, `PreCompress`, `SessionEnd` + JSON/JSONL 파서 |
| **Cursor** | `plugins/cursor/` | `hooks.json`(`sessionStart`, `stop`, `subagentStop`, `preCompact`, `sessionEnd`) + JSONL 파서 |
| **GitHub Copilot CLI** | `plugins/copilot/` | 크로스 플랫폼 `bash`/`powershell` 훅(`sessionStart`, `agentStop`, `sessionEnd`) + `events.jsonl` 파서 |

## 설치 방법

### 원라인 설치 스크립트 (권장, SHA-256 검증)

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/belowthetree/open-the-closed/main/scripts/install.ps1 | iex
```

### Cargo / 소스 빌드

```bash
cargo install --git https://github.com/belowthetree/open-the-closed.git otc-cli
# 또는 로컬 빌드
cargo build --release --workspace
```

### npm 래퍼 (외부 의존성 없음)

제로 의존성 npm 래퍼는 [npm/open-the-closed/](../../npm/open-the-closed/)에 있습니다. `OTC_BINARY_PATH` 재정의 및 SHA-256 검증을 포함한 GitHub Release 아카이브 자동 다운로드를 지원합니다(npm 레지스트리 게시 후 `npm install -g open-the-closed`로 설치 가능).

## 빠른 시작

```bash
# 1. 세 도구의 훅을 멱등적으로 설치(기존 사용자 정의 훅 보존)
otc install --target all --scope user

# 2. 바이너리, CLI 상태 및 Codex Trust Gate 안내 점검
otc doctor

# 3. 오픈소스 저장소에서 수집 활성화
cd /path/to/your-oss-repo
otc init --license CC-BY-4.0 --mode atif --workflow working-tree

# 4. Git pre-commit 비밀키·스키마 감사 훅 미리보기 또는 설치
otc install --target all --scope workspace --git-hook --dry-run
```

## CLI 명령어 참고

| 명령어 | 설명 |
| :--- | :--- |
| `otc init` | `.trajectories/`, `DATASET.json`, `README.md`, `.gitattributes` 및 검색 제외 파일 초기화(`--license`, `--mode atif\|both\|raw`, `--workflow working-tree\|auto-stage\|orphan-branch`) |
| `otc install` | Claude Code, Antigravity, Codex 설정에 훅을 멱등 병합(`--target`, `--scope`, `--absolute-bin`, `--print-only`, `--git-hook`, `--dry-run`) |
| `otc uninstall` | 기존 설정과 사용자 정의 훅은 유지한 채 `otc`가 관리하는 훅 항목만 제거 |
| `otc hook` | 호스트 도구가 호출하는 통합 라이프사이클 훅 진입점(항상 fail-open 및 유효한 stdout 반환) |
| `otc sync` | 로컬 로그에서 현재 저장소에 속한 세션을 보완 수집(`--platform`, `--since 7d`) |
| `otc audit` | 비밀키 유출, ATIF v2.0 유효성 및 `meta.json`/`DATASET.json` 준수 여부 검사(`--staged`, `--strict`, `--format text\|json\|sarif`) |
| `otc redact` | 최신 규칙으로 저장된 궤적을 소급 재마스킹(`--session <id>` 또는 `--all`) |
| `otc export` | `hf-dataset`(`train.jsonl` + `sessions.jsonl`) 또는 `harbor` 구조로 내보내기(`--filter-success`) |
| `otc status` / `doctor` | 저장소 수집 상태 확인 또는 바이너리·CLI·신뢰 요구 사항·제외 파일 진단 |
| `otc pause` / `resume` | 현재 저장소의 수집을 일시 중지 또는 재개(`OTC_DISABLE=1` 사용 가능) |

## CI 감사 템플릿

[templates/github-actions/otc-audit.yml](../../templates/github-actions/otc-audit.yml)을 저장소의 `.github/workflows/otc-audit.yml`로 복사하면 `.trajectories/**`가 변경되는 모든 PR에서 엄격 감사를 실행하고 SARIF 리포트를 업로드할 수 있습니다.

## 문서 및 스키마

> `docs/` 아래의 상세 설계 문서는 현재 중국어로 작성되어 있습니다.

- 설계 문서 목차: [docs/README.md](../README.md)
- 아키텍처 및 로드맵: [docs/architecture.md](../architecture.md)
- 플랫폼 어댑터 명세: [docs/platform-adapters.md](../platform-adapters.md)
- 데이터 형식(ATIF v2.0) 및 Git 저장: [docs/data-format-and-storage.md](../data-format-and-storage.md)
- 보안·개인정보·규정 준수: [docs/security-privacy-and-compliance.md](../security-privacy-and-compliance.md)
- JSON 스키마: [config.schema.json](../../schemas/config.schema.json) · [meta.schema.json](../../schemas/meta.schema.json) · [dataset.schema.json](../../schemas/dataset.schema.json)
- 기여 가이드: [CONTRIBUTING.md](../../CONTRIBUTING.md)

## 라이선스

MIT — [LICENSE](../../LICENSE)를 참조하세요.
