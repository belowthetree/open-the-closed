---
name: otc-control
description: Check status, pause/resume, backfill, or audit open-the-closed (.trajectories/) conversation trajectory capture in the current repository.
---

# open-the-closed Control

Use these `otc` CLI commands when the user asks about repository trajectory capture:

- Check status: `otc status`
- Diagnose installation and ignore rules: `otc doctor`
- Enable this repository: `otc init --license CC-BY-4.0 --mode atif --workflow working-tree`
- Pause / resume capture: `otc pause` / `otc resume` (or set `OTC_DISABLE=1`)
- Backfill missed sessions: `otc sync --platform all`
- Audit before commit: `otc audit --staged --strict`
