const fs = require("fs");
const path = require("path");

// Same hand-rolled .env loader as matrix-comfyuibot-nodejs: no extra dependency,
// real environment variables always win over values from the file.
function loadDotEnvFile() {
  const envPath = path.join(__dirname, ".env");
  if (!fs.existsSync(envPath)) return;

  const content = fs.readFileSync(envPath, "utf8");
  for (const rawLine of content.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;

    const eq = line.indexOf("=");
    if (eq <= 0) continue;

    const key = line.slice(0, eq).trim();
    let value = line.slice(eq + 1).trim();

    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
      value = value.slice(1, -1);
    }

    if (!(key in process.env)) {
      process.env[key] = value;
    }
  }
}

loadDotEnvFile();

function requireEnv(name) {
  const value = process.env[name];
  if (!value || !value.trim()) {
    throw new Error(`Missing required environment variable: ${name}`);
  }
  return value.trim();
}

function intEnv(name, fallback) {
  const raw = process.env[name];
  if (!raw || !raw.trim()) return fallback;
  const parsed = Number.parseInt(raw.trim(), 10);
  return Number.isNaN(parsed) ? fallback : parsed;
}

function expandEnv(value) {
  // Supports %APPDATA% style tokens used in taskitty.json (tokenFile).
  if (!value || !/%/.test(value)) return value;
  return value.replace(/%([A-Za-z_][A-Za-z0-9_]*)%/g, (_, name) => process.env[name] ?? `%${name}%`);
}

// --- Matrix ---------------------------------------------------------------
const homeserverUrl = process.env.MATRIX_HOMESERVER_URL || "https://matrix.urage.net";
const roomId = process.env.MATRIX_ROOM_ID || "";
const accessToken = requireEnv("MATRIX_ACCESS_TOKEN");
const allowedSender = process.env.MATRIX_ALLOWED_SENDER || "";
const commandPrefix = process.env.MATRIX_COMMAND_PREFIX || "Taskitty";
const allowSelfMessages = (process.env.MATRIX_ALLOW_SELF_MESSAGES || "").toLowerCase() === "true";
const botStorageFile = process.env.BOT_STORAGE_FILE || "bot-storage.json";
const resetSyncOnStart = (process.env.MATRIX_RESET_SYNC_ON_START || "").toLowerCase() === "true";

// --- Taskitty local API -----------------------------------------------------
// Defaults mirror the project's taskitty.json so a bare .env works on this machine.
const taskittyApiBaseUrl = process.env.TASKITTY_API_BASE_URL || "http://127.0.0.1:38473";
const taskittyTokenFile = expandEnv(
  process.env.TASKITTY_TOKEN_FILE || "%APPDATA%\\taskitty\\api-token"
);
// Optional explicit workspace (registered database path) sent in request bodies.
const taskittyWorkspace = process.env.TASKITTY_WORKSPACE || "";

// --- Cline SDK runner ---------------------------------------------------------
// The agent works inside TASKITTY_PROJECT_DIR (defaults to the repository root,
// i.e. the parent of this matrix-bot folder).
const projectDir = path.resolve(__dirname, process.env.CLINE_CWD || "..");
const clineProviderId = process.env.CLINE_PROVIDER_ID || "openai-compatible";
const clineModelId = process.env.CLINE_MODEL_ID || "";
const clineApiKey = process.env.CLINE_API_KEY || (clineProviderId === "openai" ? process.env.OPENAI_API_KEY : "");
const clineBaseUrl = process.env.CLINE_BASE_URL || "";
const maxTasksPerRun = intEnv("CLINE_AGENT_MAX_TASKS", 1); // the bot always runs exactly one task; kept for parity with the old runner
const workerTimeoutMs = intEnv("CLINE_AGENT_TIMEOUT_MS", 60 * 60 * 1000);

module.exports = {
  homeserverUrl,
  roomId,
  accessToken,
  allowedSender,
  commandPrefix,
  allowSelfMessages,
  botStorageFile,
  resetSyncOnStart,
  taskittyApiBaseUrl,
  taskittyTokenFile,
  taskittyWorkspace,
  projectDir,
  clineProviderId,
  clineModelId,
  clineApiKey,
  clineBaseUrl,
  maxTasksPerRun,
  workerTimeoutMs,
};
