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
