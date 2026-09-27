// Thin client for the Taskitty local API (same surface the bundled CLI uses).
// Auth: Bearer token read from a file on disk (%APPDATA%\taskitty\api-token by default).
//
// Verified against src-tauri/src/api.rs and the model/ structs:
//   - Base path is /v1 (there is no /api prefix).
//   - Every task endpoint is POST with a JSON body { workspace? } — reads included.
//     Only GET /v1/health takes no body, but it still requires the Bearer token.
//   - POST /v1/boards             -> bare array of board summaries (lists empty)
//   - POST /v1/boards/{id}        -> full board object with .lists[]
//   - POST /v1/lists/{id}/tasks   -> list object; tasks under .tasks[]
//   - POST /v1/tasks/{id}         -> { id, board_id, list_name, task: {...full...} }
//   - POST /v1/tasks/{id}/comments-> created comment ({ id })
// Task objects carry their title in `name` (see model/src/task.rs).

const fs = require("fs");

class TaskittyClient {
  /**
   * @param {{apiBaseUrl?: string, tokenFile?: string, workspace?: string}} opts
   */
  constructor({ apiBaseUrl = "http://127.0.0.1:38473", tokenFile = "", workspace = "" } = {}) {
    this.apiBaseUrl = apiBaseUrl.replace(/\/+$/, "");
    this.tokenFile = tokenFile;
    this.workspace = workspace || "";
  }

  _token() {
    if (!this.tokenFile) return null;
    try {
      const raw = fs.readFileSync(this.tokenFile, "utf8").trim();
      return raw || null;
    } catch {
      return null;
    }
  }

  /**
   * Perform one API request. `pathName` is relative to /v1 (e.g. "/boards/3").
   * Reads are POSTs with a JSON body (the server's WorkspaceRequest); only the
   * health check is a GET without a body. The optional workspace goes in the
   * body, not the query string.
   */
  async _request(method, pathName, body) {
    const url = `${this.apiBaseUrl}/v1${pathName}`;
    const headers = { accept: "application/json" };
    const token = this._token();
    if (token) headers.authorization = `Bearer ${token}`;

    let payload;
    if (method !== "GET") {
      headers["content-type"] = "application/json";
      const reqBody = Object.assign({}, body || {});
      if (this.workspace) reqBody.workspace = this.workspace;
      payload = JSON.stringify(reqBody);
    }

    let res;
    try {
      res = await fetch(url, { method, headers, body: payload });
    } catch (err) {
      throw new Error(`Taskitty API unreachable at ${url}: ${err.message}`);
    }
    const text = await res.text();
    let data;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      data = text;
    }
    if (!res.ok) {
      const detail =
        (data && typeof data === "object" && (data.message || data.error)) ||
        (typeof data === "string" && data ? data.slice(0, 300) : `HTTP ${res.status}`);
      throw new Error(`Taskitty API ${method} /v1${pathName} failed: ${detail}`);
    }
    return data;
  }

  /** GET /v1/health -> { ok: true, service }. Requires the Bearer token. */
  async health() {
    const data = await this._request("GET", "/health");
    if (!data || data.ok !== true) {
      throw new Error(`Taskitty API health check failed: ${JSON.stringify(data)}`);
    }
    return data;
  }

  /** POST /v1/boards -> array of board summaries (lists are empty in this view). */
  async listBoards() {
    const data = await this._request("POST", "/boards");
    return Array.isArray(data) ? data : [];
  }

  /** POST /v1/boards/{id} -> full board object with .lists[]. */
  async getBoard(boardId) {
    return this._request("POST", `/boards/${boardId}`);
  }

  /** POST /v1/lists/{id}/tasks -> the list's tasks (Task[]). */
  async listTasks(listId) {
    const data = await this._request("POST", `/lists/${listId}/tasks`);
    return data && Array.isArray(data.tasks) ? data.tasks : [];
  }

  /** POST /v1/tasks/{id} -> { id, board_id, list_name, task: {...full Task...} }. */
  async getTask(taskId) {
    return this._request("POST", `/tasks/${taskId}`);
  }

  /** POST /v1/tasks/{id}/comments -> the created comment. */
  async addComment(taskId, message) {
    return this._request("POST", `/tasks/${taskId}/comments`, { message });
  }

  /**
   * Find a task by id across all boards/lists.
   * @returns {{task: object, boardId: number, listId: number, listName: string}}
   */
  async findTask(taskId) {
    const want = Number(taskId);
    const boards = await this.listBoards();
    for (const board of boards) {
      let lists = Array.isArray(board.lists) ? board.lists : [];
      if (!lists.length) {
        // Board summaries omit lists; fetch the full board graph.
        try {
          const full = await this.getBoard(board.id);
          lists = full && Array.isArray(full.lists) ? full.lists : [];
        } catch {
          continue;
        }
      }
      for (const list of lists) {
        let tasks = [];
        try {
          tasks = await this.listTasks(list.id);
        } catch {
          continue;
        }
        const task = tasks.find((t) => t && Number(t.id) === want);
        if (task) return { task, boardId: board.id, listId: list.id, listName: list.name };
      }
    }
    // Last resort: the detail endpoint works even when listing missed the task.
    try {
      const data = await this.getTask(taskId);
      if (data && data.task) {
        return {
          task: data.task,
          boardId: typeof data.board_id === "number" ? data.board_id : null,
          listId: typeof data.task.list_id === "number" ? data.task.list_id : null,
          listName: typeof data.list_name === "string" ? data.list_name : "",
        };
      }
    } catch {
      /* fall through to the not-found error */
    }
    throw new Error(`Task ${taskId} not found on any board`);
  }

  /**
   * Build the prompt handed to the Cline agent for a Taskitty task.
   * The API's title field is `name`; `title` is accepted as a fallback.
   */
  static buildPrompt(task) {
    const name = (task && (task.name || task.title)) || "(untitled)";
    const lines = [
      `Work on Taskitty task #${task.id}: "${name}".`,
      "",
      "Task details:",
      task.description ? String(task.description).trim() : "(no description)",
      "",
      "When you are done, summarize what you changed. Do not commit or push.",
    ];
    return lines.join("\n");
  }
}

module.exports = { TaskittyClient };
