// Packages a finished Windows release build into the files a release offers for
// download. The Release workflow (.github/workflows/release.yml) runs this; it
// also works locally after `npm run build`:
//
//   node scripts/package-release.js 0.2.0
//
// Writes to target/release-package/out/:
//   Taskitty_0.2.0_x64-setup.exe     installer (Tauri's NSIS bundler)
//   Taskitty_0.2.0_x64_portable.zip  the same files as a folder to unzip anywhere
//   SHA256SUMS.txt                   checksums of both
//
// A build folder only runs on the machine that made it, because that machine has
// the developer tools installed. This script adds what another PC is missing:
//   - the ONNX Runtime DLLs of the speech engine (cargo puts them beside the exes),
//   - the Visual C++ runtime DLLs the executables import, taken from Visual
//     Studio's redistributable folder, so nobody has to install the VC++ runtime.
// It refuses to package when an executable still imports a DLL that is neither in
// the package nor part of Windows, and it starts the packaged API once to prove
// the result runs.
//
// Close Taskitty and its API before running it locally: Tauri's bundler rewrites
// the built taskitty.exe, which fails while the program is running.
//
// Options:
//   --skip-installer   only the portable zip (no NSIS download or bundling)
//   --skip-start-check do not start the packaged API

const { execFileSync, spawn, spawnSync } = require("node:child_process");
const crypto = require("node:crypto");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");

const PRODUCT = "Taskitty";
const ARCH = "x64";

const MAIN_EXE = "taskitty.exe";
const API_EXE = "taskitty-api.exe";

// DLLs cargo's build places beside the executables for the speech engine.
const SPEECH_DLL = /^(DirectML|onnxruntime[\w.-]*)\.dll$/i;
// Visual C++ runtime DLLs: never part of Windows itself, so they ship with the app.
const VC_RUNTIME_DLL = /^(vcruntime|msvcp|concrt|vccorlib|vcomp)\d+[\w.-]*\.dll$/i;
// Windows has its own copy of these, but the app is built and tested against the
// newer one from the build, so the package must carry it.
const MUST_SHIP = new Set(["directml.dll"]);

const START_CHECK_TIMEOUT_MS = 45_000;
const START_CHECK_POLL_MS = 500;

const root = path.resolve(__dirname, "..");
// Cargo's own setting for a build folder other than ./target is honoured, so the
// script packages whatever folder the build (and Tauri's bundler) used.
const targetDir = process.env.CARGO_TARGET_DIR ? path.resolve(root, process.env.CARGO_TARGET_DIR) : path.join(root, "target");
const releaseDir = path.join(targetDir, "release");
const packageDir = path.join(targetDir, "release-package");
const appDir = path.join(packageDir, PRODUCT);
const outDir = path.join(packageDir, "out");
const systemDir = path.join(process.env.SystemRoot || "C:\\Windows", "System32");

/** A problem to report in plain words, without a stack trace. */
class PackagingError extends Error {}

// Throws instead of exiting so `finally` blocks still stop what they started.
function fail(message) {
  throw new PackagingError(message);
}

/** A path for messages: relative to the repository when the file is inside it. */
function shown(file) {
  const inside = path.relative(root, file);
  return inside.startsWith("..") || path.isAbsolute(inside) ? file : inside.replace(/\\/g, "/");
}

function parseArgs() {
  const args = process.argv.slice(2);
  const flags = new Set(args.filter((arg) => arg.startsWith("--")));
  const [version] = args.filter((arg) => !arg.startsWith("--"));
  for (const flag of flags) {
    if (flag !== "--skip-installer" && flag !== "--skip-start-check") fail(`unknown option ${flag}`);
  }
  if (!version) fail("give the version to package, for example: node scripts/package-release.js 0.2.0");
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) fail(`"${version}" is not a version like 0.2.0 or 0.2.0-beta.1`);
  return { version, installer: !flags.has("--skip-installer"), startCheck: !flags.has("--skip-start-check") };
}

