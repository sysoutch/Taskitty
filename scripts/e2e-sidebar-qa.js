#!/usr/bin/env node
// Read-only browser QA for contextual sidebar navigation.
const { chromium } = require("playwright-core");

async function run() {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.TASKITTY_BROWSER_PATH || "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  });
  try {
    const page = await browser.newPage({ viewport: { width: Number(process.env.TASKITTY_QA_WIDTH || 1440), height: 900 } });
    await page.goto(process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000", { waitUntil: "domcontentloaded" });
    await page.locator('.rail-btn[title="Boards"]').waitFor();
    await page.locator('.rail-btn[title="Notes"]').click();
    await page.locator(".sidebar .note-item").first().waitFor();
    if (await page.locator(".notes-view .notes-list").count()) throw new Error("Duplicate Notes navigation remains");
    if (await page.locator(".sidebar .note-item").count() < 2) throw new Error("Notes did not load in sidebar");
    if (await page.locator(".sidebar .board-search:visible").count()) throw new Error("Board search shown in Notes");
    if (await page.locator(".sidebar .ws-group-picker:visible").count() !== 1 || await page.locator(".sidebar .ws-select:visible").count() !== 1) throw new Error("Workspace group or workspace selector missing in Notes");
    const firstTitle = (await page.locator(".sidebar .note-item strong").first().textContent()).trim();
    await page.locator(".sidebar .note-item").first().click();
    if ((await page.locator(".note-title").inputValue()).trim() !== firstTitle) throw new Error("Sidebar note selection did not open editor");
    await page.locator(".sidebar .note-filter").fill(firstTitle);
    if (await page.locator(".sidebar .note-item").count() !== 1) throw new Error("Notes filter did not narrow the list");
    await page.locator('.rail-btn[title="Calendar"]').click();
    if (await page.locator(".sidebar .board-search:visible").count()) throw new Error("Board search shown in Calendar");
    if (await page.locator(".sidebar .ws-group-picker:visible").count() !== 1 || await page.locator(".sidebar .ws-select:visible").count() !== 1) throw new Error("Workspace group or workspace selector missing in Calendar");
    await page.locator('.rail-btn[title="Boards"]').click();
    if (await page.locator(".sidebar .board-search:visible").count() !== 1 || await page.locator(".sidebar .ws-group-picker:visible").count() !== 1 || await page.locator(".sidebar .ws-select:visible").count() !== 1) throw new Error("Board search or workspace selectors missing in Boards");
    await page.locator('.rail-btn[title="Flow Chart"]').click();
    await page.locator(".flow-card").first().waitFor();
    if (await page.locator(".flow-editor-shell .flow-palette").count()) throw new Error("Duplicate Flow Chart palette remains");
    if (await page.locator(".sidebar .flowchart-only .flow-palette-grid button:visible").count() !== 6) throw new Error("Flow Chart component palette missing from sidebar");
    const nodes = await page.locator(".flow-card").count();
    await page.locator(".sidebar .flow-palette-grid button").first().click();
    await page.waitForFunction((before) => document.querySelectorAll(".flow-card").length === before + 1, nodes);
    const groups = await page.locator(".flow-group").count();
    await page.locator(".sidebar .flow-palette-section button").first().click();
    await page.waitForFunction((before) => document.querySelectorAll(".flow-group").length === before + 1, groups);
    console.log("PASS: Notes and Flow Chart use the contextual sidebar; palette actions work; workspace selectors stay global");
  } finally {
    await browser.close();
  }
}

run().catch((error) => { console.error(error); process.exitCode = 1; });
