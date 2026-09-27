// Taskitty Matrix Bot
// Listens for "[Taskitty]: do <taskId>" commands in a Matrix room and runs the
// task through the Cline SDK runner, reporting progress back to the room.
//
// Pattern follows matrix-comfyuibot-nodejs (matrix-bot-sdk + .env config).

const path = require("path");
const fs = require("fs");
const { MatrixClient } = require("matrix-bot-sdk");

const cfg = require("./matrixConfig");
const { extractCommand } = require("./commandParser");
const { TaskittyClient } = require("./taskittyClient");
const { ClineRunner } = require("./clineRunner");

// --- PID lock: only one bot process at a time (same idea as the old runner) --
function acquirePidLock() {
  const lockPath = path.join(__dirname, "bot.lock");
  try {
    if (fs.existsSync(lockPath)) {
      const raw = fs.readFileSync(lockPath, "utf8").trim();
      const pid = Number.parseInt(raw, 10);
      if (Number.isFinite(pid) && pid > 0) {
        try {
          process.kill(pid, 0); // throws when the process does not exist
          console.error(`Another bot instance is already running (pid ${pid}, lock ${lockPath}). Exiting.`);
          process.exit(1);
        } catch {
          console.warn(`Stale lock file found (pid ${pid} not running). Removing it.`);
        }
      }
    }
  } catch {
    /* fall through and (re)write the lock */
  }
  fs.writeFileSync(lockPath, String(process.pid));
  return () => { try { fs.unlinkSync(lockPath); } catch { /* ignore */ } };
}

const releasePidLock = acquirePidLock();

// --- Matrix client -----------------------------------------------------------
function createClient() {
  const opts = {
    homeserverUrl: cfg.homeserverUrl,
    accessToken: cfg.accessToken,
    storagePath: path.join(__dirname, cfg.botStorageFile),
  };
  if (cfg.resetSyncOnStart) {
    try { fs.unlinkSync(opts.storagePath); } catch { /* first run */ }
  }
  return new MatrixClient(opts);
}

const client = createClient();
const taskitty = new TaskittyClient({
  apiBaseUrl: cfg.taskittyApiBaseUrl,
  tokenFile: cfg.taskittyTokenFile,
  workspace: cfg.taskittyWorkspace,
});

// --- Run state ---------------------------------------------------------------
let activeRun = null; // { taskId, title, startedAt } | null

function formatElapsed(ms) {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${s % 60}s`;
}

function truncate(text, max = 3500) {
  text = String(text || "");
  if (text.length <= max) return text;
  return `${text.slice(0, max)}\n…[truncated]`;
}

async function sendRoomMessage(text) {
  await client.sendText(cfg.roomId, truncate(text));
}

// Throttled progress relay: at most one Matrix update per PROGRESS_INTERVAL_MS.
const PROGRESS_INTERVAL_MS = 60 * 1000;
function makeProgressRelay(taskId) {
  let lastSentAt = 0;
  return (line) => {
    const now = Date.now();
    if (now - lastSentAt < PROGRESS_INTERVAL_MS) return;
    lastSentAt = now;
    sendRoomMessage(`⏳ Task #${taskId}: ${truncate(line, 300)}`).catch(() => {});
  };
}

// --- Command handlers ----------------------------------------------------------
async function handleTaskCommand(taskId, note) {
  if (activeRun) {
    await sendRoomMessage(
      `⚠️ Already working on task #${activeRun.taskId} (${formatElapsed(Date.now() - activeRun.startedAt)} in). ` +
        "Wait for it to finish or ask me for `status`."
    );
    return;
  }

  // Resolve the task first so we can reject unknown ids before starting anything.
  let found;
  try {
    found = await taskitty.findTask(taskId);
  } catch (err) {
    await sendRoomMessage(`❌ ${err.message}`);
    return;
  }

  const runner = new ClineRunner({
    projectDir: cfg.projectDir,
    providerId: cfg.clineProviderId,
    modelId: cfg.clineModelId,
    apiKey: cfg.clineApiKey,
    baseUrl: cfg.clineBaseUrl,
    timeoutMs: cfg.workerTimeoutMs,
    onProgress: makeProgressRelay(taskId),
  });

  activeRun = { taskId, title: found.task.name, startedAt: Date.now() };
  const noteLine = note ? ` Note: ${note}` : "";
  await sendRoomMessage(
    `🚀 Starting task #${taskId} "${found.task.name}" in list "${found.listName}".${noteLine}\n` +
      `Workspace: ${cfg.projectDir}\nModel: ${cfg.clineProviderId}/${cfg.clineModelId}`
  );

  try {
    const result = await runner.runTask(found.task);
    if (result.ok) {
      await sendRoomMessage(
        `✅ Task #${taskId} finished after ${formatElapsed(Date.now() - activeRun.startedAt)}.\n\n` +
          `${truncate(result.summary, 2500)}`
      );
      try {
        await taskitty.addComment(taskId, `[matrix-bot] Cline run finished (${formatElapsed(Date.now() - activeRun.startedAt)}):\n${result.summary || "(no summary)"}`);
      } catch (err) {
        console.warn(`Could not comment on task ${taskId}: ${err.message}`);
      }
    } else {
      await sendRoomMessage(
        `❌ Task #${taskId} failed after ${formatElapsed(Date.now() - activeRun.startedAt)}: ${truncate(result.error, 1500)}`
      );
      try {
        await taskitty.addComment(taskId, `[matrix-bot] Cline run FAILED (${formatElapsed(Date.now() - activeRun.startedAt)}): ${result.error}`);
      } catch (err) {
        console.warn(`Could not comment on task ${taskId}: ${err.message}`);
      }
    }
  } catch (err) {
    await sendRoomMessage(`❌ Runner crashed: ${truncate(err && err.message ? err.message : String(err), 1500)}`).catch(() => {});
  } finally {
    activeRun = null;
  }
}

