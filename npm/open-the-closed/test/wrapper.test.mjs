import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import platformMod from "../lib/platform.cjs";

const { archiveName, resolveTarget } = platformMod;
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const pkgRoot = path.resolve(__dirname, "..");
const repoRoot = path.resolve(pkgRoot, "..", "..");
const wrapperPath = path.join(pkgRoot, "bin", "otc.js");

test("resolveTarget maps all supported platforms", () => {
  assert.equal(resolveTarget("linux", "x64")?.target, "x86_64-unknown-linux-gnu");
  assert.equal(resolveTarget("linux", "arm64")?.target, "aarch64-unknown-linux-gnu");
  assert.equal(resolveTarget("darwin", "x64")?.target, "x86_64-apple-darwin");
  assert.equal(resolveTarget("darwin", "arm64")?.target, "aarch64-apple-darwin");
  assert.equal(resolveTarget("win32", "x64")?.target, "x86_64-pc-windows-msvc");
  assert.equal(resolveTarget("freebsd", "x64"), null);
  assert.equal(
    archiveName("v0.1.0", resolveTarget("linux", "x64")),
    "otc-v0.1.0-x86_64-unknown-linux-gnu.tar.gz",
  );
  assert.equal(
    archiveName("v0.1.0", resolveTarget("win32", "x64")),
    "otc-v0.1.0-x86_64-pc-windows-msvc.zip",
  );
});

test("wrapper forwards --version and hook stdin/stdout cleanly", () => {
  const binName = process.platform === "win32" ? "otc.exe" : "otc";
  const debugBin = path.join(repoRoot, "target", "debug", binName);
  const releaseBin = path.join(repoRoot, "target", "release", binName);
  const targetBin = process.env.OTC_BINARY_PATH || (fs.existsSync(debugBin) ? debugBin : releaseBin);
  assert.ok(fs.existsSync(targetBin), `expected compiled otc binary at ${targetBin}`);

  const env = { ...process.env, OTC_BINARY_PATH: targetBin };
  const ver = spawnSync(process.execPath, [wrapperPath, "--version"], {
    env,
    encoding: "utf8",
  });
  assert.equal(ver.status, 0);
  assert.match(ver.stdout, /^otc /);

  const hook = spawnSync(
    process.execPath,
    [wrapperPath, "hook", "--platform", "antigravity", "--event", "Stop"],
    {
      env,
      input: JSON.stringify({
        conversationId: "wrapper-test",
        workspacePaths: [repoRoot],
        hookEventName: "Stop",
        cwd: repoRoot,
      }),
      encoding: "utf8",
    },
  );
  assert.equal(hook.status, 0);
  assert.equal(hook.stdout.trim(), '{"decision":"allow"}');
});