/** Names of the DLLs a Windows executable or DLL loads at start (import and delay-import tables). */
function importedDlls(file) {
  const data = fs.readFileSync(file);
  const pe = data.readUInt32LE(0x3c);
  if (data.toString("latin1", pe, pe + 4) !== "PE\0\0") throw new Error(`${file} is not a Windows executable`);
  const sectionCount = data.readUInt16LE(pe + 6);
  const optionalSize = data.readUInt16LE(pe + 20);
  const optional = pe + 24;
  const is64Bit = data.readUInt16LE(optional) === 0x20b;
  const directories = optional + (is64Bit ? 112 : 96);

  const sections = [];
  for (let index = 0; index < sectionCount; index += 1) {
    const header = optional + optionalSize + 40 * index;
    const virtualSize = data.readUInt32LE(header + 8);
    const virtualAddress = data.readUInt32LE(header + 12);
    const rawSize = data.readUInt32LE(header + 16);
    const rawOffset = data.readUInt32LE(header + 20);
    sections.push({ virtualAddress, size: Math.max(virtualSize, rawSize), rawOffset });
  }
  const fileOffset = (address) => {
    const section = sections.find((s) => address >= s.virtualAddress && address < s.virtualAddress + s.size);
    return section ? address - section.virtualAddress + section.rawOffset : null;
  };
  const tableNames = (directoryIndex, entrySize, nameField) => {
    const tableAddress = data.readUInt32LE(directories + 8 * directoryIndex);
    const names = [];
    if (!tableAddress) return names;
    for (let entry = fileOffset(tableAddress); entry !== null; entry += entrySize) {
      const nameAddress = data.readUInt32LE(entry + nameField);
      if (!nameAddress) break;
      const start = fileOffset(nameAddress);
      names.push(data.toString("latin1", start, data.indexOf(0, start)));
    }
    return names;
  };
  const IMPORT_TABLE = 1;
  const DELAY_IMPORT_TABLE = 13;
  return [...tableNames(IMPORT_TABLE, 20, 12), ...tableNames(DELAY_IMPORT_TABLE, 32, 4)];
}

/** Visual Studio's redistributable runtime DLLs for this architecture, by lower-case file name. */
function vcRedistDlls() {
  const found = new Map();
  const vswhere = path.join(process.env["ProgramFiles(x86)"] || "C:\\Program Files (x86)", "Microsoft Visual Studio", "Installer", "vswhere.exe");
  if (!fs.existsSync(vswhere)) return found;
  const install = execFileSync(vswhere, ["-latest", "-products", "*", "-property", "installationPath"], { encoding: "utf8" }).trim();
  const redistRoot = path.join(install, "VC", "Redist", "MSVC");
  if (!install || !fs.existsSync(redistRoot)) return found;
  // Folders are named by toolset version (14.44.35112); the newest one wins.
  const versions = fs.readdirSync(redistRoot).filter((name) => /^\d+(\.\d+)+$/.test(name))
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).reverse();
  for (const version of versions) {
    const archDir = path.join(redistRoot, version, ARCH);
    if (!fs.existsSync(archDir)) continue;
    for (const group of fs.readdirSync(archDir)) {
      const groupDir = path.join(archDir, group);
      if (!fs.statSync(groupDir).isDirectory()) continue;
      for (const name of fs.readdirSync(groupDir)) {
        if (name.toLowerCase().endsWith(".dll")) found.set(name.toLowerCase(), path.join(groupDir, name));
      }
    }
    if (found.size) break;
  }
  return found;
}

function copyInto(source, directory, name = path.basename(source)) {
  fs.copyFileSync(source, path.join(directory, name));
  console.log(`  ${name}  <- ${shown(source)}`);
}

