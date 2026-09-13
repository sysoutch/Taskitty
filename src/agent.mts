import "dotenv/config";

import { Agent, createDefaultExecutors, createDefaultTools, createTool, type AgentTool } from "@cline/sdk";
import { mkdir, open, readFile, rm } from "node:fs/promises";
import { spawn } from "node:child_process";
import { dirname, join, resolve } from "node:path";

const ROOT = resolve(process.cwd());
const AUTOPILOT_SKILL = join(ROOT, ".agents", "skills", "taskitty-autopilot", "SKILL.md");
const TASKITTY_LAUNCHER = join(ROOT, ".agents", "skills", "taskitty", "scripts", "taskitty-launcher.cjs");
const LOCK_PATH = join(ROOT, ".taskitty-agent", "runner.lock");

type AgentSettings = { providerId: string; modelId: string; apiKey: string; baseUrl?: string };
type Outcome = { taskId: number; status: "completed" | "blocked" | "no_eligible_task"; summary: string };

function settingsFromEnvironment(env: NodeJS.ProcessEnv): AgentSettings {
  const providerId = env.CLINE_PROVIDER_ID ?? "openai-compatible";
  const modelId = env.CLINE_MODEL_ID ?? "unsloth/qwen3.8-27b";
  const apiKey = env.CLINE_API_KEY ?? (providerId === "openai" ? env.OPENAI_API_KEY : undefined);
  if (!apiKey) throw new Error("Missing provider credentials. Set CLINE_API_KEY, or set OPENAI_API_KEY when CLINE_PROVIDER_ID=openai. See .env.example.");
  return { providerId, modelId, apiKey, baseUrl: env.CLINE_BASE_URL };
}

function boundedTaskCount(value: string | undefined): number {
  const parsed = Number.parseInt(value ?? "1", 10);
  if (!Number.isSafeInteger(parsed) || parsed < 1 || parsed > 10) throw new Error("CLINE_AGENT_MAX_TASKS must be an integer from 1 through 10");
  return parsed;
}

function boundedWorkerTimeout(value: string | undefined): number {
  const parsed = Number.parseInt(value ?? "900000", 10);
  if (!Number.isSafeInteger(parsed) || parsed < 60_000 || parsed > 3_600_000) {
    throw new Error("CLINE_AGENT_TIMEOUT_MS must be from 60000 through 3600000");
  }
  return parsed;
}

async function runTaskitty(args: string[]): Promise<string> {
  return new Promise((resolveCommand, rejectCommand) => {
    const child = spawn(process.execPath, [TASKITTY_LAUNCHER, ...args], { cwd: ROOT, shell: false, windowsHide: true });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk: Buffer) => { stdout += chunk.toString(); });
    child.stderr.on("data", (chunk: Buffer) => { stderr += chunk.toString(); });
    child.once("error", rejectCommand);
    child.once("close", (code) => {
      if (code === 0) resolveCommand(stdout.trim());
      else rejectCommand(new Error(`Taskitty CLI failed (${code}): ${(stderr || stdout).trim()}`));
    });
  });
}

async function acquireRunnerLock(): Promise<() => Promise<void>> {
  await mkdir(dirname(LOCK_PATH), { recursive: true });
  try {
    const handle = await open(LOCK_PATH, "wx");
    await handle.writeFile(JSON.stringify({ pid: process.pid, startedAt: new Date().toISOString() }));
    await handle.close();
  } catch (error) {
    if (!(error instanceof Error) || !("code" in error) || error.code !== "EEXIST") throw error;
    const previous = await readFile(LOCK_PATH, "utf8").catch(() => "unknown owner");
    const owner = JSON.parse(previous) as { pid?: unknown };
    const pid = typeof owner.pid === "number" ? owner.pid : undefined;
    if (!pid) throw new Error(`Cannot safely recover an invalid runner lock at ${LOCK_PATH}: ${previous}`);
    try {
      process.kill(pid, 0);
      throw new Error(`Another local Taskitty Cline runner is active at ${LOCK_PATH}: ${previous}`);
    } catch (probeError) {
      if (probeError instanceof Error && !("code" in probeError && probeError.code === "ESRCH")) throw probeError;
      await rm(LOCK_PATH, { force: true });
      return acquireRunnerLock();
    }
  }
  return async () => { await rm(LOCK_PATH, { force: true }); };
}

