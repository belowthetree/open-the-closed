# OpenCode Plugin

Auto-captures OpenCode session snapshots on `session.execution.succeeded`, `session.execution.failed`, `session.execution.interrupted`, `session.idle`, and `session.compacted` (plus shutdown flush for active sessions), forwarding them to `otc hook --platform opencode`.

Install automatically via:

```bash
otc install --target opencode --scope user
```

This installs an OpenCode v2 directory plugin (`package.json` with `"exports": { "./server": "./server.js" }` + `server.js`) to:

- **User scope**: `~/.config/opencode/plugins/open-the-closed/`
- **Workspace scope**: `.opencode/plugins/open-the-closed/`
