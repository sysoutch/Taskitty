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
    if (await page.locator(".sidebar .board-search:visible, .sidebar .workspace-head:visible").count()) throw new Error("Board controls shown in Notes");
    const firstTitle = (await page.locator(".sidebar .note-item strong").first().textContent()).trim();
    await page.locator(".sidebar .note-item").first().click();
    if ((await page.locator(".note-title").inputValue()).trim() !== firstTitle) throw new Error("Sidebar note selection did not open editor");
    await page.locator(".sidebar .note-filter").fill(firstTitle);
    if (await page.locator(".sidebar .note-item").count() !== 1) throw new Error("Notes filter did not narrow the list");
    await page.locator('.rail-btn[title="Calendar"]').click();
    if (await page.locator(".sidebar .board-search:visible, .sidebar .workspace-head:visible").count()) throw new Error("Board controls shown in Calendar");
    await page.locator('.rail-btn[title="Boards"]').click();
    if (await page.locator(".sidebar .board-search:visible").count() !== 1 || await page.locator(".sidebar .workspace-head:visible").count() !== 1) throw new Error("Board controls missing in Boards");
    console.log("PASS: single Notes navigation, selection, filter, and board-only controls");
  } finally {
    await browser.close();
  }
}

run().catch((error) => { console.error(error); process.exitCode = 1; });
