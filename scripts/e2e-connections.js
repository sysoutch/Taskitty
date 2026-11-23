#!/usr/bin/env node
// e2e-connections.js -- browser (wasm) end-to-end test for the Connections view
// and the task editor's Links card (task #341).
//
// Usage:
//   node scripts/e2e-connections.js [pass-name]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL),
//     started with TASKITTY_DATA_DIR pointing at a throwaway data folder: the test writes data.
//   - Because the script cannot see which workspace the server opened, it refuses to run unless
//     you confirm with --allow-writes (or TASKITTY_E2E_ALLOW_WRITES=1).
//   - A Chromium-based browser (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH).
//
// What it does (all writes go through /browser-api from inside the page, so the
// server's write-origin check passes):
//   1. Creates a temporary list "Connections E2E <stamp>" on the first board with five tasks:
//      A blocks B, C is parent of D, B mentions A (#tk:task in its description), E has no links.
//   2. Opens Connections from the rail and checks: the five tasks render, a blocks edge and a
//      parent edge exist, a mention edge exists, selecting A lists "Blocks" in the panel and dims
//      unrelated nodes, "Only linked tasks" hides E, a far-future date range shows the empty state.
//   3. Double-clicks A to open the editor: the Links card lists "Blocks #B", a refused link
//      (B blocks A = loop) shows the rule in the status bar, adding "related to E" works and
//      removing it works.
//   4. Takes light and dark screenshots, deletes the temporary list (its cards cascade) and fails
//      on any wasm panic or uncaught page exception.
//
// Output: test-results/connections-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let passName = "run";
for (const arg of process.argv.slice(2)) if (!arg.startsWith("--")) passName = arg;
const ALLOW_WRITES = process.argv.includes("--allow-writes") || process.env.TASKITTY_E2E_ALLOW_WRITES === "1";

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "connections-e2e", passName);
const PANIC_RE = /panicked at|RefCell already borrowed|unreachable!|wasm_bindgen::/;
const VIEWPORT = { width: 1440, height: 900 };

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
        await sleep(200);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

