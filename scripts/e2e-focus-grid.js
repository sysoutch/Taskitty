#!/usr/bin/env node
// Read-only browser regression for Focus mode's multi-column card grid.
const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const baseUrl = (process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000").replace(/\/$/, "");
const output = path.join(__dirname, "..", "test-results", "focus-grid-e2e");

function browserPath() {
    for (const candidate of [
        process.env.TASKITTY_BROWSER_PATH,
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ]) if (candidate && fs.existsSync(candidate)) return candidate;
    throw new Error("no Chromium browser found; set TASKITTY_BROWSER_PATH");
}

async function main() {
    fs.mkdirSync(output, { recursive: true });
    const browser = await chromium.launch({ headless: true, executablePath: browserPath() });
    try {
        const page = await browser.newPage({ viewport: { width: 2048, height: 1108 } });
        await page.goto(baseUrl, { waitUntil: "domcontentloaded" });
        await page.waitForFunction(() => document.querySelectorAll(".list .card").length > 0);
        const opened = await page.evaluate(() => {
            const list = [...document.querySelectorAll(".list")].find((node) => node.querySelector(".row-name")?.textContent.trim() === "Done");
            if (!list) return false;
            list.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 320, clientY: 180 }));
            return true;
        });
        if (!opened) throw new Error("missing Done list");
        await page.waitForFunction(() => [...document.querySelectorAll(".context-popover button")].some((node) => node.textContent.includes("Focus this list")));
        await page.evaluate(() => [...document.querySelectorAll(".context-popover button")].find((node) => node.textContent.includes("Focus this list"))?.click());
        await page.waitForFunction(() => document.querySelector(".list.list-focused")?.querySelectorAll(".card").length > 5);
        const state = await page.evaluate(() => {
            const cards = [...document.querySelectorAll(".list.list-focused .card")];
            return { mountedCards: cards.length, renderedRows: new Set(cards.map((card) => Math.round(card.getBoundingClientRect().top))).size };
        });
        if (state.renderedRows < 2) throw new Error(`focused grid rendered only ${state.renderedRows} row(s)`);
        await page.screenshot({ path: path.join(output, "focused-grid.png"), fullPage: false });
        fs.writeFileSync(path.join(output, "report.json"), JSON.stringify(state, null, 2));
        console.log(JSON.stringify(state));
    } finally {
        await browser.close();
    }
}

main().catch((error) => { console.error(error); process.exit(1); });
