#!/usr/bin/env node
// e2e-browser-dates.js — browser (wasm) regression test for task start/due dates in the editor.
//
// Usage:
//   node scripts/e2e-browser-dates.js [pass-name]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL)
//   - A Chromium-based browser installed (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH)
//
// What it does (regression for the "date not displayed, gone after save" bug):
//   1. Creates a task via /browser-api and sets both start + due dates on it.
//   2. Loads the app, opens the editor for that card, and asserts both `datetime-local`
//      inputs display the expected local values (the old code rendered them blank).
//   3. Saves without touching the dates and verifies via /browser-api that both persist.
//   4. Reloads the page, reopens the editor, and asserts the inputs still show the dates.
//   5. Changes only the title, saves again, and verifies the dates survive an unrelated edit.
//   6. Deletes the task (cleanup) and fails on any wasm panic / uncaught exception.
//
// Output: test-results/browser-dates-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// --- args --------------------------------------------------------------------
let passName = "run";
for (const arg of process.argv.slice(2)) {
    if (!arg.startsWith("--")) passName = arg;
}

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "browser-dates-e2e", passName);
const PANIC_RE = /panicked at|time not implemented on this platform|RefCell already borrowed|unreachable!|wasm_bindgen::/;

// Write endpoints require the app-origin header (mirrors the desktop IPC trust boundary).
const H = { "Content-Type": "application/json", Origin: BASE_URL };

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

