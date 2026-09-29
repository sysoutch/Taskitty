# Taskitty shared browser client plan

## Goal

Make the same-origin service UI a capable client for a shared Taskitty
workspace, while retaining the service revision fence that prevents one client
from replacing another client's work.

## Shipped baseline

- Sign-in only, with the access token held only in browser `sessionStorage`.
  Browser self-registration is intentionally absent; account provisioning stays
  under the server administrator's explicit registration policy.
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

1. **In progress:** replace the compact script with the standalone
  `web/` TypeScript/Vite application. It now has distinct API, public-board,
  and backstage publishing modules, is built inside the service Docker image,
  and is served same-origin directly at `/`; `/backstage` is its private entry.
  The public welcome page explains Taskitty and only shows the Backstage switch
  to browsers with a sign-in session. Continue splitting features by domain; it
  must never import source from the desktop repository.
2. Add task detail, comments, tags, checklist, and attachment panels first;
   these make the board usable without changing board topology.
3. Add board/list administration and drag/drop only after revision-safe move
   APIs exist.
4. Add accessible keyboard interactions, mobile layout tests, and an
   authenticated browser smoke suite against a disposable workspace.

## Public-board extension (2026-09-29)

The service now has a separate public-dashboard requirement. This is an
intentional exception to the former rule against unauthenticated boards:
publication must be owner-controlled, opt-in per board, use opaque public IDs,
and filter hidden lists plus every disabled field before a response leaves the
service. The public dashboard and backstage UI remain independent TypeScript
service assets; they never import Taskitty Rust source.

## Non-goals and safety rules

- No global user directory or unauthenticated private boards. A public board
  exists only through explicit owner publication and its filtered public route.
- No token in localStorage, URLs, exports, or server logs.
- No direct SQLite download/edit/upload from a browser.
- Do not prefetch attachment objects during workspace/board load or pull.
  Download them only after an explicit user action, with hash verification.
- Browser build/static checks do not prove deployed HTTPS, authentication,
  WebView/browser rendering, or real concurrent edits.

## Audit after the current implementation (2026-09-29)

- Done: public-dashboard/backstage routing, owner-controlled publication and
  response redaction, modular TypeScript client foundation, login/session
  handling, restored Taskitty paw/palette styling across the welcome and
  Backstage screens, root URL serving, public product introduction, workspace
  discovery, public settings forms, private board/task browsing, revision-fenced
  task editing, and revision-fenced comment creation.
- Fixed: shared-board detail queries now follow Taskitty's actual `comment`
  schema (which has no soft-delete column); previously the comment count query
  made populated boards fail to load.
- Still required for browser parity: task creation, tag, checklist, member,
  board/list, and attachment APIs plus their UI; keyboard/mobile/browser smoke
  coverage.
- Attachment sync now protects existing desktop shared-workspace pushes by
  uploading missing managed hashes first and rejecting unmanifested snapshot
  keys server-side. Pull/download, Android support, and browser uploads remain
  separate unimplemented phases.
