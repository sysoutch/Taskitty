/**
 * Dependency-free Chrome DevTools Protocol pass that verifies comment
 * attachments in the real Tauri WebView2 window (task 196, follow-up to
 * task 178): composer staging before posting, per-comment paperclip attach,
 * remove-with-confirm, and image previews.
 *
 * Launch Taskitty with remote debugging enabled first:
 *   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"
 *   .\target\debug\taskitty.exe        (or the release exe)
 * then run:
 *   node scripts/e2e-comment-attachments.js
 *
 * Env overrides: TASKITTY_CDP_PORT, CA_FIXTURE_TITLE, CA_PNG_FILE, CA_TXT_FILE.
 * The script posts its own scratch comments (a plain seed plus the staged
 * attachment comment) on the fixture task; each run tags them uniquely so
 * re-runs never match stale comments. Delete those comments afterwards.
 * Evidence (PNGs + report.json + browser-events.json) lands in
 * test-results/desktop-e2e/comment-attachments/.
 */
const fs = require("fs");
const path = require("path");

const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const fixtureTitle = process.env.CA_FIXTURE_TITLE || "SCRATCH: PW comment-attach verify fixture (delete after task 196)";
const pngFile = process.env.CA_PNG_FILE || path.join(root, ".tmp_pw", "ca-test.png");
const txtFile = process.env.CA_TXT_FILE || path.join(root, ".tmp_pw", "ca-test.txt");
const evidenceDir = path.join(root, "test-results", "desktop-e2e", "comment-attachments");
fs.mkdirSync(evidenceDir, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let liveCdp = null;

async function target() {
    for (let attempt = 0; attempt < 150; attempt += 1) {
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
        this.dialogs = [];
        this.onDialog = null; // (params) => "accept" | "dismiss"
        this.ws = new WebSocket(url);
        this.ws.onmessage = (event) => {
            const message = JSON.parse(event.data);
            if (!message.id) {
                if (["Runtime.consoleAPICalled", "Runtime.exceptionThrown"].includes(message.method)) {
                    this.events.push({ at: new Date().toISOString(), method: message.method, params: message.params });
                } else if (message.method === "Page.javascriptDialogOpening") {
                    const decision = this.onDialog ? this.onDialog(message.params) : "accept";
                    this.dialogs.push({ at: new Date().toISOString(), ...message.params, handledAs: decision });
                    this.call("Page.handleJavaScriptDialog", { accept: decision === "accept" }).catch(() => {});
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
        const result = await this.call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
        if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
        return result.result.value;
    }
    close() { this.ws.close(); }
}

async function waitFor(cdp, expression, label, tries = 150) {
    for (let attempt = 0; attempt < tries; attempt += 1) {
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

/** Sets files on a hidden <input type=file> via CDP (fires the change event). */
async function setFiles(cdp, selector, files) {
    const doc = await cdp.call("DOM.getDocument", {});
    const node = await cdp.call("DOM.querySelector", { nodeId: doc.root.nodeId, selector });
    if (!node || !node.nodeId) throw new Error(`file input not found: ${selector}`);
    await cdp.call("DOM.setFileInputFiles", { files, nodeId: node.nodeId });
}

/** Sets files on an <input type=file> located by a JS expression (for inputs CSS can't target). */
async function setFilesOn(cdp, finderExpression, files) {
    const res = await cdp.call("Runtime.evaluate", { expression: finderExpression, returnByValue: false });
    const remote = res && (res.result || res); // Runtime.evaluate wraps the RemoteObject in `result`
    if (!remote || !remote.objectId) throw new Error(`file input not found via: ${finderExpression}`);
    await cdp.call("DOM.setFileInputFiles", { files, objectId: remote.objectId });
}

const RUN_TAG = Date.now().toString(36); // unique per run so re-runs never match stale comments
const SEED_TEXT = `seed comment ${RUN_TAG} (scratch)`;
const POSTED_TEXT = `posted with two staged attachments ${RUN_TAG} (scratch)`;
const postedArticleSel = `(function(){ const arts = Array.from(document.querySelectorAll('.comments-list article.comment')); return arts.find(a => a.querySelector('p')?.textContent.includes(${quoted(POSTED_TEXT)})); })()`;
const seedArticleSel = `(function(){ const arts = Array.from(document.querySelectorAll('.comments-list article.comment')); return arts.find(a => a.querySelector('p')?.textContent.includes(${quoted(SEED_TEXT)})); })()`;

async function waitForPerCommentAttach(cdp2) {
    for (let attempt = 0; attempt < 80; attempt += 1) {
        const state = await cdp2.eval(`(() => {
            const seed = ${seedArticleSel};
            if (!seed) return { attached: false, reason: 'seed comment not found' };
            const chips = seed.querySelectorAll('.comment-attachments .att-chip').length;
            const status = document.querySelector('.status')?.textContent || '';
            return { attached: chips >= 1 && /file attached/i.test(status), chipCount: chips, status };
        })()`);
        if (state.attached) return state;
        await sleep(250);
    }
    throw new Error("per-comment attach did not complete");
}

async function main() {
    for (const file of [pngFile, txtFile]) {
        if (!fs.existsSync(file)) throw new Error(`test fixture file missing: ${file}`);
    }
    const page = await target();
    const cdp = new Cdp(page.webSocketDebuggerUrl);
    liveCdp = cdp;
    await cdp.open();
    await cdp.call("Page.enable", {});
    await cdp.call("Runtime.enable", {});
    await cdp.call("DOM.enable", {});

    const checks = [];
    const check = (name, pass, detail = "") => { checks.push({ name, pass: Boolean(pass), detail }); };
    const shots = [];

    // --- 1. App loaded; make sure the General board is open -------------------
    await waitFor(cdp, "!!document.querySelector('.board-row')", "sidebar board rows");
    const generalSelected = await cdp.eval(`Array.from(document.querySelectorAll('.board-row.selected .row-name')).some(n => n.textContent.trim() === 'General')`);
    if (!generalSelected) {
        await cdp.eval(`(() => { const row = Array.from(document.querySelectorAll('.board-row')).find(n => n.querySelector('.row-name')?.textContent.trim() === 'General'); if (row) row.click(); return !!row; })()`);
        await waitFor(cdp, "Array.from(document.querySelectorAll('.board-row.selected .row-name')).some(n => n.textContent.trim() === 'General')", "General board selected");
    }
    check("app loaded with General board open", true);

    // --- 2. Find the fixture card (scroll its column if virtualized away) -----
    const findCard = `(async () => {
        const byTitle = () => Array.from(document.querySelectorAll('.card')).find(n => n.querySelector('.card-title')?.textContent.trim() === ${quoted(fixtureTitle)});
        let card = byTitle();
        if (card) return true;
        for (const scroller of document.querySelectorAll('.list .cards')) { scroller.scrollTop = scroller.scrollHeight; }
        await new Promise(r => setTimeout(r, 900));
        card = byTitle();
        if (!card) return false;
        card.scrollIntoView({ block: 'center' });
        return true;
    })()`;
    let found = false;
    for (let attempt = 0; attempt < 12 && !found; attempt += 1) {
        found = await cdp.eval(findCard);
        if (!found) await sleep(500);
    }
    check("fixture card visible in Doing column", found, fixtureTitle);
    if (!found) throw new Error("fixture card not found");

    // --- 3. Open the editor, then the comments surface ------------------------
    await cdp.eval(`Array.from(document.querySelectorAll('.card')).find(n => n.querySelector('.card-title')?.textContent.trim() === ${quoted(fixtureTitle)}).click()`);
    await waitFor(cdp, "!!document.querySelector('.editor')", "task editor");
    shots.push(await shot(cdp, 1, "editor-open"));

    await cdp.eval(`(() => { const btn = Array.from(document.querySelectorAll('.ed-btn-wide')).find(b => /comments|discussion/i.test(b.textContent)); if (btn) btn.click(); return !!btn; })()`);
    await waitFor(cdp, "!!document.querySelector('.comments-overlay .comments-compose')", "comments surface");
    shots.push(await shot(cdp, 2, "comments-open"));
    check("comments surface opens from the editor", true);

    // --- 4. Post a plain seed comment (per-comment attach target later) -------
    await cdp.eval(`(() => { const ta = document.querySelector('.comments-overlay .comments-compose textarea'); ta.value = ${quoted(SEED_TEXT)}; ta.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await cdp.eval(`Array.from(document.querySelectorAll('.comments-overlay button[title="Add comment"]')).find(Boolean)?.click()`);
    await waitFor(cdp, `${seedArticleSel} ? !!${seedArticleSel}.querySelector('p') : false`, "seed comment rendered");

    // --- 5. Stage two files in the composer paperclip -------------------------
    await setFiles(cdp, ".comments-overlay .comments-compose input[type=file]", [pngFile, txtFile]);
    await waitFor(cdp, "document.querySelectorAll('.comments-staged .staged-chip').length === 2", "two staged chips");
    const stagedLabels = await cdp.eval(`Array.from(document.querySelectorAll('.comments-staged .staged-chip')).map(n => n.textContent.trim())`);
    check("composer stages picked files before posting", stagedLabels.some(t => t.includes("ca-test.png")) && stagedLabels.some(t => t.includes("ca-test.txt")), JSON.stringify(stagedLabels));
    shots.push(await shot(cdp, 3, "staged-chips"));

    // --- 6. Post the comment; staged files attach to the new comment ----------
    await cdp.eval(`(() => { const ta = document.querySelector('.comments-overlay .comments-compose textarea'); ta.value = ${quoted(POSTED_TEXT)}; ta.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await cdp.eval(`Array.from(document.querySelectorAll('.comments-overlay button[title="Add comment"]')).find(Boolean)?.click()`);
    await waitFor(cdp, `${postedArticleSel} ? !!${postedArticleSel}.querySelector('p') : false`, "posted comment rendered");
    // Attachment chips render asynchronously after the comment text; wait for both before asserting.
    await waitFor(cdp, `(() => { const art = ${postedArticleSel}; return art && art.querySelectorAll('.comment-attachments .att-chip').length === 2; })()`, "both attachment chips on posted comment");
    const postedState = await cdp.eval(`(() => {
        const art = ${postedArticleSel};
        if (!art) return null;
        const chips = Array.from(art.querySelectorAll('.comment-attachments .att-chip'));
        const imgChip = chips.find(c => c.querySelector('img'));
        const icoChip = chips.find(c => c.querySelector('.att-ico'));
        return { chipCount: chips.length, hasImagePreview: !!imgChip, imageSrcPrefix: imgChip?.querySelector('img')?.src.slice(0, 22) || null, hasFileIcon: !!icoChip };
    })()`);
    check("posted comment carries both staged attachments", postedState && postedState.chipCount === 2, JSON.stringify(postedState));
    await waitFor(cdp, `(() => { const art = ${postedArticleSel}; const img = art?.querySelector('.comment-attachments img'); return !!img && img.complete && img.naturalWidth > 0; })()`, "image preview decoded");
    check("PNG attachment renders an image preview", postedState && postedState.hasImagePreview && String(postedState.imageSrcPrefix || "").startsWith("data:image/png"), JSON.stringify(postedState));
    check("non-image attachment shows the file icon, not a broken img", postedState && postedState.hasFileIcon);
    shots.push(await shot(cdp, 4, "posted-with-attachments"));

    // --- 7. Per-comment paperclip attaches to the seed comment ----------------
    await setFilesOn(cdp, `(() => { const seed = ${seedArticleSel}; return seed?.querySelector('input[type=file]'); })()`, [pngFile]);
    const attachState = await waitForPerCommentAttach(cdp);
    check("per-comment paperclip attaches a file", attachState.attached, JSON.stringify(attachState));
    shots.push(await shot(cdp, 5, "per-comment-attach"));

    // --- 8. Remove with confirm ----------------------------------------------
    const before = await cdp.eval(`(() => { const art = ${postedArticleSel}; return art ? art.querySelectorAll('.comment-attachments .att-chip').length : -1; })()`);
    await cdp.eval(`(() => { const art = ${postedArticleSel}; const btn = art?.querySelector('.comment-attachments .icon-btn.danger[title="Remove file"]'); if (btn) btn.click(); return !!btn; })()`);
    await waitFor(cdp, `(() => { const art = ${postedArticleSel}; return art && art.querySelectorAll('.comment-attachments .att-chip').length === ${before - 1}; })()`, "chip removed after confirm");
    const removeDialog = cdp.dialogs.find(d => /remove this file/i.test(d.message || ""));
    check("remove asks for confirmation and deletes the chip", before > 0 && !!removeDialog, `chips ${before} -> ${before - 1}; dialog: ${JSON.stringify(removeDialog?.message || null)}`);
    shots.push(await shot(cdp, 6, "after-remove"));

    // --- 9. Console hygiene ---------------------------------------------------
    const errors = cdp.events.filter(e => e.method === "Runtime.exceptionThrown" || (e.method === "Runtime.consoleAPICalled" && e.params.type === "error"));
    check("no console errors or page exceptions", errors.length === 0, JSON.stringify(errors.slice(0, 3)));

    const report = { fixtureTitle, pngFile, txtFile, checks, dialogs: cdp.dialogs, screenshots: shots };
    fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
    fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
    const failed = checks.filter((c) => !c.pass);
    cdp.close();
    liveCdp = null;
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
    if (failed.length > 0) { console.error(`FAILED ${failed.length}/${checks.length} checks: ${failed.map((f) => f.name).join("; ")}`); process.exit(1); }
    console.log(`OK ${checks.length}/${checks.length} comment-attachment checks passed`);
}

main().catch(async (error) => {
    let diagnostics = null;
    if (liveCdp) {
        try {
            await shot(liveCdp, 99, "failure");
            diagnostics = await liveCdp.eval(`({
                bodyText: document.body.innerText.slice(0, 2000),
                boardTitle: document.querySelector('.board-title-row h2')?.textContent || null,
                listNames: Array.from(document.querySelectorAll('.list .row-name')).map(n => n.textContent),
                cardNames: Array.from(document.querySelectorAll('.card-title')).map(n => n.textContent).slice(0, 40),
                status: document.querySelector('.status')?.textContent || null
            })`);
            fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(liveCdp.events, null, 2));
        } catch {}
    }
    fs.writeFileSync(path.join(evidenceDir, "failure.txt"), `${error.stack || error}\n\n${JSON.stringify(diagnostics, null, 2)}\n`);
    console.error(error);
    process.exit(1);
});
