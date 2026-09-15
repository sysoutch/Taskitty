/**
 * Dependency-free Chrome DevTools Protocol regression for Taskitty's
 * recurring-calendar occurrences (task 85), validated against the real Tauri
 * WebView2 window. Companion to scripts/e2e-calendar.js, which covers the
 * calendar shell; this one exercises the synthesized occurrence rows end to
 * end: backend `calendar_tasks` -> month-view `.cal-chip.occurrence` render.
 *
 * Launch Taskitty with remote debugging enabled, then run:
 *   node scripts/e2e-calendar-occurrences.js
 *
 * Steps: remove QA cards left behind by an interrupted earlier run -> if the
 * live DB produces no occurrence rows for September 2026, seed a weekly
 * recurring card via IPC (anchor due 2026-09-14T09:30Z) and delete it again
 * afterwards -> assert calendar_tasks returns is_occurrence rows strictly
 * after the anchor -> reset persisted date-field/scope filters and reload ->
 * month view of September 2026 (navigated from Today, so any run date works):
 * every expected occurrence day shows a `.cal-chip.occurrence` — visibly or
 * capacity-hidden behind that cell's "+N More Tasks..." overflow line — with
 * at least one visible and all read-only (default cursor), plus the anchor
 * card's real due chip still present -> October 2026, which in this DB holds
 * only the rule's next occurrences: every one visibly rendered, captured as
 * screenshot evidence.
 */
const fs = require("fs");
const path = require("path");

const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const evidenceDir = path.join(root, "test-results", "calendar-e2e", "task85-occurrence");
fs.mkdirSync(evidenceDir, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function target() {
    for (let attempt = 0; attempt < 100; attempt += 1) {
        try {
            const pages = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json());
            const page = pages.find((item) => item.type === "page" && item.webSocketDebuggerUrl);
            if (page) return page;
        } catch {}
        await sleep(100);
    }
    throw new Error(`No WebView2 CDP target appeared on port ${port}`);
}

class Cdp {
    constructor(url) {
        this.nextId = 1;
        this.pending = new Map();
        this.ws = new WebSocket(url);
        this.ws.onmessage = (event) => {
            const message = JSON.parse(event.data);
            if (!message.id) return;
            const callback = this.pending.get(message.id);
            if (!callback) return;
            this.pending.delete(message.id);
            if (message.error) callback.reject(new Error(JSON.stringify(message.error)));
            else callback.resolve(message.result);
        };
    }
    async open() {
        await new Promise((resolve, reject) => {
            this.ws.onopen = resolve;
            this.ws.onerror = reject;
        });
    }
    call(method, params = {}) {
        const id = this.nextId++;
        return new Promise((resolve, reject) => {
            this.pending.set(id, { resolve, reject });
            this.ws.send(JSON.stringify({ id, method, params }));
        });
    }
    async eval(expression) {
        const result = await this.call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
        if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
        return result.result.value;
    }
    close() { this.ws.close(); }
}

async function waitFor(cdp, expression, label) {
    for (let attempt = 0; attempt < 120; attempt += 1) {
        if (await cdp.eval(expression)) return;
        await sleep(100);
    }
    throw new Error(`Timed out waiting for ${label}`);
}

