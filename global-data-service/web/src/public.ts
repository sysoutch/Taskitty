import type { PublicBoardGraph, PublicBoard, ServiceApi } from "./api";

function shell(body: string) {
  return `<main><a class="backstage" href="/web/?backstage=1">Backstage sign in →</a>${body}</main>`;
}

function status(task: PublicBoardGraph["lists"][number]["tasks"][number]) {
  if (task.done) return "Done";
  if (task.doing) return "Doing";
  if (task.on_hold) return "On hold";
  return task.due ? `Due ${task.due}` : "Open";
}

export async function renderPublicHome(root: HTMLElement, api: ServiceApi) {
  root.innerHTML = shell('<p class="eyebrow">PUBLIC BOARDS</p><h1>Taskitty</h1><p class="muted">Published boards from this server.</p><section id="boards" class="boards">Loading public boards…</section>');
  const boards = root.querySelector<HTMLElement>("#boards");
  if (!boards) return;
  try {
    const items: PublicBoard[] = await api.publicBoards();
    boards.replaceChildren(...items.map(item => {
      const card = document.createElement("a");
      card.className = "board";
      card.href = "/web/?board=" + encodeURIComponent(item.public_id);
      card.innerHTML = "<strong></strong><small></small>";
      card.querySelector("strong")!.textContent = item.name;
      card.querySelector("small")!.textContent = item.workspace_name;
      return card;
    }));
    if (!items.length) boards.textContent = "No boards have been published yet.";
  } catch {
    boards.textContent = "Public boards are temporarily unavailable.";
  }
}

export async function renderPublicBoard(root: HTMLElement, api: ServiceApi, id: string) {
  root.innerHTML = shell('<a class="backstage" href="/web/">← Public boards</a><p class="eyebrow">PUBLIC TASKITTY BOARD</p><h1 id="board-title">Loading…</h1><p id="board-description" class="muted"></p><section id="lists" class="lists"></section>');
  try {
    const board = await api.publicBoard(id);
    root.querySelector("#board-title")!.textContent = board.name;
    root.querySelector("#board-description")!.textContent = board.description || "";
    const lists = root.querySelector<HTMLElement>("#lists")!;
    lists.replaceChildren(...board.lists.map(list => {
      const column = document.createElement("section");
      column.className = "list";
      const heading = document.createElement("h2");
      heading.textContent = list.name;
      column.append(heading);
      for (const task of list.tasks) {
        const card = document.createElement("article");
        card.className = "task " + (task.done ? "done" : "");
        const title = document.createElement("strong"); title.textContent = task.name;
        const description = document.createElement("p"); description.textContent = task.description || "";
        const meta = document.createElement("small"); meta.textContent = status(task);
        card.append(title, description, meta); column.append(card);
      }
      return column;
    }));
  } catch {
    root.innerHTML = shell('<a class="backstage" href="/web/">← Public boards</a><h1>Board unavailable</h1><p class="muted">This board may have been unpublished or changed.</p>');
  }
}
