// Copies the release-user Taskitty CLI clients next to the built executables in
// target/release, so a machine with only the final build — no source checkout, no Node,
// no Cargo — can drive the local API from PowerShell:
//
//   <release folder>\taskitty.bat boards            (Windows, Node-free via taskitty.ps1)
//   node <release folder>\taskitty-launcher.cjs ... (anywhere with Node 18+)
//
// The clients resolve taskitty-api.exe "beside this script" first among the portable
// layout sources, so a flat copy beside the executables needs no configuration.
// `npm run build` runs this after cargo; it is also available standalone as
// `npm run release-cli`.

const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");
const cliSourceDirs = [
  path.join(root, ".agents", "skills", "taskitty", "scripts"),
  path.resolve(root, "..", ".agents", "skills", "taskitty", "scripts"),
];
const srcDir = cliSourceDirs.find((directory) => fs.existsSync(path.join(directory, "taskitty-launcher.cjs")));
const destDir = path.join(root, "target", "release");

if (!fs.existsSync(path.join(destDir, process.platform === "win32" ? "taskitty.exe" : "taskitty"))) {
  console.error(`missing ${path.relative(root, destDir)} - run "npm run build" (or cargo build --release -p taskitty) first.`);
  process.exit(1);
}

const clients = ["taskitty-launcher.cjs", "taskitty.ps1", "taskitty.bat", "taskitty.sh"];
if (!srcDir) {
  throw new Error(`Taskitty CLI scripts were not found. Checked: ${cliSourceDirs.map((directory) => path.relative(root, directory)).join(", ")}`);
}
for (const name of clients) {
  const src = path.join(srcDir, name);
  if (!fs.existsSync(src)) throw new Error(`missing ${path.relative(root, src)}`);
  fs.copyFileSync(src, path.join(destDir, name));
  console.log(`copied ${path.relative(root, src)} -> ${path.relative(root, destDir)}/${name}`);
}