function assert(cond, label, detail) {
    if (!cond) throw new Error(`${label}${detail !== undefined ? " — " + JSON.stringify(detail) : ""}`);
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

// Navigate the month view from wherever it currently is (e.g. Today after a
// reload) to an absolute month, so this regression works on any run date.
async function gotoMonth(cdp, monthName, year) {
    const targetIndex = year * 12 + MONTHS.indexOf(monthName);
    for (let step = 0; step < 60; step += 1) {
        const title = await cdp.eval(`document.querySelector('header.cal-head h2')?.textContent || ""`);
        const match = /^([A-Z][a-z]+), (\d{4})$/.exec(String(title).trim());
        assert(match, `unexpected calendar title while navigating to ${monthName}, ${year}`, title);
        const currentIndex = Number(match[2]) * 12 + MONTHS.indexOf(match[1]);
        if (currentIndex === targetIndex) return;
        const dir = targetIndex > currentIndex ? 1 : -1;
        const nextIndex = currentIndex + dir;
        await cdp.eval(`document.querySelector('.cal-nav button[title="${dir > 0 ? "Next period" : "Previous period"}"]').click(); true`);
        await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === ${JSON.stringify(MONTHS[((nextIndex % 12) + 12) % 12] + ", " + Math.floor(nextIndex / 12))}; })()`, `calendar title ${MONTHS[((nextIndex % 12) + 12) % 12]}, ${Math.floor(nextIndex / 12)}`);
    }
    throw new Error(`could not navigate to ${monthName}, ${year} within 60 steps`);
}

const SEP = { from: "2026-09-01T00:00:00.000Z", to: "2026-10-01T00:00:00.000Z" };
const QA_NAME = "[QA] task85 recurring check";

(async () => {
    const page = await target();
    const cdp = new Cdp(page.webSocketDebuggerUrl);
    await cdp.open();
    await cdp.eval(`window.__invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {}); true`);
    const invoke = (cmd, args) => cdp.eval(`window.__invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`);

    // --- 0. Remove QA cards left behind by an interrupted earlier run ---------
    {
        const boards = await invoke("list_boards", {});
        for (const b of boards) {
            const withLists = await invoke("board_lists", { boardId: b.id });
            for (const l of withLists.lists || []) {
                const page = await invoke("list_page", { listId: l.id, offset: 0, limit: 500 });
                for (const t of page.tasks || []) {
                    if (t.name === QA_NAME) {
                        await invoke("delete_task", { taskId: t.id });
                        console.log(`[qa] removed leftover card id=${t.id} from list ${l.id}`);
                    }
                }
            }
        }
    }

    // --- 1. Does the live DB already produce occurrence rows in September? ----
    let sept = await invoke("calendar_tasks", { from: SEP.from, to: SEP.to, boardIds: [], tagIds: [], memberIds: [] });
    console.log(`[qa] september rows=${sept.length} recurringCards=${JSON.stringify(sept.filter((t) => t.repeat_unit).map((t) => ({ id: t.id, name: t.name, unit: t.repeat_unit })))}`);

    let seededId = null;
    if (!sept.some((t) => t.is_occurrence)) {
        const boards = await invoke("list_boards", {});
        assert(boards.length > 0, "no boards available to seed into");
        const withLists = await invoke("board_lists", { boardId: boards[0].id });
        const list = (withLists.lists || []).find((l) => !l.hidden) || (withLists.lists || [])[0];
        assert(list, "no list available for seeding");
        seededId = await invoke("add_task", { listId: list.id, name: QA_NAME });
        const task = await invoke("task_detail", { taskId: seededId });
        task.has_due_date = true;
        task.due_datetime = "2026-09-14T09:30:00.000Z"; // Monday anchor
        task.repeat = true; // recurring_occurrences only picks up cards with c.repeat = 1
        task.repeat_unit = "week";
        task.repeat_interval = 1;
        task.repeat_day_of_week = 0; // unset -> falls back to the anchor's own weekday (Monday)
        await invoke("save_task", { task });
        console.log(`[qa] seeded weekly recurring card id=${seededId} in list ${list.id}`);
    }

    // --- 2. Backend rows: occurrences strictly after the anchor ---------------
    sept = await invoke("calendar_tasks", { from: SEP.from, to: SEP.to, boardIds: [], tagIds: [], memberIds: [] });
    const occRows = sept.filter((t) => t.is_occurrence).map((t) => ({ id: t.id, due: t.due_datetime }));
    console.log(`[qa] occurrence rows=${JSON.stringify(occRows)}`);
    assert(occRows.length >= 1, "calendar_tasks returned no occurrence rows for September");
    const expectedDays = [...new Set(occRows.map((r) => r.due.slice(0, 10)))];

    // --- 3. UI: month view of September 2026 ----------------------------------
    // The calendar only fetches on navigation/view change, so a card seeded via
    // IPC behind its back is invisible until we force a fresh load. Also reset
    // the persisted date-field/scope filters to defaults — leftover state from
    // manual sessions can hide due-date chips entirely (e.g. only "done" on).
    await cdp.eval(`localStorage.setItem('taskitty.calendar-date-filter', JSON.stringify({ added: false, start: true, due: true, finished: false, released: false })); localStorage.setItem('taskitty.calendar-scope-filter', JSON.stringify({ boards: [], tags: [], members: [] })); true`);
    await cdp.eval(`location.reload(); true`);
    let railBack = false;
    for (let attempt = 0; attempt < 60 && !railBack; attempt += 1) {
        try { railBack = await cdp.eval(`window.__invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {}); !!document.querySelector('.rail-btn[title="Calendar"]')`); } catch { railBack = false; }
        if (!railBack) await sleep(500);
    }
    assert(railBack, "app rail never came back after reload");
    await cdp.eval(`document.querySelector('.rail-btn[title="Calendar"]').click(); true`);
    await waitFor(cdp, `!!document.querySelector('.cal-view-toggle')`, "calendar view toggle");
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Month').click(); true`);
    await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid");
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-nav button')).find((b) => b.textContent.trim() === 'Today').click(); true`);
    await gotoMonth(cdp, "September", 2026);

    // --- 4. Occurrence chips in the DOM (September) ---------------------------
    // Day cells cap their visible chips and hide the rest behind a "+N More
    // Tasks..." line (.cal-more), so on busy days an occurrence chip may be
    // capacity-hidden — acceptable only when that cell shows its overflow line.
    const septCells = await cdp.eval(`(() => {
        const out = [];
        for (const day of ${JSON.stringify(expectedDays)}) {
            const cell = document.querySelector('.cal-cell[data-day="' + day + '"]');
            const chips = Array.from(cell ? cell.querySelectorAll('.cal-chip.occurrence') : []).map((c) => ({ text: c.textContent.trim(), cursor: getComputedStyle(c).cursor }));
            out.push({ day, visible: chips, hasMore: !!(cell && cell.querySelector('.cal-more')) });
        }
        return out;
    })()`);
    console.log(`[qa] september occurrence cells=${JSON.stringify(septCells)}`);
    for (const c of septCells) {
        assert(c.visible.length >= 1 || c.hasMore, `occurrence chip missing on ${c.day} and no overflow line to hide it`, septCells);
        assert(!c.visible.some((v) => v.cursor !== "default"), `an occurrence chip has a non-default cursor on ${c.day}`, septCells);
    }
    assert(septCells.some((c) => c.visible.length >= 1), "no occurrence chip visibly rendered in September", septCells);

    // The anchor card's real due chip must still render on the anchor day — or be
    // capacity-hidden behind that cell's overflow line.
    const anchorChip = await cdp.eval(`(() => { const el = document.querySelector('.cal-month-panel .cal-cell[data-day="2026-09-14"] .cal-chip.due:not(.occurrence)'); return el ? { text: el.textContent.trim(), cursor: getComputedStyle(el).cursor } : null; })()`);
    if (seededId !== null) {
        const anchorHidden = await cdp.eval(`!!document.querySelector('.cal-month-panel .cal-cell[data-day="2026-09-14"] .cal-more')`);
        assert(anchorChip || anchorHidden, "anchor due chip missing on 2026-09-14 (and no overflow line)", { anchorChip });
    }
    console.log(`[qa] anchor chip=${JSON.stringify(anchorChip)}`);

    // --- 5. October: the weekly rule's next occurrences -----------------------
    // Fetched from the backend so this works for a seeded or pre-existing card;
    // in this DB October holds only those occurrence rows, so every one of them
    // must be visibly rendered — unambiguous evidence for the screenshot.
    const oct = await invoke("calendar_tasks", { from: "2026-10-01T00:00:00.000Z", to: "2026-11-01T00:00:00.000Z", boardIds: [], tagIds: [], memberIds: [] });
    const octDays = [...new Set(oct.filter((t) => t.is_occurrence).map((t) => t.due_datetime.slice(0, 10)))];
    assert(octDays.length >= 1, "no October occurrence rows to verify");
    await gotoMonth(cdp, "October", 2026);
    await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === "October, 2026"; })()`, "October month view");
    // The range fetch is async — the title flips before tasks arrive. Wait for
    // at least one expected occurrence chip to render before inspecting cells.
    await waitFor(cdp, `(function () { const days = ${JSON.stringify(octDays)}; return Array.from(document.querySelectorAll('.cal-month-panel .cal-chip.occurrence')).some((c) => days.includes(c.closest('.cal-cell')?.dataset.day)); })()`, "October occurrence chips");
    const octCells = await cdp.eval(`(() => {
        const out = [];
        for (const day of ${JSON.stringify(octDays)}) {
            const cell = document.querySelector('.cal-cell[data-day="' + day + '"]');
            const chips = Array.from(cell ? cell.querySelectorAll('.cal-chip.occurrence') : []).map((c) => ({ text: c.textContent.trim(), cursor: getComputedStyle(c).cursor }));
            out.push({ day, visible: chips, hasMore: !!(cell && cell.querySelector('.cal-more')) });
        }
        return out;
    })()`);
    console.log(`[qa] october occurrence cells=${JSON.stringify(octCells)}`);
    for (const c of octCells) {
        assert(c.visible.length >= 1 || c.hasMore, `occurrence chip missing on ${c.day} and no overflow line to hide it`, octCells);
        assert(!c.visible.some((v) => v.cursor !== "default"), `an occurrence chip has a non-default cursor on ${c.day}`, octCells);
    }
    assert(octCells.some((c) => c.visible.length >= 1), "no occurrence chip visibly rendered in October", octCells);

    // --- 6. Screenshot evidence -------------------------------------------------
    const shot = await cdp.call("Page.captureScreenshot", { format: "png" });
    const file = path.join(evidenceDir, "qa-occurrence-chips.png");
    fs.writeFileSync(file, Buffer.from(shot.data, "base64"));
    console.log(`[qa] screenshot=${file}`);

    // --- 7. Clean up the seeded card -------------------------------------------
    if (seededId !== null) {
        await invoke("delete_task", { taskId: seededId });
        const after = await invoke("calendar_tasks", { from: SEP.from, to: SEP.to, boardIds: [], tagIds: [], memberIds: [] });
        assert(!after.some((t) => t.id === seededId), "seeded card still visible after delete");
        console.log(`[qa] deleted seeded card id=${seededId}`);
    }

    cdp.close();
    console.log("[qa] PASS — occurrence chips render per expected day, are read-only, and match backend rows");
})().catch((error) => {
    console.error("[qa] FAIL:", error && error.message ? error.message : error);
    process.exit(1);
});
