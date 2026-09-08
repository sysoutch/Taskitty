# Board: General (id=3)

> Exported from Taskitty at `2026-09-07T22:47:39.331Z` (no filters applied)

## List: Done (id=12) — board 'General' (id=3)

- [x] **Move AGENTS.md session rules into the Taskitty skill and introduce finishing comments** (id=13) — tags: Docs
- [x] **Add Unity-compatible default tag presets to boards** (id=5) — tags: Feature
- [x] **some lists dont show scrollbar, i guess it happens when task arent loaded yet. other lists are fine. also check my last prompts i gave u about tasks then do it for lists too, the lazy load/unload things when out of view and keep lists same height and show empty tasks and so on** (id=3) — tags: Bug
- [x] **i also need presets for default lists, we have that also in our unity version, so u can chec there if needed. there should be a button to import presets in the empty board, and when a list is added remove that. also extend the settings with tabs so we can add more settings there later** (id=2) — tags: Feature
- [x] **Add an example task** (id=4) — tags: Demo
  > Completion note: asdf
- [x] **Add intro-post preset Markdown that the Blog studio reads and loads as an example blog post** (id=10) — tags: Feature
- [x] **Fix completion-note overlay not appearing when marking tasks done from board cards** (id=11) — tags: Bug
- [x] **Mark completion notes in board cards, editor activity, and comments surfaces** (id=12) — tags: Feature
  > Completion note: **Outcome:** Completion-note comments are now visually marked as such in all three surfaces — board cards, the editor's Activity section, and the comments surface. A shared convention decides which comment is "the" completion note (latest comment at/after done_datetime), exactly mirroring Progress Report's done-message query, so UI highlights always match what reports use. No schema change: no new column, Unity DB format untouched.
 
 - Board card: green-tinted "Completion note" line under the t…
- [x] **Include the board id in generated taskitty.json project configs** (id=14) — tags: Docs
  > Completion note: Generated taskitty.json configs now carry the project's default documentation board. write_project_config accepts optional boardId/boardName and writes them alongside databasePath; Workspaces → Link this project gained a Default board selector (defaults to the first available board, empty workspaces get no field) that is threaded through the confirm dialog into the config. This repo's taskitty.json now pins board 3 ("Taskitty-Rust"), and its howToUse plus SKILL.md/README tell scripts to use that…
- [x] **Default board-scoped launcher commands to the project's boardId** (id=15) — tags: Automation API
  > Completion note: Board-scoped launcher commands now default to the project's boardId. scripts/taskitty/taskitty-launcher.cjs: tags, create-tag and board accept an omitted <board_id>, which resolves to ./taskitty.json "boardId" - but only when that same config selected the workspace (an explicit --workspace override never inherits a board id, since ids are per-workspace); an explicit numeric arg always wins and create-tag keeps both forms (<id> "name" [color] / "name" [color]). taskitty.ps1 mirrors this for its b…
