#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

function findBinary() {
  if (process.env.OTC_BINARY_PATH) {
    return process.env.OTC_BINARY_PATH;
  }
  const binName = process.platform === "win32" ? "otc.exe" : "otc";
  const vendored = path.join(__dirname, "..", "vendor", binName);
  if (fs.existsSync(vendored)) {
    return vendored;
  }
  return binName;
}

const bin = findBinary();
const res = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (res.error) {
  process.stderr.write(`open-the-closed: failed to run '${bin}': ${res.error.message}\n`);
  process.exit(1);
}
process.exit(res.status === null ? 1 : res.status);
