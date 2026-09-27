#!/usr/bin/env node
// e2e-visual-qa.js — visual verification pass for the theme/header/Markdown work:
//   - Task 219: theme-aware Markdown code blocks (fenced `pre` + inline `code`) in light & dark.
//   - Task 220: comments window + editor latest-comment preview render Markdown.
//   - Task 222: unified `.outlook-head` metrics across all standard views, both themes, plus the
//     <=760px responsive wrap and the >=1121px blog composer layout (no double padding).
//
// Usage:
//   node scripts/e2e-visual-qa.js [pass-name]
//
// Prerequisites:
//   - `npm run serve:browser` running on http://127.0.0.1:3000 (override with TASKITTY_BROWSER_URL)
//   - A Chromium-based browser installed (Chrome/Edge auto-detected; override with TASKITTY_BROWSER_PATH)
//
// Output: test-results/visual-qa/<pass>/report.json (+ screenshots). Dark mode is driven by the
// same `data-dark` attribute on <html> that the app's theme toggle sets.

const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let passName = "run";
for (const arg of process.argv.slice(2)) passName = arg;

const BASE_URL = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const OUT_DIR = path.join(__dirname, "..", "test-results", "visual-qa", passName);
const PANIC_RE = /panicked at|time not implemented on this platform|RefCell already borrowed|unreachable!|wasm_bindgen::/;

// Standard views: rail button title -> header selector (all should be .outlook-head now).
const VIEWS = [
    { key: "calendar", rail: "Calendar", head: ".cal-head" },
    { key: "milestones", rail: "Milestones", head: ".ms-head" },
    { key: "reports", rail: "Progress report", head: ".rep-head" },
    { key: "notes", rail: "Notes", head: ".notes-head" },
    { key: "blog", rail: "Blog posts", head: ".blog-head" },
    { key: "workspaces", rail: "Workspaces", head: ".ws-head" },
];

function findBrowserExecutable() {
    if (process.env.TASKITTY_BROWSER_PATH) return process.env.TASKITTY_BROWSER_PATH;
    const candidates = [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    for (const p of candidates) if (fs.existsSync(p)) return p;
    throw new Error("no Chromium browser found — set TASKITTY_BROWSER_PATH to chrome/msedge executable");
}

// Poll page.evaluate until fn(arg) returns truthy.
async function waitFor(page, fn, label, timeoutMs = 15000, arg) {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
        try { if (await page.evaluate(fn, arg)) return; } catch (_) { /* page mid-render */ }
        await sleep(250);
    }
    throw new Error(`timeout waiting for: ${label}`);
}

async function clickRail(page, title) {
    const ok = await page.evaluate((t) => {
        const btns = [...document.querySelectorAll(".rail-btn")];
        const b = btns.find((x) => x.getAttribute("title") === t || x.textContent.trim() === t);
        if (b) { b.click(); return true; }
        return false;
    }, title);
    if (!ok) throw new Error(`rail button "${title}" not found`);
}

async function shotEl(page, selector, file, label) {
    await waitFor(page, (sel) => { const el = document.querySelector(sel); return !!el && el.offsetParent !== null; }, selector, 15000, selector).catch(() => {});
    const el = await page.$(selector);
    if (!el) throw new Error(`element not visible for screenshot: ${label} (${selector})`);
    await el.screenshot({ path: path.join(OUT_DIR, file) });
    return true;
}

// Computed metrics for a standard-view header + its title, measured in-page.
// The callback must be self-contained: Playwright serializes it into the
// browser context, so no Node-side helpers may be referenced inside it.
async function measureHead(page, selector) {
    return page.evaluate((sel) => {
        const el = document.querySelector(sel);
        if (!el) return null;
        const cs = getComputedStyle(el);
        const title = el.querySelector("h1, h2, h3");
        const ts = title ? getComputedStyle(title) : null;
        return {
            minHeight: cs.minHeight,
            padding: cs.paddingTop + " / " + cs.paddingRight + " / " + cs.paddingBottom + " / " + cs.paddingLeft,
            gap: cs.gap || cs.rowGap,
            borderBottom: cs.borderBottomWidth + " " + cs.borderBottomStyle + " " + cs.borderBottomColor,
            titleFontSize: ts ? ts.fontSize : null,
            titleLetterSpacing: ts ? ts.letterSpacing : null,
        };
    }, selector);
}

// Task 219 — type Markdown with fenced + inline code into the blog composer and measure it.
const QA_MARKDOWN = [
    "# Visual QA check",
    "",
    "Inline `const x = 42;` must stay readable on both themes.",
    "",
    "```rust",
    "fn main() {",
    '    println!("theme-aware code block");',
    "}",
    "```",
    "",
    "> Blockquote with **bold** and a [link](https://example.com).",
].join("\n");

