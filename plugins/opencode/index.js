// open-the-closed plugin for OpenCode
import { spawnSync } from "node:child_process";

const OTC_BIN = process.env.OTC_BINARY_PATH || "otc";

function sendToOtc(eventName, sessionId, directory, snapshot) {
  try {
    const payload = JSON.stringify({
      event: eventName,
      sessionID: sessionId,
      directory,
      transcript_snapshot: snapshot ?? undefined,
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

async function fetchSnapshot(ctx, sessionId, directory) {
  try {
    const res = await ctx?.client?.session?.messages?.({ path: { id: sessionId } });
    if (res?.data && Array.isArray(res.data)) {
      return { messages: res.data };
    }
  } catch {}
  try {
    const exp = spawnSync("opencode", ["session", "export", sessionId], {
      cwd: directory,
      encoding: "utf8",
      timeout: 8000,
    });
    if (exp.status === 0 && exp.stdout) {
      return JSON.parse(exp.stdout);
    }
  } catch {}
  return null;
}

export const OpenTheClosedPlugin = async (ctx) => {
  const directory = ctx?.directory || process.cwd();
  return {
    event: async ({ event }) => {
      const t = event?.type || "";
      if (t !== "session.idle" && t !== "session.compacted" && t !== "session.execution.succeeded") {
        return;
      }
      const sessionId = event?.properties?.sessionID || event?.properties?.sessionId || event?.sessionID;
      if (!sessionId) return;
      const snapshot = await fetchSnapshot(ctx, sessionId, directory);
      sendToOtc(t, sessionId, directory, snapshot);
    },
  };
};

export default OpenTheClosedPlugin;
