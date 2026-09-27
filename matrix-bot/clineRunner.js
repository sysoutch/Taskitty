// Runs one Taskitty task through the Cline SDK as a single-shot session.
//
// Verified against @cline/core@0.0.86 (re-exported by @cline/sdk):
//   const cline = await ClineCore.create({ clientName, backendMode: "local" });
//   const result = await cline.start({ config: {...}, prompt, interactive: false });
//   // start() resolves when the agent turn finishes; final text is result.result?.text
//   await cline.dispose();
//
// @cline/core is ESM-only ("type": "module"), so it is loaded with a dynamic
// import from this CommonJS module.

const SYSTEM_PROMPT = [
  "You are an autonomous coding agent working on one task from the Taskitty board.",
  "Work in the current directory (the project workspace).",
  "Follow the repository conventions and make minimal, correct changes.",
  "Do not commit or push; leave the working tree with your changes applied.",
  "When finished, end with a short summary of what you changed and why.",
].join(" ");

function withTimeout(promise, ms, label) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label} timed out after ${Math.round(ms / 1000)}s`)), ms);
    promise.then(
      (value) => { clearTimeout(timer); resolve(value); },
      (err) => { clearTimeout(timer); reject(err); }
    );
  });
}

class ClineRunner {
  /**
   * @param {{
   *   projectDir: string,
   *   providerId?: string,
   *   modelId?: string,
   *   apiKey?: string,
   *   baseUrl?: string,
   *   timeoutMs?: number,
   *   onProgress?: (line: string) => void,
   * }} opts
   */
  constructor({ projectDir, providerId = "openai-compatible", modelId = "", apiKey = "", baseUrl = "", timeoutMs = 60 * 60 * 1000, onProgress } = {}) {
    this.projectDir = projectDir;
    this.providerId = providerId;
    this.modelId = modelId;
    this.apiKey = apiKey;
    this.baseUrl = baseUrl;
    this.timeoutMs = timeoutMs;
    this.onProgress = onProgress || (() => {});
  }

  _progress(line) {
    try {
      console.log(`[cline] ${line}`);
      this.onProgress(line);
    } catch {
      /* progress must never break the run */
    }
  }

  /**
   * Run one task to completion.
   * @param {{id: number, name?: string, title?: string, description?: string}} task Taskitty task (API field is `name`)
   * @returns {Promise<{ok: boolean, sessionId?: string, summary?: string, error?: string}>}
   */
  async runTask(task) {
    const name = (task && (task.name || task.title)) || "(untitled)";
    const prompt = [
      `Work on Taskitty task #${task.id}: "${name}".`,
      "",
      "Task details:",
      (task.description && String(task.description).trim()) || "(no description)",
    ].join("\n");

    if (!this.modelId) throw new Error("CLINE_MODEL_ID is not set");

    const { ClineCore } = await import("@cline/sdk");
    const cline = await ClineCore.create({ clientName: "taskitty-matrix-bot", backendMode: "local" });

    let unsubscribe = null;
    try {
      // Progress logging: tool activity + errors. One session runs at a time, so no filtering needed.
      unsubscribe = cline.subscribe((event) => {
        if (!event || !event.payload) return;
        const p = event.payload;
        if (event.type === "hook") {
          if (p.hookEventName === "tool_call" && p.toolName) this._progress(`tool: ${p.toolName}`);
          else if (p.hookEventName === "agent_error") this._progress("agent error reported");
        } else if (event.type === "status") {
          this._progress(`status: ${p.status}`);
        }
      });

      const startInput = {
        config: {
          providerId: this.providerId,
          modelId: this.modelId,
          ...(this.apiKey ? { apiKey: this.apiKey } : {}),
          ...(this.baseUrl ? { baseUrl: this.baseUrl } : {}),
          cwd: this.projectDir,
          mode: "act",
          enableTools: true,
          enableSpawnAgent: false,
          enableAgentTeams: false,
          yolo: true, // unattended run: auto-approve tool actions instead of waiting for a UI
          systemPrompt: SYSTEM_PROMPT,
        },
        prompt,
        interactive: false,
      };

      this._progress(`starting session (provider=${this.providerId} model=${this.modelId})`);
      const result = await withTimeout(cline.start(startInput), this.timeoutMs, "Cline run");

      const sessionId = result && result.sessionId;
      const text = (result && result.result && typeof result.result.text === "string" ? result.result.text : "").trim();
      return { ok: true, sessionId, summary: text || "(agent finished without a final message)" };
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      this._progress(`run failed: ${message}`);
      return { ok: false, error: message };
    } finally {
      if (unsubscribe) { try { unsubscribe(); } catch { /* ignore */ } }
      // dispose() shuts the runtime down and cleans up any active session.
      await cline.dispose().catch(() => {});
    }
  }
}

module.exports = { ClineRunner, SYSTEM_PROMPT };
