#!/usr/bin/env node
// Visual regression for the shared top-level view header. This only navigates
// the browser UI; Taskitty task records are managed through the MCP tools.
const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const views = [
  ["Boards", ".board-header"], ["Calendar", ".cal-head"],
  ["Milestones", ".ms-head"], ["Mind map", ".mind-map-head"],
  ["Flow Chart", ".flow-editor-head"],
  ["Project Outlook", ".outlook-head"], ["Notes", ".notes-head"],
  ["Blog posts", ".blog-head"], ["Workspaces", ".ws-head"],
  ["Settings", ".settings-head"], ["Progress report", ".rep-head"],
];
const browserPath = process.env.TASKITTY_BROWSER_PATH || "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";
const url = process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000";
const out = path.join(__dirname, "..", "test-results", "visual-qa", "task222-header-contract");
fs.mkdirSync(out, { recursive: true });

async function run() {
  const browser = await chromium.launch({ headless: true, executablePath: browserPath });
  const results = [];
  const cases = [[1440, "light"], [900, "light"], [1440, "dark"]]
    .filter(([width, theme]) =>
      (!process.env.TASKITTY_HEADER_QA_WIDTH || Number(process.env.TASKITTY_HEADER_QA_WIDTH) === width) &&
      (!process.env.TASKITTY_HEADER_QA_THEME || process.env.TASKITTY_HEADER_QA_THEME === theme));
  try {
    for (const [width, theme] of cases) {
      const context = await browser.newContext({ viewport: { width, height: 900 } });
      const page = await context.newPage();
      page.setDefaultTimeout(10000);
      await page.goto(url, { waitUntil: "domcontentloaded" });
      await page.locator('.rail-btn[title="Boards"]').waitFor();
      if (theme === "dark") await page.evaluate(() => document.documentElement.setAttribute("data-dark", "true"));
      for (const [name, selector] of views) {
        try {
          await page.locator(`.rail-btn[title="${name}"]`).click({ timeout: 10000 });
          const header = page.locator(selector);
          await header.waitFor({ state: "visible", timeout: 10000 });
          const metrics = await header.evaluate((el) => {
            const h = getComputedStyle(el);
            const title = el.querySelector("h2, h3");
            const t = title && getComputedStyle(title);
            const description = el.querySelector(":scope > p, :scope > div:first-child > p, .board-title-block > p");
            const d = description && getComputedStyle(description);
            const kicker = el.querySelector('.eyebrow, [class$="-kicker"]');
            const k = kicker && getComputedStyle(kicker);
            return {
              sharedClass: el.classList.contains("view-header"),
              minHeight: h.minHeight, padding: h.padding, gap: h.gap,
              background: h.backgroundColor, backgroundImage: h.backgroundImage,
              borderBottom: h.borderBottom,
              borderRadius: h.borderRadius, boxShadow: h.boxShadow,
              titleFont: t && t.fontFamily, titleSize: t && t.fontSize,
              titleWeight: t && t.fontWeight, titleLineHeight: t && t.lineHeight,
              descriptionSize: d && d.fontSize, descriptionMargin: d && d.marginTop,
              kickerSize: k && k.fontSize, kickerWeight: k && k.fontWeight,
              kickerMargin: k && k.marginBottom,
            };
          });
          await page.screenshot({ path: path.join(out, `${theme}-${width}-${name.toLowerCase().replaceAll(" ", "-")}.png`), timeout: 10000 });
          results.push({ width, theme, name, ...metrics });
          if (name === "Flow Chart") {
            const heading = await header.locator("h2").textContent();
            if (heading?.trim() !== "Flow Chart" || await header.locator("input").count() || !await page.locator(".flow-document-bar input.flow-document-input").count()) {
              throw new Error("Flow Chart heading and separate diagram-name control are missing");
            }
          }
          if (name === "Blog posts") {
            const outerPadding = await page.locator(".blog-view").evaluate((el) => getComputedStyle(el).padding);
            if (outerPadding !== "0px") throw new Error(`Blog view has outer padding: ${outerPadding}`);
          }
          console.log(`${theme} ${width} ${name}: ${JSON.stringify(metrics)}`);
          if (name === "Settings") await page.locator(".settings-close").click().catch(() => {});
        } catch (error) {
          const diagnostic = await page.evaluate(() => ({
            railButtons: document.querySelectorAll(".rail-btn").length,
            bodyStart: document.body?.textContent?.slice(0, 180),
          })).catch(() => null);
          await page.screenshot({ path: path.join(out, `failure-${theme}-${width}-${name.toLowerCase().replaceAll(" ", "-")}.png`), timeout: 3000 }).catch(() => {});
          results.push({ width, theme, name, url: page.url(), diagnostic, error: String(error.message || error) });
          console.error(`${theme} ${width} ${name}: ${error.message}`);
        }
      }
      await context.close();
    }
  } finally {
    await browser.close();
    fs.writeFileSync(path.join(out, "report.json"), JSON.stringify(results, null, 2));
  }
  const fields = ["minHeight", "padding", "gap", "background", "backgroundImage", "borderBottom", "borderRadius", "boxShadow", "titleFont", "titleSize", "titleWeight", "titleLineHeight", "descriptionSize", "descriptionMargin", "kickerSize", "kickerWeight", "kickerMargin"];
  const mismatches = [];
  for (const [width, theme] of cases) {
    const samples = results.filter((x) => x.width === width && x.theme === theme && !x.error);
    for (const field of fields) {
      if (new Set(samples.map((x) => x[field])).size > 1) mismatches.push(`${theme}-${width}:${field}`);
    }
  }
  if (results.some((x) => x.error || !x.sharedClass || !x.backgroundImage?.includes("linear-gradient")) || mismatches.length) {
    throw new Error(`header QA failed: ${results.filter((x) => x.error).length} view errors, mismatched fields: ${mismatches.join(", ")}`);
  }
  console.log(`PASS: ${results.length} header samples; report and screenshots in ${out}`);
}
run().catch((error) => { console.error(error); process.exitCode = 1; });