// --- API helpers --------------------------------------------------------------
async function api(pathname, method = "GET", body) {
    const res = await fetch(`${BASE_URL}${pathname}`, {
        method,
        headers: H,
        body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!res.ok) throw new Error(`API ${method} ${pathname} → ${res.status}: ${await res.text()}`);
    const text = await res.text();
    return text ? JSON.parse(text) : null;
}

// Pick a short, visible list whose cards are guaranteed to render without horizontal scrolling.
// The board only lazy-loads cards for the FIRST `INITIAL_VISIBLE_LISTS` columns on load
// (app.rs `INITIAL_VISIBLE_LISTS`; other columns stay parked until horizontal scroll).
const INITIAL_VISIBLE_LISTS = 3; // mirrors frontend/src/app.rs

async function pickList() {
    const boards = await api("/browser-api/boards");
    if (!Array.isArray(boards) || !boards.length) throw new Error("no boards found via /browser-api/boards");
    for (const board of boards) {
        const b = await api(`/browser-api/boards/${board.id}/lists`);
        const lists = Array.isArray(b.lists) ? b.lists : [];
        if (!lists.length) continue;
        const total = (l) => (Number.isFinite(l.task_total) ? l.task_total : 0);
        // Only the first three columns render cards on load — pick the shortest visible one.
        let candidates = lists.slice(0, INITIAL_VISIBLE_LISTS).filter((l) => !l.hidden);
        if (!candidates.length) candidates = lists.filter((l) => !l.hidden); // fallback: best effort
        if (!candidates.length) continue;
        candidates.sort((a, c) => total(a) - total(c));
        return { board, list: candidates[0], seedLists: lists.slice(0, INITIAL_VISIBLE_LISTS) };
    }
    throw new Error("no lists found on any board");
}

// Delete cards a crashed earlier run left behind so the host column stays short and the fixture
// card locator stays unambiguous (same convention as scripts/e2e-browser-card-color.js).
async function cleanLeftovers(lists) {
    for (const l of lists) {
        const lp = await api(`/browser-api/lists/${l.id}/page?offset=0&limit=50`);
        const tasks = Array.isArray(lp.tasks) ? lp.tasks : [];
        for (const t of tasks) {
            if (String(t.name || "").startsWith("[e2e] date persistence")) {
                await api(`/browser-api/tasks/${t.id}`, "DELETE");
                console.log(`[dates-e2e] pre-cleanup DELETE task ${t.id}`);
            }
        }
    }
}

// UTC ISO-8601 → the value a `datetime-local` input must show in this browser's timezone.
function expectedLocalValue(isoUtc) {
    const d = new Date(isoUtc);
    if (Number.isNaN(d.getTime())) throw new Error(`test date is not valid: ${isoUtc}`);
    const p = (n, w = 2) => String(n).padStart(w, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

// --- fixture card mounting (adapted from scripts/e2e-tk-ref.js) -----------------
// Columns are windowed-rendered: only rows near the scroller viewport stay in the DOM, and a new
// task is appended at MAX(position)+1 — i.e. the tail of its column, which starts out unmounted.
// Phase 1 waits for the column's data to be resident WITHOUT scrolling (a vertical scroll event
// while the first page loads drops it via list_scroll_gen invalidation); phase 2 then drives a real
// vertical walk until our card mounts (wrapping to the top at the bottom).
async function probeCardColumn(page, listId, taskId, nudge) {
    try {
        return await page.evaluate(
            ({ listId, id, nudge }) => {
                const col = document.querySelector(`.list[data-list-id="${listId}"]`);
                if (!col) return { found: false, hasRealCard: false };
                if (col.querySelector(`.card[data-task-id="${id}"]`)) return { found: true, hasRealCard: true };
                const scroller = col.querySelector(":scope > .cards");
                if (!scroller) return { found: false, hasRealCard: false };
                const real = [...col.querySelectorAll(".card")].some((c) => c.hasAttribute("data-task-id"));
                if (nudge) {
                    // Walk down the column so the windowed pass remounts rows near it (wrapping to the top at the bottom).
                    if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 4) scroller.scrollTop = 0;
                    else scroller.scrollTop += Math.max(160, Math.round(scroller.clientHeight * 0.75));
                }
                return { found: false, hasRealCard: real };
            },
            { listId: String(listId), id: String(taskId), nudge }
        );
    } catch (_) { /* page mid-navigation */ return { found: false, hasRealCard: false }; }
}

async function mountFixtureCard(page, listId, taskId) {
    await page.evaluate(() => { const vp = document.querySelector(".lists"); if (vp) vp.scrollLeft = 0; });
    const start = Date.now();
    // Phase 1: wait for the column's data to come back, hands off the scroller.
    while (Date.now() - start < 6000) {
        const r = await probeCardColumn(page, listId, taskId, false);
        if (r.found) return;
        if (r.hasRealCard) break; // data resident — the windowed walk below can do its job.
        await sleep(250);
    }
    // Phase 2: drive a real vertical scroll of the column until the card mounts.
    while (Date.now() - start < 30000) {
        const r = await probeCardColumn(page, listId, taskId, true);
        if (r.found) return;
        await sleep(250);
    }
    throw new Error(`timeout waiting for card ${taskId} to mount in list ${listId}`);
}

// Click the quick-action button of our fixture card. Search + click happen in one evaluate so a
// Leptos re-render can't drop our marker between the two round-trips (a real page.click on a stale
// node just times out). The stable data-task-id is preferred; exact title text is the fallback.
async function openCardEditor(page, taskId, name) {
    const clicked = await page.evaluate(({ id, title }) => {
        const byId = document.querySelector(`.card[data-task-id="${id}"]`);
        if (byId) {
            const btn = byId.querySelector('button[title="Task details and comments"]');
            if (btn) { btn.click(); return true; }
        }
        const leaves = [...document.querySelectorAll("*")].filter((el) => el.textContent.trim() === title);
        for (const leaf of leaves) {
            let node = leaf;
            for (let i = 0; i < 6 && node; i++, node = node.parentElement) {
                const btn = node.querySelector ? node.querySelector('button[title="Task details and comments"]') : null;
                if (btn) { btn.click(); return true; }
            }
        }
        return false;
    }, { id: String(taskId), title: name });
    if (!clicked) throw new Error(`card for "${name}" not found in board view`);
}

// Read the two editor date inputs. Returns null when the editor is not open.
async function readEditorDates(page) {
    return page.evaluate(() => {
        const ed = document.querySelector(".overlay .editor");
        if (!ed) return null;
        const start = ed.querySelector('input[type="datetime-local"][aria-label="Start date"]');
        const due = ed.querySelector('input[type="datetime-local"][aria-label="Due date"]');
        if (!start || !due) return null;
        return { start: start.value, due: due.value };
    });
}

async function main() {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const executablePath = findBrowserExecutable();
    console.log(`[dates-e2e] pass=${passName} url=${BASE_URL} browser=${executablePath}`);

    // --- setup: create a dated task ------------------------------------------
    const target = await pickList();
    const list = target.list;
    await cleanLeftovers(target.seedLists);
    const title = `[e2e] date persistence ${new Date().toISOString().slice(0, 19).replace(/[:T]/g, "")}`;
    const created = await api("/browser-api/tasks", "POST", { list_id: list.id, name: title });
    const taskId = typeof created === "number" ? created : created.id;
    if (!taskId) throw new Error(`task creation did not return an id: ${JSON.stringify(created)}`);

    // A fixed instant ~7 days out so the expected value is stable across the run.
    const isoUtc = new Date(Date.now() + 86400000 * 7).toISOString();
    for (const field of ["start", "due"]) {
        await api(`/browser-api/tasks/${taskId}/date`, "POST", { field, value: isoUtc });
    }
    const seeded = await api(`/browser-api/tasks/${taskId}`);
    if (!seeded.has_start_date || !seeded.has_due_date) throw new Error("could not seed dates on the test task");
    console.log(`[dates-e2e] created task ${taskId} in list ${list.id} with start+due = ${isoUtc}`);

    const browser = await chromium.launch({ headless: true, executablePath });
    let taskIdForCleanup = taskId;
    try {
        const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
        const page = await context.newPage();
        page.setDefaultTimeout(15000);

        const consoleLogs = [];
        const pageErrors = [];
        page.on("console", (msg) => {
            const type = msg.type();
            if (type === "error" || type === "warning") consoleLogs.push({ type, text: msg.text() });
        });
        page.on("pageerror", (err) => pageErrors.push(String(err)));

        // --- load app ---------------------------------------------------------
        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view with task cards", 30000);
        console.log("[dates-e2e] app loaded, board rendered");

        // The new card sits at the tail of its column (MAX(position)+1) — windowed rendering keeps
        // it out of the DOM until we walk the column. Mount it before interacting.
        await mountFixtureCard(page, list.id, taskId);

        // --- display: editor shows the seeded dates ----------------------------
        await openCardEditor(page, taskId, title);
        const expected = expectedLocalValue(isoUtc);
        let dates = null;
        const startWait = Date.now();
        while (Date.now() - startWait < 20000) {
            dates = await readEditorDates(page);
            if (dates && dates.start === expected && dates.due === expected) break;
            await sleep(250);
        }
        if (!dates || dates.start !== expected || dates.due !== expected) {
            throw new Error(`editor date inputs do not display the seeded dates — got ${JSON.stringify(dates)}, expected both = "${expected}"`);
        }
        console.log(`[dates-e2e] editor displays start+due = ${expected}`);
        await page.screenshot({ path: path.join(OUT_DIR, "editor-dates.png") });

        // --- persistence: save without touching the dates ----------------------
        await page.getByRole("button", { name: "Save changes" }).click();
        await waitFor(page, () => !document.querySelector(".overlay .editor"), "editor closed after save", 20000);
        const afterSave = await api(`/browser-api/tasks/${taskId}`);
        if (!afterSave.has_start_date || !afterSave.has_due_date) {
            throw new Error(`dates were wiped by an unchanged save — ${JSON.stringify({ has_start_date: afterSave.has_start_date, has_due_date: afterSave.has_due_date })}`);
        }
        console.log("[dates-e2e] unchanged save preserved both dates");

        // --- reload: values survive a full page reload -------------------------
        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view after reload", 30000);
        // Fresh load re-seeds the column at scrollTop=0 — walk to our tail card again.
        await mountFixtureCard(page, list.id, taskId);
        await openCardEditor(page, taskId, title);
        const startWait2 = Date.now();
        while (Date.now() - startWait2 < 20000) {
            dates = await readEditorDates(page);
            if (dates && dates.start === expected && dates.due === expected) break;
            await sleep(250);
        }
        if (!dates || dates.start !== expected || dates.due !== expected) {
            throw new Error(`after reload the editor no longer shows the dates — got ${JSON.stringify(dates)}, expected both = "${expected}"`);
        }
        console.log("[dates-e2e] dates still displayed after page reload");

        // --- unrelated edit: change only the title, dates must survive --------
        const newTitle = `${title} (edited)`;
        await page.fill('.overlay .editor textarea[placeholder="Task title"]', newTitle);
        await page.getByRole("button", { name: "Save changes" }).click();
        await waitFor(page, () => !document.querySelector(".overlay .editor"), "editor closed after title save", 20000);
        const afterEdit = await api(`/browser-api/tasks/${taskId}`);
        if (afterEdit.name !== newTitle) throw new Error(`title edit did not persist — got "${afterEdit.name}"`);
        if (!afterEdit.has_start_date || !afterEdit.has_due_date) {
            throw new Error(`dates were wiped by an unrelated title save — ${JSON.stringify({ has_start_date: afterEdit.has_start_date, has_due_date: afterEdit.has_due_date })}`);
        }
        console.log("[dates-e2e] title edit preserved both dates");

        // --- console audit ------------------------------------------------------
        const hardErrors = consoleLogs.filter((l) => l.type === "error" && PANIC_RE.test(l.text));
        if (hardErrors.length || pageErrors.length) {
            throw new Error(`wasm panic / uncaught exception detected:\n  pageerrors: ${JSON.stringify(pageErrors)}\n  panics: ${JSON.stringify(hardErrors)}`);
        }

        const report = {
            pass: passName,
            url: BASE_URL,
            browser: executablePath,
            timestamp: new Date().toISOString(),
            taskId,
            seededIsoUtc: isoUtc,
            expectedLocalValue: expected,
            consoleErrors: consoleLogs.filter((l) => l.type === "error"),
            consoleWarnings: consoleLogs.filter((l) => l.type === "warning"),
            pageErrors,
            ok: true,
        };
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        console.log(`[dates-e2e] PASS — report at ${path.join("test-results", "browser-dates-e2e", passName, "report.json")}`);
    } finally {
        // Cleanup: remove the test card (best effort).
        try { await api(`/browser-api/tasks/${taskIdForCleanup}`, "DELETE"); console.log(`[dates-e2e] cleaned up task ${taskIdForCleanup}`); }
        catch (err) { console.warn(`[dates-e2e] cleanup failed for task ${taskIdForCleanup}: ${err.message}`); }
        await browser.close();
    }
}

main().catch((err) => {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    fs.writeFileSync(path.join(OUT_DIR, "failure.txt"), String(err && err.stack || err));
    console.error(`[dates-e2e] FAIL — ${err.message}`);
    process.exitCode = 1;
});