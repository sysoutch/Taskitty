// Interim placeholder UI for the Taskitty Tauri backend.
// Exercises the real IPC layer so the exe doubles as a smoke test until the
// Leptos frontend replaces this page (see tauri.conf.json `frontendDist`).

const out = document.getElementById("out");
const invoke = window.__TAURI__?.core?.invoke;

function show(value) {
  out.textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
}

async function run(fn) {
  try {
    show(await fn());
  } catch (e) {
    show(String(e));
  }
}

if (!invoke) {
  show("Tauri IPC is not available here. This page works inside the Taskitty app window, not in a plain browser.");
} else {
  document.getElementById("listBtn").addEventListener("click", () => run(() => invoke("list_boards")));
  document.getElementById("createBtn").addEventListener("click", () =>
    run(async () => ({
      createdBoardId: await invoke("create_board", { name: "Smoke test" }),
      boards: await invoke("list_boards"),
    }))
  );
  // Show the current board list as soon as the page loads.
  run(() => invoke("list_boards"));
}
