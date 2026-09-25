/**
 * Dependency-free Chrome DevTools Protocol pass for the batch workspace-create UI.
 * Launch Taskitty with remote debugging enabled and its working directory set to
 * C:\Files\github\URage-suite (so the folder browser starts one level above the
 * URage Unity asset folders), e.g.:
 *   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"
 *   cargo run --manifest-path <repo>\Cargo.toml -p taskitty --bin taskitty  (cwd = C:\Files\github\URage-suite)
 * then run:
 *   node scripts/e2e-batch-workspaces.js
 *
 * The pass drives the real UI: open Workspaces, target the "Unity Assets" group
 * in the batch bar's own selector (never a row-level one), navigate into the
 * URage folder, click "Create from subfolders…" and assert that every existing
 * workspace is reported as skipped (idempotent re-run) while the registry
 * totals and per-group membership stay exactly as they were before the run.
 */
const fs = require("fs");
const path = require("path");

const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const evidenceDir = path.join(root, "test-results", "desktop-e2e", "batch-workspaces");
fs.mkdirSync(evidenceDir, { recursive: true });

// Folder-browser steps from the app's working directory (C:\Files\github\URage-suite)
// down to the Unity asset folder that holds one subfolder per workspace.
const NAV_STEPS = ["URage Assets", "Unity", "Assets", "URage"];
const EXPECTED_SUBFOLDERS = 36; // immediate subfolders of ...\Assets\URage
const EXPECTED_REGISTERED_TOTAL = 125; // registry size before the idempotent re-run (sanity anchor)
// The batch bar's group selector. NOTE: every workspace row also carries a
// `.ws-group-select` that renders earlier in the DOM, so all interactions must
// stay scoped to the batch bar — driving a row select would move that
// workspace between groups and corrupt the registry under test.
const BATCH_SELECT = ".ws-batch-bar select.ws-group-select";
// On-disk registry used as ground truth for the dynamic pre/post group-count assertions.
const REGISTRY_PATH = process.env.TASKITTY_REGISTRY || "C:\\Users\\rainer\\AppData\\Roaming\\taskitty\\workspaces.json";

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let liveCdp = null;