function completionReporter(store: { outcome?: Outcome }) {
  return createTool({
    name: "report_task_outcome",
    description: "End the current worker run. Call only after updating Taskitty through its bundled CLI. A completed task is verified as Done before another task can begin.",
    inputSchema: {
      type: "object", additionalProperties: false, required: ["taskId", "status", "summary"],
      properties: {
        taskId: { type: "integer", minimum: 1 },
        status: { type: "string", enum: ["completed", "blocked", "no_eligible_task"] },
        summary: { type: "string", minLength: 1, maxLength: 4000 },
      },
    },
    execute: async (outcome: Outcome) => {
      if (outcome.status === "completed") {
        const task = await runTaskitty(["task", String(outcome.taskId)]);
        if (!task.includes("— done")) throw new Error(`Task ${outcome.taskId} is not Done in Taskitty. Add a reflection and mark it done before reporting completion.`);
      }
      store.outcome = outcome;
      return { accepted: true, status: outcome.status };
    },
    lifecycle: { completesRun: true },
  });
}

async function runOneTask(settings: AgentSettings, sequence: number): Promise<Outcome | undefined> {
  const outcomeStore: { outcome?: Outcome } = {};
  const executors = createDefaultExecutors({ bash: { timeoutMs: 120_000 } });
  const tools = createDefaultTools({
    executors, cwd: ROOT, enableWebFetch: false, enableAskQuestion: false, enableSkills: false, enableSubmitAndExit: false,
  });
  tools.push(completionReporter(outcomeStore) as unknown as AgentTool);
  const agent = new Agent({
    ...settings,
    tools,
    systemPrompt: [
      "You are the single Taskitty coding worker for this repository.",
      "Read AGENTS.md and the complete .agents/skills/taskitty-autopilot/SKILL.md before acting.",
      "Use only the bundled Taskitty CLI for task operations; never call Taskitty HTTP directly and never expose its token.",
      "Select at most one eligible task, work only on it, preserve unrelated changes, validate appropriately, and do not commit or push unless explicitly requested by that task or the user.",
      "Before declaring completion, add a progress comment, write a structured reflection, mark the task Done, then call report_task_outcome with status completed.",
      "If no task is safely eligible, or a task needs a human decision, update it through the CLI when appropriate and call report_task_outcome with blocked or no_eligible_task.",
      "Do not treat the Doing flag as a distributed lease. This runner's lock prevents only duplicate local npm runners.",
    ].join("\n"),
  });
  const timeoutMs = boundedWorkerTimeout(process.env.CLINE_AGENT_TIMEOUT_MS);
  const timeout = setTimeout(() => agent.abort(new Error(`Worker exceeded ${timeoutMs}ms without completing.`)), timeoutMs);
  try {
    const result = await agent.run(`Worker pass ${sequence}: inspect the current Taskitty board and complete one eligible task according to the autopilot skill.`);
    console.log(result.outputText);
    return outcomeStore.outcome;
  } finally {
    clearTimeout(timeout);
  }
}

async function main(): Promise<void> {
  if (process.argv.includes("--dry-run")) {
    console.log(JSON.stringify({ root: ROOT, maxTasks: boundedTaskCount(process.env.CLINE_AGENT_MAX_TASKS), timeoutMs: boundedWorkerTimeout(process.env.CLINE_AGENT_TIMEOUT_MS), skill: AUTOPILOT_SKILL, taskittyLauncher: TASKITTY_LAUNCHER }, null, 2));
    return;
  }
  const releaseLock = await acquireRunnerLock();
  try {
    const settings = settingsFromEnvironment(process.env);
    const maxTasks = boundedTaskCount(process.env.CLINE_AGENT_MAX_TASKS);
    for (let sequence = 1; sequence <= maxTasks; sequence += 1) {
      const outcome = await runOneTask(settings, sequence);
      if (outcome?.status !== "completed") {
        console.log(`Autopilot stopped: ${outcome?.status ?? "worker exited without a verified outcome"}.`);
        return;
      }
    }
  } finally {
    await releaseLock();
  }
}

main().catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  console.error(`Cline SDK agent failed: ${message}`);
  process.exitCode = 1;
});
