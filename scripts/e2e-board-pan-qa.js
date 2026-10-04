#!/usr/bin/env node
// Regression for task 227: a missed pointerup outside the window must not
// leave grab-to-pan active when the pointer returns.
const { chromium } = require("playwright-core");

const url = process.env.TASKITTY_BROWSER_URL || "http://127.0.0.1:3000";
const executablePath = process.env.TASKITTY_BROWSER_PATH || "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe";

async function run() {
  const browser = await chromium.launch({ headless: true, executablePath });
  try {
    const page = await browser.newPage({ viewport: { width: 1100, height: 800 } });
    await page.goto(url, { waitUntil: "domcontentloaded" });
    await page.locator('.rail-btn[title="Boards"]').click();
    await page.locator(".lists").waitFor();
    const result = await page.evaluate(() => {
      const lists = document.querySelector(".lists");
      const app = document.querySelector(".app");
      const max = lists.scrollWidth - lists.clientWidth;
      if (max < 100) return { skipped: true, max };
      const rect = lists.getBoundingClientRect();
      const x = Math.round(rect.left + rect.width / 2);
      const y = Math.round(rect.top + Math.min(20, rect.height / 2));
      const send = (target, type, buttons, clientX) => target.dispatchEvent(new PointerEvent(type, {
        bubbles: type !== "pointerleave", pointerId: 1, pointerType: "mouse",
        button: 0, buttons, clientX, clientY: y,
      }));
      const start = Math.round(max / 2);
      const check = (label, cancel) => {
        lists.scrollLeft = start;
        send(lists, "pointerdown", 1, x);
        send(app, "pointermove", 1, x - 35);
        const moved = lists.scrollLeft;
        cancel();
        const stopped = lists.scrollLeft;
        send(app, "pointermove", 1, x - 90);
        const afterReturn = lists.scrollLeft;
        if (moved <= start || afterReturn !== stopped) {
          throw new Error(`${label}: start=${start}, moved=${moved}, stopped=${stopped}, afterReturn=${afterReturn}`);
        }
        return { start, moved, stopped, afterReturn };
      };
      return {
        max,
        leave: check("pointerleave", () => send(app, "pointerleave", 1, x - 35)),
        missedUp: check("buttonless re-entry", () => send(app, "pointermove", 0, x - 35)),
        normalUp: check("normal pointerup", () => send(app, "pointerup", 0, x - 35)),
      };
    });
    if (result.skipped) throw new Error(`board does not overflow horizontally (max=${result.max}); cannot verify pan`);
    console.log(`PASS: ${JSON.stringify(result)}`);
  } finally {
    await browser.close();
  }
}
run().catch((error) => { console.error(error); process.exitCode = 1; });