async function target() {
    for (let attempt = 0; attempt < 1200; attempt += 1) {
        try {
            const pages = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json());
            const page = pages.find((item) => item.type === "page" && item.webSocketDebuggerUrl);
            if (page) return page;
        } catch {}
        await sleep(500); // the app may still be compiling/starting: wait up to 10 minutes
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
    for (let attempt = 0; attempt < 300; attempt += 1) {
        if (await cdp.eval(expression)) return;
        await sleep(200);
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

// Snapshot of the on-disk registry: total workspace count plus per-group member
// counts. Zero-member groups are included (so group create/delete is caught),
// and orphaned `group_of` entries for deleted workspaces are ignored because we
// iterate live workspaces only.
function readRegistry() {
    const d = JSON.parse(fs.readFileSync(REGISTRY_PATH, "utf8"));
    const counts = {};
    let ungrouped = 0;
    for (const p of d.workspaces) {
        const g = (d.group_of || {})[p];
        if (g == null) ungrouped += 1;
        else counts[String(g)] = (counts[String(g)] || 0) + 1;
    }
    for (const grp of d.groups || []) {
        if (!(String(grp.id) in counts)) counts[String(grp.id)] = 0;
    }
    const aliasById = {};
    for (const grp of d.groups || []) aliasById[String(grp.id)] = grp.alias || null;
    return { total: d.workspaces.length, groupCount: (d.groups || []).length, counts, ungrouped, aliasById };
}

// Fails if any group's member count (or the totals) differs between two snapshots.
function assertSameGroupCounts(label, pre, post) {
    if (post.total !== pre.total) throw new Error(`${label}: registered total changed ${pre.total} -> ${post.total}`);
    const keys = [...new Set([...Object.keys(pre.counts), ...Object.keys(post.counts)])].sort();
    for (const k of keys) {
        const a = pre.counts[k] || 0;
        const b = post.counts[k] || 0;
        if (a !== b) throw new Error(`${label}: group ${k} member count changed ${a} -> ${b}`);
    }
    if (post.ungrouped !== pre.ungrouped) throw new Error(`${label}: ungrouped count changed ${pre.ungrouped} -> ${post.ungrouped}`);
    if (post.groupCount !== pre.groupCount) throw new Error(`${label}: group total changed ${pre.groupCount} -> ${post.groupCount}`);
}

async function main() {
    const page = await target();
    liveCdp = new Cdp(page.webSocketDebuggerUrl);
    await liveCdp.open();
    const cdp = liveCdp;
    const evidence = [];

    // Auto-approve the batch-create confirmation dialog.
    await cdp.eval("window.confirm = () => true");
    await waitFor(cdp, "!!document.querySelector('.app')", "app shell");

    // Open the Workspaces view from the rail.
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(n=>n.title==='Workspaces').click()`);
    await waitFor(cdp, `!!document.querySelector(${quoted(BATCH_SELECT)})`, "batch bar with group selector");
    // Guard: the element we drive must be the batch bar's own selector. Row-level
    // `.ws-group-select` elements exist earlier in the DOM and must never be touched.
    const scoped = await cdp.eval(`!!document.querySelector(${quoted(BATCH_SELECT)})?.closest('.ws-batch-bar')`);
    if (!scoped) throw new Error("batch group selector is not inside .ws-batch-bar");
    evidence.push(await shot(cdp, 1, "workspaces-view"));

    // Registry ground truth before the run: membership must be identical afterwards.
    const pre = readRegistry();

    // The target group must be offered in the batch selector; select it.
    // Group 6 is named "Unity" (alias unity-assets) under "URage / Assets", so
    // match on the leaf name of the rendered path and wait for groups to load.
    await waitFor(cdp, `Array.from(document.querySelector(${quoted(BATCH_SELECT)}).options).some(x => x.text.trim().endsWith('Unity'))`, "Unity group option in batch selector");
    const unityOption = await cdp.eval(`(() => {
        const s = document.querySelector(${quoted(BATCH_SELECT)});
        const o = Array.from(s.options).find(x => x.text.trim().endsWith('Unity'));
        return o ? { value: o.value, text: o.text } : null;
    })()`);
    if (!unityOption) throw new Error("Unity Assets group missing from the batch target selector");
    await cdp.eval(`(() => {
        const s = document.querySelector(${quoted(BATCH_SELECT)});
        if (!s.closest('.ws-batch-bar')) throw new Error('refusing to drive a non-batch-bar group select');
        s.value = ${quoted(unityOption.value)};
        s.dispatchEvent(new Event('change', { bubbles: true }));
        return true;
    })()`);

    // Navigate the folder browser down to the URage Unity asset folder. The
    // listing is stateful: if a previous run left the browser at the target,
    // skip straight past the navigation (the entry-settle wait below still applies).
    const alreadyAtTarget = await cdp.eval(`document.querySelector('.ws-path.current')?.textContent.trim().endsWith('URage') === true`);
    for (const step of NAV_STEPS) {
        if (alreadyAtTarget) break;
        // Wait until the current listing actually exposes this entry (the new
        // folder loads asynchronously after each click).
        await waitFor(cdp, `Array.from(document.querySelectorAll('.ws-browse-list button.ws-entry')).some(n => n.querySelector('.ws-entry-label')?.textContent === ${quoted(step)})`, `entry "${step}" in the listing`);
        await cdp.eval(`(() => {
            const b = Array.from(document.querySelectorAll('.ws-browse-list button.ws-entry'))
                .find(n => n.querySelector('.ws-entry-label')?.textContent === ${quoted(step)});
            if (!b) throw new Error('folder entry not found: ' + ${quoted(step)});
            b.click();
            return true;
        })()`);
        await waitFor(cdp, `document.querySelector('.ws-path.current')?.textContent.trim().endsWith(${quoted(step)})`, `path ends with "${step}"`);
    }

    // The listing must settle on exactly the expected number of subfolders.
    await waitFor(cdp, `document.querySelectorAll('.ws-browse-list button.ws-entry').length === ${EXPECTED_SUBFOLDERS}`, `${EXPECTED_SUBFOLDERS} folder entries in the URage folder`);
    evidence.push(await shot(cdp, 2, "urage-folder"));

    // Run the batch create through the real UI button.
    await cdp.eval(`Array.from(document.querySelectorAll('.ws-batch-bar button')).find(n=>n.textContent.trim()==='Create from subfolders\u2026').click()`);
    await waitFor(cdp, "!!document.querySelector('.ws-batch-results')", "batch results panel");
    evidence.push(await shot(cdp, 3, "batch-results"));

    const summary = (await cdp.eval(`document.querySelector('.ws-batch-results .muted')?.textContent || ''`)).trim();
    const rows = await cdp.eval(`Array.from(document.querySelectorAll('.ws-batch-row')).map(r => ({
        status: r.querySelector('.ws-batch-tag')?.textContent || '',
        name: r.querySelector('.ws-entry-label')?.textContent || ''
    }))`);

    // Idempotent re-run against the real registry: everything must be skipped.
    const expectedSummary = `0 created \u00b7 ${EXPECTED_SUBFOLDERS} skipped \u00b7 0 failed`;
    if (summary !== expectedSummary) throw new Error(`unexpected batch summary "${summary}" (expected "${expectedSummary}")`);
    if (rows.length !== EXPECTED_SUBFOLDERS) throw new Error(`expected ${EXPECTED_SUBFOLDERS} result rows, got ${rows.length}`);
    const notSkipped = rows.filter((r) => r.status.toUpperCase() !== "SKIPPED");
    if (notSkipped.length > 0) throw new Error(`non-skipped outcomes: ${JSON.stringify(notSkipped)}`);

    // Registry totals must be unchanged by the idempotent re-run.
    const registered = await cdp.eval(`document.querySelector('.ws-overview article strong')?.textContent || ''`);
    if (Number(registered) !== EXPECTED_REGISTERED_TOTAL) throw new Error(`registered total changed: ${registered} (expected ${EXPECTED_REGISTERED_TOTAL})`);

    // Group membership must be identical to the pre-run snapshot: an idempotent
    // re-run creates nothing and moves no workspace between groups.
    const post = readRegistry();
    assertSameGroupCounts("after batch run", pre, post);

    // Cross-check that the live UI reflects the registry for the target group
    // (dynamic count from the registry — no hard-coded badge text).
    const unityId = Object.keys(post.aliasById).find((id) => post.aliasById[id] === "unity-assets");
    if (!unityId) throw new Error("unity-assets alias missing from the registry after the run");
    await waitFor(cdp, `!!document.querySelector('.ws-group[data-tk-group-alias="unity-assets"] .ws-badge')`, "Unity group badge in DOM");
    const unityBadge = await cdp.eval(`document.querySelector('.ws-group[data-tk-group-alias="unity-assets"] .ws-group-title-row .ws-badge')?.textContent || null`);
    const expectedBadge = `${post.counts[unityId]} ${post.counts[unityId] === 1 ? "workspace" : "workspaces"}`;
    if (unityBadge !== expectedBadge) throw new Error(`Unity Assets group badge is "${unityBadge}" (expected "${expectedBadge}" per registry)`);

    const report = {
        pass: "batch-workspaces",
        targetGroup: unityOption,
        navigation: NAV_STEPS,
        subfolders: rows.length,
        summary,
        rows,
        registeredTotal: Number(registered),
        groupCountsBefore: pre.counts,
        ungroupedBefore: pre.ungrouped,
        groupCountsAfter: post.counts,
        ungroupedAfter: post.ungrouped,
        unityAssetsBadge: unityBadge,
        evidence,
    };
    fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
    fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
    cdp.close();
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
}

main().catch(async (error) => {
    let diagnostics = null;
    if (liveCdp) {
        try {
            await shot(liveCdp, 99, "failure");
            diagnostics = await liveCdp.eval(`({
                bodyText: document.body.innerText.slice(0, 4000),
                path: document.querySelector('.ws-path.current')?.textContent || null,
                batchBar: !!document.querySelector('.ws-batch-bar'),
                resultsSummary: document.querySelector('.ws-batch-results .muted')?.textContent || null,
                status: document.querySelector('.status')?.textContent || null
            })`);
            fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(liveCdp.events, null, 2));
            liveCdp.close();
        } catch {}
    }
    fs.writeFileSync(path.join(evidenceDir, "failure.txt"), `${error.stack || error}\n\n${JSON.stringify(diagnostics, null, 2)}\n`);
    console.error(error);
    process.exit(1);
});


