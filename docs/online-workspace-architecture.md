# Online Workspaces: Online-first with local fallback

## Decision

An online workspace is an authoritative, versioned Taskitty SQLite snapshot on
`taskitty.urage.net`. Each desktop keeps a normal Unity-compatible SQLite cache
so the existing app and Unity can still open it locally. The user can choose a
local workspace or an online workspace in the desktop UI; choosing online opens
its cache and synchronizes it deliberately.

This is not a cosmetic remote toggle and it is not a direct PostgreSQL driver
swap. The normal Taskitty SQLite file remains the on-device format.

## Sync contract

1. The service owns a workspace id, monotonic revision, latest SQLite snapshot,
   and members with `owner`, `editor`, or `viewer` role.
2. The desktop records the revision used to create its local cache.
3. Pull downloads a newer snapshot only after the local cache is safely backed
   up. Push sends the local snapshot with its expected revision.
4. The server accepts a push only when the expected revision equals its current
   revision, then increments it atomically. A mismatch is a visible conflict,
   never a silent overwrite.
5. A conflict UI offers: pull server copy (keeping a dated local backup), keep
   local copy only, or force-push for owners after explicit confirmation.
6. Offline use stays available from the local cache. Changes wait for an
   explicit sync; automatic background sync can be added only after the
   revision/conflict path is proven.

## Implementation sequence

1. ~~Add server workspace/membership/snapshot endpoints and revision tests.~~
   Complete: `/v1/workspaces`, membership routes, snapshot pull/push and a
   `409 Conflict` revision fence are implemented in `global-data-service`.
2. Desktop settings now provide Local / Online mode guidance, a configurable
   service URL, OS-credential-store bearer token, remote workspace list, and
   safe download/open into a validated cache. The token is never written to
   `workspaces.json` or returned to the frontend.
3. Desktop can now create an online workspace from the active local database,
   pull/open a remote workspace into a validated backed-up cache, and push the
   active online cache using its expected revision. Snapshot creation uses
   SQLite's backup API so WAL-backed local changes are included. A stale push
   remains a visible `409 Conflict`; owner force-push and conflict-choice UI
   remain follow-up work.
4. Add the Workspace Settings UI: Local / Online mode, sign-in, workspace
   picker, sync status, pull/push, fallback and conflict actions.
5. Validate against the deployed HTTPS service with two desktop caches and a
   deliberate concurrent-edit conflict.

## Non-goals for the first sync release

- Per-card real-time merging. Snapshot revision conflicts protect data but do
  not automatically merge independent SQLite changes.
- Silent migration of any existing local workspace. The user must explicitly
  create an online workspace from a selected local file or select an existing
  remote workspace.
