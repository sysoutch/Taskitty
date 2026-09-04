// Prepares the `taskitty-api` executable for Tauri's externalBin bundling.
//
// NOTE: tauri.conf.json deliberately does NOT enable bundle.externalBin — this
// repo ships plain exe builds (npm run build), where taskitty.exe and
// taskitty-api.exe already sit side by side in target/{debug,release} and the
// app finds its server binary at runtime next to its own executable. If you
// later adopt `tauri build` installers, add
//   "bundle": { ..., "externalBin": ["binaries/taskitty-api"] }
// and stage this file first; Tauri expects sidecars named
// <name>-<target-triple>[.exe] in src-tauri/binaries/:
//
//   npm run build       # builds target/release/taskitty{,-api}.exe
//   npm run bundle-api  # stages src-tauri/binaries/taskitty-api-<triple>.exe
//   npx tauri build     # produces installers with both binaries side by side

const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");

function hostTriple() {
  const out = execFileSync(process.env.RUSTC || "rustc", ["-vV"], { encoding: "utf8" });
  const line = out.split(/\r?\n/).find((l) => l.startsWith("host:"));
  if (!line) throw new Error("could not determine the host triple from `rustc -vV`");
  return line.slice(5).trim();
}

const isWindows = process.platform === "win32";
const exeExt = isWindows ? ".exe" : "";
const src = path.join(root, "target", "release", `taskitty-api${exeExt}`);
if (!fs.existsSync(src)) {
  console.error(`missing ${path.relative(root, src)} — run "npm run build" (or cargo build --release -p taskitty) first.`);
  process.exit(1);
}

const destDir = path.join(root, "src-tauri", "binaries");
fs.mkdirSync(destDir, { recursive: true });
const dest = path.join(destDir, `taskitty-api-${hostTriple()}${exeExt}`);
fs.copyFileSync(src, dest);
console.log(`staged ${path.relative(root, src)} -> ${path.relative(root, dest)}`);
