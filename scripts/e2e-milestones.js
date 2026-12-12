#!/usr/bin/env node
// e2e-milestones.js -- end-to-end test for milestones on tasks (tasks #354, #355).
//
// Usage:
//   node scripts/e2e-milestones.js [pass-name] --allow-writes
//   TASKITTY_CDP_URL=http://127.0.0.1:9222 node scripts/e2e-milestones.js desktop --allow-writes
//
// Desktop mode (TASKITTY_CDP_URL set) attaches to the release exe's WebView2 window (start it with
// WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222 and TASKITTY_DATA_DIR on a throwaway
// folder) and builds the fixture through the app's own Tauri commands. Browser mode needs
// `cargo run -p server` on http://127.0.0.1:3000 with TASKITTY_DATA_DIR on a throwaway folder.
//
// What it checks:
//   1. A task without a milestone shows the editor's Milestones card with the "No milestone yet" hint.
//   2. The picker finds the milestone by name, links it, and the task shows it as a chip (hint gone).
//   3. The board card shows the milestone badge.
//   4. Once every linked task is done, the Milestones view shows the milestone as done (row, badge).
//   5. Reopening one of its tasks reopens the milestone.
//   6. Unlinking from the editor removes the chip. Screenshots throughout; fails on any wasm panic.
//
// Output: test-results/milestones-e2e/<pass>/report.json (+ screenshots)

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
const OUT_DIR = path.join(__dirname, "..", "test-results", "milestones-e2e", passName);
const PANIC_RE = /panicked at|RefCell already borrowed|unreachable!|wasm_bindgen::/;

function findBrowserExecutable() {
    if (process.env.TASKITTY_BROWSER_PATH) return process.env.TASKITTY_BROWSER_PATH;
    for (const p of [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ]) if (fs.existsSync(p)) return p;
    throw new Error("no Chromium browser found -- set TASKITTY_BROWSER_PATH");
}

async function waitFor(page, fn, label, timeoutMs = 15000, arg) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
        try { if (await page.evaluate(fn, arg)) return; } catch (_) { /* mid-render */ }
        await sleep(150);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

async function invoke(page, cmd, args) {
    return page.evaluate(({ cmd, args }) => window.__TAURI__.core.invoke(cmd, args), { cmd, args });
}