/** Fills target/release-package/Taskitty with everything the app needs to run on another PC. */
function stageApp() {
  for (const exe of [MAIN_EXE, API_EXE]) {
    if (!fs.existsSync(path.join(releaseDir, exe))) {
      fail(`missing ${shown(path.join(releaseDir, exe))}: build first (npm run build, or cargo build --release -p taskitty)`);
    }
  }
  fs.rmSync(packageDir, { recursive: true, force: true });
  fs.mkdirSync(appDir, { recursive: true });
  fs.mkdirSync(outDir, { recursive: true });

  console.log(`Staging ${shown(appDir)}`);
  copyInto(path.join(releaseDir, MAIN_EXE), appDir);
  copyInto(path.join(releaseDir, API_EXE), appDir);
  for (const name of fs.readdirSync(releaseDir).filter((entry) => SPEECH_DLL.test(entry)).sort()) {
    copyInto(path.join(releaseDir, name), appDir);
  }
  copyInto(path.join(root, "LICENSE"), appDir, "LICENSE.txt");

  // Follow the import tables from the two executables and bring in every Visual
  // C++ runtime DLL on the way. Anything else must be in the package already or
  // be a part of Windows.
  const redist = vcRedistDlls();
  const staged = () => new Map(fs.readdirSync(appDir).map((name) => [name.toLowerCase(), name]));
  const queue = [MAIN_EXE, API_EXE];
  const checked = new Set();
  const problems = [];
  while (queue.length) {
    const current = queue.shift();
    if (checked.has(current.toLowerCase())) continue;
    checked.add(current.toLowerCase());
    for (const imported of importedDlls(path.join(appDir, current))) {
      const key = imported.toLowerCase();
      if (staged().has(key)) {
        queue.push(staged().get(key));
      } else if (VC_RUNTIME_DLL.test(imported)) {
        const source = redist.get(key) || path.join(systemDir, imported);
        if (!fs.existsSync(source)) {
          problems.push(`${current} needs ${imported}, which was not found in Visual Studio's redistributable folder`);
          continue;
        }
        if (!redist.has(key)) console.warn(`  note: ${imported} taken from ${systemDir} (no Visual Studio redistributable folder found)`);
        copyInto(source, appDir, imported.toLowerCase());
        queue.push(imported.toLowerCase());
      } else if (MUST_SHIP.has(key)) {
        problems.push(`${current} needs ${imported}, which the build should have placed in ${shown(releaseDir)}`);
      } else if (!/^(api|ext)-ms-/i.test(imported) && !fs.existsSync(path.join(systemDir, imported))) {
        problems.push(`${current} needs ${imported}, which is neither in the package nor part of Windows`);
      }
    }
  }
  if (problems.length) fail(`the package would not start on another PC:\n  - ${problems.join("\n  - ")}`);
  return fs.readdirSync(appDir).sort();
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/**
 * Starts the packaged API on a spare port with an empty data folder and waits
 * for it to answer. Any HTTP answer counts (without a token it is "401"): the
 * point is that the executable loads its DLLs and serves from the package.
 */
async function startCheck() {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "taskitty-release-check-"));
  const port = await freePort();
  const child = spawn(path.join(appDir, API_EXE), ["--port", String(port)], {
    cwd: appDir,
    env: { ...process.env, TASKITTY_DATA_DIR: dataDir },
    stdio: ["ignore", "ignore", "pipe"],
    windowsHide: true,
  });
  let errors = "";
  let exit = null;
  child.stderr.on("data", (chunk) => { errors += chunk; });
  child.once("exit", (code) => { exit = code; });
  child.once("error", (error) => { exit = error.message; });
  try {
    const deadline = Date.now() + START_CHECK_TIMEOUT_MS;
    while (Date.now() < deadline) {
      if (exit !== null) fail(`the packaged ${API_EXE} stopped right after starting (${exit}).\n${errors.trim()}`);
      try {
        const response = await fetch(`http://127.0.0.1:${port}/v1/health`);
        console.log(`Start check: packaged ${API_EXE} answered on a test port (HTTP ${response.status}).`);
        return;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, START_CHECK_POLL_MS));
      }
    }
    fail(`the packaged ${API_EXE} did not answer within ${START_CHECK_TIMEOUT_MS / 1000} seconds.\n${errors.trim()}`);
  } finally {
    child.kill();
    await new Promise((resolve) => (exit !== null ? resolve() : child.once("exit", resolve)));
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
}

