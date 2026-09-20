#!/usr/bin/env node
// e2e-tk-ref.js -- browser (wasm) regression test for clickable #tk: reference tokens.
//
// Usage:
//   node scripts/e2e-tk-ref.js [pass-name]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL)
//   - A Chromium-based browser installed (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH)
//
// What it does:
//   1. Discovers the first board that has at least one list and at least one task via /browser-api.
//   2. Loads the app headlessly, then creates temporary cards in the shortest of its first three
//      lists (same-origin fetch from inside the page so the server's write-origin check passes):
//        - a title containing #tk:task-<id> pointing at an existing card on that board,
//        - a title containing #tk:list-<id> pointing at another column of the same board,
//        - invalid tokens (#tk:board-0 / #tk:nope-1) which must stay plain text,
//        - a valid #tk:board-<id> plus an unknown #tk:workspace-<name>,
//        - (when the registry has workspaces/groups) known #tk:workspace- and #tk:workspacegroup- refs.
//   3. Reloads and verifies rendering + clicks each rendered .tk-ref anchor:
//        - resolved display names: task/list/board/workspace/group anchors show the referenced item's NAME, not the token,
//        - unknown workspace tokens stay plain text (no registry hit),
//        - task token -> editor opens showing the REFERENCED card's title (proves navigation AND that
//          the click is swallowed -- otherwise the host card's own editor would open),
//        - list token -> the column ends up centered in the .lists viewport (mirrors center_on_list math),
//        - invalid tokens -> no .tk-ref anchors at all.
//   4. Deletes the temporary cards and fails on any wasm panic / uncaught page exception.
//
// Output: test-results/tk-ref-e2e/<pass>/report.json (+ screenshots)

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// --- args --------------------------------------------------------------------
let passName = "run";
for (const arg of process.argv.slice(2)) if (!arg.startsWith("--")) passName = arg;

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "tk-ref-e2e", passName);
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
    throw new Error("no Chromium browser found -- set TASKITTY_BROWSER_PATH to chrome/msedge executable");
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

// --- API discovery -------------------------------------------------------------
// Read-only GETs need no origin check. Returns the first board that has at least
// one list and at least one task (the app auto-opens boards.first() on load).
async function discoverTarget(baseUrl) {
    const boards = await (await fetch(`${baseUrl}/browser-api/boards`)).json();
    if (!Array.isArray(boards) || !boards.length) throw new Error("no boards found via /browser-api/boards");
    for (const board of boards) {
        const b = await (await fetch(`${baseUrl}/browser-api/boards/${board.id}/lists`)).json();
        const lists = Array.isArray(b.lists) ? b.lists : [];
        if (!lists.length) continue;
        // First page of every list: task_total drives fixture-column picking, the rows supply a target
        // task, and any "e2e-tk" leftovers from a crashed earlier run are collected for pre-cleanup.
        let targetTask = null;
        const totals = new Map();
        const leftovers = [];
        for (const list of lists) {
            const lp = await (await fetch(`${baseUrl}/browser-api/lists/${list.id}/page?offset=0&limit=50`)).json();
            const tasks = Array.isArray(lp.tasks) ? lp.tasks : [];
            totals.set(list.id, typeof lp.task_total === "number" ? lp.task_total : tasks.length);
            for (const t of tasks) {
                if (String(t.name || "").startsWith("e2e-tk ")) leftovers.push({ id: t.id, list_id: list.id });
                else if (!targetTask) targetTask = { id: t.id, name: t.name, list_id: list.id };
            }
        }
        if (targetTask) return { board, lists, targetTask, totals, leftovers };
    }
    throw new Error("no board with a task found via /browser-api -- nothing to test");
}

// Pick a #tk:workspace- ref that resolves against the registry: prefer the active workspace's
// display name (unique + token-safe), fall back to any unique safe name, then to the path form.
// Returns null when no registered workspace can be addressed by token at all.
function pickWorkspaceRef(workspaces) {
    const isTokenSafe = (s) => typeof s === "string" && /^[A-Za-z0-9_\-./:\\]+$/.test(s);
    const safe = workspaces.filter((w) => isTokenSafe(w.name));
    const ordered = [...safe].sort((a, b) => Number(b.active || false) - Number(a.active || false));
    for (const w of ordered) {
        const dupes = workspaces.filter((x) => String(x.name).toLowerCase() === w.name.toLowerCase()).length;
        if (dupes === 1) return { ref: `#tk:workspace-${w.name}`, label: w.name, via: "name" };
    }
    const w = workspaces.find((x) => x.active) || workspaces[0];
    if (w && isTokenSafe(w.path)) return { ref: `#tk:workspace-${w.path}`, label: w.name, via: "path" };
    return null;
}

