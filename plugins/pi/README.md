# Pi (`pi-coding-agent`) Extension

Listens to `agent_end`, `session_before_compact`, and `session_shutdown` and forwards the active JSONL session path from `ctx.sessionManager.getSessionFile()` to `otc hook --platform pi`.

Install automatically via:

```bash
otc install --target pi --scope user
```
