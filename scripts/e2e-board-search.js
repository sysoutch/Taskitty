#!/usr/bin/env node
// e2e-board-search.js -- browser (wasm) end-to-end test for board search and list search
// on lazily paged lists (task #348).
//
// Usage:
//   node scripts/e2e-board-search.js [pass-name] --allow-writes
//   TASKITTY_CDP_URL=http://127.0.0.1:9222 node scripts/e2e-board-search.js desktop --allow-writes
//
// Desktop mode (TASKITTY_CDP_URL set): attaches to the running release exe's WebView2 window
// (start it with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222 and
// TASKITTY_DATA_DIR on a throwaway folder) and creates the fixture through the app's own Tauri
// commands, so the filter travels the real IPC path.
//
// Prerequisites (browser mode):
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL),
//     started with TASKITTY_DATA_DIR pointing at a throwaway data folder: the test writes data.
//   - A Chromium-based browser (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH).
//
// What it checks:
//   1. A fresh board with a 400-card list ("Big") and a 10-card list ("Small"). Matches for
//      "zebra" sit at the top, the middle and the very end of Big (one only in a description),
//      far outside the first resident page.
//   2. Board search "zebra": every match shows (also the deep ones), nothing else does, the
//      column badges and the header count matches across the whole list.
//   3. Word order does not matter ("stripe zebra"), every word must match ("zebra crash").
//   4. A loose search ("card", 397 matches) can be scrolled to its last match without paging
//      the whole list into memory and without "memory cap reached".
//   5. Clearing restores the full list; the list-header search filters its own column only.
//   6. Both search fields keep keyboard focus while results refetch mid-typing.
//   7. Light and dark screenshots; fails on any wasm panic or page exception.
//
// Output: test-results/board-search-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let passName = "run";
for (const arg of process.argv.slice(2)) if (!arg.startsWith("--")) passName = arg;
const ALLOW_WRITES = process.argv.includes("--allow-writes") || process.env.TASKITTY_E2E_ALLOW_WRITES === "1";

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const CDP_URL = process.env.TASKITTY_CDP_URL || "";
const DESKTOP = Boolean(CDP_URL);
const OUT_DIR = path.join(__dirname, "..", "test-results", "board-search-e2e", passName);
const PANIC_RE = /panicked at|RefCell already borrowed|unreachable!|wasm_bindgen::/;
const VIEWPORT = { width: 1440, height: 900 };
const BIG_CARDS = 400;
const SMALL_CARDS = 10;
/// Big-list cards named "zebra stripe <n>" (top, middle, end) plus one with "zebra" only in its description.
const ZEBRA_NAMED = [5, 150, 390];
const ZEBRA_DESCRIPTION = 395;
/// A loose search must reach its last match while fetching far fewer rows than the list holds.
const MAX_ROWS_FOR_LOOSE_SEARCH = 250;

