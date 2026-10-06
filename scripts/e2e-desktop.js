/**
 * Dependency-free Chrome DevTools Protocol smoke test for the real Tauri
 * WebView2 window. Launch Taskitty with remote debugging enabled, then run:
 *   node scripts/e2e-desktop.js <pass-name>
 */
const fs = require("fs");
const path = require("path");

const pass = process.argv[2] || "pass";
const port = Number(process.env.TASKITTY_CDP_PORT || 9222);
const root = path.resolve(__dirname, "..");
const evidenceDir = path.join(root, "test-results", "desktop-e2e", pass);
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

async function main() {
    const page = await target();
    const cdp = new Cdp(page.webSocketDebuggerUrl);
    liveCdp = cdp;
    await cdp.open();
    await cdp.call("Runtime.enable");
    await cdp.call("Page.enable");
    await waitFor(cdp, "document.readyState === 'complete' && !!document.querySelector('.app')", "application shell");
    await cdp.eval("window.confirm = () => true");

    const suffix = pass.replace(/[^a-z0-9_-]/gi, "-");
    const boardName = `E2E ${suffix} board`;
    const sourceListName = `E2E ${suffix} intake`;
    const listName = `E2E ${suffix} review`;
    const taskName = `E2E ${suffix} task`;
    const evidence = [];
    evidence.push(await shot(cdp, 1, "startup"));

    // Native voice defaults and model-management surface. The dedicated
    // voice-install pass performs the explicit, potentially long model install.
    if (pass.startsWith("voice-settings")) {
        const previousBackend = await cdp.eval(`localStorage.getItem('taskitty.voice-backend')`);
        await cdp.eval(`localStorage.removeItem('taskitty.voice-backend'); document.querySelector('.rail-btn[title="Settings"]')?.click()`);
        await waitFor(cdp, "!!document.querySelector('.settings-panel')", "Preferences panel");
        await cdp.eval(`Array.from(document.querySelectorAll('.settings-tabs button')).find((node) => node.textContent.includes('Voice & AI'))?.click()`);
        await waitFor(cdp, `Array.from(document.querySelectorAll('.settings-section h3')).some((node) => node.textContent === 'Local models')`, "native voice settings");
        const directNativeStatus = await cdp.eval(`window.__TAURI__.core.invoke('native_voice_status')`);
        if (directNativeStatus.ready) {
            await waitFor(cdp, `Array.from(document.querySelectorAll('button')).some((node) => node.textContent.includes('Models installed'))`, "installed model status");
        }
        const state = await cdp.eval(`(async () => ({
            selectedBackend: Array.from(document.querySelectorAll('select')).find((node) => Array.from(node.options).some((option) => option.value === 'native'))?.value || null,
            voiceTabSelected: document.querySelector('.settings-tabs button.active')?.textContent.trim() || null,
            spokenToggle: (() => { const node = Array.from(document.querySelectorAll('.dark-toggle-row')).find((item) => item.textContent.includes('Spoken confirmation')); return node ? { pressed: node.getAttribute('aria-pressed'), text: node.textContent.trim() } : null; })(),
            localModelsVisible: Array.from(document.querySelectorAll('.settings-section')).some((node) => node.textContent.includes('Local models') && getComputedStyle(node).display !== 'none'),
            installAction: Array.from(document.querySelectorAll('button')).find((node) => node.textContent.includes('Install native models'))?.textContent.trim() || null,
            nativeStatus: await window.__TAURI__.core.invoke('native_voice_status'),
            llmProvider: document.querySelector('select[aria-label="Voice command LLM provider"]')?.value || null,
            llmKeyInputType: document.querySelector('input[aria-label="Voice LLM API key"]')?.type || null,
            ruleInterpretation: await window.__TAURI__.core.invoke('interpret_voice_command', { text: 'Create a card called Buy milk' }),
            comfyFallbackVisible: Array.from(document.querySelectorAll('.settings-section h3')).some((node) => node.textContent === 'ComfyUI transcription'),
        }))()`);
        evidence.push(await shot(cdp, 2, "native-voice"));
        await cdp.eval(previousBackend == null
            ? `localStorage.removeItem('taskitty.voice-backend')`
            : `localStorage.setItem('taskitty.voice-backend', ${quoted(previousBackend)})`);
        const report = { pass, evidence, state, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    if (pass.startsWith("voice-install")) {
        await cdp.eval(`document.querySelector('.rail-btn[title="Settings"]')?.click()`);
        await waitFor(cdp, "!!document.querySelector('.settings-panel')", "Preferences panel");
        await cdp.eval(`Array.from(document.querySelectorAll('.settings-tabs button')).find((node) => node.textContent.includes('Voice & AI'))?.click()`);
        await waitFor(cdp, `Array.from(document.querySelectorAll('.settings-section h3')).some((node) => node.textContent === 'Local models')`, "native voice settings");
        const before = await cdp.eval(`(() => {
            const button = Array.from(document.querySelectorAll('button')).find((node) => node.textContent.includes('Install native models'));
            return { label: button?.textContent.trim() || null, disabled: button?.disabled ?? null };
        })()`);
        if (!before.disabled) {
            await cdp.eval(`Array.from(document.querySelectorAll('button')).find((node) => node.textContent.includes('Install native models'))?.click()`);
            for (let attempt = 0; attempt < 14400; attempt += 1) {
                const state = await cdp.eval(`(() => {
                    const section = Array.from(document.querySelectorAll('.settings-section')).find((node) => node.textContent.includes('Local models'));
                    const button = section ? Array.from(section.querySelectorAll('button')).find((node) => node.textContent.includes('Downloading') || node.textContent.includes('Models installed') || node.textContent.includes('Install native models')) : null;
                    return { label: button?.textContent.trim() || null, error: section?.querySelector('.settings-error')?.textContent.trim() || null };
                })()`);
                if (state.error) throw new Error(`Native model install failed: ${state.error}`);
                if (state.label === 'Models installed') break;
                if (attempt === 14399) throw new Error('Timed out waiting for native voice model installation');
                await sleep(500);
            }
        }
        const installed = await cdp.eval(`(() => {
            const section = Array.from(document.querySelectorAll('.settings-section')).find((node) => node.textContent.includes('Local models'));
            return { text: section?.textContent.trim() || null };
        })()`);
        const state = { before, ...installed };
        evidence.push(await shot(cdp, 2, "models-installed"));
        const report = { pass, evidence, state, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    if (pass.startsWith("voice-credential")) {
        const state = await cdp.eval(`(async () => {
            const saved = await window.__TAURI__.core.invoke('save_voice_llm_settings', {
                provider: 'rules', baseUrl: 'http://127.0.0.1:11434', model: 'qwen3:8b', apiKey: 'taskitty-e2e-temporary-key'
            });
            const cleared = await window.__TAURI__.core.invoke('clear_voice_llm_api_key');
            return { savedApiKey: saved.hasApiKey, clearedApiKey: cleared.hasApiKey, secretReadBack: false };
        })()`);
        const report = { pass, evidence, state, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    // Focused privacy/interaction proof for the Preferences workspace. Never
    // return the credential itself: asserting the input type is sufficient to
    // prove that the default surface masks it.
    if (pass.startsWith("preferences")) {
        await cdp.eval(`document.querySelector('.rail-btn[title="Settings"]')?.click()`);
        await waitFor(cdp, "!!document.querySelector('.settings-panel')", "Preferences panel");
        await cdp.eval(`Array.from(document.querySelectorAll('.settings-tabs button')).find((node) => node.textContent.includes('Automation API'))?.click()`);
        await waitFor(cdp, "!document.querySelector('.settings-api-grid')?.classList.contains('hidden')", "Automation API tab");
        const state = await cdp.eval(`(() => {
            const token = document.querySelector('.api-token');
            const panel = document.querySelector('.settings-panel');
            return {
                tokenInputType: token?.type || null,
                tokenValueRead: false,
                panelVisible: !!panel && getComputedStyle(panel).display !== 'none',
                automationSelected: document.querySelector('.settings-tabs button.active')?.textContent.trim() || null,
            };
        })()`);
        evidence.push(await shot(cdp, 2, "automation-api"));
        const report = { pass, evidence, state, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    // Standalone Flow Chart authoring proof. This intentionally verifies the
    // diagram model without reading or mutating the selected Taskitty board.
    if (pass.startsWith("flow-chart")) {
        await cdp.eval(`document.querySelector('.rail-btn[title="Flow Chart"]')?.click()`);
        await waitFor(cdp, "!!document.querySelector('.flow-stage-editor')", "Flow Chart studio");
        const before = await cdp.eval(`({ nodes: document.querySelectorAll('.flow-card').length, edges: document.querySelectorAll('.flow-wire').length, groups: document.querySelectorAll('.flow-group').length })`);
        await cdp.eval(`Array.from(document.querySelectorAll('.flow-palette-grid button')).find((node) => node.textContent.includes('Service'))?.click()`);
        await waitFor(cdp, `document.querySelectorAll('.flow-card').length === ${before.nodes + 1}`, "new Flow Chart node");
        await cdp.eval(`(() => { const input=document.querySelector('input[aria-label="Node title"]'); const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set; set.call(input,'Notification service'); input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
        await waitFor(cdp, "Array.from(document.querySelectorAll('.flow-card strong')).some((node) => node.textContent === 'Notification service')", "edited node title");
        await cdp.eval(`Array.from(document.querySelectorAll('.flow-mode-switch button')).find((node) => node.textContent.includes('Connect'))?.click()`);
        await cdp.eval(`document.querySelectorAll('.flow-card')[0]?.click(); document.querySelectorAll('.flow-card')[1]?.click()`);
        await waitFor(cdp, `document.querySelectorAll('.flow-wire').length === ${before.edges + 1}`, "new Flow Chart connection");
        await cdp.eval(`Array.from(document.querySelectorAll('.flow-head-actions button')).find((node) => node.textContent.includes('Save'))?.click()`);
        const state = await cdp.eval(`(() => ({
            title: document.querySelector('input[aria-label="Flow chart title"]')?.value || null,
            nodes: document.querySelectorAll('.flow-card').length,
            edges: document.querySelectorAll('.flow-wire').length,
            groups: document.querySelectorAll('.flow-group').length,
            editedNodeVisible: Array.from(document.querySelectorAll('.flow-card strong')).some((node) => node.textContent === 'Notification service'),
            savedLocally: !!localStorage.getItem('taskitty.flow-chart.v1'),
            boardTaskCardsVisible: document.querySelectorAll('.task-card').length,
        }))()`);
        evidence.push(await shot(cdp, 2, "flow-chart-studio"));
        const report = { pass, before, state, evidence, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    // Read-only capture of each non-board primary surface. This is kept apart
    // from the CRUD smoke pass so visual-review evidence never mutates a
    // user's workspace.
    if (pass.startsWith("views")) {
        const views = [
            ["Calendar", "calendar"], ["Milestones", "milestones"],
            ["Mind map", "mind-map"], ["Flow Chart", "flow-chart"],
            ["Progress report", "progress-report"], ["Project Outlook", "project-outlook"],
            ["Notes", "notes"], ["Blog posts", "blog-posts"], ["Workspaces", "workspaces"],
            ["Settings", "settings"],
        ];
        const viewState = [];
        for (let index = 0; index < views.length; index += 1) {
            const [title, name] = views[index];
            const clicked = await cdp.eval(`(() => {
                const button = Array.from(document.querySelectorAll('.rail-btn')).find((node) => node.title === ${quoted(title)});
                if (!button) return false;
                button.click();
                return true;
            })()`);
            if (!clicked) throw new Error(`missing rail view: ${title}`);
            await sleep(300);
            viewState.push(await cdp.eval(`(() => ({ title: ${quoted(title)}, mainText: document.querySelector('.board, .mind-map-view, .flowchart-view, .ws-view')?.innerText || '', active: document.querySelector('.rail-btn.active')?.title || null }))()`));
            evidence.push(await shot(cdp, index + 2, name));
        }
        const report = { pass, evidence, viewState, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    // Read-only responsive/performance probe for UI work. Unlike the CRUD pass
    // below, this never changes the user's Taskitty database.
    if (pass.startsWith("focus-grid")) {
        const opened = await cdp.eval(`(() => {
            const list = Array.from(document.querySelectorAll('.list')).find((node) => node.querySelector('.row-name')?.textContent.trim() === 'Done');
            if (!list) return false;
            list.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 320, clientY: 180 }));
            return true;
        })()`);
        if (!opened) throw new Error('missing Done list');
        await waitFor(cdp, "Array.from(document.querySelectorAll('.context-popover button')).some((node) => node.textContent.includes('Focus this list'))", "list focus action");
        await cdp.eval("Array.from(document.querySelectorAll('.context-popover button')).find((node) => node.textContent.includes('Focus this list'))?.click()");
        await waitFor(cdp, "document.querySelector('.list.list-focused')?.querySelectorAll('.card').length > 5", "focused list cards");
        const state = await cdp.eval(`(() => {
            const list = document.querySelector('.list.list-focused');
            const cards = Array.from(list?.querySelectorAll('.card') || []);
            const rows = new Set(cards.map((card) => Math.round(card.getBoundingClientRect().top)));
            return { focused: !!list, mountedCards: cards.length, renderedRows: rows.size };
        })()`);
        if (state.renderedRows < 2) throw new Error(`focused list rendered only ${state.renderedRows} grid row(s)`);
        evidence.push(await shot(cdp, 2, "focused-grid"));
        const report = { pass, state, evidence, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    if (pass.startsWith("layout")) {
        await cdp.call("Emulation.setDeviceMetricsOverride", {
            width: 1920,
            height: 900,
            deviceScaleFactor: 1,
            mobile: false,
        });
        await sleep(250);
        const state = await cdp.eval(`(() => {
            const viewport = document.querySelector('.lists');
            const tools = Array.from(document.querySelectorAll('.board-action-tools summary, .board-export .btn'));
            const toolRects = tools.map((node) => {
                const rect = node.getBoundingClientRect();
                const style = getComputedStyle(node);
                return { text: node.textContent.trim(), left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom, display: style.display, visibility: style.visibility };
            });
            const header = document.querySelector('.board-header')?.getBoundingClientRect();
            return {
                viewportWidth: innerWidth,
                toolRects,
                allToolsVisible: toolRects.length === 4 && toolRects.every((rect) => rect.display !== 'none' && rect.visibility !== 'hidden' && rect.left >= 0 && rect.right <= innerWidth && rect.top >= 0 && rect.bottom <= innerHeight),
                header: header ? { left: header.left, right: header.right, top: header.top, bottom: header.bottom, height: header.height } : null,
                listCount: document.querySelectorAll('.list').length,
                boardScrollWidth: viewport?.scrollWidth || 0,
                boardClientWidth: viewport?.clientWidth || 0,
            };
        })()`);
        const scrolling = await cdp.eval(`(async () => {
            const viewport = document.querySelector('.lists');
            if (!viewport) return null;
            viewport.scrollLeft = 0;
            await new Promise(requestAnimationFrame);
            const mutationTimes = [];
            const observer = new MutationObserver((records) => { if (records.length) mutationTimes.push(performance.now()); });
            observer.observe(document.querySelector('.board'), { childList: true, subtree: true });
            const frameTimes = [];
            let previous = performance.now();
            const maximum = Math.max(0, viewport.scrollWidth - viewport.clientWidth);
            for (let step = 1; step <= 36; step += 1) {
                await new Promise(requestAnimationFrame);
                const now = performance.now();
                frameTimes.push(now - previous);
                previous = now;
                viewport.scrollLeft = Math.round(maximum * step / 36);
            }
            const motionEndedAt = performance.now();
            await new Promise((resolve) => setTimeout(resolve, 90));
            const mutationsDuringMotion = mutationTimes.filter((time) => time <= motionEndedAt + 90).length;
            await new Promise((resolve) => setTimeout(resolve, 100));
            observer.disconnect();
            return {
                maximum,
                averageFrameMs: frameTimes.reduce((sum, value) => sum + value, 0) / Math.max(1, frameTimes.length),
                worstFrameMs: Math.max(...frameTimes),
                mutationsDuringMotion,
                mutationsAfterSettle: mutationTimes.length - mutationsDuringMotion,
            };
        })()`);
        evidence.push(await shot(cdp, 2, "wide-board"));
        const report = { pass, state, scrolling, evidence, browserEvents: cdp.events };
        fs.writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2));
        fs.writeFileSync(path.join(evidenceDir, "browser-events.json"), JSON.stringify(cdp.events, null, 2));
        cdp.close();
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
        return;
    }

    await cdp.eval(`(() => { const i=document.querySelector('.new-board input'); const s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set; s.call(i,${quoted(boardName)}); i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
    await sleep(150);
    await cdp.eval("document.querySelector('.new-board-btn').click()");
    await waitFor(cdp, `document.querySelector('.board-title-row h2')?.textContent === ${quoted(boardName)} && document.querySelectorAll('.list').length === 0`, "created empty board");
    evidence.push(await shot(cdp, 2, "board-created"));

    await cdp.eval(`(() => { const i=document.querySelector('.new-list input'); const s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set; s.call(i,${quoted(sourceListName)}); i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
    await sleep(150);
    await cdp.eval("document.querySelector('.new-list .btn.primary').click()");
    await waitFor(cdp, `Array.from(document.querySelectorAll('.list .row-name')).some(n => n.textContent === ${quoted(sourceListName)}) && document.querySelectorAll('.list').length === 1`, "added source list");
    evidence.push(await shot(cdp, 3, "list-added"));

    await cdp.eval(`(() => { const i=document.querySelector('.new-list input'); const s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set; s.call(i,${quoted(listName)}); i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
    await sleep(150);
    await cdp.eval("document.querySelector('.new-list .btn.primary').click()");
    await waitFor(cdp, `Array.from(document.querySelectorAll('.list .row-name')).some(n => n.textContent === ${quoted(listName)}) && document.querySelectorAll('.list').length === 2`, "added target list");
    await cdp.eval(`(() => { const list=Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(sourceListName)}); const i=list.querySelector('.add-task input'); const s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set; s.call(i,${quoted(taskName)}); i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
    await sleep(150);
    await cdp.eval(`Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(sourceListName)}).querySelector('.add-card-btn').click()`);
    await waitFor(cdp, `document.querySelector('.board-title-row h2')?.textContent === ${quoted(boardName)} && Array.from(document.querySelectorAll('.card-title')).some(n => n.textContent === ${quoted(taskName)}) && document.querySelectorAll('.list').length === 2`, "added task without losing board");
    evidence.push(await shot(cdp, 4, "task-added-board-intact"));

    await cdp.eval(`(() => {
        const card=Array.from(document.querySelectorAll('.card')).find(n=>n.querySelector('.card-title')?.textContent===${quoted(taskName)});
        const target=Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(listName)}).querySelector('.cards');
        const transfer=new DataTransfer();
        card.dispatchEvent(new DragEvent('dragstart',{bubbles:true,dataTransfer:transfer}));
        target.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:transfer}));
        target.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:transfer}));
        card.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:transfer}));
        return true;
    })()`);
    await waitFor(cdp, `Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(listName)})?.querySelector('.card-title')?.textContent===${quoted(taskName)}`, "task moved to added list");
    evidence.push(await shot(cdp, 5, "task-moved-to-list"));

    await cdp.eval(`(() => {
        const card=Array.from(document.querySelectorAll('.card')).find(n=>n.querySelector('.card-title')?.textContent===${quoted(taskName)});
        const target=Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(sourceListName)}).querySelector('.cards');
        const transfer=new DataTransfer();
        card.dispatchEvent(new DragEvent('dragstart',{bubbles:true,dataTransfer:transfer}));
        target.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:transfer}));
        target.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:transfer}));
        card.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:transfer}));
        return true;
    })()`);
    await waitFor(cdp, `Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(sourceListName)})?.querySelector('.card-title')?.textContent===${quoted(taskName)}`, "task moved back to source list");
    evidence.push(await shot(cdp, 6, "task-moved-back"));

    await cdp.eval(`Array.from(document.querySelectorAll('.card')).find(n=>n.querySelector('.card-title')?.textContent===${quoted(taskName)}).click()`);
    await waitFor(cdp, "!!document.querySelector('.editor')", "task editor");
    evidence.push(await shot(cdp, 7, "task-editor"));
    await cdp.eval(`Array.from(document.querySelectorAll('.editor-actions button')).find(n=>n.textContent.trim()==='Delete task').click()`);
    await waitFor(cdp, `!Array.from(document.querySelectorAll('.card-title')).some(n => n.textContent === ${quoted(taskName)}) && !document.querySelector('.editor')`, "task deletion");
    evidence.push(await shot(cdp, 8, "task-deleted"));

    await cdp.eval(`(() => { const list=Array.from(document.querySelectorAll('.list')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(listName)}); list.querySelector('.icon-btn.danger').click(); return true; })()`);
    await waitFor(cdp, `!Array.from(document.querySelectorAll('.list .row-name')).some(n => n.textContent === ${quoted(listName)}) && document.querySelectorAll('.list').length === 1`, "list deletion");
    evidence.push(await shot(cdp, 9, "list-deleted"));

    await cdp.eval(`(() => { const row=Array.from(document.querySelectorAll('.board-row')).find(n=>n.querySelector('.row-name')?.textContent===${quoted(boardName)}); row.querySelector('.icon-btn.danger').click(); return true; })()`);
    await waitFor(cdp, `!Array.from(document.querySelectorAll('.board-row .row-name')).some(n => n.textContent === ${quoted(boardName)})`, "board deletion");
    evidence.push(await shot(cdp, 10, "board-deleted"));

    const state = await cdp.eval(`({ boardTitle: document.querySelector('.board-title-row h2')?.textContent || null, boardRows: Array.from(document.querySelectorAll('.board-row .row-name')).map(n=>n.textContent), listCount: document.querySelectorAll('.list').length, cardCount: document.querySelectorAll('.card').length, status: document.querySelector('.status')?.textContent || null })`);
    const report = { pass, boardName, listName, taskName, state, evidence };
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
                bodyText: document.body.innerText,
                boardTitle: document.querySelector('.board-title-row h2')?.textContent || null,
                boardRows: Array.from(document.querySelectorAll('.board-row .row-name')).map(n=>n.textContent),
                listNames: Array.from(document.querySelectorAll('.list .row-name')).map(n=>n.textContent),
                cardNames: Array.from(document.querySelectorAll('.card-title')).map(n=>n.textContent),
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
