"use strict";

const crypto = require("node:crypto");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const { archiveName, resolveTarget } = require("../lib/platform.cjs");
const pkg = require("../package.json");

const REPO = "belowthetree/open-the-closed";

async function downloadToFile(url, dest) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} downloading ${url}`);
  }
  const buf = Buffer.from(await res.arrayBuffer());
  fs.writeFileSync(dest, buf);
  return buf;
}

async function main() {
  if (process.env.OTC_SKIP_DOWNLOAD === "1") {
    return;
  }

  const info = resolveTarget();
  if (!info) {
    console.warn(`open-the-closed: no prebuilt binary for ${process.platform}/${process.arch}`);
    return;
  }

  const tag = process.env.OTC_VERSION || `v${pkg.version}`;
  const file = archiveName(tag, info);
  const baseUrl = `https://github.com/${REPO}/releases/download/${tag}`;
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "otc-npm-"));

  try {
    const archivePath = path.join(tmpDir, file);
    const sumsPath = path.join(tmpDir, "SHA256SUMS.txt");

    const archiveBytes = await downloadToFile(`${baseUrl}/${file}`, archivePath);
    await downloadToFile(`${baseUrl}/SHA256SUMS.txt`, sumsPath);

    const sumsText = fs.readFileSync(sumsPath, "utf8");
    const line = sumsText.split(/\r?\n/).find((l) => l.trim().endsWith(` ${file}`));
    if (!line) {
      throw new Error(`checksum entry missing for ${file}`);
    }
    const expected = line.trim().split(/\s+/)[0].toLowerCase();
    const actual = crypto.createHash("sha256").update(archiveBytes).digest("hex").toLowerCase();
    if (expected !== actual) {
      throw new Error(`SHA-256 mismatch for ${file}: expected ${expected}, got ${actual}`);
    }

    const vendorDir = path.join(__dirname, "..", "vendor");
    fs.mkdirSync(vendorDir, { recursive: true });

    if (info.ext === "tar.gz") {
      const r = spawnSync("tar", ["-xzf", archivePath, "-C", vendorDir], { stdio: "inherit" });
      if (r.status !== 0) throw new Error("tar extraction failed");
      fs.chmodSync(path.join(vendorDir, info.bin), 0o755);
    } else {
      const r = spawnSync(
        "powershell",
        [
          "-NoProfile",
          "-Command",
          `Expand-Archive -Path '${archivePath}' -DestinationPath '${vendorDir}' -Force`,
        ],
        { stdio: "inherit" },
      );
      if (r.status !== 0) throw new Error("Expand-Archive failed");
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.warn(`open-the-closed: postinstall skipped (${err.message})`);
});