async function checkCodeBlocks(page, mode) {
    await clickRail(page, "Blog posts");
    await waitFor(page, () => !!document.querySelector(".blog-head"), ".blog-head", 15000);
    const ta = await page.$("label.blog-source textarea");
    if (!ta) throw new Error("blog content textarea not found (Task 219 check)");
    await ta.fill(QA_MARKDOWN);
    await waitFor(page, () => !!document.querySelector(".blog-preview .markdown-preview pre code"), "fenced code in blog preview", 15000);
    await waitFor(page, () => { const c = document.querySelector(".blog-preview .markdown-preview p code"); return !!c; }, "inline code in blog preview", 10000).catch(() => {});
    await shotEl(page, ".blog-preview", `${mode}-blog-code-preview.png`, "blog preview with code blocks");

    const styles = await page.evaluate(() => {
        const pick = (el) => { if (!el) return null; const cs = getComputedStyle(el); return { color: cs.color, background: cs.backgroundColor, border: cs.borderTopWidth + " " + cs.borderTopStyle + " " + cs.borderTopColor, borderRadius: cs.borderRadius }; };
        return {
            bodyBackground: getComputedStyle(document.body).backgroundColor,
            pre: pick(document.querySelector(".blog-preview .markdown-preview pre")),
            preCode: pick(document.querySelector(".blog-preview .markdown-preview pre code")),
            inlineCode: pick(document.querySelector(".blog-preview .markdown-preview p code")),
        };
    });

    // Contrast sanity: text color must differ from its own background in both modes.
    const problems = [];
    for (const [label, s] of [["pre", styles.pre], ["inline code", styles.inlineCode]]) {
        if (!s) continue;
        if (s.color && s.background && s.color.toLowerCase() === s.background.toLowerCase()) problems.push(`${label}: text color equals background (${s.color})`);
    }
    return { styles, problems };
}

// Task 220 — open a commented task's editor + comments window and verify Markdown rendering.
async function discoverCommentedTasks(baseUrl, need) {
    const boards = await (await fetch(`${baseUrl}/browser-api/boards`)).json();
    if (!Array.isArray(boards) || !boards.length) return [];
    const out = [];
    for (const board of boards) {
        if (out.length >= need) break;
        const b = await (await fetch(`${baseUrl}/browser-api/boards/${board.id}/lists`)).json();
        const lists = Array.isArray(b.lists) ? b.lists : [];
        for (const list of lists) {
            if (out.length >= need) break;
            let offset = 0;
            while (out.length < need) {
                const lp = await (await fetch(`${baseUrl}/browser-api/lists/${list.id}/page?offset=${offset}&limit=50`)).json();
                for (const t of Array.isArray(lp.tasks) ? lp.tasks : []) {
                    if (t.comments && t.comments.length) out.push({ id: t.id, name: t.name });
                }
                offset += 50;
                const total = Number.isFinite(lp.task_total) ? lp.task_total : 0;
                if (!total || offset >= total) break;
            }
        }
    }
    return out.slice(0, need);
}

async function openCardEditor(page, name) {
    const tryOpen = () => page.evaluate((title) => {
        const leaves = [...document.querySelectorAll("*")].filter((el) => el.textContent.trim() === title);
        for (const leaf of leaves) {
            let node = leaf;
            for (let i = 0; i < 6 && node; i++, node = node.parentElement) {
                const btn = node.querySelector ? node.querySelector('button[title="Task details and comments"]') : null;
                if (btn) { btn.click(); return true; }
            }
        }
        return false;
    }, name);

    let opened = await tryOpen();
    // Boards lazy-load columns: only the first ~3 lists are seeded on load, so a
    // commented card may live in an unmounted column. Walk the horizontal
    // viewport rightward until it renders or the end of the board is reached.
    for (let step = 0; !opened && step < 16; step++) {
        const advanced = await page.evaluate(() => {
            const vp = document.querySelector(".lists");
            if (!vp) return false;
            const before = vp.scrollLeft;
            vp.scrollLeft = Math.min(vp.scrollLeft + 700, vp.scrollWidth);
            return vp.scrollLeft > before;
        });
        if (!advanced) break; // end of board reached (or no horizontal viewport)
        await new Promise((r) => setTimeout(r, 500)); // let lazy columns mount
        opened = await tryOpen();
    }
    if (!opened) throw new Error(`card for "${name}" not found in board view`);
}

