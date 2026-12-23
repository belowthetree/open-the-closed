"use strict";

function resolveTarget(platform = process.platform, arch = process.arch) {
  if (platform === "linux") {
    if (arch === "x64") return { target: "x86_64-unknown-linux-gnu", ext: "tar.gz", bin: "otc" };
    if (arch === "arm64") return { target: "aarch64-unknown-linux-gnu", ext: "tar.gz", bin: "otc" };
  } else if (platform === "darwin") {
    if (arch === "x64") return { target: "x86_64-apple-darwin", ext: "tar.gz", bin: "otc" };
    if (arch === "arm64") return { target: "aarch64-apple-darwin", ext: "tar.gz", bin: "otc" };
  } else if (platform === "win32") {
    if (arch === "x64") return { target: "x86_64-pc-windows-msvc", ext: "zip", bin: "otc.exe" };
  }
  return null;
}

function archiveName(tag, info) {
  return `otc-${tag}-${info.target}.${info.ext}`;
}

module.exports = { resolveTarget, archiveName };