- [x] **Capture and improve non-board views** (id=16) — doing · tags: UI review
- [x] **Unify non-board Taskitty visual language** (id=27) — tags: UI review
- [x] **Deepen refined Taskitty view layouts** (id=28) — tags: UI review
- [x] **Elevate Calendar and Project Outlook** (id=29) — tags: UI review
- [x] **Review refined Calendar planning view** (id=30) — tags: UI review
- [x] **Review refined Project Outlook forecast** (id=31) — tags: UI review
- [x] **Deepen secondary view polish** (id=32) — tags: UI review
- [x] **Elevate workspace and notes surfaces** (id=33) — tags: UI review
- [x] **Match Calendar and Outlook reference compositions** (id=34) — tags: UI review
- [x] **Redesign Preferences workspace** (id=35) — tags: UI review
- [x] **Build connected Mind Map canvas** (id=36) — tags: UI review
- [x] **Turn Milestones into a delivery dashboard** (id=37) — tags: UI review
- [x] **Create a workspace directory dashboard** (id=38) — tags: UI review
- [x] **Refine Flowchart workflow canvas** (id=39) — tags: UI review
- [x] **Replace Board Flow with standalone Flow Chart editor** (id=40) — tags: UI review
- [x] **Generate and save taskitty.json through the local API** (id=43) — tags: Automation API.agents
- [x] **Ship CLI client with final build so skill works without the repo** (id=44) — tags: Automation API
  > Completion note: **Correction to the finishing comment above:** SKILL.md is no longer copied into `target/release/` — `.ai/skills` ships as its own repository that users download separately, so bundling it was wrong. `scripts/copy-cli-to-release.js` now copies only the four CLI clients (`taskitty-launcher.cjs`, `taskitty.ps1`, `taskitty.bat`, `taskitty.sh`). SKILL.md itself was also stripped of every reference to the taskitty-rust repository (npm-alias mentions removed, dev-only build/test/screenshot appendix dr…
- [x] **SKILL.md: add names-with-ids reporting rule; fix start/stop action names** (id=45) — tags: Docs · @Rainer
- [x] **API/CLI member support; require tags and members on every task at creation** (id=46) — tags: Docs, Automation API · @Rainer
- [x] **Umbrella: profile identity, board-member assignment and author fields** (id=47) — tags: Feature, Automation API · @Rainer
  > Completion note: **Split:** Per the new SKILL.md rule (one card per piece of work), this umbrella is now split into per-feature cards — #52 Profile identity, #53 Board member assignment settings, #54 taskitty.json author fields (all done); follow-ups recorded as open cards: #55 Live UI verification (Normal Priority) and #56 Desktop task author attribution (Ideas + Nice to have). This umbrella is kept for history.
- [x] **SKILL.md: one or more tasks per prompt + follow-up task cards** (id=51) — tags: Docs · @Rainer
- [x] **Profile identity: workspace display name/avatar overlay** (id=52) — tags: Feature · @Rainer
- [x] **Board member assignment settings (tabbed Board Settings)** (id=53) — tags: Feature, Automation API · @Rainer
- [x] **Optional author fields in taskitty.json with CLI attribution** (id=54) — tags: Feature, Automation API · @Rainer
- [x] **visual markdown and html support for task titles and descriptions in task card and "edit task" also for links like <a href="https://urage.net/" target="_blank">https://urage.net/</a>** (id=59) — doing · start 2026-09-06 · tags: Feature · @Rainer
- [x] **Export board/list/task as Markdown with GUI filters (board view, API, CLI)** (id=92) — doing · start 2026-09-07 · due 2026-09-08 · tags: Feature, Automation API
  > Completion note: **Follow-up (UI):** Board export options moved out of the standalone "Export" popover into the shared board context menu ("…" → Export section): "Export markdown" (native full-graph render honouring the active filter), "Export text", and "Export HTML". Removed the `.board-export` details element and its CSS; added close-on-click to the board menu for consistency with the list/card menus. Verified in a real browser via Playwright: all three items present under the Export section label, downloads …
- [x] **Memory-bank workflow: read exported board markdown before starting work; update SKILL.md** (id=93) — doing · start 2026-09-07 · due 2026-09-08 · tags: Docs
- [x] **in sidebar, when board isnt hovered, it should cut at the end of the div** (id=87) — doing · tags: Bug · @Rainer
  > Completion note: Fixed — idle board rows no longer reserve space for the hidden action buttons.
 
 Change: `.board-row:not(:hover):not(.selected) .icon-btn { display: none }` in `frontend/style/scss/components/_controls.scss`. The rename/delete/settings buttons are now fully out of the layout while a row is neither hovered nor selected, so `.row-name` (flex:1 + ellipsis) extends to the actual edge of the row and only truncates there. On hover — or while selected — the buttons reappear and the name truncates earl…
- [x] **add new taskitty theme with yellow-ish colors. references: - artifacts\ui-review\calendar_taskitty_theme.png - artifacts\ui-review\board_taskitty_theme.png** (id=94) — doing
- [x] **Make Honey theme hardcoded dark chips orange-ish** (id=95) — doing · start 2026-09-07 · due 2026-09-08 · tags: UI review, Improvement

## List: Doing (id=6) — board 'General' (id=3)

- [ ] **options to move task to a list of another board. when dragging task over board in sidebar, show an overlay menu that displays the lists of that board so we can move the task to that list easily** (id=60) — doing · tags: Feature · @Rainer
- [ ] **extend "finishing comment" feature** (id=57) — doing · start 2026-09-08 · due 2026-09-16 · tags: Improvement · @Rainer
- [ ] **check if tasks added through the api properly sets the added datetime** (id=88)

## List: High Priority (id=7) — board 'General' (id=3)

- [ ] **Audit and complete Taskitty tag, checklist, comment, todo, and milestone CRUD** (id=7) — start 2026-09-07 · due 2026-09-14 · tags: Automation API · @Rainer
- [ ] **Fix report scrolling and add lazy report cover images** (id=9) — start 2026-09-07 · due 2026-09-11 · tags: Bug · @Rainer
- [ ] **Fix shared context menus and compact export actions across Taskitty** (id=6) — start 2026-09-07 · due 2026-09-14 · tags: Bug
- [ ] **Option to Import Default Milestones from frontend\res\templates\milestones** (id=50) — start 2026-09-08 · due 2026-09-15 · tags: Feature · @Rainer
- [ ] **ctrl+v to add image from clipboard to edit task for attachment/cover** (id=89)

## List: Normal Priority (id=8) — board 'General' (id=3)

- [ ] **Improve Calendar view** (id=17) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Milestones view** (id=18) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Mind map view** (id=19) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Flowchart view** (id=20) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Progress report view** (id=21) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Project Outlook view** (id=22) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Notes view** (id=23) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Blog posts view** (id=24) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Workspaces view** (id=25) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Improve Settings view** (id=26) — start 2026-09-07 · due 2026-09-30 · tags: UI review · @Rainer
- [ ] **Add API taskitty.json generation** (id=42) — start 2026-09-07 · due 2026-09-18 · tags: Docs · @Rainer
- [ ] **Live UI verification: Profile overlay + Board Settings tabs** (id=55) — start 2026-09-06 · due 2026-09-07 · tags: UI review · @Rainer

## List: Low Priority (id=9) — board 'General' (id=3)

- [ ] **Fix cross-board tag assignments on feature board cards (61-79)** (id=86) — tags: Bug · @Rainer

## List: Ideas + Nice to have (id=10) — board 'General' (id=3)

- [ ] **Attribute desktop-created tasks to profiled member (author_id)** (id=56) — start 2026-09-14 · due 2026-09-21 · tags: Feature · @Rainer

## List: On Hold (id=11) — board 'General' (id=3)

_No cards match the current filter (0 card(s) in this list)._