async function checkComments(page, mode, candidates) {
    const result = { task: null, editorPreviewRendered: null, commentBodiesRendered: 0, totalCommentBodies: 0 };
    await clickRail(page, "Boards");
    await waitFor(page, () => !!document.querySelector('button[title="Task details and comments"]'), "board view with task cards", 20000);

    let opened = false;
    for (const t of candidates) {
        try { await openCardEditor(page, t.name); opened = true; result.task = t; break; } catch (_) { /* not on active board */ }
    }
    if (!opened) return { ...result, skipped: "no commented task visible on the active board" };

    await waitFor(page, () => !!document.querySelector(".overlay .editor"), "task editor overlay", 20000);

    // Editor Activity card latest-comment preview (Task 220).
    const edPreview = await page.evaluate(() => {
        const el = document.querySelector(".ed-comment-preview .ed-comment-text");
        if (!el) return null;
        return { hasHtml: /<[a-z][\s\S]*>/i.test(el.innerHTML), sample: el.innerHTML.slice(0, 200) };
    });
    result.editorPreviewRendered = edPreview ? edPreview.hasHtml : false;
    if (edPreview) await shotEl(page, ".ed-comment-preview", `${mode}-editor-comment-preview.png`, "editor latest-comment preview");

    // Open the comments window.
    const openedComments = await page.evaluate(() => {
        const btns = [...document.querySelectorAll(".overlay .editor button")];
        const b = btns.find((x) => x.textContent.trim() === "Open comments" || x.textContent.trim() === "Start discussion");
        if (b) { b.click(); return true; }
        return false;
    });
    if (!openedComments) throw new Error('"Open comments" button not found in editor');
    await waitFor(page, () => !!document.querySelector(".comments-window article.comment"), "comment window with entries", 20000);

    const bodies = await page.evaluate(() => {
        return [...document.querySelectorAll(".comments-window .comment-body")].map((b) => ({
            hasHtml: /<(p|ul|ol|pre|code|a|h[1-6]|blockquote)[\s>]/i.test(b.innerHTML),
            sample: b.innerHTML.slice(0, 200),
        }));
    });
    result.totalCommentBodies = bodies.length;
    result.commentBodiesRendered = bodies.filter((b) => b.hasHtml).length;
    await shotEl(page, ".comments-window", `${mode}-comments-window.png`, "comments window");

    // Close comments + editor for a clean slate.
    await page.evaluate(() => { const b = document.querySelector('.comments-window button[title="Close comments"]'); if (b) b.click(); });
    await page.click(".overlay .ed-close").catch(() => {});
    await waitFor(page, () => !document.querySelector(".overlay .editor"), "editor closed", 10000).catch(() => {});
    return result;
}

async function checkHeaders(page, mode) {
    const out = {};
    for (const v of VIEWS) {
        await clickRail(page, v.rail);
        await waitFor(page, (sel) => !!document.querySelector(sel), `${v.head} visible`, 15000, v.head);
        await shotEl(page, v.head, `${mode}-${v.key}-head.png`, `${v.key} header`);
        out[v.key] = await measureHead(page, v.head);
    }
    // Settings dialog header.
    await clickRail(page, "Settings");
    await waitFor(page, () => !!document.querySelector(".settings-head"), ".settings-head", 15000);
    await shotEl(page, ".settings-head", `${mode}-settings-head.png`, "settings header");
    out.settings = await measureHead(page, ".settings-head");
    await page.click(".settings-close").catch(() => {});
    await waitFor(page, () => !document.querySelector(".settings-panel"), "settings closed", 10000).catch(() => {});
    return out;
}

async function checkBlogComposerLayout(page) {
    await clickRail(page, "Blog posts");
    await waitFor(page, () => !!document.querySelector(".blog-head"), ".blog-head", 15000);
    const layout = await page.evaluate(() => {
        const pick = (sel) => { const el = document.querySelector(sel); if (!el) return null; const cs = getComputedStyle(el); return { padding: cs.padding, display: cs.display, gridTemplateColumns: cs.gridTemplateColumns }; };
        return { blogView: pick(".blog-view"), workbench: pick(".blog-workbench"), editorGrid: pick(".blog-editor-grid") };
    });
    await page.screenshot({ path: path.join(OUT_DIR, "light-blog-composer.png") });
    return layout;
}

async function checkResponsive(page) {
    const out = {};
    for (const v of [VIEWS[0], VIEWS[2], VIEWS[4], VIEWS[5]]) { // calendar, reports, blog, workspaces
        await clickRail(page, v.rail);
        await waitFor(page, (sel) => !!document.querySelector(sel), `${v.head} visible`, 15000, v.head);
        await shotEl(page, v.head, `mobile-${v.key}-head.png`, `mobile ${v.key} header`);
        // The app shell has an intentional min-width floor (body { min-width: 820px }),
        // so below it the document is always wider than the viewport — expected.
        // A real regression is content overflowing beyond that floor.
        const m = await page.evaluate(() => {
            const vw = window.innerWidth;
            const sw = document.documentElement.scrollWidth;
            const floor = Math.max(vw, parseInt(getComputedStyle(document.body).minWidth) || 0);
            return { viewport: vw, scrollWidth: sw, overflowX: sw > vw + 1, beyondFloor: sw > floor + 1, floor };
        });
        out[v.key] = m;
        if (m.beyondFloor) throw new Error(`${v.key}: content overflows the app shell floor (${m.scrollWidth}px > ${m.floor}px)`);
    }
    return out;
}

