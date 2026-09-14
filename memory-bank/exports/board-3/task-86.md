# Task: Fix cross-board tag assignments on feature board cards (61-79) (id=86)

> Exported from Taskitty at `2026-09-14T13:41:22.134Z`.

- **State:** open
- **List:** Low Priority (id=9)
- **Added:** 2026-09-07T14:46:05.817Z
- **Tags:** Bug
- **Members:** @Rainer

## Description

Cards on the feature boards (5 MindMap, 6 Blog, 7 Docs, 8 Automation API, 9 Reports, 10 Outlook) — ids 61–79 — likely carry tag links to **Board 3's** tags instead of their own board's tags.

Mechanism: `add_tag_to_card` inserts into `card_tag` without validating the tag's board, but every read path (`load_board`, used by task detail and board loads) filters with `t.board_id = <card's board>` (src-tauri/src/query.rs). Cross-board links therefore exist in the DB yet are invisible in the desktop UI and the CLI `task` output.

Evidence: cards 80–85 on Board 4 were tagged this way during creation (tag ids 144/147 = Board 3's Feature/Improvement) and showed no tags at all until re-tagged with Board 4's own ids (122/123). `task 61` currently shows no tags or members line either, which matches the same mistake from earlier sessions.

Fix procedure:
1. For each card 61–79 run `task <id>` — a missing `tags:` line means suspect links (or genuinely untagged; check the session history / intended tag).
2. List the card's own board tags with `tags <board_id>`.
3. Remove wrong links (`untag-task <card> <wrong-tag-id>`) and assign the board-local equivalent (`tag-task <card> <local-tag-id>`); re-assign member Rainer (1) where it was intended but is missing.

Deferred audit with no planned work window, so no start/due dates are set on this card.

## Comments (1)

> **Rainer** — 2026-09-08T22:30:55.318Z
> human here: actually every board needs to have their own tags cause trello does it like that as well

