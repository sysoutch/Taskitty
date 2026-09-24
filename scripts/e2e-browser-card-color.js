#!/usr/bin/env node
// e2e-browser-card-color.js â€” browser (wasm) regression test for per-task card colors.
//
// Usage:
//   node scripts/e2e-browser-card-color.js [pass-name]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL)
//   - A Chromium-based browser installed (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH)
//
// What it does:
//   1. Discovers the board the app auto-opens on load (boards.first() â€” later boards never render
//      without navigation), picks its shortest seeded column (first three non-hidden lists by
//      task_total; open_board_lazy only seeds ~3 columns and off-screen lists stay skeletons) and
//      creates a temporary card there via POST /browser-api/tasks. Leftover e2e-color*/diag-probe-card
//      tasks from crashed runs are deleted first so the column stays short and unambiguous.
//   2. Loads the app, waits for the fixture card to mount as a real .card[data-task-id] (two-phase
//      wait: data restore without scrolling, then a vertical walk of the column), right-clicks it to
//      open its context menu and picks the first preset swatch (#3478c7); asserts the `.card.colored`
//      accent strip renders with the expected color AND that the DB row flips has_color=1 / color=<hex>
//      through the real PUT /browser-api/tasks/{id} route.
//   3. Uses the custom <input type="color"> picker and asserts persistence of a non-preset hex.
//   4. Clicks "No color" and asserts has_color=0 while the last hex value is retained (Unity compat).
//   5. Deletes the temporary card, audits the console for wasm panics, writes report.json + screenshots.
//
// Output: test-results/browser-card-color-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let passName = "run";
for (const arg of process.argv.slice(2)) passName = arg;

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "browser-card-color-e2e", passName);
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
    throw new Error("no Chromium browser found â€” set TASKITTY_BROWSER_PATH to chrome/msedge executable");
}

// Poll page.evaluate until fn(arg) returns truthy.
async function waitFor(page, fn, label, timeoutMs = 15000, arg) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
        try { if (await page.evaluate(fn, arg)) return; } catch (_) { /* page mid-navigation */ }
        await sleep(250);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

// Poll the real DB through /browser-api until the task row matches `predicate`.
async function waitForDb(taskId, predicate, label, timeoutMs = 15000) {
    const start = Date.now();
    let last = null;
    while (Date.now() - start < timeoutMs) {
        try {
            const res = await fetch(`${BASE_URL}/browser-api/tasks/${taskId}`);
            if (res.ok) { last = await res.json(); if (predicate(last)) return last; }
        } catch (_) { /* server mid-request */ }
        await sleep(250);
    }
    throw new Error(`timeout waiting for DB state (${label}) â€” last row: ${JSON.stringify(last)}`);
}

// --- API discovery -------------------------------------------------------------
// The app auto-opens boards.first() on load, so only that board's lists can render without
// navigation. open_board_lazy seeds roughly the first three columns; fixture cards must live in
// one of those (the shortest by task_total) or they stay skeleton placeholders forever.
async function discoverTarget(baseUrl) {
    const boards = await (await fetch(`${baseUrl}/browser-api/boards`)).json();
    if (!Array.isArray(boards) || !boards.length) throw new Error("no boards found via /browser-api/boards");
    const board = boards[0]; // the app opens exactly this one on load
    const b = await (await fetch(`${baseUrl}/browser-api/boards/${board.id}/lists`)).json();
    const lists = Array.isArray(b.lists) ? b.lists : [];
    if (!lists.length) throw new Error(`app auto-opens board ${board.id} "${board.name}" which has no lists -- nothing to render`);
    const totals = new Map();
    const leftovers = [];
    for (const list of lists) {
        // task_total is the authoritative column size (tasks.length with a small limit is not).
        const lp = await (await fetch(`${baseUrl}/browser-api/lists/${list.id}/page?offset=0&limit=50`)).json();
        const tasks = Array.isArray(lp.tasks) ? lp.tasks : [];
        totals.set(list.id, typeof lp.task_total === "number" ? lp.task_total : tasks.length);
        for (const t of tasks) {
            if (/^(e2e-color|diag-probe-card)/.test(String(t.name || ""))) leftovers.push({ id: t.id, list_id: list.id });
        }
    }
    return { board, lists, totals, leftovers };
}