async function main() {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const executablePath = findBrowserExecutable();
    console.log(`[visual-qa] pass=${passName} url=${BASE_URL} browser=${executablePath}`);

    const commented = await discoverCommentedTasks(BASE_URL, 5).catch(() => []);
    if (!commented.length) console.warn("[visual-qa] no commented tasks found via /browser-api — Task 220 UI check will be skipped");
    else console.log(`[visual-qa] commented task candidates: ${JSON.stringify(commented)}`);

    const browser = await chromium.launch({ headless: true, executablePath });
    try {
        const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
        const page = await context.newPage();
        page.setDefaultTimeout(15000);

        const consoleLogs = [];
        const pageErrors = [];
        page.on("console", (msg) => { const t = msg.type(); if (t === "error" || t === "warning") consoleLogs.push({ type: t, text: msg.text() }); });
        page.on("pageerror", (err) => pageErrors.push(String(err)));

        await page.goto(BASE_URL + "/", { waitUntil: "domcontentloaded" });
        await waitFor(page, () => !!document.querySelector('.rail-btn[title="Boards"]'), "app rail ready", 30000);
        console.log("[visual-qa] app loaded");

        const report = { pass: passName, url: BASE_URL, timestamp: new Date().toISOString(), screenshots: [] };

        // --- LIGHT MODE -------------------------------------------------------
        console.log("[visual-qa] light mode: headers…");
        report.lightHeaders = await checkHeaders(page, "light");
        console.log("[visual-qa] light mode: code blocks (task 219)…");
        report.codeBlocksLight = await checkCodeBlocks(page, "light");
        if (report.codeBlocksLight.problems.length) throw new Error(`code block contrast problems (light): ${report.codeBlocksLight.problems.join("; ")}`);
        console.log("[visual-qa] light mode: comments (task 220)…");
        report.commentsLight = await checkComments(page, "light", commented);
        if (!report.commentsLight.skipped && report.commentsLight.commentBodiesRendered === 0) throw new Error("no comment body rendered as Markdown in light mode");
        console.log("[visual-qa] desktop blog composer layout…");
        report.composerLayout = await checkBlogComposerLayout(page);

        // --- DARK MODE --------------------------------------------------------
        await page.evaluate(() => { document.documentElement.setAttribute("data-dark", "true"); try { localStorage.setItem("taskitty.dark", "true"); } catch (_) {} });
        console.log("[visual-qa] dark mode: headers…");
        report.darkHeaders = await checkHeaders(page, "dark");
        console.log("[visual-qa] dark mode: code blocks (task 219)…");
        report.codeBlocksDark = await checkCodeBlocks(page, "dark");
        if (report.codeBlocksDark.problems.length) throw new Error(`code block contrast problems (dark): ${report.codeBlocksDark.problems.join("; ")}`);
        console.log("[visual-qa] dark mode: comments (task 220)…");
        report.commentsDark = await checkComments(page, "dark", commented);

        // --- RESPONSIVE (light) ----------------------------------------------
        await page.evaluate(() => { document.documentElement.removeAttribute("data-dark"); try { localStorage.setItem("taskitty.dark", "false"); } catch (_) {} });
        await page.setViewportSize({ width: 740, height: 900 });
        console.log("[visual-qa] responsive 740px…");
        report.responsive = await checkResponsive(page);

        // --- audit ------------------------------------------------------------
        const hardErrors = consoleLogs.filter((l) => l.type === "error" && PANIC_RE.test(l.text));
        if (hardErrors.length || pageErrors.length) {
            throw new Error(`wasm panic / uncaught exception detected:\n  pageerrors: ${JSON.stringify(pageErrors)}\n  panics: ${JSON.stringify(hardErrors)}`);
        }

        report.consoleErrors = consoleLogs.filter((l) => l.type === "error");
        report.consoleWarnings = consoleLogs.filter((l) => l.type === "warning").slice(0, 20);
        report.pageErrors = pageErrors;
        report.screenshots = fs.readdirSync(OUT_DIR).filter((f) => f.endsWith(".png")).sort();
        report.ok = true;
        fs.writeFileSync(path.join(OUT_DIR, "report.json"), JSON.stringify(report, null, 2));
        console.log(`[visual-qa] PASS — ${report.screenshots.length} screenshots + report at test-results/visual-qa/${passName}/`);
    } finally {
        await browser.close();
    }
}

main().catch((err) => {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    fs.writeFileSync(path.join(OUT_DIR, "failure.txt"), String(err && err.stack || err));
    console.error(`[visual-qa] FAIL — ${err.message}`);
    process.exitCode = 1;
});





