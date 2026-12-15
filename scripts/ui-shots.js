#!/usr/bin/env node
// Screenshot gallery of the browser UI: every rail view and the main overlays,
// in any mix of themes and light/dark. Read-only: it only navigates, opens and
// closes surfaces; it never saves, creates or deletes anything.
//
//   node scripts/ui-shots.js                         all views, taskitty light
//   node scripts/ui-shots.js --themes paper,taskitty-purple --modes light,dark
//   node scripts/ui-shots.js --only boards,editor --width 1000
//
// Needs the browser dev server (npm run serve:browser). PNGs land in
// test-results/visual-qa/ui-shots/<theme>-<mode>/.
const { chromium } = require("playwright-core");
const fs = require("fs");
const path = require("path");

const ALL_THEMES = ["paper", "taskitty", "taskitty2", "taskitty-orange", "taskitty-purple", "taskitty-green"];
const RAIL_VIEWS = [
  "Boards", "Calendar", "Milestones", "Mind map", "Flow Chart", "Connections",
  "Progress report", "Project Outlook", "Notes", "Blog posts", "Workspaces",
];
const SETTLE_MS = 700;

function option(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index > -1 ? process.argv[index + 1] : fallback;
}

const themes = option("themes", "taskitty").split(",").map((t) => (t === "all" ? ALL_THEMES : [t])).flat();
const modes = option("modes", "light").split(",");
const only = option("only", "").split(",").filter(Boolean);
const width = Number(option("width", "1440"));
const height = Number(option("height", "900"));
const url = process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000";
const browserPath = process.env.TASKITTY_BROWSER_PATH || "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";
const outRoot = option("out", path.join(__dirname, "..", "test-results", "visual-qa", "ui-shots"));

const slug = (name) => name.toLowerCase().replaceAll(" ", "-");
const wanted = (name) => !only.length || only.includes(slug(name));

// The app sets data-theme on <html> and .app; both must change or a stale
// value on one of them wins (see memory-bank note on card 111).
async function applyTheme(page, theme, mode) {
  await page.evaluate(([themeName, dark]) => {
    for (const el of [document.documentElement, document.querySelector(".app")]) {
      if (el) el.setAttribute("data-theme", themeName);
    }
    if (dark) document.documentElement.setAttribute("data-dark", "true");
    else document.documentElement.removeAttribute("data-dark");
  }, [theme, mode === "dark"]);
}

async function shoot(page, dir, name) {
  await page.waitForTimeout(SETTLE_MS);
  await page.screenshot({ path: path.join(dir, `${slug(name)}.png`) });
  console.log(`  ${slug(name)}`);
}

async function closeOverlays(page) {
  for (let i = 0; i < 3; i += 1) await page.keyboard.press("Escape");
  // Menus that ignore Escape close on an outside click; the window title is inert.
  await page.locator(".window-title").click({ force: true }).catch(() => {});
  await page.waitForTimeout(150);
}

// Each overlay: how to open it from the Boards view. All are closed with
// Escape or their own close button, never with a saving action.
const OVERLAYS = [
  ["Editor", async (page) => page.locator(".card:not(.card-skeleton) .card-title").first().click()],
  ["Card menu", async (page) => page.locator(".card:not(.card-skeleton)").first().click({ button: "right" })],
  ["List menu", async (page) => page.locator(".list-head").first().click({ button: "right" })],
  ["Filter", async (page) => page.locator('.board-toolbar button[title="Card filters"]').click()],
  ["Workflow", async (page) => page.locator('.board-toolbar summary[title="Workflow routing"]').click()],
  ["Go to", async (page) => page.keyboard.press("Control+g")],
  ["Workspace switcher", async (page) => page.locator(".ws-switcher-current").first().click()],
  ["Agent context", async (page) => page.getByRole("button", { name: "Agent context" }).click()],
  ["Profile", async (page) => page.getByRole("button", { name: "Open profile" }).click()],
  ["Settings", async (page) => page.locator('.rail-btn[title="Settings"]').click()],
];

async function settingsTabs(page, dir) {
  const tabs = page.locator(".settings-nav button");
  const count = await tabs.count();
  for (let i = 0; i < count; i += 1) {
    const label = (await tabs.nth(i).innerText()).trim().split("\n").pop();
    await tabs.nth(i).click();
    await shoot(page, dir, `Settings ${label}`);
    const subtabs = page.locator(".settings-subtabs button");
    const subCount = await subtabs.count();
    for (let j = 1; j < subCount; j += 1) {
      const subLabel = (await subtabs.nth(j).innerText()).trim();
      await subtabs.nth(j).click();
      await shoot(page, dir, `Settings ${label} ${subLabel}`);
    }
  }
}

async function run() {
  const browser = await chromium.launch({ headless: true, executablePath: browserPath });
  const failures = [];
  try {
    for (const theme of themes) {
      for (const mode of modes) {
        const dir = path.join(outRoot, `${theme}-${mode}`);
        fs.mkdirSync(dir, { recursive: true });
        console.log(`${theme} ${mode}`);
        const context = await browser.newContext({ viewport: { width, height } });
        const page = await context.newPage();
        page.setDefaultTimeout(8000);
        page.on("pageerror", (error) => failures.push(`${theme}-${mode}: page error ${error.message}`));
        await page.goto(url, { waitUntil: "domcontentloaded" });
        await page.locator('.rail-btn[title="Boards"]').waitFor();
        await page.locator(".card").first().waitFor().catch(() => {});
        await applyTheme(page, theme, mode);

        for (const view of RAIL_VIEWS.filter(wanted)) {
          try {
            await page.locator(`.rail-btn[title="${view}"]`).click();
            await applyTheme(page, theme, mode);
            await shoot(page, dir, view);
          } catch (error) {
            failures.push(`${theme}-${mode} ${view}: ${error.message.split("\n")[0]}`);
          }
        }

        for (const [name, open] of OVERLAYS.filter(([overlayName]) => wanted(overlayName))) {
          try {
            await page.locator('.rail-btn[title="Boards"]').click();
            await page.waitForTimeout(250);
            await open(page);
            await applyTheme(page, theme, mode);
            await shoot(page, dir, name);
            if (name === "Settings") await settingsTabs(page, dir);
          } catch (error) {
            failures.push(`${theme}-${mode} ${name}: ${error.message.split("\n")[0]}`);
          }
          await closeOverlays(page);
        }
        await context.close();
      }
    }
  } finally {
    await browser.close();
  }
  if (failures.length) {
    console.log(`\n${failures.length} problem(s):`);
    for (const failure of failures) console.log(`  ${failure}`);
    process.exitCode = 1;
  }
}

run();
