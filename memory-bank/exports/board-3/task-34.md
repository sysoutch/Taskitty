# Task: Match Calendar and Outlook reference compositions (id=34)

> Exported from Taskitty at `2026-09-14T14:53:01.879Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-03T19:38:15.287Z
- **Tags:** UI review

## Description

Correct the earlier visual approach by reproducing the generated references' actual information architecture: Calendar month plus agenda rail, Outlook dashboard panels and data charts, richer color-coded surfaces and purposeful icons, using only real Taskitty data.

## Comments (2)

> **unknown** — 2026-09-03T19:53:35.819Z
> Direction implemented: replaced the earlier flat visual treatment with the reference compositions themselves—Calendar month plus agenda, Outlook KPI/quality/capacity/health dashboard, and Progress completion donut plus real KPI cards. All figures are derived from the active workspace.

> **unknown** — 2026-09-03T19:54:17.457Z
> Outcome: Calendar now has the reference's month-grid plus upcoming-agenda composition; Progress Report has a real completion donut and completed/open/released KPI strip; Project Outlook has real KPI, forecast-quality, weekly-capacity, and forecast-health regions. Relevant files: frontend/src/calendar.rs, frontend/src/report.rs, frontend/src/outlook.rs, frontend/style/scss/views/_visual-polish.scss. Verification: npm wasm:release, css, dist-css, cargo release build, and live desktop capture test-results/desktop-e2e/views-reference-dashboard all passed; browserEvents was empty.