async function handleStatusCommand() {
  if (activeRun) {
    await sendRoomMessage(
      `🏃 Working on task #${activeRun.taskId} "${activeRun.title}" — ${formatElapsed(Date.now() - activeRun.startedAt)} elapsed.`
    );
  } else {
    await sendRoomMessage("💤 Idle. Send `[Taskitty]: do <taskId>` to start a task.");
  }
}

async function handleHelpCommand() {
  const p = cfg.commandPrefix;
  await sendRoomMessage(
    [
      `Commands (prefix: [${p}]):`,
      `- [${p}]: do <taskId> — run the Taskitty task with the Cline agent`,
      `- [${p}]: do <taskId> <note> — same, with an extra note for context`,
      `- [${p}]: status — what is currently running (if anything)`,
      `- [${p}]: help — this message`,
    ].join("\n")
  );
}

// --- Message routing -----------------------------------------------------------
client.onRoomMessage(async (roomId, room, event) => {
  const sender = event.sender;
  if (!cfg.allowSelfMessages && sender === client.getUserId()) return;
  if (cfg.allowedSender && sender !== cfg.allowedSender) {
    console.log(`Ignoring message from ${sender} (only ${cfg.allowedSender} is allowed)`);
    return;
  }

  const body = event.content && typeof event.content.body === "string" ? event.content.body : "";
  const parsed = extractCommand(body, cfg.commandPrefix);
  if (!parsed) return; // not a command for this bot

  console.log(`Command from ${sender}: "${body}"`);
  try {
    if (!parsed.command) {
      await sendRoomMessage("Unrecognized command. Try `[Taskitty]: help`.");
      return;
    }
    switch (parsed.command.type) {
      case "task":
        await handleTaskCommand(parsed.command.taskId, parsed.command.note);
        break;
      case "status":
        await handleStatusCommand();
        break;
      case "help":
        await handleHelpCommand();
        break;
    }
  } catch (err) {
    console.error("Error handling command:", err);
    await sendRoomMessage(`❌ Internal error: ${truncate(err && err.message ? err.message : String(err), 500)}`).catch(() => {});
  }
});

// --- Startup -------------------------------------------------------------------
client.start().then(async () => {
  console.log("Taskitty Matrix Bot started");
  console.log(`  homeserver:   ${cfg.homeserverUrl}`);
  console.log(`  room:         ${cfg.roomId || "(not set — commands will not be answered)"}`);
  console.log(`  allowed user: ${cfg.allowedSender || "(anyone)"}`);
  console.log(`  taskitty api: ${cfg.taskittyApiBaseUrl}`);
  console.log(`  project dir:  ${cfg.projectDir}`);
  console.log(`  model:        ${cfg.clineProviderId}/${cfg.clineModelId}${cfg.clineBaseUrl ? ` @ ${cfg.clineBaseUrl}` : ""}`);

  if (!cfg.roomId) {
    console.warn("MATRIX_ROOM_ID is not set. The bot will connect but cannot answer in a room.");
  }
}).catch((err) => {
  console.error("Failed to start Matrix client:", err);
  releasePidLock();
  process.exit(1);
});

// --- Shutdown ------------------------------------------------------------------
function shutdown(signal) {
  console.log(`\n${signal} received, shutting down...`);
  if (activeRun) {
    console.warn(`Task #${activeRun.taskId} is still running; the Cline session will be disposed with the process.`);
  }
  try { client.stop(); } catch { /* ignore */ }
  releasePidLock();
  setTimeout(() => process.exit(0), 1500).unref();
}

process.on("SIGINT", () => shutdown("SIGINT"));
process.on("SIGTERM", () => shutdown("SIGTERM"));