/// Same-origin JSON call from inside the page.
async function api(page, method, url, body) {
    return page.evaluate(async ({ method, url, body }) => {
        const r = await fetch(url, { method, headers: { "Content-Type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
        const text = await r.text();
        if (!r.ok) throw new Error(`${method} ${url} -> ${r.status} ${text}`);
        return text ? JSON.parse(text) : null;
    }, { method, url, body });
}

async function main() {
    if (!ALLOW_WRITES) {
        console.error("e2e-connections writes test tasks into whatever workspace the browser server opened.\n"
            + "Start the server with TASKITTY_DATA_DIR set to a throwaway folder, then rerun with --allow-writes.");
        process.exit(2);
    }
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const report = { pass: passName, base: BASE_URL, checks: [], errors: [] };
    const check = (name, ok, detail) => {
        report.checks.push({ name, ok: Boolean(ok), detail });
        console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
    };

    const browser = await chromium.launch({ executablePath: findBrowserExecutable(), headless: true });
    const page = await browser.newPage({ viewport: VIEWPORT });
    page.on("console", (m) => { if (PANIC_RE.test(m.text())) report.errors.push(`console: ${m.text()}`); });
    page.on("pageerror", (e) => report.errors.push(`pageerror: ${e.message}`));

    let listId = null;
    try {
        await page.goto(BASE_URL);
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail");

        // 1. Fixture.
        const boards = await api(page, "GET", "/browser-api/boards");
        if (!boards.length) throw new Error("the workspace has no board to host the fixture");
        const boardId = boards[0].id;
        listId = await api(page, "POST", "/browser-api/lists", { board_id: boardId, name: `Connections E2E ${Date.now()}` });
        const t = {};
        for (const name of ["A", "B", "C", "D", "E"]) t[name] = await api(page, "POST", "/browser-api/tasks", { list_id: listId, name: `E2E ${name}` });
        await api(page, "POST", "/browser-api/links", { from_id: t.A, to_id: t.B, kind: "blocks" });
        await api(page, "POST", "/browser-api/links", { from_id: t.C, to_id: t.D, kind: "parent" });
        const b = await api(page, "GET", `/browser-api/tasks/${t.B}`);
        b.description = `Waits for #tk:task:${t.A}`;
        await api(page, "PUT", `/browser-api/tasks/${t.B}`, b);
        report.fixture = { boardId, listId, tasks: t };

        // Show exactly the fixture board, done tasks hidden, every node kind.
        await page.evaluate((boardId) => {
            for (let i = localStorage.length - 1; i >= 0; i--) {
                const key = localStorage.key(i);
                if (key && key.startsWith("taskitty.connections.filter.")) localStorage.removeItem(key);
            }
            window.__cxBoard = boardId;
        }, boardId);
        await page.reload();
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail after reload");

        // 2. The view.
        await page.click('.app-rail button[aria-label="Connections"]');
        await waitFor(page, () => document.querySelector(".connections-view"), "connections view");
        await page.evaluate((name) => {
            const row = [...document.querySelectorAll(".cx-board-row")].find((r) => r.getAttribute("aria-label") === name);
            if (row && !row.classList.contains("active")) row.click();
        }, boards[0].name);
        const key = (id) => `task:${id}`;
        await waitFor(page, (ids) => ids.every((id) => document.querySelector(`.cx-node[data-key="task:${id}"]`)), "fixture nodes", 20000, Object.values(t));
        check("all five fixture tasks render", true);
        const edgeCounts = await page.evaluate(() => ({
            blocks: document.querySelectorAll(".cx-edges path.cx-edge.blocks").length,
            parent: document.querySelectorAll(".cx-edges path.cx-edge.parent").length,
            ref: document.querySelectorAll(".cx-edges path.cx-edge.ref").length,
        }));
        check("blocks, parent and mention edges are drawn", edgeCounts.blocks >= 1 && edgeCounts.parent >= 1 && edgeCounts.ref >= 1, JSON.stringify(edgeCounts));
        await page.click(".cx-canvas-bar button[aria-label='Fit to view']");
        await sleep(300);
        await page.screenshot({ path: path.join(OUT_DIR, "01-graph-light.png") });

        // Select A: panel lists Blocks, unrelated nodes dim.
        await page.click(`.cx-node[data-key="${key(t.A)}"]`);
        await waitFor(page, () => document.querySelector(".cx-details"), "details panel");
        const panel = await page.evaluate((e) => ({
            groups: [...document.querySelectorAll(".cx-group h4")].map((h) => h.firstChild.textContent),
            eDim: document.querySelector(`.cx-node[data-key="task:${e}"]`).classList.contains("dim"),
        }), t.E);
        check("selecting A shows its Blocks group", panel.groups.includes("Blocks"), panel.groups.join(", "));
        check("unrelated task E is dimmed while A is selected", panel.eDim);
        await page.screenshot({ path: path.join(OUT_DIR, "02-selected.png") });

        // Only linked tasks hides E.
        await page.click('.cx-toggle[aria-label="Only linked tasks"]');
        await waitFor(page, (e) => !document.querySelector(`.cx-node[data-key="task:${e}"]`), "E hidden by Only linked tasks", 15000, t.E);
        check("Only linked tasks hides the unlinked task", true);
        await page.click('.cx-toggle[aria-label="Only linked tasks"]');
        await waitFor(page, (e) => document.querySelector(`.cx-node[data-key="task:${e}"]`), "E back", 15000, t.E);

        // Far-future range: empty state.
        await page.fill('input[aria-label="From date"]', "2099-01-01");
        await page.dispatchEvent('input[aria-label="From date"]', "change");
        await waitFor(page, () => document.querySelector(".cx-empty"), "empty state");
        check("a date range without tasks shows the empty state", true);
        await page.fill('input[aria-label="From date"]', "");
        await page.dispatchEvent('input[aria-label="From date"]', "change");
        await waitFor(page, (a) => document.querySelector(`.cx-node[data-key="task:${a}"]`), "graph back", 15000, t.A);

        // 3. Links card.
        await page.dblclick(`.cx-node[data-key="${key(t.A)}"]`);
        await waitFor(page, () => document.querySelector(".ed-links"), "editor Links card");
        // Links load asynchronously after the card mounts.
        await waitFor(page, () => document.querySelectorAll(".ed-links .ed-link").length > 0, "Links card rows").catch(() => {});
        const rows = await page.evaluate(() => [...document.querySelectorAll(".ed-links .ed-link")].map((li) => li.innerText.replace(/\s+/g, " ").trim()));
        check("Links card lists 'Blocks' for A", rows.some((r) => r.startsWith("Blocks")), rows.join(" | "));
        await page.selectOption(".ed-link-kind-select", "blocked_by");
        await page.fill(".ed-link-search input", `#${t.B}`);
        await page.press(".ed-link-search input", "Enter");
        await waitFor(page, () => /loop/.test(document.body.innerText), "loop refusal message");
        check("a looping link is refused with the rule's message", true);
        await page.selectOption(".ed-link-kind-select", "related");
        await page.fill(".ed-link-search input", `#${t.E}`);
        await page.press(".ed-link-search input", "Enter");
        await waitFor(page, () => [...document.querySelectorAll(".ed-links .ed-link.related")].length === 1, "related link added");
        check("adding a related link from the editor works", true);
        await page.screenshot({ path: path.join(OUT_DIR, "03-links-card.png") });
        await page.click(".ed-links .ed-link.related button[aria-label='Remove link']");
        await waitFor(page, () => document.querySelectorAll(".ed-links .ed-link.related").length === 0, "related link removed");
        check("removing a link from the editor works", true);
        await page.keyboard.press("Escape");
        await waitFor(page, () => !document.querySelector(".ed-links"), "editor closed");

        // 4. Dark mode screenshot.
        await page.click('button[aria-label="Toggle dark mode"]');
        await sleep(400);
        await page.screenshot({ path: path.join(OUT_DIR, "04-graph-dark.png") });
        await page.click('button[aria-label="Toggle dark mode"]');
    } catch (e) {
        report.errors.push(`failure: ${e.message}`);
        console.log(`FAIL  ${e.message}`);
        await page.screenshot({ path: path.join(OUT_DIR, "failure.png") }).catch(() => {});
    } finally {
        if (listId !== null) {
            await api(page, "DELETE", `/browser-api/lists/${listId}`).then(() => console.log("cleanup: temporary list removed")).catch((e) => report.errors.push(`cleanup: ${e.message}`));
        }
        await browser.close();
    }
    report.ok = report.errors.length === 0 && report.checks.every((c) => c.ok);
    fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
    console.log(`${report.ok ? "OK" : "FAILED"}  report: ${path.join(OUT_DIR, "report.json")}`);
    process.exit(report.ok ? 0 : 1);
}

main();
