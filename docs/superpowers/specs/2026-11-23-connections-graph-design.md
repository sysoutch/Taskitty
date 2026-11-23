# Connections graph view — design

_2026-11-23 · Taskitty task #341 · status: awaiting approval_

## Intent

Taskitty already holds many hidden links between work items: `#tk:task:<id>` references in descriptions and
comments, tags, milestones, assignees, boards. Nothing shows them. The Mind Map and Flow Chart are drawn by hand.

**Connections** is a new left-rail view that Taskitty builds from the workspace data, so the user sees how work
hangs together without drawing anything: which tasks reference each other, what blocks what, what belongs to a
milestone, who is on what. The same graph exports as a Graphify-compatible `graph.json`, so Graphify and AI
agents can query a Taskitty workspace with Graphify's tools.

Rainer had no strong prior goal ("idk"); he picked this proposal from three options (own view + export, Graphify
code bridge first, charts only).

## Goals

1. Auto-built graph of one workspace: nodes for tasks, tags, milestones, members, boards.
2. Edges from data that already exists (`#tk:task` refs, tags, milestones, members, board membership) plus new
   explicit task links: **blocks**, **related**, **parent**, **follow-up**.
3. Edit task links in the task editor; agents can set them through MCP and CLI.
4. Interactive canvas: pan, zoom, drag nodes, hover to highlight neighbours, click a task to open it.
5. Filters: board, tag, date range, node types, hide done.
6. Export the graph as Graphify `graph.json` through API, CLI and a new MCP tool.
7. Works in desktop (Tauri), browser mode (`server/`) and on PostgreSQL workspaces.

## Non-goals

- Graphify import / code-to-task bridge (possible later step).
- Charts or statistics (burndown, throughput).
- A cross-workspace graph (later; one workspace at a time now).
- Android support in this pass.
- `taskitty-server` / hosted web client support for links (links in online snapshots travel with the file and
  are read by desktop; the server ignores them).
- Saving hand-placed node positions (layout is computed each time; dragging is temporary).

## Anti-goals (fails even if it "works")

- A hairball: hundreds of overlapping nodes and lines with no way to narrow down. Filters and sensible defaults are
  required, not optional.
- Slow: freezing the UI on a big workspace. Layout must be bounded.
- A second, divergent `#tk:` parser that disagrees with the renderer.
- An export Graphify rejects or misreads.

## Constraints (from the codebase)

- Views: `MainView` enum (`frontend/src/app.rs:52`), routing match (`app.rs:1148`), rail buttons
  (`frontend/src/app/chrome.rs:59`), view keys (`app/dom.rs:302`), `#tk:view:` resolution
  (`frontend/src/markdown.rs:156`, test `:1463`), reference picker (`reference_picker.rs:184`). A new view must be
  registered in **all** of them.
- Schema: single `SCHEMA` constant (`src-tauri/src/schema.rs`), run on every SQLite open. PostgreSQL creates the
  schema only when `board` is missing (`db.rs:53`), and tables are copied in `COPY_ORDER`
  (`pg_workspace.rs:20`). A new table needs both handled.
- `#tk:` parsing lives only in the frontend (`find_tk_ref`, `markdown.rs:573`, private). No backend parser exists.
- Reflection follow-ups are plain new tasks titled `Follow-up: …` with **no stored link** to the source task
  (API `api.rs:988`, desktop `app/reflections.rs:84`, CLI `taskitty-launcher.cjs:1163`).
- IPC pattern: query/mutate fn → `#[tauri::command]` in `lib.rs` + `generate_handler!` → frontend wrapper in
  `frontend/src/ipc/` with `is_tauri()` browser fallback → route in `server/src/main.rs`.
- API/CLI/MCP pattern: route in `task_router()` (`api.rs:2254`) → launcher `case` → MCP `tools` entry + `call()`
  case in `taskitty-mcp-server.mjs`. The global `%USERPROFILE%\.agents\skills\taskitty` copy and the suite mirror
  must stay in sync.
- Graphify `graph.json` (from Graphify source `export.py`, `validate.py`, `serve.py`): NetworkX node-link with
  `"links"` (not `"edges"`); node fields `id`, `label`, `file_type` ∈ {`code`,`document`,`paper`,`image`},
  `source_file`, optional `community` (int), `source_location`; edge fields `source`, `target`, `relation` (free
  string), `confidence` ∈ {`EXTRACTED`,`INFERRED`,`AMBIGUOUS`}, `source_file`, optional `confidence_score`. Top
  level also `"hyperedges": []`. HTML export refuses > 5000 nodes.
- Project UI rules: icons on texts and sections, modern styled controls, existing `ed-card` editor pattern.

## Approaches considered

| Approach | Trade-off | Picked |
|---|---|---|
| **Own Connections view + Graphify export** | Useful inside Taskitty on its own; export is one extra serializer over the same graph. | ✅ Rainer's choice |
| Graphify code bridge first | Strong for agents, but only pays off after running Graphify on a repo. | Later step |
| Charts only | Easy, but statistics, not connections. | Separate idea |

