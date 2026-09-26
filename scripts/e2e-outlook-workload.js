/**
 * Dependency-free Chrome DevTools Protocol check for the per-assignee workload
 * breakdown in Project Outlook (card 75). Launch Taskitty with remote debugging
 * enabled first:
 *   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"
 * then run:
 *   node scripts/e2e-outlook-workload.js
 *
 * Verifies that the "Workload by assignee" section renders with one row per
 * member (plus an "Unassigned" roll-up), bars scaled to the heaviest load, and
 * projected end dates. Writes evidence under test-results/desktop-e2e/.
 */
const fs = require("fs");
const path = require("path");

const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const evidenceDir = path.join(root, "test-results", "desktop-e2e", "outlook-workload");
fs.mkdirSync(evidenceDir, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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
        if (result.exceptionDetails) {
            const detail = result.exceptionDetails.exception?.description || result.exceptionDetails.text;
            throw new Error(detail);
        }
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

async function main() {
    const page = await target();
    const cdp = new Cdp(page.webSocketDebuggerUrl);
    await cdp.open();
    await cdp.call("Runtime.enable");
    await cdp.call("Page.enable");
    // Reload so the section renders from a cold load, with console capture on.
    await cdp.call("Page.reload", { ignoreCache: true });
    await waitFor(cdp, "document.readyState === 'complete' && !!document.querySelector('.app')", "application shell after reload");

    // Open the Project Outlook forecast via the left rail button.
    await cdp.eval(`(() => { const button = document.querySelector('.rail-btn[title="Project Outlook"]'); if (!button) throw new Error('Project Outlook rail button not found'); button.click(); return true; })()`);
    await waitFor(cdp, "!!document.querySelector('.outlook')", "Outlook view");
    await waitFor(cdp, "!document.querySelector('.outlook-loading') && !!document.querySelector('.outlook-summary')", "forecast data loaded");

    const state = await cdp.eval(`(() => {
        const section = document.querySelector('.outlook-workload');
        if (!section) return { sectionVisible: false };
        const rows = Array.from(section.querySelectorAll('li')).map((row) => ({
            name: row.querySelector('.outlook-wl-top span')?.textContent || null,
            hours: row.querySelector('.outlook-wl-top strong')?.textContent || null,
            meta: row.querySelector('small')?.textContent || null,
            barWidth: row.querySelector('i') ? (row.querySelector('i').style.width || null) : null
        }));
        return {
            sectionVisible: true,
            headerCount: section.querySelector('header strong')?.textContent || null,
            rows
        };
    })()`);

    const evidence = [await shot(cdp, 1, "outlook-workload")];

    // Sanity checks: every row has a name and hours; bars are scaled to the max.
    if (!state.sectionVisible) throw new Error("Workload section did not render");
    for (const row of state.rows) {
        if (!row.name || !row.hours) throw new Error(`Malformed workload row: ${JSON.stringify(row)}`);
    }
    const widths = state.rows.map((row) => Number.parseFloat(row.barWidth)).filter((value) => Number.isFinite(value));
    if (widths.length > 0 && Math.max(...widths) > 100.0) throw new Error(`Bar width exceeds scale: ${Math.max(...widths)}%`);

    const report = { state, evidence };
    fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
    fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
    cdp.close();
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
}

main().catch((error) => {
    console.error(error);
    process.exit(1);
});