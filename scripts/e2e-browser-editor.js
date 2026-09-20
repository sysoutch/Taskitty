#!/usr/bin/env node
// e2e-browser-editor.js — browser (wasm) regression test for the task editor and board Markdown export.
//
// Usage:
//   node scripts/e2e-browser-editor.js [pass-name] [--export]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL)
//   - A Chromium-based browser installed (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH)
//
// What it does:
//   1. Launches headless Chromium via playwright-core and loads the app.
//   2. Auto-discovers commented tasks through /browser-api (no hardcoded titles).
//   3. Opens the editor for each of the first two commented tasks, asserts "Open comments" renders
//      (that path runs relative_time → now_ms(), which used to panic on wasm), then closes it.
//   4. Switches Boards → Calendar → Boards to verify post-editor UI health.
//   5. With --export: runs the full board Markdown export, waits for the completion toast and counts
//      real download events (catches the sequential-download promise hang). Logs every status toast
//      it sees (the toast auto-clears after ~6s), prints progress every 15s, and fails fast if
//      downloads stall for 120s after the first one.
//   6. Fails on any console error matching wasm panic patterns or any uncaught page exception.
//
// Output: test-results/browser-editor-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const os = require("os");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// --- args ------------------------------------------------------------------
let passName = "run";
let withExport = false;
for (const arg of process.argv.slice(2)) {
    if (arg === "--export") withExport = true;
    else passName = arg;
}

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "browser-editor-e2e", passName);
const PANIC_RE = /panicked at|time not implemented on this platform|RefCell already borrowed|unreachable!|wasm_bindgen::/;