// Same-origin write from inside the page (the server rejects writes without the local page origin).
async function apiInPage(page, method, urlPath, body) {
    return page.evaluate(async ({ method, urlPath, body }) => {
        const res = await fetch(urlPath, {
            method,
            headers: body ? { "content-type": "application/json" } : undefined,
            body: body ? JSON.stringify(body) : undefined,
        });
        if (!res.ok) throw new Error(`${method} ${urlPath} -> HTTP ${res.status}: ${(await res.text()).slice(0, 200)}`);
        return res.json();
    }, { method, urlPath, body });
}

// Defensive safety net: columns are windowed-rendered (per-column virtual scroll), so after any
// navigation make sure the fixture host column is back in the horizontal viewport and the named card
// is mounted before clicking it. With fixtures in a short seeded column this returns almost
// immediately; for long columns it restores the leftmost view first.
async function ensureFixtureMounted(page, name) {
    const prefix = name.split(" #tk:")[0];
    await page.evaluate(() => { const vp = document.querySelector(".lists"); if (vp) vp.scrollLeft = 0; });
    await waitFor(
        page,
        (p) => [...document.querySelectorAll(".card")].some((c) => (c.querySelector(".card-title")?.textContent || "").includes(p)),
        `fixture card "${prefix}" mounted`,
        15000,
        prefix
    );
}

