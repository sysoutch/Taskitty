# View headers

Every top-level view header carries the `view-header` class. Its authoritative
rendered styles live in `scss/base/_view-header.scss`, loaded last by
`scss/main.scss`. View-specific styles may arrange actions and content, but
must not redefine the shared shell-gradient header surface, border, padding, typography,
kicker, description spacing, or responsive breakpoints.

After changing a header, run `npm run css`, `npm run wasm`, and
`npm run dist-css`. With the browser development server running, use
`node scripts/e2e-header-qa.js` from the repository root to compare all
11 headers in desktop light/dark and narrow layouts and capture screenshots
under `test-results/visual-qa/task222-header-contract/`.

The Flow Chart header shows the fixed view title; its editable diagram name
lives in a separate labeled bar below the header. Blog posts keeps the shared
header flush with the view edges; only the workbench has inner content padding.

The left sidebar keeps workspace group and workspace selection in every view,
while board search appears only in Boards. Notes uses that same sidebar for its single filterable note list
with title, snippet, and selection state; the Notes editor has no second list.
Run `node scripts/e2e-sidebar-qa.js` to check this navigation in the browser.
Flow Chart uses the same left sidebar for its component and structure palette;
the diagram canvas starts beside it, while the inspector remains on the right.
