# Taskitty-Rust — October 2026: what moved forward

Every month, the board turns finished cards into a story. This October progress report is that story: what shipped across the board, the calendar, the workspaces, and the automation surface. It was generated straight from the workspace with Taskitty's Progress Reporter, then written up here as a post.

## A busier, more honest calendar

The calendar stopped faking months. Month cells now fill their real week count, and overflow opens in an overlay instead of hiding tasks. Day and Week grids gained a scrollable 24-hour schedule with a fixed time gutter, so tasks that carry an actual time sit at the right hour while date-only values stay in an all-day lane. Added, done, and released markers are positioned by hour, which makes "when did this land" readable at a glance.

## Boards that stay workable when they get large

Focused lists now fill the board width and switch to a responsive task-card grid, with grid-aware windowing so lazy spacers, tail previews, and jump targets match the K-column layout. A list's options menu offers **Focus this list** — render just that list, keep the others as a footer tab strip, and step back with **Show all lists**. There is a **+ New List** tile at the end of the columns that creates a placeholder, focuses the rename field, and selects its text without growing the board's height. Lists can be grouped by added date or done date with customizable presets, and the old horizontal-scroll bug (keeps scrolling after the mouse is released off-window) is fixed.

## Workspaces and their source of truth

The workspace surface got an overhaul: a registered local SQLite workspace is now explicitly the primary source, `online-workspaces` is named as legacy local storage, and shared-service operations are clearly optional. New workspaces default to version `0.1.0` with a settings window offering **Major / Feature / Patch** bumps that live in the database so they travel with copied or shared files. The automation settings now allow a different project directory per workspace, and stale desktop saves no longer overwrite MCP task updates — idle boards refresh after external MCP changes.

## Sharing and linking work

Tasks open from `localhost` and `taskitty://` deep links, and a new `#tk:view:<view>` reference renders a live link to a view such as Calendar. Progress reports, changelogs, and roadmaps gained an export option (txt / markdown / html / pdf), and large Progress Reports are now virtualized so off-screen task text and cover images unmount and only fetch while a row is visible.

## Safer by default

Security work landed on the companion and automation surface: the companion API and safe export writes are restricted, and companion pairing fails closed and is hardened. Deleting a recurring task now asks for an extra client-side confirmation.

## Smaller things that add up

- **@User mentions** in titles, descriptions, checklists, and comments turn into links with a Mentions tab in the profile.
- An **emoji chooser** pops up when you type `:` anywhere, backed by an e2e browser test that types `:`, selects a glyph, and confirms it is inserted.
- **Mind map** became a real canvas: draggable nodes, persisted positions and parent relationships, and functional zoom with a reset view.
- **Local Whisper transcription** now shows actionable progress and cancellation.
- **Blog Posts** can save username and/or password safely encrypted (persistent or session-only), and the saved posts endpoint is restored after restart so "Load saved" finds vault credentials.
- One contextual **Notes** navigation and the **Flow Chart** palette moved into the left sidebar; board descriptions got a textarea; and a consistent header style now matches Project Outlook and Milestones across views.
- When you send a task to an LLM and it starts working, Taskitty marks the tool **doing** itself, so the model does not have to.

## Where this leaves us

October was a month of consolidation: the board, calendar, workspaces, and sharing surfaces all got deeper and safer, and the automation and MCP handoff stopped fighting the desktop. The board remains the home of the work; these changes make it hold more of it without getting heavier.
