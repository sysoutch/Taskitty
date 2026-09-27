# Taskitty Matrix Bot

A small Node.js bot that watches a Matrix room for `[Taskitty]:` commands and
runs the referenced Taskitty task through the **Cline SDK** agent, reporting
progress back to the room.

Pattern follows [`matrix-comfyuibot-nodejs`](https://github.com/urage/matrix-comfyuibot-nodejs)
(`matrix-bot-sdk` + `.env` config), and reuses the operational ideas from the
old (removed) Cline SDK runner: PID lock, timeout handling, single-run guard.

## Commands

| Command | Effect |
| --- | --- |
| `[Taskitty]: do <taskId>` | Run that Taskitty task with the Cline agent in `CLINE_CWD` |
| `[Taskitty]: do <taskId> <note>` | Same, with an extra note appended to the prompt |
| `[Taskitty]: status` | What is currently running (if anything) |
| `[Taskitty]: help` | Usage summary |

Only `MATRIX_ALLOWED_SENDER` may issue commands. While one task runs, further
`do` commands are rejected until it finishes. On finish/failure the bot posts a
summary to the room and adds a comment on the Taskitty task.

## Setup

```bash
cd matrix-bot
npm install
cp .env.example .env   # then fill in MATRIX_* and CLINE_* values
node test/selftest.js  # sanity checks (no network needed)
node bot.js            # start the bot
```

Notes:

- `CLINE_CWD` is where the agent works; it defaults to the repository root
  (the parent of this folder). Relative paths resolve against `matrix-bot/`.
- The runner starts each task as a single Cline session with
  `interactive: false, yolo: true`, so tool actions are auto-approved —
  only point it at workspaces you trust.
- One run is bounded by `CLINE_AGENT_TIMEOUT_MS` (default 60 min). On timeout
  the SDK instance is disposed and the failure is reported to the room.
- The bot writes `bot.lock` (PID) while running; a second start exits instead
  of double-running, and stale locks are cleaned up automatically.

## Files

| File | Purpose |
| --- | --- |
| `bot.js` | Matrix client, command routing, run state, PID lock |
| `matrixConfig.js` | `.env` loading + defaults (same loader style as the ComfyUI bot) |
| `commandParser.js` | Pure `[Taskitty]: ...` parsing (unit-tested in selftest) |
| `taskittyClient.js` | Thin client for the Taskitty local API (boards/tasks/comments) |
| `clineRunner.js` | One-shot Cline SDK session per task (`ClineCore.create/start/dispose`) |
| `test/selftest.js` | Offline checks + optional live-API verification |

## Cline SDK usage (verified against @cline/core 0.0.86)

```js
const { ClineCore } = await import("@cline/sdk"); // ESM-only package
const cline = await ClineCore.create({ clientName: "taskitty-matrix-bot", backendMode: "local" });
const result = await cline.start({
  config: {
    providerId: "openai-compatible", modelId, apiKey, baseUrl,
    cwd, mode: "act", enableTools: true,
    enableSpawnAgent: false, enableAgentTeams: false, yolo: true,
    systemPrompt: "...",
  },
  prompt, interactive: false,
});
// start() resolves when the turn finishes; final text is result.result?.text
await cline.dispose();
```