Within the chosen approach:
- **Graph built in the backend (Rust, `src-tauri`)**, not the frontend: one code path serves the view, the API,
  the CLI, MCP and the export; the frontend never needs every comment of every task. ✅
- **Tags, milestones, members, boards as hub nodes** instead of pairwise "shares a tag" edges: N tasks with one tag
  cost N edges, not N². ✅

## Design

### 1. Data: task links

New table, added to `SCHEMA`, to `COPY_ORDER`, and created on existing PostgreSQL workspaces by an idempotent
`CREATE TABLE IF NOT EXISTS` step that runs even when `board` exists:

```sql
CREATE TABLE IF NOT EXISTS card_link (
  id INTEGER PRIMARY KEY,
  from_card_id INTEGER NOT NULL REFERENCES card(id) ON DELETE CASCADE,
  to_card_id   INTEGER NOT NULL REFERENCES card(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,            -- 'blocks' | 'related' | 'parent' | 'follow_up'
  added_datetime TEXT,
  UNIQUE(from_card_id, to_card_id, kind)
);
```

Meaning: `A blocks B`, `A parent of B`, `A follow_up of B` (A was created from B's reflection), `A related B`
(stored once, shown both ways). Self-links are refused. Kinds are a Rust enum in `model/` (`TaskLinkKind`), stored
as the lowercase string.

Reflection follow-ups (API, desktop, CLI paths) now also write a `follow_up` link to the source task from
**every** task a reflection creates: the optional `Follow-up: …` card and each Todos-line task. Old follow-ups
stay unlinked (only a title prefix exists; guessing is out). _(Builder-check call: all reflection-created tasks.)_

**Integrity rules** (enforced in one backend function used by IPC, browser route, API, CLI and MCP; each refusal
returns a plain error message) _(builder-check call)_:
- no self-links; target task must exist in the same workspace;
- `parent`: a task has at most one parent; no cycles (walk up before insert);
- `blocks`: no cycles (A blocks B blocks A is refused);
- `related` is symmetric: stored with `from_card_id < to_card_id`, so A–B and B–A are the same row;
- `follow_up`: written only by the reflection paths, but can be removed like any link.

**Moves across workspaces** (`xworkspace.rs` `copy_board_into` / `copy_list_into` / task copy): links whose
both ends are in the moved set are remapped to the new ids; links reaching outside the set are dropped (like
milestones today), and the move result reports how many were dropped. _(Builder-check call.)_

**Dangling links:** `taskitty-server` edits online snapshots itself and may delete cards without SQLite cascades.
Server-side link support and its hosted web client are **out of scope**; instead every reader (graph builder,
Links card, link list API) joins against `card` and ignores rows whose ends no longer exist, and
`AppDb::open` deletes such orphan rows once on open. _(Builder-check call.)_

### 2. Shared reference parser

Move `find_tk_ref` / `TkToken` from `frontend/src/markdown.rs` into the `model` crate (`model/src/tk_ref.rs`),
public, with its existing tests. The frontend re-uses it unchanged; the backend gets `task_refs(text) -> Vec<i64>`
built on it. One parser, two users.

### 3. Graph builder (backend)

`src-tauri/src/graph.rs`, model types in `model/src/graph.rs`:

```rust
ConnectionGraph { nodes: Vec<GraphNode>, edges: Vec<GraphEdge>, truncated: bool }
GraphNode { key: String /* "task:12", "tag:5", … */, kind: NodeKind, label, board_id, state, due, color }
GraphEdge { from: String, to: String, kind: EdgeKind /* Ref, Blocks, Related, Parent, FollowUp, Tag, Milestone, Member, Board */ }
GraphFilter { board_ids, tag_ids, from, to, node_kinds, hide_done, max_nodes }
```

One pass per query (lists → cards → card_tag/card_member/card_milestone → card_link → descriptions + comments
scanned with the shared parser). References to tasks outside the filter are dropped; duplicate edges merged.
`max_nodes` default 400 (named constant); when exceeded, keep the most-connected tasks and set `truncated`.

Exposed as:
- Tauri command `load_connection_graph(filter)` + browser route `POST /browser-api/graph`.
- Task-link commands: `list_task_links(card_id)`, `add_task_link(from, to, kind)`, `remove_task_link(id)`, with
  browser routes.
- API `POST /v1/graph` (body: workspace + filter, `format`: `taskitty` | `graphify`), `GET/POST/DELETE
  /v1/tasks/{id}/links`.

### 4. Graphify export

Serializer `graph_to_graphify(&ConnectionGraph) -> serde_json::Value`:

- Top level: `directed: true`, `multigraph: false`, `graph: { "generator": "taskitty", "taskitty_version": … }`,
  `nodes`, `links`, `hyperedges: []`.
- Node: `id` = key (`task:12`), `label` = `#12 Title` / tag name / …, `file_type: "document"` (Graphify's only
  fitting type), `source_file: "taskitty://<kind>/<id>"`, `community` = board id (int), plus extra fields
  `taskitty_kind`, `state`, `due`, `board`.
- Edge: `relation` = `references` | `blocks` | `related_to` | `parent_of` | `follow_up_of` | `tagged` |
  `in_milestone` | `assigned_to` | `on_board`; `confidence: "EXTRACTED"` for everything (all of it is read from
  stored data, nothing guessed), `confidence_score: 1.0`, `source_file` = the task's `taskitty://task/<id>`.
- Export caps at 5000 nodes (Graphify HTML limit) and says so when truncated.

Surface: launcher `graph-export [--board id,…] [--tags …] [--out path]` (default `graphify-out/graph.json` in
the project), MCP tools `taskitty_export_graph` (writes the file, returns path + counts) and
`taskitty_link_tasks` / `taskitty_unlink_tasks` / `taskitty_list_task_links`. Both MCP copies updated; SKILL.md
gets a short "Task links and graph" section.

### 5. Connections view (frontend)

`frontend/src/connections.rs` + `frontend/src/connections/{layout,canvas,filters}.rs`.

- **Rail:** "Connections" button with lucide `Waypoints` (or `Share2`) icon, registered in every place listed in
  Constraints; `#tk:view:connections` works.
- **Layout (`layout.rs`, pure, unit-tested):** deterministic force-directed layout (seeded initial positions per
  board cluster, fixed iteration cap, Barnes-Hut not needed under the 400-node cap). Runs once per graph load.
- **Canvas (`canvas.rs`):** SVG edges + HTML node chips in a transformed layer, like the Mind Map. Pure pan/zoom
  helpers (`next_zoom`, `clamp_zoom`, `pan_for_zoom`, wheel maths) move from `mindmap.rs` into a shared
  `frontend/src/canvas_math.rs` that both views use (Mind Map behaviour unchanged, its tests keep passing).
- **Nodes:** tasks as rounded cards (`#id` + title, state colour: todo / doing / on hold / done dimmed), tags as
  pills in their tag colour, milestones as diamonds, members as avatar circles, boards as larger labels. Each with
  its lucide icon.
- **Edges:** styled per kind — `blocks` red arrow, `parent` thick, `follow_up` dashed arrow, `references` thin
  arrow, `related` plain, hub edges (tag/milestone/member/board) faint. Legend in a corner card.
- **Interaction:** hover highlights the node and its neighbours (others fade); click a task → `navigate_tk_ref(m,
  TkRef::Task(id))`; click a hub → filter to it; drag moves a node for the session; Fit, zoom in/out buttons;
  search box focuses a node.
- **Filters (header toolbar, `filters.rs`):** board multi-select (default: current board), tag multi-select, date
  range (task added / due within), node-kind toggles (tasks always on), "Hide done" (default on). Filter choice is
  remembered per workspace in localStorage like Mind Map folds.
- **Empty / truncated states:** friendly message with icon; truncated banner "Showing the 400 most connected
  tasks — narrow the filter".

### 6. Task editor "Links" card

New `ed-card` after Activity (`editor.rs:353`), module `frontend/src/editor/links.rs`: lists the task's links
grouped by kind (incoming shown with reversed wording: "blocked by #12"), each with remove button; "Add link"
row with a kind select and the existing reference picker for the target task. Clicking a linked task opens it.
Also lists read-only "Mentioned in / mentions" from `#tk:task` refs.

### 7. Tests and verification

- Model: parser moved with its tests; `TaskLinkKind` round-trip; layout determinism and bounds.
- Backend: graph builder on a temp SQLite (refs from description + comments, links, hubs, filters, cap,
  dangling refs dropped); Graphify serializer passes a port of Graphify's `validate.py` rules in a Rust test;
  follow-up reflection writes links for the Follow-up card and every Todos task; link CRUD incl. self-link,
  second-parent, parent/blocks cycle refusal, `related` symmetry, cascade on delete, orphan cleanup on open,
  remap/drop on cross-workspace board and list moves.
- Frontend: `cargo test -p taskitty-frontend` (Mind Map tests unchanged), wasm check.
- E2E: new `scripts/e2e-connections.js` (Playwright, browser mode): open view via rail, check nodes render, hover
  highlight, filter, click opens editor, add/remove link in editor; screenshots light + dark.
- Desktop: release build smoke via `scripts/e2e-desktop.js` path + manual screenshots.
- Export: run `graph-export` on this workspace; if Graphify is installed locally, `graphify query` /
  `graphify export html --graph` on the file; otherwise say plainly it was only checked against the ported rules.
- MCP: call the new tools against this workspace.

## Left to the builder

- Exact colours/sizes within the existing theme tokens; exact lucide icon names available in `lucide_leptos`.
- Force-layout constants (named), as long as the 400-node graph lays out in well under a second in release wasm.
- Splitting of `graph.rs` into submodules if it grows.
