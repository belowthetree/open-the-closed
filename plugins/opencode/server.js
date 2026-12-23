// open-the-closed server plugin for OpenCode v2
import { spawnSync } from "node:child_process";
import path from "node:path";

const OTC_BIN = process.env.OTC_BINARY_PATH || "otc";
const CAPTURE_EVENTS = new Set([
  "session.execution.succeeded",
  "session.execution.failed",
  "session.execution.interrupted",
  "session.idle",
  "session.compacted",
]);
const ACTIVITY_EVENTS = new Set([
  "session.execution.started",
  "session.step.ended",
  "session.text.ended",
  "session.usage.updated",
]);

function extractSessionId(ev) {
  return (
    ev?.data?.sessionID ??
    ev?.data?.sessionId ??
    ev?.data?.session?.id ??
    ev?.properties?.sessionID ??
    ev?.properties?.sessionId ??
    ev?.sessionID ??
    null
  );
}

function exportSessionSnapshot(sessionId, directory) {
  if (!sessionId || !/^[a-zA-Z0-9_-]+$/.test(sessionId)) return null;
  try {
    const exeName = path.basename(process.execPath || "").toLowerCase();
    const isOpenCodeBin = exeName === "opencode" || exeName === "opencode.exe";
    const cmd = isOpenCodeBin
      ? process.execPath
      : process.platform === "win32"
        ? "opencode.cmd"
        : "opencode";
    const exp = spawnSync(cmd, ["session", "export", sessionId], {
      cwd: directory,
      env: { ...process.env, OTC_OPENCODE_SUBPROCESS: "1" },
      encoding: "utf8",
      timeout: 8000,
      shell: !isOpenCodeBin && process.platform === "win32",
    });
    if (exp.status === 0 && exp.stdout) {
      return JSON.parse(exp.stdout);
    }
  } catch {
    // Always fail open so OpenCode turns are never disrupted.
  }
  return null;
}

function captureSession(eventName, sessionId, directory) {
  if (!sessionId) return;
  try {
    const snapshot = exportSessionSnapshot(sessionId, directory);
    if (!snapshot) return;
    const payload = JSON.stringify({
      event: eventName,
      sessionID: sessionId,
      directory,
      transcript_snapshot: snapshot,
    });
    spawnSync(OTC_BIN, ["hook", "--platform", "opencode", "--event", eventName], {
      input: payload,
      stdio: ["pipe", "ignore", "ignore"],
      timeout: 10000,
    });
  } catch {
    // Always fail open so OpenCode turns are never disrupted.
  }
}

export default {
  id: "open-the-closed",
  async setup(ctx) {
    if (process.env.OTC_OPENCODE_SUBPROCESS === "1") {
      return () => {};
    }
    const defaultDirectory = ctx?.location?.directory || process.cwd();
    const controller = new AbortController();
    const dirtySessions = new Map();
    let inFlight = null;

    const runCapture = (eventName, sessionId, directory) => {
      try {
        dirtySessions.delete(sessionId);
        captureSession(eventName, sessionId, directory);
      } catch {}
    };

    if (typeof ctx?.event?.subscribe === "function") {
      inFlight = (async () => {
        try {
          const stream = await ctx.event.subscribe({ signal: controller.signal });
          if (!stream || !(Symbol.asyncIterator in Object(stream))) return;
          for await (const ev of stream) {
            const eventType = String(ev?.type || "");
            const sessionId = extractSessionId(ev);
            if (!sessionId) continue;
            const directory = ev?.location?.directory || defaultDirectory;
            if (ACTIVITY_EVENTS.has(eventType)) {
              dirtySessions.set(sessionId, directory);
            } else if (CAPTURE_EVENTS.has(eventType)) {
              runCapture(eventType, sessionId, directory);
            }
          }
        } catch {
          // Stream aborted or closed.
        }
      })();
    }

    return async () => {
      controller.abort();
      if (inFlight) {
        try {
          await inFlight;
        } catch {}
      }
      for (const [sessionId, directory] of dirtySessions.entries()) {
        runCapture("session.shutdown", sessionId, directory);
      }
    };
  },
};