/** Builds the installer from the staged files with Tauri's bundler; returns its path. */
function buildInstaller(version, files) {
  const tauriDir = path.join(root, "src-tauri");
  const resources = {};
  for (const name of files) {
    if (name === MAIN_EXE || name === API_EXE) continue;
    resources[path.relative(tauriDir, path.join(appDir, name)).replace(/\\/g, "/")] = name;
  }
  // Release-only settings, merged over src-tauri/tauri.conf.json (which names the
  // publisher and the homepage shown under "Installed apps"). The bundler
  // installs every program of the package by itself (taskitty.exe as the main one,
  // see `default-run` in src-tauri/Cargo.toml, and taskitty-api.exe beside it);
  // the DLLs and the licence are listed here so they land beside them too.
  const config = {
    version,
    bundle: {
      targets: ["nsis"],
      resources,
    },
  };
  const configFile = path.join(packageDir, "tauri.release.json");
  fs.writeFileSync(configFile, `${JSON.stringify(config, null, 2)}\n`);

  let tauriCli;
  try {
    tauriCli = require.resolve("@tauri-apps/cli/tauri.js", { paths: [root] });
  } catch {
    fail("the Tauri bundler is not installed: run npm ci (or npm install) first");
  }
  const bundleDir = path.join(releaseDir, "bundle", "nsis");
  fs.rmSync(bundleDir, { recursive: true, force: true });
  console.log("Building the installer");
  const result = spawnSync(process.execPath, [tauriCli, "bundle", "--bundles", "nsis", "--config", configFile], { cwd: root, stdio: "inherit" });
  if (result.status !== 0) fail("the Tauri bundler failed (see its output above)");

  const expected = path.join(bundleDir, `${PRODUCT}_${version}_${ARCH}-setup.exe`);
  if (!fs.existsSync(expected)) fail(`the bundler did not write ${shown(expected)}`);
  return expected;
}

function buildPortableZip(version) {
  const zip = path.join(outDir, `${PRODUCT}_${version}_${ARCH}_portable.zip`);
  // Windows' own tar.exe (bsdtar) writes zip files; no extra tool needed. Called
  // by full path because Git Bash puts a GNU tar without zip support first.
  const tar = path.join(systemDir, "tar.exe");
  if (!fs.existsSync(tar)) fail(`${tar} not found; it is part of Windows 10 and later`);
  execFileSync(tar, ["-a", "-c", "-f", zip, "-C", packageDir, PRODUCT], { stdio: "inherit" });
  return zip;
}

function writeChecksums(files) {
  const lines = files.map((file) => {
    const hash = crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
    // "<hash> *<name>" is the binary-mode line `sha256sum --check` reads back.
    return `${hash} *${path.basename(file)}`;
  });
  fs.writeFileSync(path.join(outDir, "SHA256SUMS.txt"), `${lines.join("\n")}\n`);
}

async function main() {
  if (process.platform !== "win32") fail("Taskitty's desktop release is built on Windows");
  const { version, installer, startCheck: wantsStartCheck } = parseArgs();

  const files = stageApp();
  if (wantsStartCheck) await startCheck();

  const assets = [];
  if (installer) {
    const setup = buildInstaller(version, files);
    const target = path.join(outDir, path.basename(setup));
    fs.copyFileSync(setup, target);
    assets.push(target);
  }
  assets.push(buildPortableZip(version));
  writeChecksums(assets);

  console.log(`\n${PRODUCT} ${version} packaged in ${shown(outDir)}:`);
  for (const file of [...assets, path.join(outDir, "SHA256SUMS.txt")]) {
    console.log(`  ${path.basename(file)}  ${(fs.statSync(file).size / 1024 / 1024).toFixed(1)} MB`);
  }
}

main().catch((error) => {
  console.error(`package-release: ${error instanceof PackagingError ? error.message : error.stack || error}`);
  process.exit(1);
});