function findBrowserExecutable() {
    if (process.env.TASKITTY_BROWSER_PATH) return process.env.TASKITTY_BROWSER_PATH;
    const candidates = [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    for (const p of candidates) if (fs.existsSync(p)) return p;
    throw new Error("no Chromium browser found -- set TASKITTY_BROWSER_PATH to chrome/msedge executable");
}

async function waitFor(page, fn, label, timeoutMs = 15000, arg) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
        try { if (await page.evaluate(fn, arg)) return; } catch (_) { /* page mid-render */ }
        await sleep(150);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

/// Desktop mode: the same fixture calls mapped onto the app's Tauri commands.
async function desktopApi(page, method, url, body) {
    const call = (cmd, args) => page.evaluate(({ cmd, args }) => window.__TAURI__.core.invoke(cmd, args), { cmd, args });
    let m;
    if (method === "POST" && url === "/browser-api/boards") return call("create_board", { name: body.name, description: null });
    if (method === "GET" && (m = url.match(/^\/browser-api\/boards\/(\d+)\/lists$/))) return call("board_lists", { boardId: Number(m[1]) });
    if (method === "DELETE" && (m = url.match(/^\/browser-api\/lists\/(\d+)$/))) return call("remove_list", { listId: Number(m[1]) });
    if (method === "POST" && url === "/browser-api/lists") return call("add_list", { boardId: body.board_id, name: body.name });
    if (method === "POST" && url === "/browser-api/tasks") return call("add_task", { listId: body.list_id, name: body.name });
    if (method === "GET" && (m = url.match(/^\/browser-api\/tasks\/(\d+)$/))) return call("task_detail", { taskId: Number(m[1]) });
    if (method === "PUT" && (m = url.match(/^\/browser-api\/tasks\/(\d+)$/))) return call("save_task", { task: body });
    throw new Error(`no desktop mapping for ${method} ${url}`);
}

/// Same-origin JSON call from inside the page.
async function api(page, method, url, body) {
    if (DESKTOP) return desktopApi(page, method, url, body);
    return page.evaluate(async ({ method, url, body }) => {
        const r = await fetch(url, { method, headers: { "Content-Type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
        const text = await r.text();
        if (!r.ok) throw new Error(`${method} ${url} -> ${r.status} ${text}`);
        return text ? JSON.parse(text) : null;
    }, { method, url, body });
}

/// Names of the cards rendered in a column, and its badge.
async function column(page, listId) {
    return page.evaluate((id) => {
        const col = document.querySelector(`.list[data-list-id="${id}"]`);
        if (!col) return null;
        const names = [...col.querySelectorAll(".card[data-task-id]")].map((c) => (c.querySelector(".card-title, .title, h3, h4") || c).innerText.split("\n")[0].trim());
        const badge = col.querySelector(".count");
        return { names, badge: badge ? badge.innerText.trim() : null };
    }, listId);
}

async function main() {
    if (!ALLOW_WRITES) {
        console.error("e2e-board-search writes a test board into whatever workspace the browser server opened.\n"
            + "Start the server with TASKITTY_DATA_DIR set to a throwaway folder, then rerun with --allow-writes.");
        process.exit(2);
    }
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const report = { pass: passName, base: BASE_URL, checks: [], errors: [] };
    const check = (name, ok, detail) => {
        report.checks.push({ name, ok: Boolean(ok), detail });
        console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
    };

    const browser = DESKTOP
        ? await chromium.connectOverCDP(CDP_URL)
        : await chromium.launch({ executablePath: findBrowserExecutable(), headless: true });
    const page = DESKTOP ? browser.contexts()[0].pages()[0] : await browser.newPage({ viewport: VIEWPORT });
    report.mode = DESKTOP ? "desktop" : "browser";
    page.on("console", (m) => { if (PANIC_RE.test(m.text())) report.errors.push(`console: ${m.text()}`); });
    page.on("pageerror", (e) => report.errors.push(`pageerror: ${e.message}`));
    // Every card row the page fetches, per list (memory proxy: rows that reach the client).
    const rowsFetched = {};
    let statusLog = [];
    page.on("response", async (res) => {
        // Browser: GET /browser-api/lists/<id>/page; desktop: Tauri IPC POST .../list_page with {listId}.
        let listId = (res.url().match(/\/browser-api\/lists\/(\d+)\/page/) || [])[1];
        if (!listId && /list_page/.test(res.url())) {
            try { listId = String(JSON.parse(res.request().postData() || "{}").listId); } catch (_) { /* no body */ }
        }
        if (!listId) return;
        try {
            const body = await res.json();
            rowsFetched[listId] = (rowsFetched[listId] || 0) + (body.tasks ? body.tasks.length : 0);
        } catch (_) { /* aborted */ }
    });

    try {
        if (!DESKTOP) await page.goto(BASE_URL);
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail");

        // A fresh desktop data folder opens the first-start agent-context interview; skip it.
        await page.evaluate(() => {
            const skip = [...document.querySelectorAll(".agent-ctx-overlay button")].find((b) => b.innerText.trim() === "Skip for now");
            if (skip) skip.click();
        });
        await sleep(300);

        // 1. Fixture: a fresh board with exactly two lists.
        const boardName = `Search E2E ${Date.now()}`;
        const boardId = await api(page, "POST", "/browser-api/boards", { name: boardName });
        for (const l of (await api(page, "GET", `/browser-api/boards/${boardId}/lists`)).lists || []) {
            await api(page, "DELETE", `/browser-api/lists/${l.id}`); // drop template lists
        }
        const big = await api(page, "POST", "/browser-api/lists", { board_id: boardId, name: "Big" });
        const small = await api(page, "POST", "/browser-api/lists", { board_id: boardId, name: "Small" });
        let descTask = null;
        for (let n = 0; n < BIG_CARDS; n++) {
            const name = ZEBRA_NAMED.includes(n) ? `zebra stripe ${n}` : `card ${n}`;
            const id = await api(page, "POST", "/browser-api/tasks", { list_id: big, name });
            if (n === ZEBRA_DESCRIPTION) descTask = id;
        }
        const t = await api(page, "GET", `/browser-api/tasks/${descTask}`);
        t.description = "Spotted a zebra here";
        await api(page, "PUT", `/browser-api/tasks/${descTask}`, t);
        for (let n = 0; n < SMALL_CARDS; n++) {
            await api(page, "POST", "/browser-api/tasks", { list_id: small, name: n === 3 ? "zebra two" : `small ${n}` });
        }
        report.fixture = { boardId, big, small };

        // Open the board (fresh page so the sidebar lists it; no saved filter).
        await page.evaluate(() => { for (let i = localStorage.length - 1; i >= 0; i--) { const k = localStorage.key(i); if (k && /filter/i.test(k)) localStorage.removeItem(k); } });
        await page.reload();
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail after reload");
        await page.evaluate(() => {
            const skip = [...document.querySelectorAll(".agent-ctx-overlay button")].find((b) => b.innerText.trim() === "Skip for now");
            if (skip) skip.click();
        });
        await waitFor(page, (name) => [...document.querySelectorAll(".board-row .row-name")].some((e) => e.textContent.trim() === name), "fixture board in the sidebar", 15000, boardName);
        await page.evaluate((name) => {
            // The deepest element carrying exactly the board name is its sidebar row label.
            const el = [...document.querySelectorAll("*")].find((e) => e.children.length === 0 && e.textContent.trim() === name);
            if (el) el.click();
        }, boardName);
        await waitFor(page, (id) => document.querySelector(`.list[data-list-id="${id}"] .card[data-task-id]`), "Big list cards", 20000, big);
        check("the fixture board opened", true, boardName);
        await sleep(500);
        let c = await column(page, big);
        check("unfiltered Big list shows its full total", c.badge === String(BIG_CARDS), `badge ${c.badge}`);
        const headerText = () => page.evaluate(() => (document.querySelector(".board-summary") || {}).innerText || "");
        check("header counts every card", (await headerText()).includes(`${BIG_CARDS + SMALL_CARDS} tasks`), await headerText());
        await page.screenshot({ path: path.join(OUT_DIR, "01-unfiltered.png") });

        // 2. Board search.
        await page.click('button[aria-label="Card filters"]');
        await waitFor(page, () => document.querySelector('input[aria-label="Search tasks"]'), "filter panel");
        // The backdrop's centre is covered by the panel itself; click it directly.
        const closePanel = async () => {
            await page.evaluate(() => { const b = document.querySelector(".filter-backdrop"); if (b) b.click(); });
            await waitFor(page, () => !document.querySelector(".filter-backdrop"), "filter panel closed", 5000);
        };
        const search = async (q) => {
            await page.fill('input[aria-label="Search tasks"]', q);
            await sleep(900); // debounce + refetch
        };
        // Real keystrokes with pauses longer than the debounce: refetches land mid-typing.
        const focusAfterTyping = async (selector, parts) => {
            await page.click(selector);
            for (const part of parts) {
                await page.keyboard.type(part, { delay: 60 });
                await sleep(800);
            }
            return page.evaluate((sel) => {
                const el = document.activeElement;
                return { same: !!el && el.matches(sel), value: el ? el.value : null };
            }, selector);
        };
        const typed = await focusAfterTyping('input[aria-label="Search tasks"]', ["ze", "b", "ra"]);
        check("board search keeps focus while typing", typed.same && typed.value === "zebra", JSON.stringify(typed));
        await sleep(400);
        await waitFor(page, (id) => { const b = document.querySelector(`.list[data-list-id="${id}"] .count`); return b && b.innerText.trim() === "4"; }, "Big badge 4", 10000, big);
        c = await column(page, big);
        const expected = [...ZEBRA_NAMED.map((n) => `zebra stripe ${n}`), `card ${ZEBRA_DESCRIPTION}`];
        check("board search shows every match in Big, also the deep ones", expected.every((n) => c.names.includes(n)), c.names.join(", "));
        check("board search shows nothing that does not match", c.names.length === expected.length, `${c.names.length} cards`);
        const s = await column(page, small);
        check("Small list shows its one match", s.badge === "1" && s.names.length === 1 && s.names[0] === "zebra two", `${s.badge}: ${s.names.join(", ")}`);
        check("header shows matches of total", (await headerText()).includes(`5 of ${BIG_CARDS + SMALL_CARDS} tasks`), await headerText());
        await closePanel();
        await page.screenshot({ path: path.join(OUT_DIR, "02-search-zebra.png") });

        // 3. Word order and every-word rules.
        await page.click('button[aria-label="Card filters"]');
        await search("stripe zebra");
        c = await column(page, big);
        check("word order does not matter", c.badge === "3" && c.names.length === 3, `${c.badge}: ${c.names.join(", ")}`);
        await search("zebra crash");
        c = await column(page, big);
        check("every word has to match", c.badge === "0" && c.names.length === 0, `${c.badge}: ${c.names.join(", ")}`);

        // 4. Loose search: reach the last match without loading the whole list.
        for (const k of Object.keys(rowsFetched)) delete rowsFetched[k];
        await search("card");
        const looseMatches = String(BIG_CARDS - ZEBRA_NAMED.length);
        await waitFor(page, ([id, n]) => { const b = document.querySelector(`.list[data-list-id="${id}"] .count`); return b && b.innerText.trim() === n; }, `Big badge ${looseMatches}`, 10000, [big, looseMatches]);
        await closePanel();
        await page.evaluate((id) => {
            const sc = document.querySelector(`.list[data-list-id="${id}"] .cards`) || document.querySelector(`.list[data-list-id="${id}"] [class*="scroll"]`);
            window.__bigScroller = !!sc;
        }, big);
        // Scroll the column to its very bottom in steps (wheel over the column).
        const box = await page.evaluate((id) => { const r = document.querySelector(`.list[data-list-id="${id}"]`).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }, big);
        await page.mouse.move(box.x, box.y);
        for (let i = 0; i < 60; i++) {
            await page.mouse.wheel(0, 4000);
            await sleep(120);
            c = await column(page, big);
            if (c.names.includes("card 399")) break;
        }
        await sleep(600);
        c = await column(page, big);
        check("a loose search scrolls to its last match", c.names.includes("card 399"), c.names.slice(-4).join(", "));
        const rows = rowsFetched[String(big)];
        if (rows === undefined) {
            report.notMeasured = "page responses were not visible over this transport";
            console.log("SKIP  rows fetched (IPC responses not visible)");
        } else {
            check("the loose search fetches far fewer rows than the list holds", rows <= MAX_ROWS_FOR_LOOSE_SEARCH, `${rows} rows fetched for ${BIG_CARDS} cards`);
        }
        statusLog = await page.evaluate(() => (document.querySelector(".status") || {}).innerText || "");
        check("no memory cap message", !/memory cap/i.test(statusLog), statusLog || "status empty");
        await page.screenshot({ path: path.join(OUT_DIR, "03-loose-search-bottom.png") });

        // 5. Clear restores everything.
        await page.click('button[aria-label="Card filters"]');
        await page.click('button[aria-label="Clear search"]');
        await sleep(900);
        await closePanel();
        c = await column(page, big);
        check("clearing the search restores the full list", c.badge === String(BIG_CARDS) && c.names.includes("card 0"), `${c.badge}: ${c.names.slice(0, 3).join(", ")}`);

        // List-header search: only its own column is filtered.
        // Header actions show on hover.
        await page.hover(`.list[data-list-id="${big}"] .row-name`);
        await page.click(`.list[data-list-id="${big}"] button[title="Search cards in this list"]`);
        await waitFor(page, (id) => document.querySelector(`.list[data-list-id="${id}"] .list-search input`), "list search field", 5000, big);
        const listTyped = await focusAfterTyping(`.list[data-list-id="${big}"] .list-search input`, ["ze", "b", "ra"]);
        check("list search keeps focus while typing", listTyped.same && listTyped.value === "zebra", JSON.stringify(listTyped));
        await sleep(400);
        c = await column(page, big);
        check("list search finds every match in its column", expected.every((n) => c.names.includes(n)) && c.names.length === expected.length, c.names.join(", "));
        const s2 = await column(page, small);
        check("list search leaves other columns alone", s2.badge === String(SMALL_CARDS), `Small badge ${s2.badge}`);
        await page.screenshot({ path: path.join(OUT_DIR, "04-list-search.png") });
        await page.click('button[aria-label="Toggle dark mode"]').catch(() => {});
        await sleep(400);
        await page.screenshot({ path: path.join(OUT_DIR, "05-list-search-dark.png") });
        await page.click('button[aria-label="Toggle dark mode"]').catch(() => {});
        await page.press(`.list[data-list-id="${big}"] .list-search input`, "Escape");
        await sleep(900);
        c = await column(page, big);
        check("closing the list search restores the column", c.badge === String(BIG_CARDS), `badge ${c.badge}`);
    } catch (e) {
        report.errors.push(`failure: ${e.message}`);
        await page.screenshot({ path: path.join(OUT_DIR, "error.png") }).catch(() => {});
    }
    await browser.close();
    report.rowsFetched = rowsFetched;
    fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
    const failed = report.checks.filter((c) => !c.ok).length + report.errors.length;
    for (const e of report.errors) console.log(`ERROR ${e}`);
    console.log(`${report.checks.length - report.checks.filter((c) => !c.ok).length}/${report.checks.length} checks passed, ${report.errors.length} errors`);
    process.exit(failed ? 1 : 0);
}

main();