async function http(page, method, url, body) {
    return page.evaluate(async ({ method, url, body }) => {
        const r = await fetch(url, { method, headers: { "Content-Type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
        const text = await r.text();
        if (!r.ok) throw new Error(`${method} ${url} -> ${r.status} ${text}`);
        return text ? JSON.parse(text) : null;
    }, { method, url, body });
}

// Fixture operations, desktop (Tauri commands) or browser (/browser-api).
const fx = {
    createBoard: (p, name) => DESKTOP ? invoke(p, "create_board", { name, description: null }) : http(p, "POST", "/browser-api/boards", { name }),
    boardLists: async (p, id) => ((DESKTOP ? await invoke(p, "board_lists", { boardId: id }) : await http(p, "GET", `/browser-api/boards/${id}/lists`)).lists || []),
    removeList: (p, id) => DESKTOP ? invoke(p, "remove_list", { listId: id }) : http(p, "DELETE", `/browser-api/lists/${id}`),
    addList: (p, boardId, name) => DESKTOP ? invoke(p, "add_list", { boardId, name }) : http(p, "POST", "/browser-api/lists", { board_id: boardId, name }),
    addTask: (p, listId, name) => DESKTOP ? invoke(p, "add_task", { listId, name }) : http(p, "POST", "/browser-api/tasks", { list_id: listId, name }),
    addCategory: (p, name) => DESKTOP ? invoke(p, "add_milestone_category", { name }) : http(p, "POST", "/browser-api/milestone-categories", { name }),
    addMilestone: (p, categoryId, name) => DESKTOP ? invoke(p, "add_milestone", { categoryId, name }) : http(p, "POST", "/browser-api/milestones", { category_id: categoryId, name }),
    link: (p, cardId, milestoneId) => DESKTOP ? invoke(p, "link_card_to_milestone", { cardId, milestoneId }) : http(p, "POST", `/browser-api/tasks/${cardId}/milestones`, { milestone_id: milestoneId }),
    milestones: (p) => DESKTOP ? invoke(p, "list_milestones", {}) : http(p, "GET", "/browser-api/milestones"),
    setDone: async (p, taskId, done) => {
        const detail = DESKTOP ? await invoke(p, "task_detail", { taskId }) : await http(p, "GET", `/browser-api/tasks/${taskId}`);
        const t = detail.task || detail;
        t.done = done;
        return DESKTOP ? invoke(p, "save_task", { task: t }) : http(p, "PUT", `/browser-api/tasks/${taskId}`, t);
    },
};

async function skipOverlay(page) {
    await page.evaluate(() => {
        const skip = [...document.querySelectorAll(".agent-ctx-overlay button")].find((b) => b.innerText.trim() === "Skip for now");
        if (skip) skip.click();
    });
    await sleep(250);
}

async function clickRail(page, label) {
    await page.evaluate((label) => document.querySelector(`.app-rail button[title="${label}"]`)?.click(), label);
    await sleep(400);
}

async function milestoneRow(page, name) {
    return page.evaluate((name) => {
        const row = [...document.querySelectorAll(".ms-row")].find((r) => r.querySelector(".ms-name")?.textContent.trim() === name);
        if (!row) return null;
        return { done: row.classList.contains("done"), badge: row.querySelector(".ms-done-badge")?.innerText.trim() || null, count: row.querySelector(".count")?.innerText.trim(), checked: row.querySelector("input[type=checkbox]")?.checked };
    }, name);
}

async function main() {
    if (!ALLOW_WRITES) {
        console.error("e2e-milestones writes a test board and milestone: point the app at a throwaway data folder and pass --allow-writes.");
        process.exit(2);
    }
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const report = { pass: passName, mode: DESKTOP ? "desktop" : "browser", checks: [], errors: [] };
    const check = (name, ok, detail) => {
        report.checks.push({ name, ok: Boolean(ok), detail });
        console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
    };
    const shot = (page, name) => page.screenshot({ path: path.join(OUT_DIR, `${name}.png`) });

    const browser = DESKTOP ? await chromium.connectOverCDP(CDP_URL) : await chromium.launch({ executablePath: findBrowserExecutable(), headless: true });
    const page = DESKTOP ? browser.contexts()[0].pages()[0] : await browser.newPage({ viewport: { width: 1440, height: 900 } });
    page.on("console", (m) => { if (PANIC_RE.test(m.text())) report.errors.push(`console: ${m.text()}`); });
    page.on("pageerror", (e) => report.errors.push(`pageerror: ${e.message}`));

    try {
        if (!DESKTOP) await page.goto(BASE_URL);
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail");
        await skipOverlay(page);

        // Fixture: a board with one list and two tasks, a category with one milestone.
        const stamp = Date.now();
        const boardName = `Milestone E2E ${stamp}`;
        const msName = `GA ${stamp}`;
        const boardId = await fx.createBoard(page, boardName);
        for (const l of await fx.boardLists(page, boardId)) await fx.removeList(page, l.id);
        const listId = await fx.addList(page, boardId, "Todo");
        const taskA = await fx.addTask(page, listId, "Ship the installer");
        const taskB = await fx.addTask(page, listId, "Write release notes");
        const categoryId = await fx.addCategory(page, `Release E2E ${stamp}`);
        const milestoneId = await fx.addMilestone(page, categoryId, msName);
        report.fixture = { boardId, listId, taskA, taskB, categoryId, milestoneId };

        await page.reload();
        await waitFor(page, () => document.querySelector(".app-rail"), "app rail after reload");
        await skipOverlay(page);
        await clickRail(page, "Boards");
        await waitFor(page, (name) => [...document.querySelectorAll(".board-row .row-name")].some((e) => e.textContent.trim() === name), "board in sidebar", 15000, boardName);
        await page.evaluate((name) => [...document.querySelectorAll(".board-row .row-name")].find((e) => e.textContent.trim() === name)?.click(), boardName);
        await waitFor(page, (id) => document.querySelector(`.card[data-task-id="${id}"]`), "task A card", 15000, taskA);

        // 1. Editor: Milestones card with the missing-milestone hint.
        await page.evaluate((id) => document.querySelector(`.card[data-task-id="${id}"] .card-title`)?.click(), taskA);
        await waitFor(page, () => document.querySelector(".ed-milestones"), "editor milestones card");
        const before = await page.evaluate(() => ({ hint: document.querySelector(".ed-milestones .ms-missing")?.innerText.trim() || null, chips: document.querySelectorAll(".ed-milestones .ms-chip").length }));
        check("a task without a milestone shows the missing-milestone hint", before.hint && before.chips === 0, before.hint);
        await page.evaluate(() => document.querySelector(".ed-milestones").scrollIntoView({ block: "center" }));
        await shot(page, "1-editor-no-milestone");

        // 2. Picker: search and link.
        await page.evaluate(() => document.querySelector(".ed-milestones .ed-add-ms").click());
        await waitFor(page, () => document.querySelector(".ms-picker .ms-search input"), "milestone picker");
        await page.click(".ms-picker .ms-search input");
        await page.keyboard.type(String(stamp).slice(-6), { delay: 15 });
        await sleep(300);
        const options = await page.evaluate(() => [...document.querySelectorAll(".ms-picker .ms-option .ms-option-name")].map((e) => e.textContent.trim()));
        check("the picker search finds the milestone by name", options.length === 1 && options[0] === msName, options.join(" | "));
        const focused = await page.evaluate(() => document.activeElement?.matches(".ms-search input"));
        check("the picker search keeps focus while typing", focused);
        await shot(page, "2-editor-picker");
        await page.evaluate((name) => [...document.querySelectorAll(".ms-picker .ms-option")].find((b) => b.querySelector(".ms-option-name")?.textContent.trim() === name)?.click(), msName);
        await waitFor(page, (name) => [...document.querySelectorAll(".ed-milestones .ms-chip-name")].some((e) => e.textContent.trim() === name), "linked milestone chip", 10000, msName);
        const after = await page.evaluate(() => ({ hint: Boolean(document.querySelector(".ed-milestones .ms-missing")), picker: Boolean(document.querySelector(".ms-picker")) }));
        check("linking shows the chip, hides the hint and closes the picker", !after.hint && !after.picker);
        await page.evaluate(() => document.querySelector(".ed-milestones").scrollIntoView({ block: "center" }));
        await shot(page, "3-editor-linked");

        // 3. Board card badge.
        await page.evaluate(() => document.querySelector(".ed-close")?.click());
        await sleep(400);
        await waitFor(page, ({ id, name }) => [...document.querySelectorAll(`.card[data-task-id="${id}"] .card-milestone`)].some((e) => e.textContent.trim() === name), "card milestone badge", 10000, { id: taskA, name: msName });
        check("the board card shows the milestone badge", true);
        await shot(page, "4-board-card-badge");

        // 4. Every linked task done -> milestone done in the Milestones view.
        await fx.link(page, taskB, milestoneId);
        await fx.setDone(page, taskA, true);
        let ms = (await fx.milestones(page)).flatMap((c) => c.milestones).find((m) => m.id === milestoneId);
        check("one of two linked tasks done leaves the milestone open", ms && !ms.done && ms.task_count === 2 && ms.done_task_count === 1, ms && `${ms.done_task_count}/${ms.task_count}`);
        await fx.setDone(page, taskB, true);
        ms = (await fx.milestones(page)).flatMap((c) => c.milestones).find((m) => m.id === milestoneId);
        check("the last linked task done marks the milestone done", ms && ms.done, ms && `${ms.done_task_count}/${ms.task_count}`);
        await clickRail(page, "Milestones");
        await waitFor(page, (name) => [...document.querySelectorAll(".ms-row.done .ms-name")].some((e) => e.textContent.trim() === name), "done milestone row", 10000, msName);
        const row = await milestoneRow(page, msName);
        check("the Milestones view shows it done (row, checkbox, badge)", row && row.done && row.checked && row.badge === "Done" && row.count === "2/2", JSON.stringify(row));
        await page.evaluate((name) => [...document.querySelectorAll(".ms-row")].find((r) => r.querySelector(".ms-name")?.textContent.trim() === name)?.scrollIntoView({ block: "center" }), msName);
        await shot(page, "5-milestones-view-done");

        // 5. Reopening a task reopens the milestone (view reloads when opened).
        await fx.setDone(page, taskB, false);
        await clickRail(page, "Boards");
        await clickRail(page, "Milestones");
        await waitFor(page, (name) => [...document.querySelectorAll(".ms-row:not(.done) .ms-name")].some((e) => e.textContent.trim() === name), "reopened milestone row", 10000, msName);
        const reopened = await milestoneRow(page, msName);
        check("reopening a linked task reopens the milestone", reopened && !reopened.done && !reopened.badge && reopened.count === "1/2", JSON.stringify(reopened));
        await shot(page, "6-milestones-view-reopened");

        // 6. Unlink from the editor.
        await clickRail(page, "Boards");
        await waitFor(page, (id) => document.querySelector(`.card[data-task-id="${id}"]`), "task A card again", 15000, taskA);
        await page.evaluate((id) => document.querySelector(`.card[data-task-id="${id}"] .card-title`)?.click(), taskA);
        await waitFor(page, () => document.querySelector(".ed-milestones .ms-chip-remove"), "chip remove button");
        await page.evaluate(() => document.querySelector(".ed-milestones .ms-chip-remove").click());
        await waitFor(page, () => document.querySelector(".ed-milestones .ms-missing") && !document.querySelector(".ed-milestones .ms-chip"), "chip removed");
        check("unlinking from the editor removes the chip", true);
        await page.evaluate(() => document.querySelector(".ed-close")?.click());
    } catch (e) {
        report.errors.push(`exception: ${e.message}`);
        console.log(`ERROR ${e.message}`);
        try { await shot(page, "error"); } catch (_) { /* closed */ }
    } finally {
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        if (!DESKTOP) await browser.close();
        else await browser.close().catch(() => {});
    }
    const failed = report.checks.filter((c) => !c.ok).length + report.errors.length;
    console.log(`\n${report.checks.length - report.checks.filter((c) => !c.ok).length}/${report.checks.length} checks passed, ${report.errors.length} errors -> ${OUT_DIR}`);
    process.exit(failed ? 1 : 0);
}

main();
