// Parses "[Taskitty]: ..." commands from Matrix messages.
// Pure functions only so they can be unit-tested without a Matrix connection.

const TASK_COMMAND_RE = /^\s*do\s+(\d{1,9})(?:\s+(.*))?$/i;
const STATUS_COMMAND_RE = /^\s*(status|state)\b/i;
const HELP_COMMAND_RE = /^\s*(?:help\b|\?\s*$)/i;

/**
 * Parse a raw Matrix message body into a command object.
 *
 * @param {string} body Raw message text (already stripped of the prefix).
 * @returns {{type: "task", taskId: number, note?: string}|{type:"status"}|{type:"help"}|null}
 */
function parseCommand(body) {
  if (!body || typeof body !== "string") return null;

  const taskMatch = TASK_COMMAND_RE.exec(body);
  if (taskMatch) {
    const taskId = Number.parseInt(taskMatch[1], 10);
    const note = (taskMatch[2] || "").trim();
    return { type: "task", taskId, ...(note ? { note } : {}) };
  }

  if (STATUS_COMMAND_RE.test(body)) return { type: "status" };
  if (HELP_COMMAND_RE.test(body)) return { type: "help" };
  return null;
}

/**
 * Strip the "[Taskitty]:" prefix from a message body, case-insensitive.
 * Returns the remainder (possibly empty) or null when no prefix is present.
 */
function stripPrefix(body, prefix = "Taskitty") {
  if (!body || typeof body !== "string") return null;
  const re = new RegExp(`^\\s*\\[${prefix}\\]\\s*:`, "i");
  const match = re.exec(body);
  if (!match) return null;
  return body.slice(match[0].length).trim();
}

/**
 * Full pipeline: strip prefix, then parse. Returns {command, remainder} or null.
 */
function extractCommand(body, prefix = "Taskitty") {
  const remainder = stripPrefix(body, prefix);
  if (remainder === null) return null;
  const command = parseCommand(remainder);
  // Unknown text after a valid prefix is still worth acknowledging.
  return { command, remainder };
}

module.exports = { parseCommand, stripPrefix, extractCommand };
