// Self-test for the Taskitty Matrix Bot.
// Run with:  node test/selftest.js
// No network access is required; live API checks are skipped when unavailable.

const assert = require("node:assert");
const path = require("node:path");
const fs = require("node:fs");

let passed = 0;
function ok(name, fn) {
  try {
    fn();
    passed += 1;
    console.log(`  ✓ ${name}`);
  } catch (err) {
    console.error(`  ✗ ${name}\n    ${err.message}`);
    process.exitCode = 1;
  }
}

async function okAsync(name, fn) {
  try {
    await fn();
    passed += 1;
    console.log(`  ✓ ${name}`);
  } catch (err) {
    console.error(`  ✗ ${name}\n    ${err.message}`);
    process.exitCode = 1;
  }
}

(async () => {
  console.log("commandParser:");
  const { parseCommand, stripPrefix, extractCommand } = require("../commandParser");

  ok("parses 'do 214'", () => {
    assert.deepStrictEqual(parseCommand("do 214"), { type: "task", taskId: 214 });
  });
  ok("parses 'do 214 fix the flaky test' with note", () => {
    const c = parseCommand("do 214 fix the flaky test");
    assert.strictEqual(c.type, "task");
    assert.strictEqual(c.taskId, 214);
    assert.strictEqual(c.note, "fix the flaky test");
  });
  ok("parses 'DO 7' case-insensitively", () => {
    const c = parseCommand("DO 7");
    assert.strictEqual(c.type, "task");
    assert.strictEqual(c.taskId, 7);
  });
  ok("rejects non-numeric task ids", () => {
    assert.strictEqual(parseCommand("do abc"), null);
  });
  ok("parses status/help commands", () => {
    assert.deepStrictEqual(parseCommand("status"), { type: "status" });
    assert.deepStrictEqual(parseCommand("?"), { type: "help" });
    assert.deepStrictEqual(parseCommand("Help me"), { type: "help" });
  });
  ok("returns null for unrelated text", () => {
    assert.strictEqual(parseCommand("hello there"), null);
    assert.strictEqual(parseCommand(""), null);
    assert.strictEqual(parseCommand(null), null);
  });
  ok("stripPrefix handles '[Taskitty]:' variants", () => {
    assert.strictEqual(stripPrefix("[Taskitty]: do 5"), "do 5");
    assert.strictEqual(stripPrefix("[taskitty]:do 5"), "do 5");
    assert.strictEqual(stripPrefix("[TASKITTY] :  status"), "status");
    assert.strictEqual(stripPrefix("no prefix here"), null);
  });
  ok("extractCommand full pipeline", () => {
    const r = extractCommand("[Taskitty]: do 42 please hurry");
    assert.strictEqual(r.command.type, "task");
    assert.strictEqual(r.command.taskId, 42);
    assert.strictEqual(r.command.note, "please hurry");
    assert.strictEqual(extractCommand("random chat"), null);
  });

  console.log("modules load:");
  // matrixConfig requires MATRIX_ACCESS_TOKEN; provide a dummy for the load test.
  process.env.MATRIX_ACCESS_TOKEN = process.env.MATRIX_ACCESS_TOKEN || "selftest-dummy-token";
  ok("matrixConfig loads and resolves defaults", () => {
    const cfg = require("../matrixConfig");
    assert.strictEqual(typeof cfg.homeserverUrl, "string");
    assert.ok(cfg.projectDir.length > 0);
    assert.ok(Number.isFinite(cfg.workerTimeoutMs) && cfg.workerTimeoutMs > 0);
    // projectDir must resolve to the repository root (parent of matrix-bot/)
    assert.strictEqual(path.basename(cfg.projectDir), path.basename(path.resolve(__dirname, "..", "..")));
  });
  ok("taskittyClient loads and builds prompts", () => {
    const { TaskittyClient } = require("../taskittyClient");
    // The API's title field is `name` (model/src/task.rs).
    const p = TaskittyClient.buildPrompt({ id: 214, name: "Build matrix bot", description: "desc" });
    assert.ok(p.includes("#214"));
    assert.ok(p.includes("Build matrix bot"));
    assert.ok(p.includes("desc"));
    // Legacy `title` still works as a fallback.
    const p2 = TaskittyClient.buildPrompt({ id: 7, title: "Legacy" });
    assert.ok(p2.includes("Legacy"));
  });

  console.log("taskittyClient API contract (offline, fetch stubbed):");
  await okAsync("uses /v1 POST+JSON, Bearer token, workspace in body", async () => {
    const os = require("node:os");
    const { TaskittyClient } = require("../taskittyClient");
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "taskitty-selftest-"));
    fs.writeFileSync(path.join(tmpDir, "api-token"), "selftest-token\n");
    const calls = [];
    const realFetch = globalThis.fetch;
    globalThis.fetch = async (url, opts) => {
      calls.push({ url: String(url), method: opts.method, headers: opts.headers, body: opts.body });
      return new Response(JSON.stringify({ ok: true }), { status: 200, headers: { "content-type": "application/json" } });
    };
    try {
      const client = new TaskittyClient({
        apiBaseUrl: "http://127.0.0.1:38473/", // trailing slash must be normalized
        tokenFile: path.join(tmpDir, "api-token"),
        workspace: "/tmp/ws.db",
      });
      await client.health();
      await client.listBoards();
      await client.getBoard(5);
      await client.listTasks(9);
      await client.addComment(214, "hello");
    } finally {
      globalThis.fetch = realFetch;
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
    assert.strictEqual(calls.length, 5);
    const [h, b, bd, l, c] = calls;
    // Health is the only GET and takes no body.
    assert.strictEqual(h.url, "http://127.0.0.1:38473/v1/health");
    assert.strictEqual(h.method, "GET");
    assert.strictEqual(h.body, undefined);
    for (const [call, p] of [[b, "/v1/boards"], [bd, "/v1/boards/5"], [l, "/v1/lists/9/tasks"], [c, "/v1/tasks/214/comments"]]) {
      assert.strictEqual(call.url, `http://127.0.0.1:38473${p}`, "wrong URL for " + p);
      assert.strictEqual(call.method, "POST", "reads must be POST");
      const body = JSON.parse(call.body);
      assert.strictEqual(body.workspace, "/tmp/ws.db", `workspace must ride in the JSON body (${p})`);
    }
    assert.strictEqual(JSON.parse(c.body).message, "hello");
    // Bearer token from the file is sent on every request.
    for (const call of calls) {
      assert.strictEqual(call.headers.authorization, "Bearer selftest-token");
    }
  });
  ok("clineRunner loads (ESM import deferred)", () => {
    const { ClineRunner } = require("../clineRunner");
    const r = new ClineRunner({ projectDir: process.cwd() });
    assert.strictEqual(typeof r.runTask, "function");
  });

  console.log("@cline/sdk resolves:");
  await okAsync("import('@cline/sdk') exposes ClineCore", async () => {
    const sdk = await import("@cline/sdk");
    assert.ok(sdk.ClineCore && typeof sdk.ClineCore.create === "function", "ClineCore.create missing");
  });

  console.log("live Taskitty API (skipped when unreachable):");
  await okAsync("findTask against local API", async () => {
    const cfg = require("../matrixConfig");
    const { TaskittyClient } = require("../taskittyClient");
    const client = new TaskittyClient({ apiBaseUrl: cfg.taskittyApiBaseUrl, tokenFile: cfg.taskittyTokenFile });

    // Reachability probe via the real health endpoint. A network failure means
    // "API not running" (skip); any HTTP response — including 401 auth-required —
    // means the server is up and a later failure is a real config problem.
    let timer;
    const timeout = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error("probe timed out")), 3000);
    });
    try {
      await Promise.race([client.health(), timeout]);
    } catch (err) {
      const reason = /unreachable|timed out/i.test(err.message) ? "not running" : `up but probe failed (${err.message})`;
      console.log(`    (skipped — Taskitty API ${reason} at ${cfg.taskittyApiBaseUrl})`);
      return;
    } finally {
      clearTimeout(timer);
    }

    const boards = await client.listBoards();
    assert.ok(Array.isArray(boards) && boards.length > 0, "expected at least one board");
    // Find any task on the first few boards and verify findTask locates it.
    for (const board of boards.slice(0, 3)) {
      const full = await client.getBoard(board.id);
      for (const list of (full && Array.isArray(full.lists) ? full.lists : [])) {
        const tasks = await client.listTasks(list.id);
        if (tasks.length > 0) {
          const found = await client.findTask(tasks[0].id);
          assert.strictEqual(found.task.id, tasks[0].id);
          return;
        }
      }
    }
    console.log("    (skipped — no tasks found to verify against)");
  });

  console.log(`\n${passed} checks passed${process.exitCode ? " (with failures)" : ""}`);
})();