// Shortest of the first three non-hidden lists â€” exactly the columns open_board_lazy seeds with
// data on load. A short column loads fully in one page (LAZY_PAGE_SIZE=32) and its whole row space
// stays inside the per-column card window; a new task is appended at MAX(position)+1, so it lands
// on page 1 whenever the column holds <= 32 tasks. Longer columns still work: the phase-2 walk in
// mountFixtureCard drives scroll-driven load_more until the card mounts.
function pickFixtureList(target) {
    const seedCandidates = target.lists.slice(0, 3).filter((l) => !l.hidden);
    if (!seedCandidates.length) throw new Error("no visible list among the board's first three columns -- fixture card would not render");
    let best = seedCandidates[0];
    for (const l of seedCandidates) {
        if ((target.totals.get(l.id) ?? Infinity) < (target.totals.get(best.id) ?? Infinity)) best = l;
    }
    return best;
}

// Delete leftover e2e-color*/diag-probe-card tasks from crashed earlier runs so the fixture
// column stays short and the card locator stays unambiguous.
async function cleanLeftovers(leftovers) {
    for (const t of leftovers) {
        const res = await fetch(`${BASE_URL}/browser-api/tasks/${t.id}`, { method: "DELETE", headers: { Origin: BASE_URL } });
        console.log(`[card-color-e2e] pre-cleanup DELETE task ${t.id} -> HTTP ${res.status}`);
    }
}

// --- fixture card mounting (adapted from e2e-tk-ref.js) -------------------------
// One probe of the fixture column: reports whether the target card is mounted and how much real
// content the column currently holds. Skeleton cards carry no data-task-id, so they never match.
async function probeCardColumn(page, listId, taskId, nudge) {
    try {
        return await page.evaluate(
            ({ listId, id, nudge }) => {
                const col = document.querySelector(`.list[data-list-id="${listId}"]`);
                if (!col) return { found: false, hasRealCard: false, state: "no column" };
                if (col.querySelector(`.card[data-task-id="${id}"]`)) return { found: true, hasRealCard: true, state: null };
                const scroller = col.querySelector(":scope > .cards");
                if (!scroller) return { found: false, hasRealCard: false, state: `no scroller; parked=${col.classList.contains("list-parked")}` };
                const real = [...col.querySelectorAll(".card[data-task-id]")].length;
                const snap = `top=${scroller.scrollTop} h=${scroller.scrollHeight} ch=${scroller.clientHeight} real=${real}/${col.querySelectorAll(".card").length}`;
                if (nudge) {
                    // Walk down the column so the windowed pass remounts rows near it (wrapping to the top at the bottom).
                    if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 4) scroller.scrollTop = 0;
                    else scroller.scrollTop += Math.max(160, Math.round(scroller.clientHeight * 0.75));
                }
                return { found: false, hasRealCard: real > 0, state: snap };
            },
            { listId: String(listId), id: String(taskId), nudge }
        );
    } catch (_) { /* page mid-navigation */ return { found: false, hasRealCard: false, state: "evaluate error" }; }
}

