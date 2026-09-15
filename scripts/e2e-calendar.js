/**
 * Dependency-free Chrome DevTools Protocol validation harness for Taskitty's
 * calendar (tasks 82/83): persistent board/tag/member scope filters and a
 * reusable week view, validated against the real Tauri WebView2 window.
 *
 * Launch Taskitty with remote debugging enabled, then run:
 *   node scripts/e2e-calendar.js <pass-name>
 *
 * Steps: clean persisted state -> initial month render (summary cross-checked
 * against a direct calendar_tasks IPC call) -> workspace-wide tag options vs
 * list_all_tags -> week toggle (7 Monday..Sunday cells, today highlight, view
 * key persistence) -> reload restores week view -> scope filter selection in
 * month view (ids read back from the persisted localStorage state and each
 * combination cross-checked against direct calendar_tasks IPC calls: any-of
 * within a dimension, AND across dimensions) -> clear filters -> scope + view
 * survive a reload -> Previous/Today/Next navigation for both views -> day-view
 * jump from month/week cells (task 152) -> chip drag with post-drag refetch. The
 * drag test moves one real card's start/due date to another day and immediately
 * drags it back; every other step is read-only or UI-state only (localStorage).
 */
const fs = require("fs");
const path = require("path");

const pass = process.argv[2] || "pass";
const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const evidenceDir = path.join(root, "test-results", "calendar-e2e", pass);
fs.mkdirSync(evidenceDir, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let liveCdp = null;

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
        this.events = [];
        this.ws = new WebSocket(url);
        this.ws.onmessage = (event) => {
            const message = JSON.parse(event.data);
            if (!message.id) {
                if (message.method === "Runtime.consoleAPICalled" || message.method === "Runtime.exceptionThrown") {
                    this.events.push({ at: new Date().toISOString(), method: message.method, params: message.params });
                }
                return;
            }
            const callback = this.pending.get(message.id);
            if (!callback) return;
            this.pending.delete(message.id);
            if (message.error) callback.reject(new Error(JSON.stringify(message.error)));
            else callback.resolve(message.result);
        };
    }
    async open() {
        if (this.ws.readyState === WebSocket.OPEN) return;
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
        const result = await this.call("Runtime.evaluate", {
            expression,
            awaitPromise: true,
            returnByValue: true,
        });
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

async function shot(cdp, order, name) {
    const result = await cdp.call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    const file = path.join(evidenceDir, `${String(order).padStart(2, "0")}-${name}.png`);
    fs.writeFileSync(file, Buffer.from(result.data, "base64"));
    return file;
}

function quoted(value) { return JSON.stringify(value); }
// --- local-date helpers mirroring the frontend's conventions -----------------
const pad2 = (n) => String(n).padStart(2, "0");
const keyOf = (d) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
function mondayOf(date) { const d = new Date(date); const back = (d.getDay() + 6) % 7; d.setDate(d.getDate() - back); return d; }
const addDays = (date, n) => { const d = new Date(date); d.setDate(d.getDate() + n); return d; };
const MONTH_NAMES = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const SHORT_MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
// Full weekday names in JS `getDay()` order (Sunday first), mirroring calendar.rs.
const WEEKDAY_NAMES = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
// `Month::label()` renders "September, 2026".
const monthTitle = (year, mon) => `${MONTH_NAMES[mon - 1]}, ${year}`;
// `Week::label()` renders "Sep 8 – Sep 14, 2026" (en dash).
function weekLabel(mondayKey) {
    const [y, m, d] = mondayKey.split("-").map(Number);
    const first = new Date(y, m - 1, d);
    const last = addDays(first, 6);
    if (first.getFullYear() === last.getFullYear()) {
        return `${SHORT_MONTHS[first.getMonth()]} ${first.getDate()} \u2013 ${SHORT_MONTHS[last.getMonth()]} ${last.getDate()}, ${last.getFullYear()}`;
    }
    return `${SHORT_MONTHS[first.getMonth()]} ${first.getDate()} ${first.getFullYear()} \u2013 ${SHORT_MONTHS[last.getMonth()]} ${last.getDate()} ${last.getFullYear()}`;
}
// `Day::label()` renders "Monday, September 14, 2026".
function dayTitle(dayKey) {
    const [y, m, d] = dayKey.split("-").map(Number);
    return `${WEEKDAY_NAMES[new Date(y, m - 1, d).getDay()]}, ${MONTH_NAMES[m - 1]} ${d}, ${y}`;
}
// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`), same convention as
// the frontend: local day rendered as UTC midnight.
function monthRange(year, mon) {
    const next = mon === 12 ? { year: year + 1, mon: 1 } : { year, mon: mon + 1 };
    return [`${year}-${pad2(mon)}-01T00:00:00.000Z`, `${next.year}-${pad2(next.mon)}-01T00:00:00.000Z`];
}

// A page reload destroys the JS context; retry briefly until it is back.
async function evalRetry(cdp, expression) {
    for (let attempt = 0; attempt < 40; attempt += 1) {
        try { return await cdp.eval(expression); } catch (error) {
            if (/context|execution/i.test(String(error))) { await sleep(500); continue; }
            throw error;
        }
    }
    throw new Error("page JS context never came back");
}

async function injectInvoke(cdp) {
    await evalRetry(cdp, `window.__invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {}); true`);
}

function assert(cond, label, detail) {
    if (!cond) throw new Error(`${label}${detail !== undefined ? " — " + JSON.stringify(detail) : ""}`);
}

const report = { pass, generatedAt: new Date().toISOString(), todayKey: keyOf(new Date()), steps: {} };
const evidence = [];

async function main() {
    const page = await target();
    const cdp = new Cdp(page.webSocketDebuggerUrl);
    liveCdp = cdp;
    await cdp.open();
    // WebView2 heuristically caches the asset-protocol index.html; disable the
    // HTTP cache so every reload in this run fetches fresh bundles from dist.
    await cdp.call("Network.enable");
    await cdp.call("Network.setCacheDisabled", { cacheDisabled: true });

    // --- Step 0: start from a clean persisted state ---------------------------
    // The date-field filter is reset too: with start/due disabled (a persisted
    // user preference) the drag step below would find no draggable chips and
    // silently skip. Default = { added:false, start:true, due:true, ... }.
    await evalRetry(cdp, `localStorage.removeItem('taskitty.calendar-view'); localStorage.removeItem('taskitty.calendar-scope-filter'); localStorage.removeItem('taskitty.calendar-date-filter'); location.reload(); true`);
    await sleep(2500);
    await injectInvoke(cdp);
    await waitFor(cdp, `!!document.querySelector('.rail-btn[title="Calendar"]')`, "app rail after reset reload");

    // --- Step 1: initial month render -----------------------------------------
    await cdp.eval(`document.querySelector('.rail-btn[title="Calendar"]').click(); true`);
    await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid");

    const now = new Date();
    const expectedMonthTitle = monthTitle(now.getFullYear(), now.getMonth() + 1);
    const daysInMonth = new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate();
    const [mFrom, mTo] = monthRange(now.getFullYear(), now.getMonth() + 1);

    // The initial fetch is spawned at mount; wait for the summary to settle on
    // the unfiltered count before reading anything else.
    const unfiltered = await cdp.eval(`__invoke('calendar_tasks', { from: ${quoted(mFrom)}, to: ${quoted(mTo)}, boardIds: [], tagIds: [], memberIds: [] }).then((r) => r.length)`);
    await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${unfiltered}; })()`, "initial summary to settle");

    const initial = await cdp.eval(`(() => {
        return {
            kicker: document.querySelector('.cal-kicker')?.textContent || null,
            title: document.querySelector('header.cal-head h2')?.textContent || null,
            cellCount: document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length,
            weekdays: Array.from(document.querySelectorAll('.cal-month-panel .cal-weekdays span')).map((n) => n.textContent),
            todayKeys: Array.from(document.querySelectorAll('.cal-cell.today')).map((c) => c.dataset.day),
            scopeGroups: Array.from(document.querySelectorAll('.cal-scope-group > span')).map((n) => n.textContent),
            summary: Number(document.querySelector('.cal-summary > span:first-child strong')?.textContent || NaN)
        };
    })()`);
    assert(initial.kicker === "MONTHLY PLANNING", "month kicker", initial.kicker);
    assert(initial.title === expectedMonthTitle, "month title", { got: initial.title, want: expectedMonthTitle });
    assert(initial.cellCount === daysInMonth, "month cell count", { got: initial.cellCount, want: daysInMonth });
    assert(initial.weekdays.join(",") === "Mon,Tue,Wed,Thu,Fri,Sat,Sun", "weekday headers", initial.weekdays);
    assert(initial.todayKeys.length === 1 && initial.todayKeys[0] === report.todayKey, "today highlight", initial.todayKeys);
    assert(initial.scopeGroups.join(",") === "Boards,Tags,Members", "scope groups", initial.scopeGroups);

    assert(initial.summary === unfiltered, "unfiltered summary matches IPC", { ui: initial.summary, ipc: unfiltered });
    report.steps.initial = { ...initial, ipcUnfiltered: unfiltered };
    evidence.push(await shot(cdp, 1, "month-initial"));

    // --- Step 2: workspace-wide tag options -----------------------------------
    // Chips render as `...{name}` (literal ellipsis prefix in the markup) and
    // tags are board-scoped, so compare name multisets with per-name diffs.
    const allTags = await cdp.eval(`__invoke('list_all_tags')`);
    const renderedTagNames = await cdp.eval(`Array.from(document.querySelectorAll('.cal-scope-group:nth-of-type(2) .chips button.chip')).map((n) => { const s = n.textContent; return s.startsWith('...') ? s.slice(3) : s; })`);
    const countMap = (arr) => arr.reduce((m, s) => { m[s] = (m[s] || 0) + 1; return m; }, {});
    const rMap = countMap(renderedTagNames);
    const iMap = countMap((allTags || []).map((t) => t.name));
    const tagDiffs = {};
    for (const name of new Set([...Object.keys(rMap), ...Object.keys(iMap)])) {
        if ((rMap[name] || 0) !== (iMap[name] || 0)) tagDiffs[name] = { rendered: rMap[name] || 0, ipc: iMap[name] || 0 };
    }
    assert(renderedTagNames.length === (allTags || []).length && Object.keys(tagDiffs).length === 0, "tag options match list_all_tags", { countRendered: renderedTagNames.length, countIpc: (allTags || []).length, diffs: tagDiffs });
    report.steps.tagOptions = { count: (allTags || []).length };

    // --- Step 3: week view toggle ---------------------------------------------
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Week').click(); true`);
    const mondayKey = keyOf(mondayOf(new Date()));
    await waitFor(cdp, `document.querySelectorAll('.cal-week-panel .cal-cell[data-day]').length === 7`, "week grid");

    const weekView = await cdp.eval(`(() => {
        const cells = Array.from(document.querySelectorAll('.cal-week-panel .cal-cell[data-day]'));
        return {
            kicker: document.querySelector('.cal-kicker')?.textContent || null,
            title: document.querySelector('header.cal-head h2')?.textContent || null,
            days: cells.map((c) => c.dataset.day),
            dayNums: cells.map((c) => Number(c.querySelector('.cal-daynum')?.textContent || NaN)),
            todayKeys: Array.from(document.querySelectorAll('.cal-week-panel .cal-cell.today')).map((c) => c.dataset.day),
            viewKey: localStorage.getItem('taskitty.calendar-view'),
            activeButtons: Array.from(document.querySelectorAll('.cal-view-toggle button.active')).map((b) => b.textContent.trim())
        };
    })()`);
    assert(weekView.kicker === "WEEKLY PLANNING", "week kicker", weekView.kicker);
    assert(weekView.title === weekLabel(mondayKey), "week title", { got: weekView.title, want: weekLabel(mondayKey) });
    const expectedDays = Array.from({ length: 7 }, (_, i) => keyOf(addDays(mondayOf(new Date()), i)));
    assert(weekView.days.join("|") === expectedDays.join("|"), "week days Monday..Sunday", { got: weekView.days, want: expectedDays });
    const expectedNums = expectedDays.map((k) => Number(k.slice(8)));
    assert(weekView.dayNums.join(",") === expectedNums.join(","), "week day numbers", { got: weekView.dayNums, want: expectedNums });
    assert(weekView.todayKeys.length === 1 && weekView.todayKeys[0] === report.todayKey, "week today highlight", weekView.todayKeys);
    assert(weekView.viewKey === '"Week"', "view persisted as Week", weekView.viewKey);
    assert(weekView.activeButtons.join(",") === "Week", "active toggle button", weekView.activeButtons);
    report.steps.weekView = weekView;
    evidence.push(await shot(cdp, 2, "week-view"));

    // --- Step 4: view mode survives a reload ----------------------------------
    await cdp.eval(`location.reload(); true`);
    await sleep(2500);
    await injectInvoke(cdp);
    await waitFor(cdp, `!!document.querySelector('.rail-btn[title="Calendar"]')`, "app rail after reload");
    await cdp.eval(`document.querySelector('.rail-btn[title="Calendar"]').click(); true`);
    await waitFor(cdp, `document.querySelectorAll('.cal-week-panel .cal-cell[data-day]').length === 7`, "week grid after reload");
    const weekAfterReload = await cdp.eval(`({ kicker: document.querySelector('.cal-kicker')?.textContent || null, firstDay: document.querySelector('.cal-week-panel .cal-cell[data-day]')?.dataset.day || null })`);
    assert(weekAfterReload.kicker === "WEEKLY PLANNING" && weekAfterReload.firstDay === mondayKey, "week view restored after reload", weekAfterReload);
    report.steps.weekAfterReload = weekAfterReload;
    evidence.push(await shot(cdp, 3, "week-after-reload"));

    // --- Step 5: scope filters in month view ----------------------------------
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Month').click(); true`);
    await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid after switch");

    const boardChip = await cdp.eval(`(() => {
        const chip = document.querySelector('.cal-scope-group:nth-of-type(1) .chips button.chip');
        if (!chip) return null;
        chip.click();
        return chip.textContent.trim();
    })()`);

    let scope = {};
    if (boardChip === null) {
        report.steps.scopeFilter = { skipped: "workspace has no boards" };
    } else {
        await waitFor(cdp, `!!document.querySelector('.cal-scope-clear')`, "clear-filters button");
        const lsBoard = JSON.parse(await cdp.eval(`localStorage.getItem('taskitty.calendar-scope-filter')`));
        assert(lsBoard.boards.length === 1 && Array.isArray(lsBoard.tags) && lsBoard.tags.length === 0, "board id persisted", lsBoard);
        scope.boardId = lsBoard.boards[0];

        const nBoard = await cdp.eval(`__invoke('calendar_tasks', { from: ${quoted(mFrom)}, to: ${quoted(mTo)}, boardIds: [${scope.boardId}], tagIds: [], memberIds: [] }).then((r) => r.length)`);
        await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${nBoard}; })()`, "summary after board filter");
        scope.nUnfiltered = unfiltered;
        scope.nBoard = nBoard;

        // Tag dimension — AND-combined with the active board filter.
        const tagChip = await cdp.eval(`(() => {
            const chip = document.querySelector('.cal-scope-group:nth-of-type(2) .chips button.chip');
            if (!chip) return null;
            chip.click();
            return chip.textContent.trim();
        })()`);
        if (tagChip !== null) {
            const lsTag = JSON.parse(await cdp.eval(`localStorage.getItem('taskitty.calendar-scope-filter')`));
            assert(lsTag.tags.length === 1 && lsTag.boards.length === 1, "board+tag persisted", lsTag);
            scope.tagId = lsTag.tags[0];
            const nTagOnly = await cdp.eval(`__invoke('calendar_tasks', { from: ${quoted(mFrom)}, to: ${quoted(mTo)}, boardIds: [], tagIds: [${scope.tagId}], memberIds: [] }).then((r) => r.length)`);
            const nBoardTag = await cdp.eval(`__invoke('calendar_tasks', { from: ${quoted(mFrom)}, to: ${quoted(mTo)}, boardIds: [${scope.boardId}], tagIds: [${scope.tagId}], memberIds: [] }).then((r) => r.length)`);
            assert(nBoardTag <= Math.min(nBoard, nTagOnly), "AND across dimensions (backend)", { nBoardTag, nBoard, nTagOnly });
            await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${nBoardTag}; })()`, "summary after board+tag filter");
            scope.nTagOnly = nTagOnly;
            scope.nBoardTag = nBoardTag;
        }

        // Member dimension — AND-combined with whatever is active above.
        const memberChip = await cdp.eval(`(() => {
            const chip = document.querySelector('.cal-scope-group:nth-of-type(3) .chips button.chip');
            if (!chip) return null;
            chip.click();
            return chip.textContent.trim();
        })()`);
        if (memberChip !== null) {
            const lsMember = JSON.parse(await cdp.eval(`localStorage.getItem('taskitty.calendar-scope-filter')`));
            assert(lsMember.members.length === 1, "member id persisted", lsMember);
            scope.memberId = lsMember.members[0];
            const tagIdsArg = scope.tagId !== undefined ? `[${scope.tagId}]` : "[]";
            const nAllThree = await cdp.eval(`__invoke('calendar_tasks', { from: ${quoted(mFrom)}, to: ${quoted(mTo)}, boardIds: [${scope.boardId}], tagIds: ${tagIdsArg}, memberIds: [${scope.memberId}] }).then((r) => r.length)`);
            assert(nAllThree <= (scope.nBoardTag !== undefined ? scope.nBoardTag : nBoard), "AND across three dimensions (backend)", { nAllThree, nBoardTag: scope.nBoardTag, nBoard });
            await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${nAllThree}; })()`, "summary after all filters");
            scope.nAllThree = nAllThree;
        }

        scope.boardName = boardChip;
        if (tagChip !== null) scope.tagName = tagChip;
        if (memberChip !== null) scope.memberName = memberChip;
        report.steps.scopeFilter = scope;
        evidence.push(await shot(cdp, 4, "scope-filtered"));

        // --- Step 6: clear filters restores the unfiltered result set ----------
        await cdp.eval(`document.querySelector('.cal-scope-clear').click(); true`);
        await waitFor(cdp, `!document.querySelector('.cal-scope-clear')`, "clear-filters button gone");
        const lsCleared = JSON.parse(await cdp.eval(`localStorage.getItem('taskitty.calendar-scope-filter')`));
        assert(lsCleared.boards.length === 0 && lsCleared.tags.length === 0 && lsCleared.members.length === 0, "filters cleared in storage", lsCleared);
        await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${unfiltered}; })()`, "summary back to unfiltered");
        report.steps.cleared = lsCleared;
        evidence.push(await shot(cdp, 5, "scope-cleared"));

        // --- Step 7: scope selection + view mode survive a reload --------------
        await cdp.eval(`document.querySelector('.cal-scope-group:nth-of-type(1) .chips button.chip').click(); true`);
        await waitFor(cdp, `!!document.querySelector('.cal-scope-clear')`, "clear-filters button (re-select)");
        await cdp.eval(`location.reload(); true`);
        await sleep(2500);
        await injectInvoke(cdp);
        await waitFor(cdp, `!!document.querySelector('.rail-btn[title="Calendar"]')`, "app rail after scope reload");
        await cdp.eval(`document.querySelector('.rail-btn[title="Calendar"]').click(); true`);
        await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid after scope reload");
        const persistedScope = await cdp.eval(`(() => {
            const chip = Array.from(document.querySelectorAll('.cal-scope-group:nth-of-type(1) .chips button.chip')).find((b) => b.classList.contains('active'));
            return { activeBoard: chip ? chip.textContent.trim() : null, viewKey: localStorage.getItem('taskitty.calendar-view') };
        })()`);
        assert(persistedScope.activeBoard === boardChip && persistedScope.viewKey === '"Month"', "scope + view restored after reload", persistedScope);
        await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${nBoard}; })()`, "filtered summary after reload");
        report.steps.scopeAfterReload = persistedScope;
        evidence.push(await shot(cdp, 6, "scope-persisted"));

        // Leave a clean state for the remaining steps.
        await cdp.eval(`document.querySelector('.cal-scope-clear').click(); true`);
        await waitFor(cdp, `!document.querySelector('.cal-scope-clear')`, "clear-filters button (final)");
    }

    // --- Step 8: month navigation ---------------------------------------------
    const nextMon = now.getMonth() + 1 === 12 ? { year: now.getFullYear() + 1, mon: 1 } : { year: now.getFullYear(), mon: now.getMonth() + 2 };
    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Next period"]').click(); true`);
    await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === ${quoted(monthTitle(nextMon.year, nextMon.mon))}; })()`, "next month title");
    assert(await cdp.eval(`document.querySelectorAll('.cal-cell.today').length`) === 0, "no today highlight in other months");
    evidence.push(await shot(cdp, 7, "month-nav-next"));

    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Previous period"]').click(); true`);
    await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === ${quoted(expectedMonthTitle)}; })()`, "previous month title");

    // Today jumps back to the current month from anywhere.
    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Next period"]').click(); true`);
    await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === ${quoted(monthTitle(nextMon.year, nextMon.mon))}; })()`, "next month title (again)");
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-nav button')).find((b) => b.textContent.trim() === 'Today').click(); true`);
    await waitFor(cdp, `(function () { const el = document.querySelector('header.cal-head h2'); return el && el.textContent === ${quoted(expectedMonthTitle)}; })()`, "today jump");
    report.steps.monthNav = { next: monthTitle(nextMon.year, nextMon.mon), back: expectedMonthTitle };

    // --- Step 9: week navigation ----------------------------------------------
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Week').click(); true`);
    await waitFor(cdp, `document.querySelectorAll('.cal-week-panel .cal-cell[data-day]').length === 7`, "week grid (nav)");
    const nextMondayKey = keyOf(addDays(mondayOf(new Date()), 7));

    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Next period"]').click(); true`);
    await waitFor(cdp, `(function () { return document.querySelector('.cal-week-panel .cal-cell[data-day]')?.dataset.day === ${quoted(nextMondayKey)}; })()`, "next week first day");
    const nextWeekTitle = await cdp.eval(`document.querySelector('header.cal-head h2')?.textContent || null`);
    assert(nextWeekTitle === weekLabel(nextMondayKey), "next week title", { got: nextWeekTitle, want: weekLabel(nextMondayKey) });

    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Previous period"]').click(); true`);
    await waitFor(cdp, `(function () { return document.querySelector('.cal-week-panel .cal-cell[data-day]')?.dataset.day === ${quoted(mondayKey)}; })()`, "previous week first day");

    // Today jumps back to the current week from anywhere.
    await cdp.eval(`document.querySelector('.cal-nav .icon-btn[title="Next period"]').click(); true`);
    await waitFor(cdp, `(function () { return document.querySelector('.cal-week-panel .cal-cell[data-day]')?.dataset.day === ${quoted(nextMondayKey)}; })()`, "next week first day (again)");
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-nav button')).find((b) => b.textContent.trim() === 'Today').click(); true`);
    await waitFor(cdp, `(function () { return document.querySelector('.cal-week-panel .cal-cell[data-day]')?.dataset.day === ${quoted(mondayKey)}; })()`, "today week first day");
    report.steps.weekNav = { thisWeek: mondayKey, nextWeek: nextMondayKey };
    evidence.push(await shot(cdp, 8, "week-nav"));

    // --- Step 9b: day-view navigation from month/week cells (task 152) --------
    // Clicking a Month or Week cell opens that date's Day view. Today is always
    // in the current month grid and Monday of this week is always in the week
    // grid, so both sub-steps have stable targets without touching task data.
    const todayKey = keyOf(new Date());

    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Month').click(); true`);
    await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid (day-nav)");

    // Month -> Day: click today's cell.
    const monthCellClicked = await cdp.eval(`(() => {
        const cell = document.querySelector('.cal-month-panel .cal-cell[data-day="${todayKey}"]');
        if (!cell) return null;
        cell.click();
        return cell.dataset.day;
    })()`);
    assert(monthCellClicked === todayKey, "month day cell clicked", monthCellClicked);
    await waitFor(cdp, `document.querySelector('.cal-day-panel .cal-cell[data-day="${todayKey}"]') !== null`, "day panel after month click");
    const dayFromMonth = await cdp.eval(`({
        kicker: document.querySelector('.cal-kicker')?.textContent || null,
        title: document.querySelector('header.cal-head h2')?.textContent || null,
        cellDay: document.querySelector('.cal-day-panel .cal-cell[data-day]')?.dataset.day || null,
        viewKey: localStorage.getItem('taskitty.calendar-view'),
    })`);
    assert(dayFromMonth.kicker === "DAILY PLANNING", "day kicker after month click", dayFromMonth.kicker);
    assert(dayFromMonth.title === dayTitle(todayKey), "day title after month click", { got: dayFromMonth.title, want: dayTitle(todayKey) });
    assert(dayFromMonth.cellDay === todayKey, "day cell is the clicked date (month)", dayFromMonth.cellDay);
    assert(dayFromMonth.viewKey === '"Day"', "view mode persisted as Day", dayFromMonth.viewKey);
    report.steps.dayFromMonth = dayFromMonth;

    // Week -> Day: switch back to Week and click Monday's cell.
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Week').click(); true`);
    await waitFor(cdp, `document.querySelectorAll('.cal-week-panel .cal-cell[data-day]').length === 7`, "week grid (day-nav)");
    const weekCellClicked = await cdp.eval(`(() => {
        const cell = document.querySelector('.cal-week-panel .cal-cell[data-day]');
        if (!cell) return null;
        cell.click();
        return cell.dataset.day;
    })()`);
    assert(typeof weekCellClicked === "string" && /^\d{4}-\d{2}-\d{2}$/.test(weekCellClicked), "week day cell clicked", weekCellClicked);
    await waitFor(cdp, `document.querySelector('.cal-day-panel .cal-cell[data-day="${weekCellClicked}"]') !== null`, "day panel after week click");
    const dayFromWeek = await cdp.eval(`({
        kicker: document.querySelector('.cal-kicker')?.textContent || null,
        title: document.querySelector('header.cal-head h2')?.textContent || null,
        cellDay: document.querySelector('.cal-day-panel .cal-cell[data-day]')?.dataset.day || null,
        viewKey: localStorage.getItem('taskitty.calendar-view'),
    })`);
    assert(dayFromWeek.kicker === "DAILY PLANNING", "day kicker after week click", dayFromWeek.kicker);
    assert(dayFromWeek.title === dayTitle(weekCellClicked), "day title after week click", { got: dayFromWeek.title, want: dayTitle(weekCellClicked) });
    assert(dayFromWeek.cellDay === weekCellClicked, "day cell is the clicked date (week)", dayFromWeek.cellDay);
    report.steps.dayFromWeek = dayFromWeek;
    evidence.push(await shot(cdp, 11, "day-nav"));

    // --- Step 10: chip drag + post-drag refetch -------------------------------
    await cdp.eval(`Array.from(document.querySelectorAll('.cal-view-toggle button')).find((b) => b.textContent.trim() === 'Month').click(); true`);
    await waitFor(cdp, `!document.querySelector('.cal-week-panel') && document.querySelectorAll('.cal-month-panel .cal-cell[data-day]').length > 0`, "month grid (drag)");
    // The month refetch is async: wait for the unfiltered summary to settle so
    // chips are read from this month's data, not the stale week range.
    await waitFor(cdp, `(function () { const el = document.querySelector('.cal-summary > span:first-child strong'); return el && Number(el.textContent) === ${unfiltered}; })()`, "month summary settled (drag)");

    const dragChip = await cdp.eval(`(() => {
        // Recurrence-occurrence chips (task 85) are read-only — drag a real card chip.
        const el = document.querySelector('.cal-month-panel .cal-chip.start:not(.occurrence)') || document.querySelector('.cal-month-panel .cal-chip.due:not(.occurrence)');
        if (!el) return null;
        const cell = el.closest('.cal-cell');
        return { name: el.textContent.trim(), kind: el.classList.contains('start') ? 'start' : 'due', day: cell.dataset.day };
    })()`);

    if (!dragChip) {
        report.steps.drag = { skipped: "no draggable start/due chip in the visible month" };
    } else {
        const dragTarget = await cdp.eval(`(() => {
            for (const cell of Array.from(document.querySelectorAll('.cal-month-panel .cal-cell[data-day]'))) {
                if (cell.dataset.day === ${quoted(dragChip.day)}) continue;
                const rect = cell.getBoundingClientRect();
                return { day: cell.dataset.day, x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
            }
            return null;
        })()`);
        assert(dragTarget !== null, "drag target cell");

        // Occurrence chips (task 85) share the base card's name+kind — exclude them so counts track real cards only.
        const countChips = (day) => cdp.eval(`Array.from(document.querySelectorAll('.cal-cell[data-day=${quoted(day)}] .cal-chip.' + ${quoted(dragChip.kind)} + ':not(.occurrence)')).filter((c) => c.textContent.trim() === ${quoted(dragChip.name)}).length`);
        const beforeSource = await countChips(dragChip.day);
        const beforeTarget = await countChips(dragTarget.day);

        // Mirrors the frontend's pointer gesture: down on the chip, incremental
        // moves (drop-target highlight follows), up over the destination cell.
        const dragScript = (fromDay, tx, ty) => `(async () => {
            const fire = (el, type, x, y) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y, pointerId: 7, isPrimary: true }));
            const chipEl = Array.from(document.querySelectorAll('.cal-cell[data-day=${quoted(fromDay)}] .cal-chip.' + ${quoted(dragChip.kind)} + ':not(.occurrence)')).find((c) => c.textContent.trim() === ${quoted(dragChip.name)});
            if (!chipEl) return { error: 'chip element not found' };
            const rect = chipEl.getBoundingClientRect();
            const sx = rect.left + rect.width / 2;
            const sy = rect.top + rect.height / 2;
            fire(chipEl, 'pointerdown', sx, sy);
            await new Promise((res) => setTimeout(res, 80));
            for (let i = 1; i <= 4; i += 1) {
                fire(chipEl, 'pointermove', sx + (${tx} - sx) * (i / 4), sy + (${ty} - sy) * (i / 4));
                await new Promise((res) => setTimeout(res, 80));
            }
            const highlight = document.querySelector('.cal-cell.drop-target');
            fire(chipEl, 'pointerup', ${tx}, ${ty});
            return { highlighted: highlight ? highlight.dataset.day : null };
        })()`;

        const dragMove = await cdp.eval(dragScript(dragChip.day, dragTarget.x, dragTarget.y));
        assert(!dragMove.error, "chip drag dispatch", dragMove);
        assert(dragMove.highlighted === dragTarget.day, "drop-target highlight followed pointer", dragMove);

        // The post-drag refetch must move exactly one chip of this name+kind.
        // Note: the attribute value is quoted — an unquoted [data-day=2026-09-01]
        // is not a valid CSS selector and querySelectorAll throws on every poll.
        await waitFor(cdp, `(function () {
            const inDay = (day) => Array.from(document.querySelectorAll('.cal-cell[data-day="' + day + '"] .cal-chip.' + ${quoted(dragChip.kind)} + ':not(.occurrence)')).filter((c) => c.textContent.trim() === ${quoted(dragChip.name)}).length;
            return inDay(${quoted(dragTarget.day)}) === ${beforeTarget + 1} && inDay(${quoted(dragChip.day)}) === ${beforeSource - 1};
        })()`, "chip moved to target day after refetch");
        const movedStatus = await cdp.eval(`document.querySelector('.status')?.textContent || null`);
        assert(movedStatus !== null && movedStatus.includes("Moved"), "moved status toast", movedStatus);
        report.steps.drag = { name: dragChip.name, kind: dragChip.kind, fromDay: dragChip.day, toDay: dragTarget.day, status: movedStatus };
        evidence.push(await shot(cdp, 9, "chip-dragged"));

        // Drag it back so the workspace is left as found.
        const originCenter = await cdp.eval(`(() => {
            const cell = document.querySelector('.cal-cell[data-day=${quoted(dragChip.day)}]');
            if (!cell) return null;
            const rect = cell.getBoundingClientRect();
            return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
        })()`);
        assert(originCenter !== null, "origin cell still present");
        const restoreMove = await cdp.eval(dragScript(dragTarget.day, originCenter.x, originCenter.y));
        assert(!restoreMove.error && restoreMove.highlighted === dragChip.day, "restore drag highlight", restoreMove);
        await waitFor(cdp, `(function () {
            const inDay = (day) => Array.from(document.querySelectorAll('.cal-cell[data-day="' + day + '"] .cal-chip.' + ${quoted(dragChip.kind)} + ':not(.occurrence)')).filter((c) => c.textContent.trim() === ${quoted(dragChip.name)}).length;
            return inDay(${quoted(dragChip.day)}) === ${beforeSource} && inDay(${quoted(dragTarget.day)}) === ${beforeTarget};
        })()`, "chip restored to original day");
        report.steps.drag.restored = true;
        evidence.push(await shot(cdp, 10, "chip-restored"));
    }

    // --- Report -----------------------------------------------------------------
    fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
    fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
    cdp.close();
    liveCdp = null;
    process.stdout.write(`${JSON.stringify({ pass: report.pass, ok: true, steps: Object.keys(report.steps), evidence }, null, 2)}\n`);
}

main().catch(async (error) => {
    let diagnostics = null;
    if (liveCdp) {
        try {
            await shot(liveCdp, 99, "failure");
            diagnostics = await liveCdp.eval(`({
                url: location.href,
                kicker: document.querySelector('.cal-kicker')?.textContent || null,
                title: document.querySelector('header.cal-head h2')?.textContent || null,
                cells: Array.from(document.querySelectorAll('.cal-cell[data-day]')).slice(0, 10).map((c) => c.dataset.day),
                scopeFilter: localStorage.getItem('taskitty.calendar-scope-filter'),
                viewKey: localStorage.getItem('taskitty.calendar-view'),
                status: document.querySelector('.status')?.textContent || null,
                bodyText: (document.body.innerText || '').slice(0, 2000)
            })`);
            fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(liveCdp.events, null, 2));
            liveCdp.close();
        } catch {}
    }
    fs.writeFileSync(path.join(evidenceDir, "failure.txt"), `${error.stack || error}\n\n${JSON.stringify(diagnostics, null, 2)}\n`);
    console.error(error);
    process.exit(1);
});