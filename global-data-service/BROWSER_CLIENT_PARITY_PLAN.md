# Taskitty shared browser client plan

## Goal

Make the same-origin service UI a capable client for a shared Taskitty
workspace, while retaining the service revision fence that prevents one client
from replacing another client's work.

## Shipped baseline

- Account registration and sign-in, with the access token held only in browser
  `sessionStorage`.
- Workspace discovery, member management, and owner-only workspace deletion.
- Board/list/task browsing with descriptions, tags, image previews, workflow
  flags, dates, and comment counts.
- Owner/editor task creation and field-level task editing. Saves carry the
  expected workspace revision and show a conflict instead of overwriting a
  concurrent change.
- Taskitty yellow/orange/blue palette, paw motif, and responsive board layout.

## Required service work before browser parity

The browser must never write a raw SQLite snapshot. Each mutation needs a
dedicated authenticated API that changes the authoritative snapshot only when
the caller's expected revision still matches.

1. Boards and lists: create, rename, archive/delete, reorder, move lists
   between boards, and configure workflow routing.
2. Tasks: move/reorder, delete/restore, members, colors, estimates, recurrence,
   checklists/todos, milestones, and richer status fields.
3. Collaboration: comments, members/profiles, board membership, and audit
   attribution.
4. Tags: create, edit, delete, and assign/unassign.
5. Attachments: implement the filesystem object-store plan in
   `ATTACHMENT_OBJECT_STORE_PLAN.md`; browser uploads must use object hashes,
   not SQLite BLOB/base64 payloads.
6. Conflicts: return the current entity/revision on a 409 where possible. The
   client can retry only non-overlapping field changes; overlapping fields must
   be shown to the person for a deliberate choice.

## Client milestones

1. Replace the current compact script with small state/render/API modules once
   there are enough mutation surfaces to justify a build step. Keep it
   same-origin and dependency-light until then.
2. Add task detail, comments, tags, checklist, and attachment panels first;
   these make the board usable without changing board topology.
3. Add board/list administration and drag/drop only after revision-safe move
   APIs exist.
4. Add accessible keyboard interactions, mobile layout tests, and an
   authenticated browser smoke suite against a disposable workspace.

## Non-goals and safety rules

- No global user directory or unauthenticated public boards.
- No token in localStorage, URLs, exports, or server logs.
- No direct SQLite download/edit/upload from a browser.
- Browser build/static checks do not prove deployed HTTPS, authentication,
  WebView/browser rendering, or real concurrent edits.