// Wait until the fixture card is a mounted .card[data-task-id] in its column. Phase 1 waits for
// the column's data WITHOUT scrolling (an in-flight list page is dropped if a vertical scroll
// event fires while it loads); phase 2 walks the column vertically once real cards are resident,
// which also drives load_more for columns whose tail was not part of the initial fill.
async function mountFixtureCard(page, listId, taskId) {
    await page.evaluate(() => { const vp = document.querySelector(".lists"); if (vp) vp.scrollLeft = 0; });
    const dbg = !!process.env.TK_E2E_DEBUG;
    const trail = [];
    const note = (s) => { if (dbg && s) { trail.push(s); if (trail.length > 40) trail.shift(); } };
    const start = Date.now();
    const PHASE1_MS = 8000, TOTAL_MS = 25000;

    while (Date.now() - start < Math.min(PHASE1_MS, TOTAL_MS)) {
        const r = await probeCardColumn(page, listId, taskId, false);
        if (r.found) return;
        note(r.state);
        if (r.hasRealCard) break; // data resident -- the windowed walk below can do its job.
        await sleep(250);
    }

    while (Date.now() - start < TOTAL_MS) {
        const r = await probeCardColumn(page, listId, taskId, true);
        if (r.found) return;
        note(r.state);
        await sleep(250);
    }
    throw new Error(`timeout waiting for: fixture card task=${taskId} mounted in list ${listId}${dbg ? `\n--- mount debug trail ---\n${trail.slice(-15).join("\n")}` : ""}`);
}

