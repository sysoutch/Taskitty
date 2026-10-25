#!/usr/bin/env node
// Runs the Taskitty CLI launcher for the `taskitty:*` npm scripts (card 274).
// The launcher lives in the Taskitty skill, which may sit in this repository,
// in the surrounding suite folder, or in the global ~/.agents install, so the
// scripts must not hard-code `.agents/...` relative to this repository.
//
//   npm run taskitty:start-api
//   node scripts/taskitty-cli.js boards

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const root = path.resolve(__dirname, "..");
const relative = path.join(".agents", "skills", "taskitty", "scripts", "taskitty-launcher.cjs");
const candidates = [
  path.join(root, relative),
  path.resolve(root, "..", relative),
  path.join(os.homedir(), relative),
];
const launcher = candidates.find((file) => fs.existsSync(file));
if (!launcher) {
  console.error(`Taskitty CLI launcher not found. Checked:\n  ${candidates.join("\n  ")}`);
  process.exit(1);
}
// Run from the repository root so the launcher picks up ./taskitty.json.
const result = spawnSync(process.execPath, [launcher, ...process.argv.slice(2)], { stdio: "inherit", cwd: root });
process.exit(result.status ?? 1);
