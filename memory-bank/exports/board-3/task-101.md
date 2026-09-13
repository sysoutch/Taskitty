# Task: Speed up release build times (cargo profile split) (id=101)

> Exported from Taskitty at `2026-09-13T12:55:19.109Z`.

- **State:** done, doing
- **List:** Done (id=12)
- **Added:** 2026-09-08T18:39:39.083Z
- **Start:** 2026-09-08T17:00:00Z
- **Due:** 2026-09-08T23:59:00Z
- **Tags:** Improvement

## Description

## Problem

Every `npm run build` felt like a full cold compile of the whole ~465-crate native tree, with the final `taskitty` crate taking minutes. Root cause: `[profile.release]` in the workspace root carried wasm-size-optimization settings (`lto = true` fat LTO, `codegen-units = 1`, `opt-level = "z"`) and was applied to **both** the Trunk/wasm bundle and the native desktop build — so every native rebuild re-ran whole-graph fat LTO over all dependencies.

Bonus finding: `[workspace.metadata.trunk] profile = "release"` was dead config — Trunk 0.21 expects the key `cargo_profile` and silently ignores `profile`, so dev wasm builds had actually been using cargo's debug profile all along (verified via artifact locations in `target/wasm32-unknown-unknown/{debug,release}`).

## Fix

- Split the profiles: `[profile.release]` is now a plain fast native profile (no LTO, default codegen units); the size-optimized settings moved to a new `[profile.wasm]`.
- `npm run wasm:release` passes `--cargo-profile wasm` explicitly (Trunk's cargo_profile wins over --release — verified in trunk-rs/trunk source), so the wasm bundle is built with exactly the same flags as before.
- Removed the dead metadata key and documented the real behavior in Cargo.toml.
- `scripts/copy-dist-css.js` now strips the dead `<script type="module" src="./src/main.rs">` tag that Trunk 0.21 leaves in the built index.html — it caused a "Failed to load module script" MIME console error on every launch (noise that hides real errors during CDP diagnostics).

## Comments (1)

> **Rainer** — 2026-09-08T18:40:51.127Z
> ## Outcome
> 
> Release build times fixed. Measured on this machine (rustc 1.97.1):
> 
> | Scenario | Before | After |
> |---|---|---|
> | Cold native release build (~465 crates) | minutes dominated by fat-LTO final phase | **1m 39s** |
> | No-op `cargo build --release -p taskitty` | — | ~28s (fingerprint check + relink bookkeeping) |
> | Full `npm run build` after touching one frontend .rs file | wasm step + multi-minute native LTO phase | **2m 53s total** (wasm 2m 21s incl. fat LTO, native recompile 27s) |
> 
> The remaining wasm-side cost is the intentional fat LTO in `[profile.wasm]` (keeps the bundle small). Optional follow-up: `lto = "thin"` there would cut that step further at a small bundle-size cost — left as-is to preserve the current byte-identical bundle.
> 
> ## Files
> 
> - `Cargo.toml` — profile split (`[profile.release]` fast native, `[profile.wasm]` size-optimized), dead Trunk metadata key removed with explanation
> - `package.json` — `wasm:release` now passes `--cargo-profile wasm`
> - `scripts/copy-dist-css.js` — strips the dead `src/main.rs` module script from `dist/index.html` after each Trunk build
> 
> ## Verification
> 
> - Full clean `npm run build` succeeded (exit 0); exe + api sidecar produced in `target/release`, CLI clients copied beside them.
> - Wasm bundle byte-identical to the previous release: same content hash (`taskitty-frontend-fe2a77e62969bfd9`) and size (14,884 KB) — confirms `[profile.wasm]` reproduces the old flags exactly.
> - Incremental rebuilds timed as in the table above (no-op + touched-file runs).
> - Launched `target\release\taskitty.exe` with CDP on 9333: app mounts fully (`.app`, window chrome, rail, sidebar, board all present) and the console now shows only the pre-existing benign WebView2 `integrity` preload warning — the MIME module error is gone after the dist/index.html strip was re-embedded.
> - Note for future builds: stop BOTH the app and the API sidecar before rebuilding (`taskitty-api.exe` locks its own exe in target/release) — this tripped up one rebuild during verification.