function findBrowserExecutable() {
    if (process.env.TASKITTY_BROWSER_PATH) return process.env.TASKITTY_BROWSER_PATH;
    const candidates = [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    for (const p of candidates) if (fs.existsSync(p)) return p;
    throw new Error("no Chromium browser found — set TASKITTY_BROWSER_PATH to chrome/msedge executable");
}

// Poll page.evaluate until fn() returns truthy.
async function waitFor(page, fn, label, timeoutMs = 15000) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
        try { if (await page.evaluate(fn)) return; } catch (_) { /* page mid-navigation */ }
        await sleep(250);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

// --- API discovery ----------------------------------------------------------
async function discoverCommentedTasks(baseUrl, need) {
    const boards = await (await fetch(`${baseUrl}/browser-api/boards`)).json();
    if (!Array.isArray(boards) || !boards.length) throw new Error("no boards found via /browser-api/boards");
    const out = [];
    for (const board of boards) {
        if (out.length >= need) break;
        const b = await (await fetch(`${baseUrl}/browser-api/boards/${board.id}/lists`)).json();
        const lists = Array.isArray(b.lists) ? b.lists : [];
        for (const list of lists) {
            if (out.length >= need) break;
            let offset = 0;
            while (out.length < need) {
                const lp = await (await fetch(`${baseUrl}/browser-api/lists/${list.id}/page?offset=${offset}&limit=50`)).json();
                for (const t of Array.isArray(lp.tasks) ? lp.tasks : []) {
                    if (t.comments && t.comments.length) out.push({ id: t.id, name: t.name });
                }
                offset += 50;
                const total = Number.isFinite(lp.task_total) ? lp.task_total : 0;
                if (!total || offset >= total) break;
            }
        }
    }
    return out.slice(0, need);
}

// Find the quick-action button of the card whose title matches `name` and click it.
// Search + click happen in one evaluate so a Leptos re-render can't drop our marker
// between the two round-trips (a real page.click on a stale node just times out).
async function openCardEditor(page, name) {
    const clicked = await page.evaluate((title) => {
        const leaves = [...document.querySelectorAll("*")].filter((el) => el.textContent.trim() === title);
        for (const leaf of leaves) {
            let node = leaf;
            for (let i = 0; i < 6 && node; i++, node = node.parentElement) {
                const btn = node.querySelector ? node.querySelector('button[title="Task details and comments"]') : null;
                if (btn) { btn.click(); return true; }
            }
        }
        return false;
    }, name);
    if (!clicked) throw new Error(`card for "${name}" not found in board view`);
}

async function main() {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const executablePath = findBrowserExecutable();
    console.log(`[browser-e2e] pass=${passName} url=${BASE_URL} browser=${executablePath}`);

    // Commented tasks must exist before we even launch the browser.
    const commented = await discoverCommentedTasks(BASE_URL, 2);
    if (!commented.length) throw new Error("no commented tasks found via /browser-api — nothing to test");
    console.log(`[browser-e2e] commented task candidates: ${JSON.stringify(commented)}`);

    const browser = await chromium.launch({ headless: true, executablePath });
    try {
        const downloadsDir = path.join(os.tmpdir(), `taskitty-e2e-downloads-${passName}`);
        fs.mkdirSync(downloadsDir, { recursive: true });
        const context = await browser.newContext({ acceptDownloads: true, downloadsPath: downloadsDir, viewport: { width: 1440, height: 900 } });
        const page = await context.newPage();
        page.setDefaultTimeout(15000);

        const consoleLogs = [];
        const pageErrors = [];
        const downloads = [];
        page.on("console", (msg) => {
            const type = msg.type();
            if (type === "error" || type === "warning") consoleLogs.push({ type, text: msg.text() });
        });
        page.on("pageerror", (err) => pageErrors.push(String(err)));
        page.on("download", (d) => downloads.push(d.suggestedFilename()));

        // --- load app -------------------------------------------------------
        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view with task cards", 30000);
        console.log("[browser-e2e] app loaded, board rendered");

        // --- editor regression ----------------------------------------------
        const tasksTested = [];
        for (let i = 0; i < commented.length; i++) {
            const t = commented[i];
            await openCardEditor(page, t.name);
            await waitFor(page, () => {
                const ed = document.querySelector(".overlay .editor");
                if (!ed) return false;
                return [...ed.querySelectorAll("button")].some((b) => b.textContent.trim() === "Open comments");
            }, `editor with "Open comments" for "${t.name}"`, 20000);
            await page.screenshot({ path: path.join(OUT_DIR, `editor-${i + 1}.png`) });
            tasksTested.push(t);
            console.log(`[browser-e2e] editor OK for "${t.name}" (id ${t.id})`);
            await page.click(".overlay .ed-close");
            await waitFor(page, () => !document.querySelector(".overlay .editor"), `editor closed after "${t.name}"`, 10000);
        }

        // --- view switching health -------------------------------------------
        await page.click('.rail-btn[title="Calendar"]');
        await waitFor(page, () => document.querySelectorAll(".cal-month-panel .cal-cell[data-day]").length > 0 || document.querySelectorAll(".cal-week-panel .cal-cell[data-day]").length === 7, "calendar grid", 20000);
        await page.screenshot({ path: path.join(OUT_DIR, "calendar.png") });
        console.log("[browser-e2e] calendar view rendered");
        await page.click('.rail-btn[title="Boards"]');
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view restored", 20000);
        console.log("[browser-e2e] back on boards view");

        // --- markdown export regression (opt-in) ------------------------------
        let exportToast = null;
        if (withExport) {
            await page.evaluate(() => { const d = document.querySelector("details.board-context"); if (d && !d.open) d.open = true; });
            const marked = await page.evaluate(() => {
                // Two buttons match /Export markdown/: the single-file "(board)" export and the
                // full "(board, lists & tasks)" sequential one — assert on the latter specifically.
                const btns = [...document.querySelectorAll("details.board-context button")];
                const b = btns.find((x) => /lists & tasks/.test(x.textContent));
                if (!b) return false;
                b.click();
                return true;
            });
            if (!marked) throw new Error('board context menu has no "Export markdown (board, lists & tasks)" button');
            console.log("[browser-e2e] export started, waiting for completion toast…");

            // The completion toast only lives ~6s (set_status auto-clear), so every
            // non-empty status reading is appended to a log — the wait below checks
            // the whole log, not just the latest poll. Progress is printed every 15s
            // and a stall (no new downloads for 120s after the first one) fails fast.
            const start = Date.now();
            let lastStatus = "";
            let statusLog = [];
            let lastDownloadCount = -1;
            let stallSince = null;
            let lastProgressAt = start;
            while (Date.now() - start < 300000) {
                const statusText = await page.evaluate(() => { const el = document.querySelector(".status span"); return el ? el.textContent.trim() : ""; });
                if (statusText && statusText !== lastStatus) {
                    statusLog.push(statusText);
                    console.log(`[browser-e2e] status: "${statusText}" (${downloads.length} downloads)`);
                    lastStatus = statusText;
                } else if (!statusText) {
                    lastStatus = ""; // toast cleared — a re-appearing message is logged again
                }
                const success = statusLog.find((s) => /Markdown file\(s\) downloaded/.test(s));
                if (success) { exportToast = success; break; }
                const failure = statusLog.find((s) => /could not|failed/i.test(s) && /markdown|export/i.test(s));
                if (failure) throw new Error(`export failed: ${failure}`);

                if (downloads.length > 0) {
                    if (downloads.length === lastDownloadCount) {
                        if (!stallSince) stallSince = Date.now();
                        else if (Date.now() - stallSince > 120000) {
                            throw new Error(`download stalled at ${downloads.length} files for 120s — status log: ${JSON.stringify(statusLog)}\npageerrors: ${JSON.stringify(pageErrors)}\nconsole errors: ${JSON.stringify(consoleLogs.filter((l) => l.type === "error").slice(-20))}`);
                        }
                    } else { lastDownloadCount = downloads.length; stallSince = null; }
                }

                if (Date.now() - lastProgressAt >= 15000) {
                    console.log(`[browser-e2e] export in progress: ${downloads.length} downloads, status="${lastStatus || "(none)"}"`);
                    lastProgressAt = Date.now();
                }
                await sleep(750);
            }
            if (!exportToast) {
                throw new Error(`timed out waiting for export completion toast after 300s — ${downloads.length} downloads, status log: ${JSON.stringify(statusLog)}\npageerrors: ${JSON.stringify(pageErrors)}\nconsole errors: ${JSON.stringify(consoleLogs.filter((l) => l.type === "error").slice(-20))}`);
            }
            // The toast reports how many files the export loop clicked; every one of those must
            // have produced a real download event (the original bug skipped everything after #1).
            const expected = Number(exportToast.match(/^(\d+) Markdown file/)?.[1] ?? NaN);
            if (Number.isFinite(expected) && downloads.length !== expected) {
                throw new Error(`toast says ${expected} files but only ${downloads.length} download events arrived — sequential downloads were dropped`);
            }
            console.log(`[browser-e2e] export done: "${exportToast}" (${downloads.length}/${Number.isFinite(expected) ? expected : "?"} download events)`);
        }

        // --- console audit ----------------------------------------------------
        const hardErrors = consoleLogs.filter((l) => l.type === "error" && PANIC_RE.test(l.text));
        if (hardErrors.length || pageErrors.length) {
            throw new Error(`wasm panic / uncaught exception detected:\n  pageerrors: ${JSON.stringify(pageErrors)}\n  panics: ${JSON.stringify(hardErrors)}`);
        }

        const report = {
            pass: passName,
            url: BASE_URL,
            browser: executablePath,
            timestamp: new Date().toISOString(),
            tasksTested,
            exportToast,
            downloadCount: downloads.length,
            sampleDownloads: downloads.slice(0, 5),
            consoleErrors: consoleLogs.filter((l) => l.type === "error"),
            consoleWarnings: consoleLogs.filter((l) => l.type === "warning"),
            pageErrors,
            ok: true,
        };
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        console.log(`[browser-e2e] PASS — report at ${path.join("test-results", "browser-editor-e2e", passName, "report.json")}`);
    } finally {
        await browser.close();
    }
}

main().catch((err) => {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    fs.writeFileSync(path.join(OUT_DIR, "failure.txt"), String(err && err.stack || err));
    console.error(`[browser-e2e] FAIL — ${err.message}`);
    process.exitCode = 1;
});