// Find the fixture card by title text and click its .tk-ref anchor of `kind`.
async function clickTkRef(page, name, kind) {
    return page.evaluate(({ name, kind }) => {
        // Match on the stable prefix before the first token: resolvable refs render as display names.
        const prefix = name.split(" #tk:")[0];
        const card = [...document.querySelectorAll(".card")].find((c) => (c.querySelector(".card-title")?.textContent || "").includes(prefix));
        if (!card) return "no-card";
        const a = card.querySelector(`a.tk-ref[data-tk-kind="${kind}"]`);
        if (!a) return "no-anchor";
        a.click();
        return "clicked";
    }, { name, kind });
}
async function main() {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const executablePath = findBrowserExecutable();
    console.log(`[tk-ref-e2e] pass=${passName} url=${BASE_URL} browser=${executablePath}`);

    const target = await discoverTarget(BASE_URL);
    const board = target.board;
    // Fixture cards live in the shortest of the board's first three columns -- exactly the ones
    // open_board_lazy seeds with data on load. A short column loads fully in one page and its whole row
    // space stays inside the per-column card window, so fixtures remain mounted across navigation. Long
    // columns only keep their top rows resident: cards appended at the bottom become spacers after the
    // initial render and never remount without a real scroll event (per-column virtualization), which
    // would make clicking them flaky.
    const seedCandidates = target.lists.slice(0, 3).filter((l) => !l.hidden);
    let fixtureList = (seedCandidates.length ? seedCandidates : [target.lists[0]])[0];
    for (const l of seedCandidates) {
        if ((target.totals.get(l.id) ?? Infinity) < (target.totals.get(fixtureList.id) ?? Infinity)) fixtureList = l;
    }
    // List B is the centering destination: prefer a different column than the fixture host.
    let listB = target.lists.length > 1 ? target.lists[target.lists.length - 1] : fixtureList;
    if (listB.id === fixtureList.id && target.lists.length > 1) {
        listB = target.lists.find((l) => l.id !== fixtureList.id);
    }
    console.log(`[tk-ref-e2e] board=${board.id} "${board.name}" lists=[${target.lists.map((l) => l.id).join(",")}] fixtureList=${fixtureList.id}(total ${target.totals.get(fixtureList.id)}) listB=${listB.id} targetTask=${target.targetTask.id}`);

    const browser = await chromium.launch({ headless: true, executablePath });
    let created = [];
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

        // --- load app -----------------------------------------------------------
        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view with task cards", 30000);
        console.log("[tk-ref-e2e] app loaded, board rendered");

        // --- create fixture cards -------------------------------------------------
        // Remove fixtures a crashed earlier run left in the host column so it stays short and unambiguous.
        for (const l of target.leftovers.filter((x) => x.list_id === fixtureList.id)) {
            const status = await page.evaluate(async (id) => (await fetch(`/browser-api/tasks/${id}`, { method: "DELETE" })).status, l.id);
            console.log(`[tk-ref-e2e] pre-cleanup DELETE leftover ${l.id} -> HTTP ${status}`);
        }
        // Registry data for workspace/group refs (read-only GETs; no origin check needed).
        const workspaces = await (await fetch(`${BASE_URL}/browser-api/workspaces`)).json();
        const groupsRaw = await (await fetch(`${BASE_URL}/browser-api/workspace-groups`)).json();
        const wsRefInfo = pickWorkspaceRef(Array.isArray(workspaces) ? workspaces : []);
        const group = Array.isArray(groupsRaw) && groupsRaw.length ? groupsRaw[0] : null;
        console.log(`[tk-ref-e2e] registry: ${Array.isArray(workspaces) ? workspaces.length : 0} workspace(s), ${group ? `group "${group.name}" (id=${group.id})` : "no groups"}`);

        const names = {
            taskRef: `e2e-tk task-ref #tk:task-${target.targetTask.id}`,
            listRef: `e2e-tk list-ref #tk:list-${listB.id}`,
            invalid: "e2e-tk invalid #tk:board-0 and #tk:nope-1",
            boardRef: `e2e-tk board-ref #tk:board-${board.id} plus #tk:workspace-Nope`,
        };
        if (wsRefInfo) names.wsRef = `e2e-tk ws-ref ${wsRefInfo.ref}`;
        if (group) {
            names.groupRef = `e2e-tk group-ref #tk:workspacegroup-${group.id}`;
        } else {
            // No groups in the registry: an unknown id must still render as a raw-token link,
            // and clicking it surfaces "not found" (after the load-in-flight retries).
            names.groupRefUnknown = "e2e-tk group-unknown #tk:workspacegroup-987654";
        }
        for (const [key, name] of Object.entries(names)) {
            const id = await apiInPage(page, "POST", "/browser-api/tasks", { list_id: fixtureList.id, name });
            created.push({ key, id, name });
            console.log(`[tk-ref-e2e] created ${key} card id=${id}`);
        }

        // Reload so the fresh cards are part of a clean initial render.
        await page.reload({ waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view after reload", 30000);

        // The app auto-opens boards.first(); select our board from the sidebar when it is not open.
        const myListIds = target.lists.map((l) => String(l.id));
        const onMyBoard = await page.evaluate((ids) => [...document.querySelectorAll(".list[data-list-id]")].some((el) => ids.includes(el.getAttribute("data-list-id"))), myListIds);
        if (!onMyBoard) {
            console.log("[tk-ref-e2e] auto-opened board is not the target -- selecting it from the sidebar");
            await page.click(`div.board-row[data-board-id="${board.id}"]`);
            await waitFor(page, (ids) => [...document.querySelectorAll(".list[data-list-id]")].some((el) => ids.includes(el.getAttribute("data-list-id"))), "target board columns", 20000, myListIds);
        }

        // Wait until all fixture cards are rendered. Match on the stable text prefix before
        // the first token: resolvable #tk: refs render as display names, not raw tokens.
        await waitFor(page, (names) => {
            const titles = [...document.querySelectorAll(".card-title")].map((el) => el.textContent || "");
            return Object.values(names).every((n) => {
                const prefix = n.split(" #tk:")[0];
                return titles.some((t) => t.includes(prefix));
            });
        }, "all fixture cards rendered", 30000, names);
        console.log("[tk-ref-e2e] fixture cards visible");

        // --- invalid tokens must stay plain text ------------------------------------
        const invalidCheck = await page.evaluate((name) => {
            const card = [...document.querySelectorAll(".card")].find((c) => (c.querySelector(".card-title")?.textContent || "").includes(name));
            if (!card) return null;
            const titleEl = card.querySelector(".card-title");
            return { anchors: titleEl.querySelectorAll("a.tk-ref").length, text: titleEl.textContent };
        }, names.invalid);
        if (!invalidCheck) throw new Error("fixture card with invalid tokens not rendered");
        if (invalidCheck.anchors !== 0) throw new Error(`invalid tokens produced ${invalidCheck.anchors} .tk-ref anchors -- they must stay plain text`);
        console.log("[tk-ref-e2e] invalid tokens render as plain text [ok]");

        // --- resolved display names -------------------------------------------------
        // Numeric refs must show the referenced item's NAME instead of the raw token;
        // known workspace/group refs resolve against the registry (served in browser mode
        // via /browser-api), and the unknown workspace ref has no registry hit, so it stays plain.
        const wsCardId = created.find((c) => c.key === "wsRef") ? String(created.find((c) => c.key === "wsRef").id) : null;
        const groupCardEntry = created.find((c) => c.key === "groupRef") || created.find((c) => c.key === "groupRefUnknown");
        const groupCardId = groupCardEntry ? String(groupCardEntry.id) : null;
        const labelCheck = await page.evaluate(({ taskCardId, targetTaskId, listCardId, listBId, boardRefCardId, boardId, wsCardId, groupCardId }) => {
            const byCard = (id) => document.querySelector(`[data-task-id="${id}"] .card-title`);
            const taskAnchor = byCard(taskCardId)?.querySelector(`a.tk-ref[data-tk-kind="task"][data-tk-id="${targetTaskId}"]`);
            const listAnchor = byCard(listCardId)?.querySelector(`a.tk-ref[data-tk-kind="list"][data-tk-id="${listBId}"]`);
            if (!taskAnchor || !listAnchor) return null;
            const boardCard = byCard(boardRefCardId);
            if (!boardCard) return null;
            const boardAnchor = boardCard.querySelector(`a.tk-ref[data-tk-kind="board"][data-tk-id="${boardId}"]`);
            const wsAnchor = wsCardId ? byCard(wsCardId)?.querySelector('a.tk-ref[data-tk-kind="workspace"]') : null;
            const groupTitleEl = groupCardId ? byCard(groupCardId) : null;
            const groupAnchor = groupTitleEl ? groupTitleEl.querySelector('a.tk-ref[data-tk-kind="workspacegroup"]') : null;
            return {
                taskLabel: taskAnchor.textContent,
                listLabel: listAnchor.textContent,
                boardAnchors: boardCard.querySelectorAll("a.tk-ref").length,
                boardLabel: boardAnchor ? boardAnchor.textContent : null,
                workspacePlain: boardCard.textContent.includes("#tk:workspace-Nope"),
                wsLabel: wsAnchor ? wsAnchor.textContent : (wsCardId ? "missing" : null),
                groupLabel: groupAnchor ? groupAnchor.textContent : (groupCardId ? "missing" : null),
                // Diagnostics for failure analysis: the raw title HTML of the group fixture card.
                groupTitleHtml: groupTitleEl ? groupTitleEl.innerHTML : "(card not found)",
            };
        }, {
            taskCardId: String(created.find((c) => c.key === "taskRef").id),
            targetTaskId: String(target.targetTask.id),
            listCardId: String(created.find((c) => c.key === "listRef").id),
            listBId: String(listB.id),
            boardRefCardId: String(created.find((c) => c.key === "boardRef").id),
            boardId: String(board.id),
            wsCardId,
            groupCardId,
        });
        if (!labelCheck) throw new Error("fixture cards not found for display-name checks");
        if (labelCheck.taskLabel !== target.targetTask.name) {
            throw new Error(`task token shows "${labelCheck.taskLabel}", expected referenced task name "${target.targetTask.name}"`);
        }
        if (labelCheck.listLabel !== listB.name) {
            throw new Error(`list token shows "${labelCheck.listLabel}", expected list name "${listB.name}"`);
        }
        if (labelCheck.boardAnchors !== 1 || labelCheck.boardLabel !== board.name) {
            throw new Error(`board card: ${labelCheck.boardAnchors} anchors, label="${labelCheck.boardLabel}", expected exactly one anchor named "${board.name}"`);
        }
        if (!labelCheck.workspacePlain) throw new Error("unknown workspace token did not stay plain text");
        // The registry (workspaces/groups) may load after the first paint, and Leptos re-renders replace
        // DOM nodes — poll until both anchors show their resolved labels (or time out with diagnostics).
        const expectedWsLabel = wsRefInfo ? wsRefInfo.label : null;
        const expectedGroupLabel = groupCardEntry ? (group ? group.name : "#tk:workspacegroup-987654") : null;
        for (let attempt = 0; ; attempt++) {
            const wsOk = !expectedWsLabel || labelCheck.wsLabel === expectedWsLabel;
            const groupOk = !expectedGroupLabel || labelCheck.groupLabel === expectedGroupLabel;
            if (wsOk && groupOk) break;
            if (attempt >= 20) {
                throw new Error(`workspace/group labels did not resolve within ~10s: ws="${labelCheck.wsLabel}" (expected "${expectedWsLabel}") group="${labelCheck.groupLabel}" (expected "${expectedGroupLabel}") groupTitleHtml=${JSON.stringify(labelCheck.groupTitleHtml)}`);
            }
            await sleep(500);
            const retry = await page.evaluate(({ wsCardId, groupCardId }) => {
                const byCard = (id) => document.querySelector(`[data-task-id="${id}"] .card-title`);
                const wsAnchor = wsCardId ? byCard(wsCardId)?.querySelector('a.tk-ref[data-tk-kind="workspace"]') : null;
                const groupTitleEl = groupCardId ? byCard(groupCardId) : null;
                const groupAnchor = groupTitleEl ? groupTitleEl.querySelector('a.tk-ref[data-tk-kind="workspacegroup"]') : null;
                return {
                    wsLabel: wsAnchor ? wsAnchor.textContent : (wsCardId ? "missing" : null),
                    groupLabel: groupAnchor ? groupAnchor.textContent : (groupCardId ? "missing" : null),
                    groupTitleHtml: groupTitleEl ? groupTitleEl.innerHTML : "(card not found)",
                };
            }, { wsCardId, groupCardId });
            Object.assign(labelCheck, retry);
        }
        console.log(`[tk-ref-e2e] resolved display names: task="${labelCheck.taskLabel}" list="${labelCheck.listLabel}" board="${labelCheck.boardLabel}"${wsRefInfo ? ` workspace="${labelCheck.wsLabel}" (${wsRefInfo.via})` : ""}${groupCardEntry ? ` group="${labelCheck.groupLabel}"` : ""} [ok]`);

        // --- task token: editor opens for the REFERENCED card -------------------------
        const t1 = created.find((c) => c.key === "taskRef");
        await ensureFixtureMounted(page, t1.name);
        const clickedTask = await clickTkRef(page, t1.name, "task");
        if (clickedTask !== "clicked") throw new Error(`task-token fixture: ${clickedTask}`);
        await waitFor(page, () => !!document.querySelector(".overlay .editor") && !!document.querySelector("#ed-title"), "editor opened by task token", 20000);
        const editorTitle = await page.evaluate(() => document.querySelector("#ed-title")?.value ?? "");
        if (editorTitle !== target.targetTask.name) {
            throw new Error(`task token opened the wrong card: editor shows "${editorTitle}", expected referenced task "${target.targetTask.name}"`);
        }
        console.log(`[tk-ref-e2e] task token opened referenced card "${target.targetTask.name}" [ok] (host card's own editor was NOT opened)`);
        await page.screenshot({ path: path.join(OUT_DIR, "task-token-editor.png") });
        await page.click(".overlay .ed-close");
        await waitFor(page, () => !document.querySelector(".overlay .editor"), "editor closed", 10000);

        // --- list token: column centered in the viewport ------------------------------
        const t2 = created.find((c) => c.key === "listRef");
        await ensureFixtureMounted(page, t2.name);
        const clickedList = await clickTkRef(page, t2.name, "list");
        if (clickedList !== "clicked") throw new Error(`list-token fixture: ${clickedList}`);
        // center_on_list is immediate when the column shell exists; allow one retry tick anyway.
        await sleep(1500);
        const centered = await page.evaluate((listId) => {
            const vp = document.querySelector(".lists");
            const col = document.querySelector(`.list[data-list-id="${listId}"]`);
            if (!vp || !col) return null;
            // Mirror of board.rs center_on_list: expected scrollLeft, clamped like the browser does.
            const elRect = col.getBoundingClientRect();
            const vpRect = vp.getBoundingClientRect();
            const contentLeft = vp.scrollLeft + (elRect.left - vpRect.left);
            const centerShift = Math.max(0, vp.clientWidth / 2 - elRect.width / 2);
            const expected = Math.min(Math.max(0, contentLeft - centerShift), vp.scrollWidth - vp.clientWidth);
            return { actual: vp.scrollLeft, expected };
        }, String(listB.id));
        if (!centered) throw new Error("list column or .lists viewport not found after list-token click");
        if (Math.abs(centered.actual - centered.expected) > 2) {
            throw new Error(`list token did not center the column: scrollLeft=${centered.actual}, expected~${centered.expected}`);
        }
        console.log(`[tk-ref-e2e] list token centered column ${listB.id} (scrollLeft=${centered.actual}) [ok]`);
        await page.screenshot({ path: path.join(OUT_DIR, "list-token-centered.png") });

        // --- group token: Workspaces view + centered, flashed group block --------------
        if (groupCardEntry) {
            await ensureFixtureMounted(page, groupCardEntry.name);
            const clickedGroup = await clickTkRef(page, groupCardEntry.name, "workspacegroup");
            if (clickedGroup !== "clicked") throw new Error(`group-token fixture: ${clickedGroup}`);
            if (group) {
                // Known id: the view switches to Workspaces and center_on_workspace_group retries every
                // 120ms until the block mounts, then scrolls it into view and adds .tk-flash.
                await waitFor(page, (gid) => {
                    const el = document.querySelector(`.ws-group[data-tk-group-id="${gid}"]`);
                    if (!el || !el.classList.contains("tk-flash")) return false;
                    const r = el.getBoundingClientRect();
                    return r.top < window.innerHeight && r.bottom > 0; // visible in the viewport
                }, "group block centered + flashed", 15000, String(group.id));
                console.log(`[tk-ref-e2e] group token opened Workspaces view and flashed group "${group.name}" (id=${group.id}) [ok]`);
                await page.screenshot({ path: path.join(OUT_DIR, "group-token-centered.png") });
            } else {
                // Unknown id with an empty registry: the click retries centering (~25 x 120ms) and then
                // surfaces "not found". Assert that message specifically...
                await waitFor(page, () => /Workspace group #987654 not found/.test(document.querySelector(".status span")?.textContent || ""), "group not-found status", 15000);
                console.log('[tk-ref-e2e] unknown group id surfaced "not found" status [ok]');
                // ...then wait for the toast to auto-clear (6s) so the final generic audit stays clean.
                await waitFor(page, () => !(document.querySelector(".status span")?.textContent || "").includes("not found"), "group not-found status cleared", 15000);
            }
        }

        // No error status may have surfaced from any of the navigations.
        const statusText = await page.evaluate(() => { const el = document.querySelector(".status span"); return el ? el.textContent.trim() : ""; });
        if (/not found|could not/i.test(statusText)) throw new Error(`unexpected error status after tk-ref navigation: "${statusText}"`);

        // --- console audit -------------------------------------------------------------
        const hardErrors = consoleLogs.filter((l) => l.type === "error" && PANIC_RE.test(l.text));
        if (hardErrors.length || pageErrors.length) {
            throw new Error(`wasm panic / uncaught exception detected:\n  pageerrors: ${JSON.stringify(pageErrors)}\n  panics: ${JSON.stringify(hardErrors)}`);
        }

        const report = {
            pass: passName,
            url: BASE_URL,
            board: board.id,
            fixtureList: fixtureList.id,
            listB: listB.id,
            targetTask: target.targetTask.id,
            workspaceRef: wsRefInfo ? { ref: wsRefInfo.ref, label: wsRefInfo.label, via: wsRefInfo.via } : null,
            groupTarget: group ? { id: group.id, name: group.name } : "unknown-987654",
            createdCards: created,
            resolvedLabels: labelCheck,
            editorTitleShown: editorTitle,
            centered,
            statusText,
            consoleErrors: consoleLogs.filter((l) => l.type === "error"),
            pageErrors,
            ok: true,
        };
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        console.log(`[tk-ref-e2e] PASS -- report at ${path.join("test-results", "tk-ref-e2e", passName, "report.json")}`);
    } finally {
        // Delete the fixture cards even when a step failed.
        for (const c of created) {
            try {
                const res = await fetch(`${BASE_URL}/browser-api/tasks/${c.id}`, { method: "DELETE", headers: { origin: BASE_URL } });
                console.log(`[tk-ref-e2e] cleanup DELETE ${c.id} -> HTTP ${res.status}`);
            } catch (e) {
                console.warn(`[tk-ref-e2e] cleanup failed for card ${c.id}: ${e.message}`);
            }
        }
        await browser.close();
    }
}

main().catch((err) => {
    console.error(`[tk-ref-e2e] FAIL -- ${err.message}`);
    process.exit(1);
});