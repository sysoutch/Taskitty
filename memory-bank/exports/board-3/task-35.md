# Task: Redesign Preferences workspace (id=35)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-03T21:24:01.138Z
- **Tags:** UI review

## Description

Replace the narrow developer settings modal with a full Preferences workspace: navigation, real theme cards, active-workspace context, structured automation server panels, and a masked-by-default API token.

## Comments (3)

> **unknown** — 2026-09-03T21:25:46.286Z
> Audit result: Preferences is still a narrow developer modal with an empty General tab and an exposed token field; Mind Map is a single root plus stacked textarea instead of a connected canvas; Workspaces is a flat database list; Milestones lacks the reference's category identity/detail rail; Flowchart composition is usable but needs a proper viewport/header treatment; Blog is structurally closest and needs visual hierarchy rather than a rewrite.

> **unknown** — 2026-09-03T21:45:28.796Z
> Implemented direction: full Preferences workspace with left navigation, live theme-card previews, workspace context, structured automation panels, and a masked credential field.

> **unknown** — 2026-09-03T21:46:06.919Z
> Outcome: Preferences now matches the reference hierarchy with navigation, real theme previews, workspace context, automation cards, and a masked token. Relevant files: frontend/src/app.rs, frontend/style/scss/views/_settings.scss, scripts/e2e-desktop.js. Verification: release WASM/CSS/native builds and live WebView captures passed; preferences-privacy reports tokenInputType=password, tokenValueRead=false, and no browser events.

