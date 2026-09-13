# Task: Ship CLI client with final build so skill works without the repo (id=44)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-06T11:12:51.334Z
- **Tags:** Automation API

## Description

User request: make sure the Taskitty skill works with the final build of Taskitty only — end users must not need the taskitty-rust repository (or Node/Cargo) on their machine, so `.ai/skills/taskitty/SKILL.md` is wrong yet.

Background: the release flow (`npm run build`) ships plain exe builds — `taskitty.exe` + `taskitty-api.exe` side by side in `target/release` (NSIS installers deliberately not adopted). The CLI clients (`scripts/taskitty/taskitty-launcher.cjs`, Node-free `taskitty.ps1`, `taskitty.bat`, `taskitty.sh`) are NOT copied into the final build, so an installed/final-build-only user has no way to drive the API from a shell. Both clients already support the portable layout (sidecar resolved "beside this script, then one folder up"), and `taskitty.bat` runs the ps1 next to itself — so shipping the client files flat beside the executables should make everything work with zero extra tooling on Windows.

Plan: add a copy step to `npm run build` that places the CLI clients next to the release exes; rewrite SKILL.md around the installed/final-build layout (locate the CLI beside taskitty.exe, invoke via taskitty.bat/taskitty.ps1, no npm aliases), keeping a clearly marked dev-repo appendix; update README; verify end-to-end from a simulated final-build-only folder (stop API, copy exes + clients to a clean temp dir, run lifecycle/CRUD/project-config using only that folder).

## Comments (2)

> **unknown** — 2026-09-06T11:39:46.902Z
> **Outcome:** The Taskitty skill now works with the final build only — end users no longer need the taskitty-rust repo, Node, or Cargo. `npm run build` ends by copying the CLI clients (`taskitty-launcher.cjs`, `taskitty.ps1`, `taskitty.bat`, `taskitty.sh`) plus SKILL.md flat beside the exes in `target/release/`; the clients' existing "beside this script" sidecar resolution then finds `taskitty-api.exe` with zero configuration. SKILL.md was rewritten around the installed layout (new **Locating the Taskitty CLI** section, `<folder>\taskitty.bat` / launcher invocations throughout, dev-only content moved to a marked appendix) and README documents the bundling step.
> 
> **Relevant files:**
> - `scripts/copy-cli-to-release.js` (new — copy step; also runnable standalone as `npm run release-cli`)
> - `package.json` (`build` chain + `release-cli` alias)
> - `.ai/skills/taskitty/SKILL.md` (rewritten for final-build-only usage)
> - `README.md` (bundling documented in Local automation API + Getting started)
> - `memory-bank/activeContext.md`, `memory-bank/progress.md`
> 
> **Verification:** Live end-to-end from a simulated final-build-only folder (%TEMP\taskitty-final-build with taskitty.exe + taskitty-api.exe + clients, cwd elsewhere): `which` resolved the sidecar "beside this script" after hiding the saved path; `start` launched it from that folder and `status`/`health` passed; `boards` / `board 3` worked (with `-Workspace` pinning Taskitty-Rust after noticing the persisted active workspace had moved to URage_Suite.sqlite); `project-config -BoardId 3 -BoardName "Taskitty-Rust"` wrote a valid taskitty.json. package.json parses, copy script passes node --check, no stale hardcoded repo paths remain in SKILL.md/README. Simulation cleaned up (temp folders removed, saved path restored, sidecar restarted from target/release). Not verified: a full `npm run build` re-run (wasm release step) — the new trailing copy step was executed directly against the existing release exes instead.

> **unknown** — 2026-09-06T12:01:17.561Z
> **Correction to the finishing comment above:** SKILL.md is no longer copied into `target/release/` — `.ai/skills` ships as its own repository that users download separately, so bundling it was wrong. `scripts/copy-cli-to-release.js` now copies only the four CLI clients (`taskitty-launcher.cjs`, `taskitty.ps1`, `taskitty.bat`, `taskitty.sh`). SKILL.md itself was also stripped of every reference to the taskitty-rust repository (npm-alias mentions removed, dev-only build/test/screenshot appendix dropped — that content stays in README.md), and README now notes the skill ships separately. Verified: copy script re-run against target/release (4 clients copied, no SKILL.md present) and a case-insensitive scan of SKILL.md shows zero repo references.

