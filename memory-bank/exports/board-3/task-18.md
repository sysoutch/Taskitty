# Task: Improve Milestones view (id=18)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-02T23:36:47.047Z
- **Start:** 2026-09-07T08:00:00.000Z
- **Due:** 2026-09-30T17:00:00.000Z
- **Tags:** UI review, human-verified:works
- **Members:** @Rainer

## Description

_No description._

## Comments (2)

> **unknown** — 2026-09-02T23:37:11.191Z
> Generated redesign reference attached. Implemented direction: stronger headers, grouped surfaces, consistent empty states, and clearer primary actions while preserving each existing workflow.

> **Rainer** — 2026-09-10T09:19:06.413Z
> **Milestones "delivery health" batch implemented + verified (2026-09-10):**
> 
> Outcome:
> - All name entry / destructive confirmation in the Milestones area now happens in in-app modals (`MsDialog` enum + shared rename/confirm/template-picker views on a `.modal-backdrop`) — no native prompt/confirm remains in `milestones.rs`. Rename dialogs prefill the current name; Enter or Save commits.
> - Default-template import: 12 embedded templates (`frontend/res/templates/milestones/*.json`, `include_str!`), picker modal lists them with category counts, and the backend imports a template transactionally (`mutate::import_milestones`, new Tauri command + IPC wrapper).
> - Overdue affordances: rows past their due date get `.ms-row.overdue` + amber due badge; the Release overview panel now shows live PHASES / CARD LINKS / OVERDUE totals with a warn state and a "N milestone(s) past due" next-step note.
> - Auto-complete: when every linked card is done but the milestone isn't, a green one-click mark-done button appears in the row actions (verified 1/1 → done).
> 
> Relevant files: `frontend/src/milestones.rs` (dialogs, overdue state, auto-complete), `model/src/milestone.rs` (`TemplateMilestone`/`TemplateCategory` now Serialize for IPC), `src-tauri/src/mutate.rs` + `lib.rs` (transactional import command), `frontend/src/ipc.rs`, `frontend/style/scss/views/_visual-polish.scss` (`.ms-dialog*`, `.ms-template-row`, overdue/warn styles).
> 
> Verification: `cargo check --workspace` + wasm target clean; full release build (`npm run build`) OK. Live CDP E2E on the release exe (`.tmp_pw/verify-milestones.cjs`): 18/18 passed — template import created 4 categories/12 milestones, rename prefill+Enter commit, in-app delete confirms, overdue row/badge + OVERDUE=1 warn after a past due date was set via IPC, auto-complete button appeared at 1/1 and marked the milestone done, cleanup restored baseline state, and zero native prompt/confirm/alert calls were recorded. Screenshots: `.tmp_pw/shots/ms-0*.png`.