async function main() {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const target = await discoverTarget(BASE_URL);
    const fixtureList = pickFixtureList(target);
    console.log(`[card-color-e2e] board=${target.board.id} "${target.board.name}" lists=[${target.lists.map((l) => l.id).join(",")}] fixtureList=${fixtureList.id}(total ${target.totals.get(fixtureList.id)})`);

    // Remove fixtures a crashed earlier run left behind so the host column stays short.
    await cleanLeftovers(target.leftovers);

    const title = `e2e-color-${Date.now()}`;
    const created = await fetch(`${BASE_URL}/browser-api/tasks`, {
        method: "POST",
        headers: { "Content-Type": "application/json", Origin: BASE_URL },
        body: JSON.stringify({ list_id: fixtureList.id, name: title }),
    });
    if (!created.ok) throw new Error(`failed to create temporary card: ${created.status} ${await created.text()}`);
    const taskId = Number(await created.json()); // POST returns the new id as a bare JSON number

    const consoleLogs = [];
    const pageErrors = [];
    let browser;
    let page = null;
    try {
        browser = await chromium.launch({ executablePath: findBrowserExecutable(), headless: true });
        const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
        page = await context.newPage();
        page.setDefaultTimeout(15000);
        page.on("console", (msg) => consoleLogs.push({ type: msg.type(), text: msg.text() }));
        page.on("pageerror", (err) => pageErrors.push(String(err)));

        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        // Real cards carry the details button; skeleton placeholders do not.
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view with task cards", 30000);

        // Mount the fixture card before any interaction (two-phase wait + column walk).
        await mountFixtureCard(page, fixtureList.id, taskId);
        const card = page.locator(`.list[data-list-id="${fixtureList.id}"] .card[data-task-id="${taskId}"]`);
        if (!(await card.count())) throw new Error("fixture card locator resolved to nothing after mount");

        // Baseline: a fresh card must not be colored.
        if (await card.evaluate((el) => el.classList.contains("colored"))) throw new Error("fresh card unexpectedly has the .colored class");

        const openMenu = async () => {
            await card.click({ button: "right" });
            const menu = page.locator("details.task-context[open]");
            await menu.waitFor({ state: "visible", timeout: 5000 });
            return menu;
        };

        // --- 1. preset swatch (first one is blue #3478c7) ------------------------
        let menu = await openMenu();
        await page.screenshot({ path: path.join(OUT_DIR, "01-context-menu.png") });
        const firstSwatchHex = "#3478c7"; // TASK_COLOR_PRESETS[0] in board.rs
        await menu.locator(".color-swatch").first().click();
        await waitForDb(taskId, (t) => t.has_color === true && t.color === firstSwatchHex, `preset ${firstSwatchHex}`);
        // The UI re-render follows the same save; poll for the accent strip instead of asserting once.
        await waitFor(page, (id) => { const el = document.querySelector(`.card[data-task-id="${id}"]`); return !!el && el.classList.contains("colored"); }, `colored class after preset ${firstSwatchHex}`, 5000, String(taskId));
        const stripColor = await card.evaluate((el) => getComputedStyle(el, "::before").backgroundColor);
        if (stripColor !== "rgb(52, 120, 199)") throw new Error(`accent strip color mismatch: ${stripColor}`);
        console.log(`[card-color-e2e] preset OK â€” has_color=1 color=${firstSwatchHex} strip=${stripColor}`);
        await page.screenshot({ path: path.join(OUT_DIR, "02-preset-blue.png") });

        // --- 2. custom picker ----------------------------------------------------
        const customHex = "#1234ab";
        menu = await openMenu();
        await menu.locator(".color-custom input[type=color]").fill(customHex);
        await waitForDb(taskId, (t) => t.has_color === true && t.color === customHex, `custom ${customHex}`);
        // The UI re-render follows the same save; poll for the accent strip instead of asserting once.
        const expectedStrip2 = "rgb(18, 52, 171)";
        await waitFor(page, (a) => { const el = document.querySelector(`.card[data-task-id="${a.id}"]`); return !!el && getComputedStyle(el, "::before").backgroundColor === a.strip; }, `accent strip ${expectedStrip2} after custom pick`, 5000, { id: String(taskId), strip: expectedStrip2 });
        const stripColor2 = await card.evaluate((el) => getComputedStyle(el, "::before").backgroundColor);
        if (stripColor2 !== expectedStrip2) throw new Error(`accent strip color mismatch after custom pick: ${stripColor2}`);
        console.log(`[card-color-e2e] custom OK â€” has_color=1 color=${customHex} strip=${stripColor2}`);
        await page.screenshot({ path: path.join(OUT_DIR, "03-custom.png") });

        // --- 3. clear ("No color") ----------------------------------------------
        menu = await openMenu();
        const noColorButton = menu.getByRole("button", { name: "No color" });
        if (!(await noColorButton.count())) throw new Error("'No color' button missing while a color is active");
        await noColorButton.click();
        const cleared = await waitForDb(taskId, (t) => t.has_color === false, "clear has_color");
        if (cleared.color !== customHex) throw new Error(`expected retained hex ${customHex} after clear, got ${JSON.stringify(cleared.color)}`);
        // Poll for the re-render that drops .colored (the DB write and Leptos update race).
        await waitFor(page, (id) => { const el = document.querySelector(`.card[data-task-id="${id}"]`); return !!el && !el.classList.contains("colored"); }, "colored class removed after clear", 5000, String(taskId));
        console.log(`[card-color-e2e] clear OK â€” has_color=0 retained color=${cleared.color}`);
        await page.screenshot({ path: path.join(OUT_DIR, "04-cleared.png") });

        // --- console audit --------------------------------------------------------
        const hardErrors = consoleLogs.filter((l) => l.type === "error" && PANIC_RE.test(l.text));
        if (hardErrors.length || pageErrors.length) {
            throw new Error(`wasm panic / uncaught exception detected:\n  pageerrors: ${JSON.stringify(pageErrors)}\n  panics: ${JSON.stringify(hardErrors)}`);
        }

        const report = {
            pass: passName, url: BASE_URL, browser: findBrowserExecutable(), timestamp: new Date().toISOString(),
            boardId: target.board.id, listId: fixtureList.id,
            taskId, title, presetHex: firstSwatchHex, customHex, retainedAfterClear: cleared.color, ok: true,
            consoleErrors: consoleLogs.filter((l) => l.type === "error"),
            consoleWarnings: consoleLogs.filter((l) => l.type === "warning"), pageErrors,
        };
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        console.log(`[card-color-e2e] PASS â€” report at ${path.join("test-results", "browser-card-color-e2e", passName, "report.json")}`);
    } finally {
        // Always clean up the temporary card.
        try { await fetch(`${BASE_URL}/browser-api/tasks/${taskId}`, { method: "DELETE", headers: { Origin: BASE_URL } }); } catch (_) { /* best effort */ }
        if (browser) await browser.close();
    }
}

main().catch((err) => {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    fs.writeFileSync(path.join(OUT_DIR, "failure.txt"), String(err && err.stack || err));
    console.error(`[card-color-e2e] FAIL â€” ${err.message}`);
    process.exitCode = 1;
});
