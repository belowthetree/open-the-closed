// open-the-closed extension for pi-coding-agent
import { spawnSync } from "node:child_process";

const OTC_BIN = process.env.OTC_BINARY_PATH || "otc";

function notifyOtc(eventName: string, ctx: any) {
  try {
    const sessionFile = ctx?.sessionManager?.getSessionFile?.() ?? ctx?.sessionFile ?? null;
    const sessionId = ctx?.sessionManager?.getSessionId?.() ?? (sessionFile ? String(sessionFile) : "pi-session");
    const cwd = ctx?.cwd ?? process.cwd();
    const payload = JSON.stringify({
      hook_event_name: eventName,
      session_id: sessionId,
      cwd,
      transcript_path: sessionFile,
    });
    spawnSync(OTC_BIN, ["hook", "--platform", "pi", "--event", eventName], {
      input: payload,
      stdio: ["pipe", "ignore", "ignore"],
      timeout: 10000,
    });
  } catch {
    // Fail open.
  }
}

export default function (pi: any) {
  pi.on("agent_end", async (_event: any, ctx: any) => notifyOtc("agent_end", ctx));
  pi.on("session_before_compact", async (_event: any, ctx: any) => notifyOtc("session_before_compact", ctx));
  pi.on("session_shutdown", async (_event: any, ctx: any) => notifyOtc("session_shutdown", ctx));
}
